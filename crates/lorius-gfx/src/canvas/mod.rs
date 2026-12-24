/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

mod instance;
mod pixels;
mod renderer;
mod style;

use instance::{
    ClipInstance, DROP_SHADOW, GradientInstance, INNER_SHADOW, MASK, NONE, PREMULTIPLIED, SHAPE,
    STRAIGHT, ShapeInstance, SpriteInstance,
};
use pixels::{intersection, is_empty, radii, snap, thinned};
pub use renderer::Renderer;
pub use style::{Alpha, Border, Fill, Filter, ImageStyle, LinearGradient, Shadow, Shape};

use crate::{Color, Corners, Point, Rect, Texture};

/// What to draw, back to front, in points. Edges are moved to the nearest physical pixel.
pub struct Canvas {
    scale: f32,
    clips: Vec<ClipInstance>,
    shapes: Vec<ShapeInstance>,
    gradients: Vec<GradientInstance>,
    sprites: Vec<SpriteInstance>,
    batches: Vec<Batch>,
    clip: CurrentClip,
}

#[derive(Clone, Copy)]
struct CurrentClip {
    index: u32,
    /// The pixels outside which nothing shows, if any clip is set.
    bounds: Option<[f32; 4]>,
}

struct Batch {
    kind: BatchKind,
    first: usize,
    count: usize,
}

enum BatchKind {
    Shapes,
    Sprites(Texture),
}

impl Canvas {
    /// `scale` is physical pixels per point.
    pub fn new(scale: f32) -> Self {
        assert!(scale > 0.0);
        Self {
            scale,
            clips: Vec::new(),
            shapes: Vec::new(),
            gradients: Vec::new(),
            sprites: Vec::new(),
            batches: Vec::new(),
            clip: CurrentClip {
                index: NONE,
                bounds: None,
            },
        }
    }

    pub fn scale(&self) -> f32 {
        self.scale
    }

    /// A box. One thinner than a pixel is drawn a pixel wide and fainter.
    pub fn shape(&mut self, rect: Rect, shape: &Shape) {
        let snapped = snap(rect, self.scale);
        if self.hidden(snapped.rect) {
            return;
        }
        let (fill, fill_gradient) = self.fill(&shape.fill, snapped.rect, snapped.thickness);
        let (mut border, mut border_gradient, mut border_width) = ([0.0; 4], NONE, 0.0);
        if let Some(line) = shape.border.filter(|b| b.width > 0.0) {
            let width = line.width * self.scale;
            (border, border_gradient) = self.fill(&line.fill, snapped.rect, width.min(1.0));
            border_width = width.max(1.0);
        }
        self.push_shape(ShapeInstance {
            radii: radii(shape.radius, self.scale, snapped.rect),
            fill,
            fill_gradient,
            border,
            border_gradient,
            border_width,
            ..self.instance(snapped.rect, SHAPE)
        });
    }

    /// The shadow a box casts on what is behind it. It is drawn under the box too, and shows
    /// through one that is not opaque.
    pub fn shadow(&mut self, rect: Rect, radius: Corners, shadow: &Shadow) {
        let snapped = snap(rect, self.scale).rect;
        let [x, y, width, height] = self.offset(snapped, shadow.offset);
        let sigma = self.sigma(shadow);
        let reach = (3.0 * sigma).ceil();
        let reached = [
            x - reach,
            y - reach,
            width + 2.0 * reach,
            height + 2.0 * reach,
        ];
        if is_empty(snapped) || self.hidden(reached) {
            return;
        }
        self.push_shape(ShapeInstance {
            radii: radii(radius, self.scale, snapped),
            fill: premultiplied(shadow.color),
            caster: [x, y, width, height],
            sigma,
            ..self.instance(reached, DROP_SHADOW)
        });
    }

    /// The shadow the edge of a box casts into it.
    pub fn inner_shadow(&mut self, rect: Rect, radius: Corners, shadow: &Shadow) {
        let snapped = snap(rect, self.scale).rect;
        if self.hidden(snapped) {
            return;
        }
        self.push_shape(ShapeInstance {
            radii: radii(radius, self.scale, snapped),
            fill: premultiplied(shadow.color),
            caster: self.offset(snapped, shadow.offset),
            sigma: self.sigma(shadow),
            ..self.instance(snapped, INNER_SHADOW)
        });
    }

    /// The part `src` of `texture`, in its pixels, stretched over `dst`.
    pub fn image(&mut self, texture: &Texture, src: Rect, dst: Rect, style: &ImageStyle) {
        let rect = snap(dst, self.scale).rect;
        if self.hidden(rect) {
            return;
        }
        self.push_sprite(
            texture,
            SpriteInstance {
                rect,
                uv: uv(texture, src),
                color: [style.opacity; 4],
                radii: radii(style.radius, self.scale, rect),
                clip: self.clip.index,
                kind: match style.alpha {
                    Alpha::Straight => STRAIGHT,
                    Alpha::Premultiplied => PREMULTIPLIED,
                },
                nearest: (style.filter == Filter::Nearest).into(),
                padding: 0,
            },
        );
    }

