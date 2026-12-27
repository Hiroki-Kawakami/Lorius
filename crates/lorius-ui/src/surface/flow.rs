/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

//! Shows a flow of `lorius-media-interposer` from the surfaces of its writer, without copying.

use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::Duration;

use lorius_gfx::os::macos::DeviceExt;
use lorius_gfx::{
    Alpha, Chroma, ChromaSiting, Device, Result as GpuResult, TextureFormat, Yuv, YuvMatrix,
    YuvRange, YuvTextures,
};
use lorius_media_interposer as media;
use lorius_media_interposer::os::macos::SurfaceExt;
use lorius_media_interposer::{
    Error, FlowId, FlowReader, Grain, Instance, PixelFormat, Primaries, Transfer, VideoFormat,
};

use super::{SurfaceCx, SurfaceFrame, SurfaceSource};
use crate::image::store::Textures;

/// Between attempts to open a flow, and between checks for its writer while no grain comes.
const CHECK_INTERVAL: Duration = Duration::from_millis(250);

/// Shows the video of a flow, the latest grain at each frame of the window.
pub struct FlowSource {
    domain: PathBuf,
    flow: FlowId,
    state: RefCell<State>,
}

#[derive(Default)]
struct State {
    device: Option<Device>,
    reader: Option<FlowReader>,
    checked: Option<Duration>,
    /// The grain last taken from the reader.
    index: Option<u64>,
    latest: Option<SurfaceFrame>,
    /// Of the surfaces of the ring that is read.
    textures: Vec<(media::Surface, Textures)>,
    warned: Option<String>,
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
            state.device = Some(device.clone());
            state.textures.clear();
            state.latest = None;
            state.index = None;
        }
        if let Err(e) = self.poll(&mut state, device, cx.time()) {
            state.warn(&self.flow, e.to_string());
        }
        state.latest.clone().filter(|frame| !cx.shows(frame))
    }
}

impl FlowSource {
    fn poll(&self, state: &mut State, device: &Device, now: Duration) -> media::Result<()> {
        let due = |state: &State| {
            let checked = state.checked;
            checked.is_none_or(|at| now.saturating_sub(at) >= CHECK_INTERVAL)
        };
        if state.reader.is_none() {
            if !due(state) {
                return Ok(());
            }
            state.checked = Some(now);
            let opened = Instance::new(&self.domain).and_then(|i| i.create_flow_reader(&self.flow));
            match opened {
                Ok(reader) => state.reader = Some(reader),
                Err(Error::FlowNotFound(_) | Error::FlowInactive(_)) => return Ok(()),
                Err(e) => return Err(e),
            }
        }
        let reader = state.reader.as_ref().expect("opened above");
        let Some(latest) = reader.current_index().filter(|&l| Some(l) != state.index) else {
            if due(state) {
                let active = reader.is_active();
                state.checked = Some(now);
                if !active {
                    state.stop();
                }
            }
            return Ok(());
        };
        match reader.get_grain_non_blocking(latest) {
            Ok(grain) => {
                state.checked = Some(now);
                state.index = Some(latest);
                state.show(&self.flow, grain, device)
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
    fn close(&mut self) {
        self.reader = None;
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

    /// Tells `message` unless it was the last one told, as it may come with every frame.
    fn warn(&mut self, flow: &FlowId, message: String) {
        if self.warned.as_ref() != Some(&message) {
            eprintln!("[lorius] flow {flow}: {message}");
            self.warned = Some(message);
        }
    }
}

fn textures(
    surface: &media::Surface,
    format: &VideoFormat,
    device: &Device,
) -> GpuResult<Textures> {
    let surface = surface.io_surface();
    let color = |format| {
        let texture = device.texture_from_io_surface(surface, format)?;
        Ok(Textures::Color(texture))
    };
    let (luma, chroma) = match format.pixel_format {
        PixelFormat::Rgba8 => return color(TextureFormat::Rgba8),
        PixelFormat::Bgra8 => return color(TextureFormat::Target),
        PixelFormat::Nv12 => (TextureFormat::R8, TextureFormat::Rg8),
        PixelFormat::P010 | PixelFormat::P210 => (TextureFormat::R16, TextureFormat::Rg16),
    };
    let yuv = format.yuv.expect("given for formats with chroma");
    Ok(Textures::Yuv(YuvTextures {
        luma: device.texture_from_io_surface_plane(surface, 0, luma)?,
        chroma: Chroma::CbCr(device.texture_from_io_surface_plane(surface, 1, chroma)?),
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
