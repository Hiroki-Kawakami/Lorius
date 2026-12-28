/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

use std::cell::RefCell;
use std::rc::Rc;

use lorius_gfx::{
    Alpha, Border, Canvas, Color, Corners, Device, Fill, Filter, ImageStyle, Path, Point, Rect,
    Shadow, Shape, Size, Stroke, Texture,
};

use super::picture::Log;
use crate::core::geometry::RectExt;
use crate::core::style::{Icon, TextStyle};
use crate::image::pixels::LONGEST;
use crate::image::store::{Entry, Images, Showing, Textures};
use crate::image::{Extent, Fit, Image, Placing, Surroundings};
use crate::surface::{SurfaceFrame, SurfaceNode};
use crate::text::content::{Ink, IntoText, TextSpan};
use crate::text::lines::{LineAt, Lines, Mark, Setting};
use crate::text::{GlyphImage, TextSystem};

/// How thick lines under and through text are.
const RULE: f32 = 1.0;
/// How far under the baseline a line under text is.
const UNDERLINE: f32 = 2.0;

/// How large to draw a picture for `rect` in physical pixels, in its shape: as large as that, but
/// for the most a texture can be.
fn extent(rect: Rect) -> Extent {
    let by = (LONGEST as f32 / rect.width.max(rect.height)).min(1.0);
    let side = |side: f32| (side * by).round().max(1.0) as u32;
    (side(rect.width), side(rect.height))
}

/// Draws in an element, in points from its top left.
pub struct Painter<'a> {
    pub(super) canvas: &'a mut Canvas,
    pub(super) text: &'a mut TextSystem,
    pub(super) device: &'a Device,
    pub(super) images: &'a Images,
    pub(super) surroundings: Surroundings,
    /// What was drawn of them since the node began.
    pub(super) showing: &'a RefCell<Vec<Showing>>,
    pub(super) log: Option<&'a mut Log>,
    /// Of what is drawn, in the picture.
    pub(super) origin: Point,
    pub(super) opacity: f32,
}

