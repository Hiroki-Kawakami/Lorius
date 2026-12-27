/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

use std::collections::BTreeSet;
use std::fs::{File, OpenOptions, TryLockError};
use std::io;
use std::path::Path;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use crate::files;
use crate::lock::Lock;
use crate::ring::{NO_CURSOR, READER_ACTIVE, READER_DETACHED, READER_FREE, Ring};
use crate::sys::{Gpu, HostView, Listener};
use crate::{Error, FlowDefinition, FlowId, FlowKind, Result, Storage, Surface};

/// A writer that ends without closing its ring wakes nobody, so waits are cut into pieces this
/// long to notice it.
const WRITER_CHECK_INTERVAL: Duration = Duration::from_millis(100);

/// Reads the grains of one flow. Grains it hands out stay protected from the writer until they
/// are dropped, as long as each is dropped before the writer commits `max_hold` indexes later;
/// a reader that holds one longer is detached and fails with [`Error::Detached`] from then on.
pub struct FlowReader {
    shared: Arc<Shared>,
}

/// A committed grain, held until dropped. Can be sent to another thread, for example to be
/// dropped when GPU work reading it completes.
pub struct Grain {
    shared: Arc<Shared>,
    slot: usize,
    index: u64,
    host: OnceLock<HostView>,
    surface: OnceLock<Surface>,
}

struct Shared {
    definition: FlowDefinition,
    ring: Ring,
    listener: Listener,
    /// The surface of each slot in a gpu flow.
    surfaces: Vec<Surface>,
    gpu: Gpu,
    /// Whether `surfaces` are on `gpu`, and not only readable through host memory.
    in_place: bool,
    /// Surfaces that grains not usable in place are copied into, per slot, made on first use.
    local_surfaces: Mutex<Vec<Option<Surface>>>,
    entry: usize,
    /// Indexes of the grains handed out and not yet dropped.
    held: Mutex<Vec<u64>>,
    writer_lock: File,
    _lock: Lock,
}

impl FlowReader {
    pub(crate) fn open(
        definition: FlowDefinition,
        flow_dir: &Path,
        shm_name: &str,
        writer_lock: &Path,
        gpu: &Gpu,
    ) -> Result<Self> {
        let inactive = || Error::FlowInactive(definition.id.clone());
        let writer_lock = match File::open(writer_lock) {
            Ok(lock) => lock,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Err(inactive()),
            Err(e) => return Err(Error::io(format!("open {}", writer_lock.display()))(e)),
        };
        if !writer_alive(&writer_lock) {
            return Err(inactive());
        }
        let ring = match Ring::open(shm_name, &definition) {
            Ok(ring) => ring,
            Err(Error::Io { source, .. }) if source.kind() == io::ErrorKind::NotFound => {
                return Err(inactive());
            }
            Err(e) => return Err(e),
        };
        if ring.is_closed() {
            return Err(inactive());
        }
        let mut surfaces = Vec::new();
        let mut in_place = false;
        if let (Storage::Gpu, FlowKind::Video(format)) = (definition.storage, definition.kind) {
            let adapter = ring.header().adapter.load(Ordering::SeqCst);
            let theirs = gpu
                .on(adapter)
                .map_err(Error::io("use the GPU of the writer"))?;
            in_place = theirs.is_same(gpu);
            if !in_place {
                tell_of_copies(&definition.id);
            }
            for i in 0..ring.slot_count() {
                let id = ring.slot(i).surface.load(Ordering::SeqCst);
                match Surface::open(&theirs, format, shm_name, i, id) {
                    Ok(Some(surface)) => surfaces.push(surface),
                    _ if ring.is_closed() || !writer_alive(&writer_lock) => {
                        return Err(inactive());
                    }
                    Ok(None) => {
                        return Err(Error::InvalidLayout(format!(
                            "shared memory {shm_name}: surface {id} of slot {i} not found"
                        )));
                    }
                    Err(e) => return Err(e),
                }
            }
            if ring.is_closed() || !writer_alive(&writer_lock) {
                return Err(inactive());
            }
        }
        let local_surfaces = Mutex::new(vec![None; ring.slot_count()]);
        let readers_dir = files::readers_dir(flow_dir, shm_name);
        for i in 0..ring.reader_count() {
            let path = files::reader_lock(&readers_dir, i);
            let file = match OpenOptions::new()
                .create(true)
                .truncate(false)
                .write(true)
                .open(&path)
            {
                Ok(file) => file,
                Err(e) if e.kind() == io::ErrorKind::NotFound => return Err(inactive()),
                Err(e) => return Err(Error::io(format!("open {}", path.display()))(e)),
            };
            let lock = match Lock::try_exclusive(file) {
                Ok(lock) => lock,
                Err(TryLockError::WouldBlock) => continue,
                Err(TryLockError::Error(e)) => {
                    return Err(Error::io(format!("lock {}", path.display()))(e));
                }
            };
            let listener = match Listener::open(shm_name, i) {
                Ok(listener) => listener,
                Err(e) if e.kind() == io::ErrorKind::NotFound => return Err(inactive()),
                Err(e) => return Err(Error::io(format!("wait for grains of {shm_name}"))(e)),
            };
            let entry = ring.reader(i);
            entry.cursor.store(NO_CURSOR, Ordering::SeqCst);
            entry.state.store(READER_ACTIVE, Ordering::SeqCst);
            return Ok(Self {
                shared: Arc::new(Shared {
                    definition,
                    ring,
                    listener,
                    surfaces,
                    gpu: gpu.clone(),
                    in_place,
                    local_surfaces,
                    entry: i,
                    held: Mutex::new(Vec::new()),
                    writer_lock,
                    _lock: lock,
                }),
            });
        }
        Err(Error::ReadersFull(definition.id))
    }

