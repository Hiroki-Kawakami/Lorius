/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

//! Keeps the pictures all windows show: reads each once, on other threads, and draws it again
//! for the sizes it shows at. What nothing shows for a while is let go.

use std::cell::{Cell, OnceCell, RefCell};
use std::collections::HashMap;
use std::path::Path;
use std::rc::Rc;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;

use lorius_gfx::{Chroma, Device, Result as GpuResult, Texture, YuvTextures};

use super::decode::{Decoder, Decoders, Encoded, Picture, guarded};
use super::pixels::{ChromaLevels, Levels, Pixels, Raster};
use super::{Extent, Image, ImageStatus, Key, Origin};
use crate::core::assets::AssetFile;
use crate::core::state::{State, state};
use crate::platform::Waker;

/// How many pictures of windows one that does not show is kept for.
const KEPT: u64 = 120;
const MOST_THREADS: usize = 4;

/// What draws a picture. A thread that draws it has it meanwhile.
pub(super) enum Source {
    Picture(Box<dyn Picture>),
    Pixels(Arc<Pixels>),
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Progress {
    Loading,
    /// With its own size in pixels.
    Ready(Extent),
    Failed(Rc<str>),
}

/// The textures of a picture for a size it shows at.
pub(crate) struct Drawn {
    asked: Extent,
    pub(crate) size: Extent,
    /// Until there are textures.
    raster: RefCell<Option<Raster>>,
    textures: OnceCell<Textures>,
    used: Cell<u64>,
}

#[derive(Clone)]
pub(crate) enum Textures {
    Color(Texture),
    Yuv(YuvTextures),
}

impl Textures {
    /// The one that is as large as the picture.
    pub(crate) fn first(&self) -> &Texture {
        match self {
            Self::Color(texture) | Self::Yuv(YuvTextures { luma: texture, .. }) => texture,
        }
    }
}

impl Drawn {
    pub(crate) fn textures(&self) -> Option<&Textures> {
        self.textures.get()
    }

    fn upload(&self, device: &Device) -> GpuResult<()> {
        if let Some(raster) = self.raster.take() {
            let _ = self.textures.set(raster.upload(device)?);
        }
        Ok(())
    }

    /// Whether it was drawn just as large as asked, as what has no pixels of its own is.
    fn is_exact(&self) -> bool {
        self.asked == self.size
    }

    fn covers(&self, size: Extent) -> bool {
        self.size.0 >= size.0 && self.size.1 >= size.1
    }

    /// Whether drawing for `wanted` would give nothing better.
    fn suits(&self, wanted: Extent, own: Extent) -> bool {
        self.asked == wanted || !self.is_exact() && (self.covers(wanted) || self.covers(own))
    }
}

/// What a node shows of a picture. It stays in the store as long as this is held.
pub(crate) struct Showing {
    pub(crate) _entry: Rc<Entry>,
    pub(crate) _drawn: Option<Rc<Drawn>>,
}

impl Raster {
    fn upload(self, device: &Device) -> GpuResult<Textures> {
        let texture = |levels: Levels| {
            let first = &levels.all[0];
            let count = levels.all.len() as u32;
            let texture =
                device.texture_with_levels(first.width, first.height, levels.format, count)?;
            for (at, level) in levels.all.iter().enumerate() {
                let row = level.width as usize * levels.format.bytes_per_pixel();
                texture.write_level(at as u32, &level.bytes, row);
            }
            Ok(texture)
        };
        Ok(match self {
            Self::Color(levels) => Textures::Color(texture(levels)?),
            Self::Yuv { yuv, luma, chroma } => Textures::Yuv(YuvTextures {
                luma: texture(luma)?,
                chroma: match chroma {
                    ChromaLevels::CbCr(both) => Chroma::CbCr(texture(both)?),
                    ChromaLevels::CrCb(both) => Chroma::CrCb(texture(both)?),
                    ChromaLevels::Apart(cb, cr) => Chroma::Apart(texture(cb)?, texture(cr)?),
                },
                yuv,
            }),
        })
    }
}

/// A picture as the store keeps it, for as long as something else holds it too.
pub(crate) struct Entry {
    origin: Origin,
    progress: State<Progress>,
    source: RefCell<Option<Source>>,
    drawings: RefCell<Vec<Rc<Drawn>>>,
    /// A thread is at it.
    pending: Cell<bool>,
    used: Cell<u64>,
}

impl Entry {
    /// Its own size in pixels, once that is known.
    pub(crate) fn size(&self) -> Option<Extent> {
        match self.progress.get() {
            Progress::Ready(size) => Some(size),
            _ => None,
        }
    }

