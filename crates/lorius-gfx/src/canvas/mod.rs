/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

mod instance;
mod pixels;
mod renderer;
mod style;
mod yuv;

use instance::{
    BT601, BT709, BT2020, CR_APART, CR_FIRST, ClipInstance, DROP_SHADOW, FULL_RANGE,
    GradientInstance, INNER_SHADOW, LEFT, MASK, NONE, OPAQUE, PREMULTIPLIED, SHAPE, STRAIGHT,
    ShapeInstance, SpriteInstance, TOP, UNFILTERED, WIDE,
};
use pixels::{around_turned, intersection, is_empty, radii, snap, thinned, union};
pub use renderer::Renderer;
pub use style::{
    Alpha, Border, Fill, Filter, ImageStyle, LayerStyle, LinearGradient, Shadow, Shape,
};
pub use yuv::{Chroma, ChromaSiting, Yuv, YuvMatrix, YuvRange, YuvTextures};

use crate::{Color, Corners, Point, Rect, Texture, TextureFormat};

/// What to draw, back to front, in points. Edges are moved to the nearest physical pixel.
pub struct Canvas {
    scale: f32,
    clips: Vec<ClipInstance>,
    shapes: Vec<ShapeInstance>,
    gradients: Vec<GradientInstance>,
    sprites: Vec<SpriteInstance>,
    batches: Vec<Batch>,
    clip: CurrentClip,
    /// The pixels that what was drawn reaches.
    reach: Option<[f32; 4]>,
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
    Yuv(YuvTextures),
    /// Drawn first, into a texture of so many pixels.
    Layer(Box<Canvas>, (u32, u32)),
}