    pub fn definition(&self) -> &FlowDefinition {
        &self.shared.definition
    }

    /// The latest committed index.
    pub fn current_index(&self) -> Option<u64> {
        self.shared.ring.latest()
    }

    pub fn is_detached(&self) -> bool {
        self.shared.is_detached()
    }

    /// False once the writer has closed the ring or ended without closing it. No grain comes
    /// after that; a new writer of the flow starts a ring that needs a new reader.
    pub fn is_active(&self) -> bool {
        !self.shared.ring.is_closed() && writer_alive(&self.shared.writer_lock)
    }

    /// Waits up to `timeout` for grain `index` to be committed. Fails with
    /// [`Error::GrainUnavailable`] if a later grain is committed and `index` is not in the
    /// ring, because it was skipped or already overwritten.
    pub fn get_grain(&self, index: u64, timeout: Duration) -> Result<Grain> {
        self.wait(timeout, || self.lookup(index))
    }

    /// Fails with [`Error::GrainNotReady`] instead of waiting.
    pub fn get_grain_non_blocking(&self, index: u64) -> Result<Grain> {
        self.lookup(index)?.ok_or(Error::GrainNotReady(index))
    }

    /// The latest committed grain, waiting up to `timeout` for the first one.
    pub fn get_latest(&self, timeout: Duration) -> Result<Grain> {
        self.wait(timeout, || match self.shared.ring.latest() {
            Some(latest) => self.shared.acquire(latest),
            None => Ok(None),
        })
    }

    /// `None` while `index` is not committed yet.
    fn lookup(&self, index: u64) -> Result<Option<Grain>> {
        let latest = self.shared.ring.latest();
        if let Some(grain) = self.shared.acquire(index)? {
            return Ok(Some(grain));
        }
        if latest.is_some_and(|latest| latest >= index) {
            return Err(Error::GrainUnavailable(index));
        }
        Ok(None)
    }

    fn wait<T>(
        &self,
        timeout: Duration,
        mut attempt: impl FnMut() -> Result<Option<T>>,
    ) -> Result<T> {
        let ring = &self.shared.ring;
        let deadline = Instant::now().checked_add(timeout);
        loop {
            let seen = ring.header().notify.load(Ordering::SeqCst);
            if let Some(value) = attempt()? {
                return Ok(value);
            }
            if ring.is_closed() || !writer_alive(&self.shared.writer_lock) {
                return Err(Error::FlowInactive(self.shared.definition.id.clone()));
            }
            let remaining = match deadline {
                Some(deadline) => deadline.saturating_duration_since(Instant::now()),
                None => Duration::MAX,
            };
            if remaining.is_zero() {
                return Err(Error::Timeout);
            }
            self.shared.listener.wait(
                &ring.header().notify,
                seen,
                remaining.min(WRITER_CHECK_INTERVAL),
            );
        }
    }
}

impl Grain {
    pub fn index(&self) -> u64 {
        self.index
    }