    pub(crate) fn progress(&self) -> &State<Progress> {
        &self.progress
    }

    fn fail(&self, why: &str) {
        let name = match &self.origin {
            Origin::File(path) => path.display().to_string(),
            Origin::Encoded(data) => format!("of {} bytes", data.len()),
            Origin::Pixels(pixels) => format!("of {}x{} pixels", pixels.width, pixels.height),
            Origin::Embedded(name, _) | Origin::Bundled(name) => (*name).into(),
            Origin::Variants(_) => unreachable!("a variant was picked"),
        };
        eprintln!("[lorius] image {name}: {why}");
        self.source.take();
        self.progress.set(Progress::Failed(why.into()));
    }
}

impl Progress {
    pub(crate) fn status(self, image: &Image) -> ImageStatus {
        match self {
            Self::Loading => ImageStatus::Loading,
            Self::Ready(size) => ImageStatus::Ready(image.points(size)),
            Self::Failed(why) => ImageStatus::Failed(why),
        }
    }
}

enum Outcome {
    Opened(Result<(Source, Extent), String>),
    Drawn {
        source: Source,
        asked: Extent,
        raster: Result<Raster, String>,
    },
}

type Job = Box<dyn FnOnce() -> (Key, Outcome) + Send>;

struct Workers {
    jobs: Sender<Job>,
    done: Receiver<(Key, Outcome)>,
}

impl Workers {
    fn new(waker: &Waker) -> Self {
        let (jobs, waiting) = channel::<Job>();
        let (finished, done) = channel();
        let waiting = Arc::new(Mutex::new(waiting));
        let threads = thread::available_parallelism().map_or(1, |n| n.get().min(MOST_THREADS));
        for _ in 0..threads {
            let (waiting, finished) = (Arc::clone(&waiting), finished.clone());
            let waker = Waker::clone(waker);
            let work = move || {
                loop {
                    let next = waiting.lock().unwrap_or_else(PoisonError::into_inner);
                    let Ok(job) = next.recv() else {
                        return;
                    };
                    drop(next);
                    if finished.send(job()).is_err() {
                        return;
                    }
                    waker();
                }
            };
            let started = thread::Builder::new().name("images".into()).spawn(work);
            if let Err(e) = started {
                eprintln!("[lorius] a thread for images: {e}");
            }
        }
        Self { jobs, done }
    }
}

#[derive(Default)]
struct Store {
    entries: RefCell<HashMap<Key, Rc<Entry>>>,
    decoders: RefCell<Decoders>,
    waker: OnceCell<Waker>,
    workers: OnceCell<Workers>,
    /// Counts pictures of windows.
    frame: Cell<u64>,
    /// How many pictures threads are at.
    pending: Cell<usize>,
    changes: Cell<Changes>,
}

/// Counts what changed about any picture.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub(crate) struct Changes {
    pub(crate) sizes: u64,
    pub(crate) looks: u64,
}

/// Clones refer to the same store.
#[derive(Clone, Default)]
pub(crate) struct Images(Rc<Store>);

impl Images {
    /// Has other threads do the work from now on, and `waker` called when
    /// [`receive`](Self::receive) has something to do. Until then, work is done at once.
    pub(crate) fn start(&self, waker: Waker) {
        let _ = self.0.waker.set(waker);
    }

    pub(crate) fn register(&self, decoder: impl Decoder) {
        self.0.decoders.borrow_mut().register(decoder);
    }