impl Painter<'_> {
    /// Physical pixels per point.
    pub fn scale(&self) -> f32 {
        self.canvas.scale()
    }

    /// What textures to draw here are made with. It is another, for which
    /// [`Device::is_same`] tells, once the GPU was lost.
    pub fn device(&self) -> &Device {
        self.device
    }

    fn moved(&self, rect: Rect) -> Rect {
        Rect {
            x: rect.x + self.origin.x,
            y: rect.y + self.origin.y,
            ..rect
        }
    }

    pub(super) fn faded(&self, color: Color) -> Color {
        color.alpha(color.a * self.opacity)
    }

    pub fn shape(&mut self, rect: Rect, shape: &Shape) {
        let shape = Shape {
            radius: shape.radius,
            fill: shape.fill.fade(self.opacity),
            border: shape.border.map(|border| Border {
                fill: border.fill.fade(self.opacity),
                ..border
            }),
        };
        self.canvas.shape(self.moved(rect), &shape);
    }

    /// What the lines of `path` go around.
    pub fn fill(&mut self, path: &Path, fill: impl Into<Fill>) {
        let fill = fill.into().fade(self.opacity);
        self.canvas.fill(&path.clone().moved(self.origin), fill);
    }

    /// The lines of `path`. Where they cross, what shines through is not drawn twice.
    pub fn stroke(&mut self, path: &Path, stroke: &Stroke, fill: impl Into<Fill>) {
        let fill = fill.into().fade(self.opacity);
        let path = path.clone().moved(self.origin);
        self.canvas.stroke(&path, stroke, fill);
    }

    /// The shadow a box casts on what is behind it, drawn under the box too.
    pub fn shadow(&mut self, rect: Rect, radius: Corners, shadow: &Shadow) {
        let shadow = Shadow {
            color: self.faded(shadow.color),
            ..*shadow
        };
        self.canvas.shadow(self.moved(rect), radius, &shadow);
    }

    /// The shadow the edge of a box casts into it.
    pub fn inner_shadow(&mut self, rect: Rect, radius: Corners, shadow: &Shadow) {
        let shadow = Shadow {
            color: self.faded(shadow.color),
            ..*shadow
        };
        self.canvas.inner_shadow(self.moved(rect), radius, &shadow);
    }

    /// The part `src` of `texture`, in its pixels, stretched over `dst`.
    pub fn image(&mut self, texture: &Texture, src: Rect, dst: Rect, style: &ImageStyle) {
        let style = ImageStyle {
            opacity: style.opacity * self.opacity,
            ..*style
        };
        self.canvas.image(texture, src, self.moved(dst), &style);
    }

    /// `image` in the middle of `rect`, cut off at its edge. Nothing shows until it is read, after
    /// which it is drawn again.
    pub fn picture(&mut self, image: &Image, rect: Rect, fit: Fit) {
        let placing = Placing {
            fit,
            ..Placing::default()
        };
        let image = image.pick(self.surroundings);
        let entry = self.images.entry(&image);
        self.picture_of(&entry, &image, rect, &placing);
    }

    /// The own size of `image` in points, once it is read.
    pub fn picture_size(&mut self, image: &Image) -> Option<Size> {
        let image = image.pick(self.surroundings);
        let entry = self.images.entry(&image);
        let size = entry.size();
        self.showing.borrow_mut().push(Showing {
            _entry: entry,
            _drawn: None,
        });
        size.map(|size| image.points(size))
    }

    /// As [`picture`](Self::picture), of an image that `entry` is of.
    pub(super) fn picture_of(
        &mut self,
        entry: &Rc<Entry>,
        image: &Image,
        rect: Rect,
        placing: &Placing,
    ) {
        let mut drawn = None;
        if let Some(size) = entry.size()
            && self.canvas.shows(self.moved(rect))
        {
            let whole = placing.place(image.points(size), rect);
            let (whole, rect) = (self.in_pixels(whole), self.in_pixels(rect));
            if whole.width >= 1.0 && whole.height >= 1.0 {
                drawn = self.images.drawn(entry, extent(whole), self.device);
            }
            if let Some(textures) = drawn.as_ref().and_then(|drawn| drawn.textures()) {
                let alpha = Alpha::Premultiplied;
                self.stretch(textures, alpha, whole, rect, placing.pixelated);
            }
        }
        self.showing.borrow_mut().push(Showing {
            _entry: Rc::clone(entry),
            _drawn: drawn,
        });
    }

    pub(super) fn surface(&mut self, surface: &SurfaceNode, rect: Rect) {
        let shown = surface.shown.as_ref().and_then(SurfaceFrame::picture);
        let Some((textures, alpha)) = shown else {
            return;
        };
        let texture = textures.first();
        let size = Size {
            width: texture.width() as f32 / self.scale(),
            height: texture.height() as f32 / self.scale(),
        };
        let placing = &surface.placing;
        let whole = self.in_pixels(placing.place(size, rect));
        let rect = self.in_pixels(rect);
        self.stretch(textures, alpha, whole, rect, placing.pixelated);
    }

    /// `rect` in the picture of the window, on whole physical pixels.
    fn in_pixels(&self, rect: Rect) -> Rect {
        let (rect, scale) = (self.moved(rect), self.scale());
        let (left, top) = ((rect.x * scale).round(), (rect.y * scale).round());
        let right = ((rect.x + rect.width) * scale).round();
        let bottom = ((rect.y + rect.height) * scale).round();
        Rect::new(left, top, right - left, bottom - top)
    }

    /// What `within` leaves of a picture stretched over `whole`, both in physical pixels.
    fn stretch(
        &mut self,
        textures: &Textures,
        alpha: Alpha,
        whole: Rect,
        within: Rect,
        pixelated: bool,
    ) {
        let left = whole.x.max(within.x);
        let top = whole.y.max(within.y);
        let width = (whole.x + whole.width).min(within.x + within.width) - left;
        let height = (whole.y + whole.height).min(within.y + within.height) - top;
        if width <= 0.0 || height <= 0.0 {
            return;
        }
        let texture = textures.first();
        let across = texture.width() as f32 / whole.width;
        let down = texture.height() as f32 / whole.height;
        let from = Rect::new(
            (left - whole.x) * across,
            (top - whole.y) * down,
            width * across,
            height * down,
        );
        let scale = self.scale();
        let to = Rect::new(left / scale, top / scale, width / scale, height / scale);
        let style = ImageStyle {
            opacity: self.opacity,
            alpha,
            filter: if pixelated {
                Filter::Nearest
            } else {
                Filter::Linear
            },
            ..ImageStyle::default()
        };
        match textures {
            Textures::Color(texture) => self.canvas.image(texture, from, to, &style),
            Textures::Yuv(textures) => self.canvas.yuv(textures, from, to, &style),
        }
    }

    /// `color` where the first channel of the part `src` of `texture`, in its pixels, is high,
    /// over `dst`.
    pub fn mask(&mut self, texture: &Texture, src: Rect, dst: Rect, color: Color) {
        self.canvas
            .mask(texture, src, self.moved(dst), self.faded(color));
    }

    /// Shows what `draw` draws only inside the box.
    pub fn clip<R>(
        &mut self,
        rect: Rect,
        radius: Corners,
        draw: impl FnOnce(&mut Painter) -> R,
    ) -> R {
        let rect = self.moved(rect);
        let (text, device) = (&mut *self.text, self.device);
        let (images, showing) = (self.images, self.showing);
        let (surroundings, log) = (self.surroundings, self.log.as_deref_mut());
        let (origin, opacity) = (self.origin, self.opacity);
        self.canvas.clip(rect, radius, |canvas| {
            draw(&mut Painter {
                canvas,
                text,
                device,
                images,
                surroundings,
                showing,
                log,
                origin,
                opacity,
            })
        })
    }

    /// Text in one line for each of its own, the first with its top left at `at`.
    pub fn text(&mut self, text: impl IntoText, style: &TextStyle, at: Point, color: Color) {
        let text = text.into_text();
        let lines = Lines::of(self.text, &*text, &Setting::new(style));
        let ink = Ink::of(&*text, color);
        self.behind_text(&lines, at, ink);
        self.lines(&lines, at, ink);
    }

    /// The size [`text`](Self::text) takes.
    pub fn text_size(&mut self, text: impl IntoText, style: &TextStyle) -> Size {
        let lines = Lines::of(self.text, &*text.into_text(), &Setting::new(style));
        Size {
            width: lines.width,
            height: lines.height,
        }
    }

    fn block(&mut self, rect: Rect, color: Color) {
        let shape = Shape {
            fill: color.into(),
            ..Shape::default()
        };
        self.shape(rect, &shape);
    }

    /// The backgrounds that parts of a text have of their own.
    pub(super) fn behind_text(&mut self, lines: &Lines, origin: Point, ink: Ink) {
        for span in ink.spans.iter().filter(|_| !ink.plain) {
            let Some(color) = span.style.background else {
                continue;
            };
            for mark in lines.marks(span.range.clone()) {
                self.block(mark.rect.moved(origin), color);
            }
        }
    }

    /// The letters of a text whose top left is at `origin`, with the lines under and through
    /// them.
    pub(super) fn lines(&mut self, lines: &Lines, origin: Point, ink: Ink) {
        for line in lines.all() {
            self.line(&line, origin, ink);
        }
        for TextSpan { range, style } in ink.spans {
            if !style.underline && !style.strikethrough {
                continue;
            }
            let color = ink.in_span(style);
            for mark in lines.marks(range.clone()) {
                if style.underline {
                    self.rule(&mark, origin, UNDERLINE, color);
                }
                if style.strikethrough {
                    self.rule(&mark, origin, -(mark.cap_height + RULE) / 2.0, color);
                }
            }
        }
    }

    /// A line as wide as `mark`, `below` the baseline.
    fn rule(&mut self, mark: &Mark, origin: Point, below: f32, color: Color) {
        let scale = self.scale();
        // On whole pixels, as the letters are.
        let baseline = ((self.origin.y + origin.y + mark.baseline) * scale).round();
        let top = baseline + (below * scale).round();
        let rect = Rect {
            x: origin.x + mark.rect.x,
            y: top / scale - self.origin.y,
            width: mark.rect.width,
            height: RULE,
        };
        self.block(rect, color);
    }

    /// `icon` as large as fits `rect`, in the middle of it.
    pub fn icon(&mut self, icon: Icon, rect: Rect, color: Color) {
        let scale = self.scale();
        let color = self.faded(color);
        let rect = self.moved(rect);
        // On whole pixels, for lines as sharp as the icon has them at that size.
        let side = (rect.width.min(rect.height) * scale).round();
        if side < 1.0 {
            return;
        }
        let from = |start: f32, length: f32| ((start + length / 2.0) * scale - side / 2.0).round();
        let corner = Point {
            x: from(rect.x, rect.width),
            y: from(rect.y, rect.height),
        };
        self.icon_from(icon, side, corner, color);
    }

    /// `icon` in a square of `side` from `corner` on, both in physical pixels.
    pub(super) fn icon_from(&mut self, icon: Icon, side: f32, corner: Point, color: Color) {
        let scale = self.scale();
        let whole = Point {
            x: corner.x.floor(),
            y: corner.y.floor(),
        };
        let off = Point {
            x: corner.x - whole.x,
            y: corner.y - whole.y,
        };
        if let Some(image) = self.text.icon(self.device, icon, side, scale, off) {
            let (left, top) = (whole.x + image.left, whole.y + image.top);
            self.glyph(&image, left, top, color);
        }
    }

    /// `line` of a text whose top left is at `origin`.
    pub(super) fn line(&mut self, line: &LineAt, origin: Point, ink: Ink) {
        let scale = self.scale();
        let x = self.origin.x + origin.x;
        let baseline = ((self.origin.y + origin.y + line.baseline) * scale).round();
        for glyph in &line.shaped.glyphs {
            let pen = (x + glyph.x) * scale;
            let image = self
                .text
                .glyph(self.device, glyph.font, glyph.glyph, scale, pen);
            let Some(image) = image else {
                continue;
            };
            // On whole pixels, which the glyph was rasterized for.
            let top = baseline + (glyph.y * scale).round() + image.top;
            let color = self.faded(ink.at(line.range.start + glyph.at));
            self.glyph(&image, image.left, top, color);
        }
    }

    /// `image` with its top left at (`left`, `top`), in physical pixels.
    fn glyph(&mut self, image: &GlyphImage, left: f32, top: f32, color: Color) {
        let scale = self.scale();
        let rect = Rect::new(
            left / scale,
            top / scale,
            image.source.width / scale,
            image.source.height / scale,
        );
        if image.colored {
            let style = ImageStyle {
                opacity: color.a,
                alpha: lorius_gfx::Alpha::Premultiplied,
                filter: lorius_gfx::Filter::Nearest,
                ..ImageStyle::default()
            };
            self.canvas
                .image(&image.texture, image.source, rect, &style);
        } else {
            self.canvas.mask(&image.texture, image.source, rect, color);
        }
    }
}