    /// `color` where the first channel of the part `src` of `texture`, in its pixels, is high,
    /// over `dst`. Pixels are copied as they are if `dst` is as large as `src`.
    pub fn mask(&mut self, texture: &Texture, src: Rect, dst: Rect, color: Color) {
        let rect = snap(dst, self.scale).rect;
        if self.hidden(rect) {
            return;
        }
        self.push_sprite(
            texture,
            SpriteInstance {
                rect,
                uv: uv(texture, src),
                color: premultiplied(color),
                radii: [0.0; 4],
                clip: self.clip.index,
                kind: MASK,
                nearest: (rect[2] == src.width && rect[3] == src.height).into(),
                padding: 0,
            },
        );
    }

    /// Shows what `draw` adds only inside the box, and inside the clips already around it.
    pub fn clip<R>(&mut self, rect: Rect, radius: Corners, draw: impl FnOnce(&mut Self) -> R) -> R {
        let outer = self.clip;
        let rect = snap(rect, self.scale).rect;
        self.clips.push(ClipInstance {
            rect,
            radii: radii(radius, self.scale, rect),
            parent: outer.index,
            ..ClipInstance::default()
        });
        self.clip = CurrentClip {
            index: self.clips.len() as u32 - 1,
            bounds: Some(outer.bounds.map_or(rect, |b| intersection(b, rect))),
        };
        let result = draw(self);
        self.clip = outer;
        result
    }

    fn hidden(&self, rect: [f32; 4]) -> bool {
        is_empty(rect)
            || self
                .clip
                .bounds
                .is_some_and(|b| is_empty(intersection(b, rect)))
    }

    fn sigma(&self, shadow: &Shadow) -> f32 {
        shadow.blur.max(0.0) * self.scale / 2.0
    }

    fn offset(&self, rect: [f32; 4], by: Point) -> [f32; 4] {
        [
            rect[0] + by.x * self.scale,
            rect[1] + by.y * self.scale,
            rect[2],
            rect[3],
        ]
    }

    fn instance(&self, rect: [f32; 4], kind: u32) -> ShapeInstance {
        ShapeInstance {
            rect,
            radii: [0.0; 4],
            fill: [0.0; 4],
            border: [0.0; 4],
            caster: [0.0; 4],
            border_width: 0.0,
            sigma: 0.0,
            padding: [0.0; 2],
            fill_gradient: NONE,
            border_gradient: NONE,
            clip: self.clip.index,
            kind,
        }
    }

    /// The color of `fill`, or else the index of its gradient.
    fn fill(&mut self, fill: &Fill, rect: [f32; 4], thickness: f32) -> ([f32; 4], u32) {
        let gradient = match fill {
            Fill::Solid(color) => return (premultiplied(thinned(*color, thickness)), NONE),
            Fill::Linear(gradient) => gradient,
        };
        let [_, _, width, height] = rect;
        let (sin, cos) = gradient.angle.to_radians().sin_cos();
        let length = (width * sin).abs() + (height * cos).abs();
        self.gradients.push(GradientInstance {
            colors: gradient
                .colors
                .map(|c| premultiplied(thinned(c, thickness))),
            stops: gradient.stops_along(length),
            start: [(width - sin * length) / 2.0, (height + cos * length) / 2.0],
            along: [sin / length, -cos / length],
        });
        ([0.0; 4], self.gradients.len() as u32 - 1)
    }

    fn push_shape(&mut self, instance: ShapeInstance) {
        self.shapes.push(instance);
        match self.batches.last_mut() {
            Some(batch) if matches!(batch.kind, BatchKind::Shapes) => batch.count += 1,
            _ => self.batches.push(Batch {
                kind: BatchKind::Shapes,
                first: self.shapes.len() - 1,
                count: 1,
            }),
        }
    }

    fn push_sprite(&mut self, texture: &Texture, instance: SpriteInstance) {
        self.sprites.push(instance);
        match self.batches.last_mut() {
            Some(Batch {
                kind: BatchKind::Sprites(last),
                count,
                ..
            }) if last.is_same(texture) => *count += 1,
            _ => self.batches.push(Batch {
                kind: BatchKind::Sprites(texture.clone()),
                first: self.sprites.len() - 1,
                count: 1,
            }),
        }
    }
}

fn premultiplied(color: Color) -> [f32; 4] {
    let a = color.a;
    [color.r * a, color.g * a, color.b * a, a]
}

fn uv(texture: &Texture, src: Rect) -> [f32; 4] {
    let (width, height) = (texture.width() as f32, texture.height() as f32);
    [
        src.x / width,
        src.y / height,
        src.width / width,
        src.height / height,
    ]
}
