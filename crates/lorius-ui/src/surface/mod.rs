/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

//! Pictures that others draw on the GPU, frame by frame.

#[cfg(all(feature = "media-interposer", any(target_os = "macos", windows)))]
pub(crate) mod flow;
#[cfg(all(
    test,
    feature = "automation",
    feature = "media-interposer",
    any(target_os = "macos", windows)
))]
mod flow_tests;
#[cfg(all(test, feature = "automation"))]
mod tests;

use std::any::Any;
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use lorius_gfx::{Alpha, Device, Point, Rect, Size, Texture, YuvTextures};

use crate::core::geometry::RectExt;
use crate::core::redraw::Redraw;
use crate::core::tree::{NodeKind, Tree};
use crate::image::store::Textures;
use crate::image::{Extent, Placing};

/// Where a [`surface`](crate::surface()) gets its pictures from.
pub trait SurfaceSource: 'static {
    /// Called before each frame of the window, once for every element that shows the source.
    /// Returns what the element is to show from now on, or `None` to leave it as it is.
    fn frame(&self, cx: &SurfaceCx) -> Option<SurfaceFrame>;
}

/// Given to [`SurfaceSource::frame`].
pub struct SurfaceCx<'a> {
    device: &'a Device,
    size: Extent,
    scale: f32,
    time: Duration,
    #[cfg_attr(not(feature = "media-interposer"), allow(dead_code))]
    until_shown: Duration,
    shown: Option<&'a SurfaceFrame>,
}

impl SurfaceCx<'_> {
    /// What textures to show are to be made with. It is another, for which
    /// [`Device::is_same`] tells, once the GPU was lost.
    pub fn device(&self) -> &Device {
        self.device
    }

    /// Of the element without its padding, in physical pixels.
    pub fn size(&self) -> (u32, u32) {
        self.size
    }

    /// Physical pixels per point.
    pub fn scale(&self) -> f32 {
        self.scale
    }

    /// Of this frame, since some moment before the app started.
    pub fn time(&self) -> Duration {
        self.time
    }

    /// Whether `frame`, or a clone of it, is what the element shows.
    pub fn shows(&self, frame: &SurfaceFrame) -> bool {
        self.shown.is_some_and(|shown| shown.is_same(frame))
    }
}

/// A picture on the GPU. What draws it must have finished before it is given to an element.
/// Clones are the same picture.
#[derive(Clone)]
pub struct SurfaceFrame {
    textures: Option<Textures>,
    alpha: Alpha,
    held: Arc<Held>,
}

/// Goes with the last clone of a frame, on any thread.
struct Held(#[allow(dead_code)] Mutex<Box<dyn Any + Send>>);

impl SurfaceFrame {
    pub fn new(texture: Texture, alpha: Alpha) -> Self {
        Self::of(Some(Textures::Color(texture)), alpha)
    }

    pub fn yuv(textures: YuvTextures) -> Self {
        Self::of(Some(Textures::Yuv(textures)), Alpha::Opaque)
    }

    /// Shows nothing.
    pub fn empty() -> Self {
        Self::of(None, Alpha::Opaque)
    }

    fn of(textures: Option<Textures>, alpha: Alpha) -> Self {
        Self {
            textures,
            alpha,
            held: Arc::new(Held(Mutex::new(Box::new(())))),
        }
    }

    /// Keeps `value` until nothing shows the frame any more and the GPU is done with it, then
    /// drops it on any thread. This is for what lends the texture and takes it back.
    pub fn keep(self, value: impl Send + 'static) -> Self {
        Self {
            held: Arc::new(Held(Mutex::new(Box::new((value, self.held))))),
            ..self
        }
    }

    fn is_same(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.held, &other.held)
    }

    pub(crate) fn picture(&self) -> Option<(&Textures, Alpha)> {
        self.textures
            .as_ref()
            .map(|textures| (textures, self.alpha))
    }
}

/// A source that shows the last frame sent to it, from any thread. Clones send to the same.
#[derive(Clone)]
pub struct SurfaceSender(Arc<Mutex<Sent>>);

#[derive(Default)]
struct Sent {
    latest: Option<SurfaceFrame>,
    device: Option<Device>,
    size: Extent,
}

/// Something to give to [`surface`](crate::surface()) and a clone of it to what draws.
pub fn surface_sender() -> Rc<SurfaceSender> {
    Rc::new(SurfaceSender(Arc::default()))
}

impl SurfaceSender {
    /// Has `frame` show from the next frame of the window on, in place of any sent before. One
    /// whose textures are not of [`device`](Self::device) must not be sent.
    pub fn send(&self, frame: SurfaceFrame) {
        let before = self.0.lock().expect("surface").latest.replace(frame);
        // What it keeps may take its time to drop.
        drop(before);
    }

