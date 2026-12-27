/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

//! Shows a flow of `lorius-media-interposer` from the surfaces of its writer, without copying.

#[cfg(target_os = "macos")]
#[path = "flow/macos.rs"]
mod platform;
#[cfg(windows)]
#[path = "flow/windows.rs"]
mod platform;

use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use lorius_gfx::{
    Alpha, Chroma, ChromaSiting, Device, Result as GpuResult, TextureFormat, Yuv, YuvMatrix,
    YuvRange, YuvTextures,
};
use lorius_media_interposer as media;
use lorius_media_interposer::{
    Clock, ClockId, Error, FlowId, FlowReader, Grain, HostClock, PixelFormat, Primaries, Transfer,
    VideoFormat,
};

use super::{SurfaceCx, SurfaceFrame, SurfaceSource};
use crate::image::store::Textures;

/// Between attempts to open a flow, and between checks for its writer while no grain comes.
const CHECK_INTERVAL: Duration = Duration::from_millis(250);

/// Shows the video of a flow: at each frame of the window the latest grain, or the one that
/// [`delay`](Self::delay) tells.
pub struct FlowSource {
    domain: PathBuf,
    flow: FlowId,
    state: RefCell<State>,
}

#[derive(Default)]
struct State {
    delay: Option<Duration>,
    clocks: Vec<(ClockId, Arc<dyn Clock>)>,
    device: Option<Device>,
    reader: Option<FlowReader>,
    /// The latest index as the reader first saw one.
    first: Option<u64>,
    checked: Option<Duration>,
    /// The grain last taken from the reader.
    index: Option<u64>,
    latest: Option<SurfaceFrame>,
    /// Of the surfaces of the ring that is read.
    textures: Vec<(media::Surface, Textures)>,
    warned: Option<String>,
    /// As `warned`, of why the latest grain shows in spite of a delay.
    undelayed: Option<String>,
}

/// Shows nothing until the flow has a writer and a grain. While no grain comes, the last one
/// stays; without a writer nothing shows until another starts the flow again. The flow's
/// `max_hold` must be at least 3, for the grains the GPU still draws.
pub fn flow_source(domain: impl Into<PathBuf>, flow: FlowId) -> Rc<FlowSource> {
    Rc::new(FlowSource {
        domain: domain.into(),
        flow,
        state: RefCell::default(),
    })
}

impl SurfaceSource for FlowSource {
    fn frame(&self, cx: &SurfaceCx) -> Option<SurfaceFrame> {
        let mut state = self.state.borrow_mut();
        let device = cx.device();
        if !state.device.as_ref().is_some_and(|d| d.is_same(device)) {
            state.close();
            state.device = Some(device.clone());
            state.latest = None;
        }
        if let Err(e) = self.poll(&mut state, cx) {
            state.warn(&self.flow, e.to_string());
        }
        state.latest.clone().filter(|frame| !cx.shows(frame))
    }
}

impl FlowSource {
    /// Shows each grain `delay` after its time, by the clock of the flow, as closely as the
    /// frames of the window allow. Flows of the same clock that are given the same delay show
    /// together, and sound can be played along with them. The delay may be changed at any time.
    ///
    /// It has to be longer than grains take to come, and the flow's `history` has to cover it.
    /// Where a grain cannot be told by its time, as without the clock, the latest shows and why
    /// is logged.
    pub fn delay(self: Rc<Self>, delay: Duration) -> Rc<Self> {
        self.state.borrow_mut().delay = Some(delay);
        self
    }

    /// Gives the clock that flows name `id`, as
    /// [`Instance::with_clock`](media::Instance::with_clock) does. [`delay`](Self::delay) needs
    /// it unless the flow is on a clock of the system.
    pub fn clock(self: Rc<Self>, id: impl Into<ClockId>, clock: Arc<dyn Clock>) -> Rc<Self> {
        let mut state = self.state.borrow_mut();
        state.clocks.push((id.into(), clock));
        state.close();
        drop(state);
        self
    }

    fn poll(&self, state: &mut State, cx: &SurfaceCx) -> media::Result<()> {
        let (device, now) = (cx.device(), cx.time());
        let due = |state: &State| {
            let checked = state.checked;
            checked.is_none_or(|at| now.saturating_sub(at) >= CHECK_INTERVAL)
        };
        if state.reader.is_none() {
            if !due(state) {
                return Ok(());
            }
            state.checked = Some(now);
            let mut instance = platform::instance(&self.domain, device)?;
            for (id, clock) in &state.clocks {
                instance = instance.with_clock(id.clone(), Arc::clone(clock));
            }
            match instance.create_flow_reader(&self.flow) {
                Ok(reader) => state.reader = Some(reader),
                Err(Error::FlowNotFound(_) | Error::FlowInactive(_)) => return Ok(()),
                Err(e) => return Err(e),
            }
        }
        let taken = match state.take_due(cx.until_shown) {
            Ok(taken) => taken,
            Err(e) => {
                tell(&mut state.undelayed, &self.flow, e);
                state.take_latest()
            }
        };
        match taken {
            Ok(Some(grain)) => {
                state.checked = Some(now);
                state.index = Some(grain.index());
                state.show(&self.flow, grain, device)
            }
            Ok(None) => {
                if due(state) {
                    let active = state.reader.as_ref().is_some_and(FlowReader::is_active);
                    state.checked = Some(now);
                    if !active {
                        state.stop();
                    }
                }
                Ok(())
            }
            Err(Error::FlowInactive(_)) => {
                state.stop();
                Ok(())
            }
            // The last picture stays until the flow is open again.
            Err(Error::Detached) => {
                state.close();
                Ok(())
            }
            Err(Error::GrainNotReady(_) | Error::GrainUnavailable(_)) => Ok(()),
            Err(e) => Err(e),
        }
    }
}