    pub(crate) fn decoders(&self) -> Decoders {
        self.0.decoders.borrow().clone()
    }

    pub(crate) fn changes(&self) -> Changes {
        self.0.changes.get()
    }

    /// Whether threads are at some picture.
    #[cfg(feature = "automation")]
    pub(crate) fn is_loading(&self) -> bool {
        self.0.pending.get() > 0
    }

    /// The entry of `image`, which is opened if it is not.
    pub(crate) fn entry(&self, image: &Image) -> Rc<Entry> {
        let key = image.origin.key();
        if let Some(entry) = self.0.entries.borrow().get(&key) {
            entry.used.set(self.0.frame.get());
            return Rc::clone(entry);
        }
        let entry = Rc::new(Entry {
            origin: image.origin.clone(),
            progress: state(Progress::Loading),
            source: RefCell::new(None),
            drawings: RefCell::default(),
            pending: Cell::new(false),
            used: Cell::new(self.0.frame.get()),
        });
        let known = Rc::clone(&entry);
        self.0.entries.borrow_mut().insert(key.clone(), known);
        if let Origin::Pixels(pixels) = &entry.origin {
            let opened = pixels.check().map(|()| {
                let size = (pixels.width, pixels.height);
                (Source::Pixels(Arc::clone(pixels)), size)
            });
            self.opened(&entry, opened);
            return entry;
        }
        let (origin, decoders) = (entry.origin.clone(), self.0.decoders.borrow().clone());
        self.run(
            &entry,
            Box::new(move || (key, Outcome::Opened(open(&origin, &decoders)))),
        );
        entry
    }

    /// The picture of `entry` for showing it `wanted` large. Until there is one, that is the best
    /// there is.
    pub(crate) fn drawn(
        &self,
        entry: &Rc<Entry>,
        wanted: Extent,
        device: &Device,
    ) -> Option<Rc<Drawn>> {
        let own = entry.size()?;
        let suiting = |entry: &Entry| {
            let drawings = entry.drawings.borrow();
            let suiting = drawings.iter().filter(|drawn| drawn.suits(wanted, own));
            // One just for this size, or else the smallest.
            let best = suiting.min_by_key(|drawn| (drawn.asked != wanted, drawn.size));
            best.cloned()
        };
        let mut found = suiting(entry);
        if found.is_none() {
            self.draw(entry, wanted);
            found = suiting(entry).or_else(|| {
                let drawings = entry.drawings.borrow();
                let covering = drawings.iter().filter(|drawn| drawn.covers(wanted));
                let smallest = covering.min_by_key(|drawn| drawn.size);
                let any = smallest.or_else(|| drawings.iter().max_by_key(|drawn| drawn.size));
                any.cloned()
            });
        }
        let found = found?;
        found.used.set(self.0.frame.get());
        if let Err(e) = found.upload(device) {
            entry.fail(&e.to_string());
            self.changed(|changes| changes.sizes += 1);
            return None;
        }
        Some(found)
    }

    fn draw(&self, entry: &Rc<Entry>, wanted: Extent) {
        let Some(mut source) = entry.source.take() else {
            return;
        };
        let key = entry.origin.key();
        let job = move || {
            let raster = match &mut source {
                Source::Picture(picture) => {
                    guarded(|| picture.draw(wanted)).and_then(|pixels| pixels.raster(wanted))
                }
                Source::Pixels(pixels) => pixels.raster(wanted),
            };
            let outcome = Outcome::Drawn {
                source,
                asked: wanted,
                raster,
            };
            (key, outcome)
        };
        self.run(entry, Box::new(job));
    }

    fn run(&self, entry: &Entry, job: Job) {
        entry.pending.set(true);
        self.0.pending.set(self.0.pending.get() + 1);
        let job = match self.0.waker.get() {
            Some(waker) => {
                let workers = self.0.workers.get_or_init(|| Workers::new(waker));
                match workers.jobs.send(job) {
                    Ok(()) => return,
                    // No thread could be started.
                    Err(unsent) => unsent.0,
                }
            }
            None => job,
        };
        let (key, outcome) = job();
        self.finish(&key, outcome);
    }