/// The longest side of a texture any GPU can draw into.
const LAYER_MAX: f32 = 16384.0;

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
            reach: None,
        }
    }

    pub fn scale(&self) -> f32 {
        self.scale
    }

    /// Whether what is drawn in `rect` now can show, by the clips around it.
    pub fn shows(&self, rect: Rect) -> bool {
        !self.hidden(snap(rect, self.scale).rect)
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

    /// The part `src` of `texture`, in its pixels, stretched over `dst`. Where that is smaller,
    /// the texture's [levels](crate::Device::texture_with_levels) keep it smooth.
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
                    Alpha::Opaque => OPAQUE,
                },
                level: level(src, rect, style.filter),
                turn: 0.0,
            },
        );
    }

    /// As [`image`](Self::image), with `src` in pixels of the luma. The alpha of `style` has no
    /// effect: the picture is opaque.
    pub fn yuv(&mut self, textures: &YuvTextures, src: Rect, dst: Rect, style: &ImageStyle) {
        let rect = snap(dst, self.scale).rect;
        if self.hidden(rect) {
            return;
        }
        let Yuv {
            matrix,
            range,
            siting,
        } = textures.yuv;
        let matrix = match matrix {
            YuvMatrix::Bt601 => BT601,
            YuvMatrix::Bt709 => BT709,
            YuvMatrix::Bt2020 => BT2020,
        };
        let range = match range {
            YuvRange::Limited => 0,
            YuvRange::Full => FULL_RANGE,
        };
        let siting = match siting {
            ChromaSiting::Center => 0,
            ChromaSiting::Left => LEFT,
            ChromaSiting::TopLeft => LEFT | TOP,
        };
        let order = match textures.chroma {
            Chroma::CbCr(_) => 0,
            Chroma::CrCb(_) => CR_FIRST,
            Chroma::Apart(..) => CR_APART,
        };
        let depth = match textures.luma.format() {
            TextureFormat::R16 => WIDE,
            _ => 0,
        };
        self.push(
            BatchKind::Yuv(textures.clone()),
            SpriteInstance {
                rect,
                uv: uv(&textures.luma, src),
                color: [style.opacity; 4],
                radii: radii(style.radius, self.scale, rect),
                clip: self.clip.index,
                kind: matrix | range | siting | order | depth,
                level: level(src, rect, style.filter),
                turn: 0.0,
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
                level: if rect[2] == src.width && rect[3] == src.height {
                    UNFILTERED
                } else {
                    0.0
                },
                turn: 0.0,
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

    /// Draws what `draw` adds as one picture, changed as a whole by `style`: where it overlaps
    /// itself it does not show through as it fades.
    pub fn layer<R>(&mut self, style: &LayerStyle, draw: impl FnOnce(&mut Self) -> R) -> R {
        let mut inner = Self::new(self.scale);
        let result = draw(&mut inner);
        let Some(reach) = inner.reach else {
            return result;
        };
        let turn = style.rotation.to_radians();
        let pivot = [style.pivot.x * self.scale, style.pivot.y * self.scale];
        let area = match self.clip.bounds {
            Some([x, y, width, height]) if turn == 0.0 && style.scale > 0.0 => {
                let before = |at: f32, pivot: f32| pivot + (at - pivot) / style.scale;
                let (x, y) = (before(x, pivot[0]), before(y, pivot[1]));
                let seen = [x, y, width / style.scale, height / style.scale];
                intersection(reach, seen)
            }
            _ => reach,
        };
        // With a clear pixel around it, for its edges to be smooth wherever they land.
        let [left, top] = [area[0].floor() - 1.0, area[1].floor() - 1.0];
        let side = |start: f32, length: f32, from: f32| {
            ((start + length).ceil() + 1.0 - from).clamp(1.0, LAYER_MAX)
        };
        let (width, height) = (side(area[0], area[2], left), side(area[1], area[3], top));
        if is_empty(area) || style.scale <= 0.0 || style.opacity <= 0.0 {
            return result;
        }
        inner.shift([-left, -top]);
        let (sin, cos) = turn.sin_cos();
        let middle = [
            (left + width / 2.0 - pivot[0]) * style.scale,
            (top + height / 2.0 - pivot[1]) * style.scale,
        ];
        let middle = [
            pivot[0] + middle[0] * cos - middle[1] * sin,
            pivot[1] + middle[0] * sin + middle[1] * cos,
        ];
        let (wide, high) = (width * style.scale, height * style.scale);
        let rect = [middle[0] - wide / 2.0, middle[1] - high / 2.0, wide, high];
        let instance = SpriteInstance {
            rect,
            uv: [0.0, 0.0, 1.0, 1.0],
            color: [style.opacity; 4],
            radii: [0.0; 4],
            clip: self.clip.index,
            kind: PREMULTIPLIED,
            level: if turn == 0.0 && style.scale == 1.0 {
                UNFILTERED
            } else {
                0.0
            },
            turn,
        };
        self.reaches(around_turned(rect, turn));
        self.sprites.push(instance);
        self.batches.push(Batch {
            kind: BatchKind::Layer(Box::new(inner), (width as u32, height as u32)),
            first: self.sprites.len() - 1,
            count: 1,
        });
        result
    }

    /// Moves everything by whole pixels.
    fn shift(&mut self, [x, y]: [f32; 2]) {
        let shapes = self.shapes.iter_mut();
        let boxes = shapes.flat_map(|shape| [&mut shape.rect, &mut shape.caster]);
        let sprites = self.sprites.iter_mut().map(|sprite| &mut sprite.rect);
        let clips = self.clips.iter_mut().map(|clip| &mut clip.rect);
        for rect in boxes.chain(sprites).chain(clips) {
            rect[0] += x;
            rect[1] += y;
        }
    }

    fn reaches(&mut self, rect: [f32; 4]) {
        let rect = match self.clip.bounds {
            Some(bounds) => intersection(bounds, rect),
            None => rect,
        };
        if !is_empty(rect) {
            self.reach = Some(self.reach.map_or(rect, |reach| union(reach, rect)));
        }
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
        self.reaches(instance.rect);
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
        if let Some(Batch {
            kind: BatchKind::Sprites(last),
            count,
            ..
        }) = self.batches.last_mut()
            && last.is_same(texture)
        {
            *count += 1;
            self.reaches(instance.rect);
            self.sprites.push(instance);
        } else {
            self.push(BatchKind::Sprites(texture.clone()), instance);
        }
    }

    /// Adds a sprite in a batch of its own.
    fn push(&mut self, kind: BatchKind, instance: SpriteInstance) {
        self.reaches(instance.rect);
        self.batches.push(Batch {
            kind,
            first: self.sprites.len(),
            count: 1,
        });
        self.sprites.push(instance);
    }
}

/// The level of a texture whose pixels are about as large as those of `rect`, where `src` of it
/// is drawn.
fn level(src: Rect, rect: [f32; 4], filter: Filter) -> f32 {
    match filter {
        Filter::Linear => (src.width / rect[2])
            .max(src.height / rect[3])
            .log2()
            .max(0.0),
        Filter::Nearest => UNFILTERED,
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