    /// The grain as bytes, video as [`VideoFormat::planes`](crate::VideoFormat::planes) tells. A
    /// grain of a gpu flow is mapped, or copied where its rows are padded or its planes apart,
    /// on the first call. Contents are unspecified once the reader has been detached.
    pub fn payload(&self) -> Result<&[u8]> {
        let shared = &self.shared;
        if shared.definition.storage == Storage::Host {
            let ring = &shared.ring;
            return Ok(unsafe {
                std::slice::from_raw_parts(ring.payload(self.slot), ring.grain_size())
            });
        }
        if self.host.get().is_none() {
            let _ = self.host.set(shared.surfaces[self.slot].read()?);
        }
        Ok(self.host.get().unwrap().bytes())
    }

    /// The grain as a surface the GPU can use in place. A grain of a host flow, or on another GPU
    /// than the reader's, is copied into a surface of this reader on the first call. Its contents
    /// are valid while the grain is held. Fails with [`Error::Unsupported`] on a data flow.
    pub fn surface(&self) -> Result<&Surface> {
        let shared = &self.shared;
        let FlowKind::Video(format) = shared.definition.kind else {
            return Err(Error::Unsupported("surfaces of data flows"));
        };
        if shared.in_place {
            return Ok(&shared.surfaces[self.slot]);
        }
        if self.surface.get().is_none() {
            let surface = {
                let mut local = shared.local_surfaces.lock().unwrap();
                match &local[self.slot] {
                    Some(surface) => surface.clone(),
                    None => {
                        let surface = Surface::new(&shared.gpu, format)?;
                        local[self.slot] = Some(surface.clone());
                        surface
                    }
                }
            };
            surface.write_from(self.payload()?)?;
            let _ = self.surface.set(surface);
        }
        Ok(self.surface.get().unwrap())
    }
}

impl Drop for Grain {
    fn drop(&mut self) {
        self.host.take();
        self.surface.take();
        self.shared.release(self.index);
    }
}

impl Shared {
    fn is_detached(&self) -> bool {
        self.ring.reader(self.entry).state.load(Ordering::SeqCst) == READER_DETACHED
    }

    /// Publishes the cursor before checking the slot again, so that the writer either sees the
    /// cursor or has already marked the slot.
    fn acquire(self: &Arc<Self>, index: u64) -> Result<Option<Grain>> {
        if self.is_detached() {
            return Err(Error::Detached);
        }
        let Some(slot) = self.ring.find(index) else {
            return Ok(None);
        };
        self.hold(index);
        if self.ring.find(index) == Some(slot) && !self.is_detached() {
            return Ok(Some(Grain {
                shared: Arc::clone(self),
                slot,
                index,
                host: OnceLock::new(),
                surface: OnceLock::new(),
            }));
        }
        self.release(index);
        if self.is_detached() {
            return Err(Error::Detached);
        }
        Ok(None)
    }

    fn hold(&self, index: u64) {
        let mut held = self.held.lock().unwrap();
        held.push(index);
        self.publish_cursor(&held);
    }

    fn release(&self, index: u64) {
        let mut held = self.held.lock().unwrap();
        if let Some(i) = held.iter().position(|&h| h == index) {
            held.swap_remove(i);
        }
        self.publish_cursor(&held);
    }

    fn publish_cursor(&self, held: &[u64]) {
        let cursor = held.iter().copied().min().unwrap_or(NO_CURSOR);
        self.ring
            .reader(self.entry)
            .cursor
            .store(cursor, Ordering::SeqCst);
    }
}

impl Drop for Shared {
    fn drop(&mut self) {
        let entry = self.ring.reader(self.entry);
        entry.cursor.store(NO_CURSOR, Ordering::SeqCst);
        entry.state.store(READER_FREE, Ordering::SeqCst);
    }
}

/// Once for each flow, which may be opened again and again.
fn tell_of_copies(flow: &FlowId) {
    static TOLD: Mutex<BTreeSet<FlowId>> = Mutex::new(BTreeSet::new());
    if TOLD.lock().unwrap().insert(flow.clone()) {
        eprintln!("[media-interposer] flow {flow} is on another GPU; its grains are copied");
    }
}

/// The writer holds its lock exclusively, so a shared lock is granted only once it has ended,
/// even if it crashed without closing its ring. Holding the shared lock for a moment makes a
/// starting writer retry, which it does.
fn writer_alive(writer_lock: &File) -> bool {
    match writer_lock.try_lock_shared() {
        Ok(()) => {
            let _ = writer_lock.unlock();
            false
        }
        Err(TryLockError::WouldBlock) => true,
        Err(TryLockError::Error(e)) => {
            eprintln!("[media-interposer] checking the writer lock failed: {e}");
            true
        }
    }
}