    /// What textures to send are to be made with, once an element shows this. It is another
    /// after the GPU was lost, and what was sent before does not show any more.
    pub fn device(&self) -> Option<Device> {
        self.0.lock().expect("surface").device.clone()
    }

    /// Of the element that shows this, as [`SurfaceCx::size`] tells: 0 by 0 before one does.
    pub fn size(&self) -> (u32, u32) {
        self.0.lock().expect("surface").size
    }
}

impl SurfaceSource for SurfaceSender {
    fn frame(&self, cx: &SurfaceCx) -> Option<SurfaceFrame> {
        let mut sent = self.0.lock().expect("surface");
        sent.size = cx.size();
        if !sent.device.as_ref().is_some_and(|d| d.is_same(cx.device())) {
            sent.device = Some(cx.device().clone());
            sent.latest = None;
        }
        sent.latest.clone().filter(|frame| !cx.shows(frame))
    }
}

pub(crate) struct SurfaceNode {
    source: Rc<dyn SurfaceSource>,
    pub(crate) placing: Placing,
    pub(crate) shown: Option<SurfaceFrame>,
}

impl SurfaceNode {
    pub(crate) fn new(source: Rc<dyn SurfaceSource>, placing: Placing) -> Self {
        Self {
            source,
            placing,
            shown: None,
        }
    }

    pub(crate) fn differs(&self, new: &Self) -> bool {
        !Rc::ptr_eq(&self.source, &new.source) || self.placing != new.placing
    }

    /// Makes this what `new` says, keeping what shows of the same source.
    pub(crate) fn update(&mut self, new: Self) {
        let same = Rc::ptr_eq(&self.source, &new.source);
        let shown = self.shown.take().filter(|_| same);
        *self = Self { shown, ..new };
    }
}

impl Tree {
    /// Has surfaces show what their sources have for this frame, which is on the screen
    /// `until_shown` from now.
    pub(crate) fn ask_surfaces(&mut self, device: &Device, until_shown: Duration) {
        let time = self.now;
        for at in 0..self.surfaces.len() {
            let index = self.surfaces[at];
            let mut around = std::iter::successors(Some(index), |&i| self.node(i).parent);
            if !self.is_live(index) || around.any(|i| self.is_hidden(i)) {
                continue;
            }
            let scale = self.scale_at(index);
            let node = self.node_mut(index);
            let size = pixels(node.frame.inset(node.padding), scale);
            let NodeKind::Surface(surface) = &mut node.kind else {
                continue;
            };
            if size.0 == 0 || size.1 == 0 {
                continue;
            }
            let cx = SurfaceCx {
                device,
                size,
                scale,
                time,
                until_shown,
                shown: surface.shown.as_ref(),
            };
            if let Some(frame) = surface.source.frame(&cx) {
                surface.shown = Some(frame);
                self.redraw(index, Redraw::RENEWED);
            }
        }
    }

    /// The place `at`, which is as the frame of surface `index`, on what that shows, in pixels of
    /// it.
    pub(crate) fn picture_point(&self, index: usize, at: Point) -> Option<Point> {
        let node = self.node(index);
        let NodeKind::Surface(surface) = &node.kind else {
            return None;
        };
        let (textures, _) = surface.shown.as_ref()?.picture()?;
        let texture = textures.first();
        let (width, height) = (texture.width() as f32, texture.height() as f32);
        let scale = self.scale_at(index);
        let size = Size {
            width: width / scale,
            height: height / scale,
        };
        let whole = surface.placing.place(size, node.frame.inset(node.padding));
        if whole.is_empty() {
            return None;
        }
        Some(Point {
            x: (at.x - whole.x) / whole.width * width,
            y: (at.y - whole.y) / whole.height * height,
        })
    }

    /// What surfaces show, for the GPU to hold on to.
    pub(crate) fn surface_frames(&self) -> Vec<SurfaceFrame> {
        let shown = self.surfaces.iter().filter_map(|&index| {
            let NodeKind::Surface(surface) = &self.node(index).kind else {
                return None;
            };
            surface.shown.clone()
        });
        shown.collect()
    }

    /// Lets go of what was made with a device that was lost.
    pub(crate) fn forget_surfaces(&mut self) {
        for at in 0..self.surfaces.len() {
            let index = self.surfaces[at];
            if let NodeKind::Surface(surface) = &mut self.node_mut(index).kind {
                surface.shown = None;
            }
        }
    }
}

/// The whole physical pixels `rect` covers.
fn pixels(rect: Rect, scale: f32) -> Extent {
    let side = |from: f32, length: f32| {
        let (start, end) = ((from * scale).round(), ((from + length) * scale).round());
        (end - start).max(0.0) as u32
    };
    (side(rect.x, rect.width), side(rect.y, rect.height))
}