    /// Takes what threads have done.
    pub(crate) fn receive(&self) {
        let Some(workers) = self.0.workers.get() else {
            return;
        };
        while let Ok((key, outcome)) = workers.done.try_recv() {
            self.finish(&key, outcome);
        }
    }

    fn finish(&self, key: &Key, outcome: Outcome) {
        self.0.pending.set(self.0.pending.get() - 1);
        let Some(entry) = self.0.entries.borrow().get(key).cloned() else {
            return;
        };
        entry.pending.set(false);
        match outcome {
            Outcome::Opened(opened) => self.opened(&entry, opened),
            Outcome::Drawn {
                source,
                asked,
                raster: Ok(raster),
            } => {
                entry.source.replace(Some(source));
                let mut drawings = entry.drawings.borrow_mut();
                drawings.retain(|drawn| Rc::strong_count(drawn) > 1);
                drawings.push(Rc::new(Drawn {
                    asked,
                    size: raster.size(),
                    raster: RefCell::new(Some(raster)),
                    textures: OnceCell::new(),
                    used: Cell::new(self.0.frame.get()),
                }));
                self.changed(|changes| changes.looks += 1);
            }
            Outcome::Drawn {
                raster: Err(why), ..
            } => {
                entry.fail(&why);
                self.changed(|changes| changes.sizes += 1);
            }
        }
    }

    fn opened(&self, entry: &Entry, opened: Result<(Source, Extent), String>) {
        match opened {
            Ok((source, size)) => {
                entry.source.replace(Some(source));
                entry.progress.set(Progress::Ready(size));
            }
            Err(why) => entry.fail(&why),
        }
        self.changed(|changes| changes.sizes += 1);
    }

    fn changed(&self, change: impl FnOnce(&mut Changes)) {
        let mut changes = self.0.changes.get();
        change(&mut changes);
        self.0.changes.set(changes);
    }

    /// Starts a picture of a window, and lets go of what was not in any for long.
    pub(crate) fn begin_frame(&self) {
        let frame = self.0.frame.get() + 1;
        self.0.frame.set(frame);
        let keep = |held: bool, used: &Cell<u64>| {
            if held {
                used.set(frame);
            }
            frame - used.get() <= KEPT
        };
        self.0.entries.borrow_mut().retain(|_, entry| {
            let mut drawings = entry.drawings.borrow_mut();
            drawings.retain(|drawn| keep(Rc::strong_count(drawn) > 1, &drawn.used));
            keep(
                Rc::strong_count(entry) > 1 || entry.pending.get(),
                &entry.used,
            )
        });
    }

    /// Lets go of what was made with a device, before another is drawn with.
    pub(crate) fn forget_device(&self) {
        for entry in self.0.entries.borrow().values() {
            entry.drawings.borrow_mut().clear();
        }
    }
}

pub(super) fn open(origin: &Origin, decoders: &Decoders) -> Result<(Source, Extent), String> {
    let (data, path): (_, Option<&Path>) = match origin {
        Origin::File(path) => {
            let data = std::fs::read(path).map_err(|e| e.to_string())?;
            (Arc::new(data.into()), Some(path))
        }
        Origin::Encoded(data) => (Arc::clone(data), None),
        Origin::Embedded(name, data) => (Arc::new((*data).into()), Some(Path::new(name))),
        Origin::Bundled(path) => {
            let data = AssetFile::bundled(path).read().map_err(|e| e.to_string())?;
            (Arc::new(data), Some(Path::new(path)))
        }
        Origin::Pixels(_) | Origin::Variants(_) => unreachable!("opened without a thread"),
    };
    let picture = decoders.open(&Encoded::new(data, path))?;
    let size = guarded(|| Ok(picture.size()))?;
    if size.0 == 0 || size.1 == 0 {
        return Err("the picture has no pixels".into());
    }
    Ok((Source::Picture(picture), size))
}