impl State {
    /// The latest grain, unless it was the last one taken.
    fn take_latest(&self) -> media::Result<Option<Grain>> {
        let reader = self.reader.as_ref().expect("open");
        let latest = reader.current_index();
        match latest.filter(|&latest| Some(latest) != self.index) {
            Some(latest) => reader.get_grain_non_blocking(latest).map(Some),
            None => Ok(None),
        }
    }

    /// The grain for a frame that shows `until_shown` from now, unless it was the last one
    /// taken. Fails with why there is no telling which it is.
    fn take_due(&mut self, until_shown: Duration) -> Result<media::Result<Option<Grain>>, String> {
        let Some(delay) = self.delay else {
            return Ok(self.take_latest());
        };
        let reader = self.reader.as_ref().expect("open");
        let Some(latest) = reader.current_index() else {
            return Ok(Ok(None));
        };
        let first = *self.first.get_or_insert(latest);
        let shown_at = || {
            let (time, host) = reader.clock()?.now_with_host()?;
            let since = HostClock.now()?.saturating_duration_since(host);
            Ok(time + since + until_shown)
        };
        let shown_at = shown_at().map_err(|e: Error| format!("shown without a delay: {e}"))?;
        match reader.get_grain_at_non_blocking(shown_at.saturating_sub(delay)) {
            Ok(grain) => Ok(Ok(Some(grain).filter(|g| Some(g.index()) != self.index))),
            Err(Error::TimeNotReady(_)) => {
                Err("shown without a delay: its grains have no times".into())
            }
            Err(Error::TimeUnavailable(_)) => {
                let definition = reader.definition();
                let slots = u64::from(definition.max_hold) + u64::from(definition.history) + 1;
                // Grains that came since are overwritten before they are due.
                if latest - first >= slots {
                    return Err("shown without a delay: its history is shorter than that".into());
                }
                Ok(Ok(None))
            }
            Err(e) => Ok(Err(e)),
        }
    }

    fn close(&mut self) {
        self.reader = None;
        self.first = None;
        self.checked = None;
        self.index = None;
        self.textures.clear();
    }

    fn stop(&mut self) {
        self.close();
        self.latest = self.latest.take().map(|_| SurfaceFrame::empty());
    }

    fn show(&mut self, flow: &FlowId, grain: Grain, device: &Device) -> media::Result<()> {
        let surface = grain.surface()?;
        let format = *surface.format();
        let made = self.textures.iter().find(|(s, _)| s.same_image(surface));
        let textures = match made {
            Some((_, textures)) => textures.clone(),
            None => {
                let textures = match textures(surface, &format, device) {
                    Ok(textures) => textures,
                    Err(e) => {
                        self.warn(flow, e.to_string());
                        return Ok(());
                    }
                };
                self.textures.push((surface.clone(), textures.clone()));
                textures
            }
        };
        let color = format.color;
        if color.primaries != Primaries::Bt709
            || matches!(color.transfer, Transfer::Pq | Transfer::Hlg)
        {
            self.warn(flow, format!("{color:?} is shown as if it were sRGB"));
        }
        let alpha = match format.alpha {
            media::Alpha::Opaque => Alpha::Opaque,
            media::Alpha::Straight => Alpha::Straight,
            media::Alpha::Premultiplied => Alpha::Premultiplied,
        };
        self.latest = Some(SurfaceFrame::of(Some(textures), alpha).keep(grain));
        Ok(())
    }

    fn warn(&mut self, flow: &FlowId, message: String) {
        tell(&mut self.warned, flow, message);
    }
}

/// Tells `message` unless it was the `last` one told, as it may come with every frame.
fn tell(last: &mut Option<String>, flow: &FlowId, message: String) {
    if last.as_ref() != Some(&message) {
        eprintln!("[lorius] flow {flow}: {message}");
        *last = Some(message);
    }
}

fn textures(
    surface: &media::Surface,
    format: &VideoFormat,
    device: &Device,
) -> GpuResult<Textures> {
    let color = |format| platform::whole(device, surface, format).map(Textures::Color);
    let plane = |i, format| platform::plane(device, surface, i, format);
    let (luma, chroma) = match format.pixel_format {
        PixelFormat::Rgba8 => return color(TextureFormat::Rgba8),
        PixelFormat::Bgra8 => return color(TextureFormat::Target),
        PixelFormat::Nv12 => (TextureFormat::R8, TextureFormat::Rg8),
        PixelFormat::P010 | PixelFormat::P210 => (TextureFormat::R16, TextureFormat::Rg16),
    };
    let yuv = format.yuv.expect("given for formats with chroma");
    Ok(Textures::Yuv(YuvTextures {
        luma: plane(0, luma)?,
        chroma: Chroma::CbCr(plane(1, chroma)?),
        yuv: Yuv {
            matrix: match yuv.matrix {
                media::YuvMatrix::Bt601 => YuvMatrix::Bt601,
                media::YuvMatrix::Bt709 => YuvMatrix::Bt709,
                media::YuvMatrix::Bt2020 => YuvMatrix::Bt2020,
            },
            range: match yuv.range {
                media::YuvRange::Limited => YuvRange::Limited,
                media::YuvRange::Full => YuvRange::Full,
            },
            siting: match yuv.siting {
                media::ChromaSiting::Center => ChromaSiting::Center,
                media::ChromaSiting::Left => ChromaSiting::Left,
                media::ChromaSiting::TopLeft => ChromaSiting::TopLeft,
            },
        },
    }))
}
