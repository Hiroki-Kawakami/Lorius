/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

use lorius_gfx::{
    Border, Canvas, Color, Corners, Device, ImageStyle, LayerStyle, Point, Rect, Shadow, Shape,
    Size, Texture,
};

use crate::core::style::{Icon, TextStyle};
use crate::text::lines::{LineAt, Lines, Setting};
use crate::text::{GlyphImage, TextSystem};

/// Draws in an element, in points from its top left.
pub struct Painter<'a> {
    pub(super) canvas: &'a mut Canvas,
    pub(super) text: &'a mut TextSystem,
    pub(super) device: &'a Device,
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
        let (origin, opacity) = (self.origin, self.opacity);
        self.canvas.clip(rect, radius, |canvas| {
            draw(&mut Painter {
                canvas,
                text,
                device,
                origin,
                opacity,
            })
        })
    }

    pub(super) fn layer(&mut self, style: &LayerStyle, draw: impl FnOnce(&mut Painter)) {
        let style = LayerStyle {
            pivot: Point {
                x: style.pivot.x + self.origin.x,
                y: style.pivot.y + self.origin.y,
            },
            ..*style
        };
        let (text, device) = (&mut *self.text, self.device);
        let (origin, opacity) = (self.origin, self.opacity);
        self.canvas.layer(&style, |canvas| {
            draw(&mut Painter {
                canvas,
                text,
                device,
                origin,
                opacity,
            });
        });
    }

    /// Text in one line for each of its own, the first with its top left at `at`.
    pub fn text(&mut self, text: &str, style: &TextStyle, at: Point, color: Color) {
        let lines = Lines::lay(self.text, text, &Setting::new(style), None);
        for line in lines.all() {
            self.line(&line, at, color);
        }
    }

    /// The size [`text`](Self::text) takes.
    pub fn text_size(&mut self, text: &str, style: &TextStyle) -> Size {
        let lines = Lines::lay(self.text, text, &Setting::new(style), None);
        Size {
            width: lines.width,
            height: lines.height,
        }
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
    pub(super) fn line(&mut self, line: &LineAt, origin: Point, color: Color) {
        let scale = self.scale();
        let color = self.faded(color);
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
