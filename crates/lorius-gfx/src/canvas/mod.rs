/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

mod area;
mod instance;
mod layer;
mod parts;
mod path;
mod pixels;
mod renderer;
mod stroke;
mod style;
mod tiles;
mod yuv;

pub use area::Area;
use instance::{
    BT601, BT709, BT2020, CR_APART, CR_FIRST, ClipInstance, DROP_SHADOW, FULL_RANGE,
    GradientInstance, INNER_SHADOW, LEFT, MASK, NONE, OPAQUE, PREMULTIPLIED, SHAPE, STRAIGHT,
    ShapeInstance, SpriteInstance, TOP, TileInstance, UNFILTERED, WIDE,
};
pub use layer::Layer;
pub use parts::{Clip, Position};
pub use path::Path;
use pixels::{intersection, is_empty, radii, snap, thinned, union};
pub use renderer::Renderer;
pub use stroke::{Cap, Join, Stroke};
use stroke::{LONGEST_POINT, Outliner, dashes};
pub use style::{
    Alpha, Border, Fill, Filter, ImageStyle, LayerPlace, LayerStyle, LinearGradient, Shadow, Shape,
};
use tiles::{Edge, Tiler};
pub use yuv::{Chroma, ChromaSiting, Yuv, YuvMatrix, YuvRange, YuvTextures};

use crate::{Color, Corners, Point, Rect, Texture, TextureFormat};

/// What to draw, back to front, in points. Edges are moved to the nearest physical pixel, but
/// for those of paths.
pub struct Canvas {
    scale: f32,
    clips: Vec<ClipInstance>,
    /// The pixels outside which nothing shows in each clip.
    bounds: Vec<[f32; 4]>,
    shapes: Vec<ShapeInstance>,
    gradients: Vec<GradientInstance>,
    sprites: Vec<SpriteInstance>,
    tiles: Vec<TileInstance>,
    /// Of the tiles, those of each together.
    edges: Vec<Edge>,
    batches: Vec<Batch>,
    clip: CurrentClip,
    /// The clip of another canvas that this is a part for.
    outer: CurrentClip,
    /// The pixels that what was drawn reaches.
    reach: Option<[f32; 4]>,
    /// What comes next is not to go into the last batch.
    is_cut: bool,
}

#[derive(Debug, Clone, Copy)]
struct CurrentClip {
    index: u32,
    /// The pixels outside which nothing shows, if any clip is set.
    bounds: Option<[f32; 4]>,
}

impl Default for CurrentClip {
    fn default() -> Self {
        Self {
            index: NONE,
            bounds: None,
        }
    }
}

struct Batch {
    kind: BatchKind,
    first: u32,
    count: u32,
    reach: [f32; 4],
}

#[derive(Clone)]
enum BatchKind {
    Shapes,
    Tiles,
    Sprites(Texture),
    Yuv(Box<YuvTextures>),
    Layer(Layer),
}

impl Canvas {
    /// `scale` is physical pixels per point.
    pub fn new(scale: f32) -> Self {
        assert!(scale > 0.0);
        Self {
            scale,
            clips: Vec::new(),
            bounds: Vec::new(),
            shapes: Vec::new(),
            gradients: Vec::new(),
            sprites: Vec::new(),
            tiles: Vec::new(),
            edges: Vec::new(),
            batches: Vec::new(),
            clip: CurrentClip::default(),
            outer: CurrentClip::default(),
            reach: None,
            is_cut: false,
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
        let (fill, fill_gradient) = self.paint(&shape.fill, snapped.rect, snapped.thickness);
        let (mut border, mut border_gradient, mut border_width) = ([0.0; 4], NONE, 0.0);
        if let Some(line) = shape.border.filter(|b| b.width > 0.0) {
            let width = line.width * self.scale;
            (border, border_gradient) = self.paint(&line.fill, snapped.rect, width.min(1.0));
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

    /// What the lines of `path` go around. One that is not closed counts as going straight back
    /// to its start.
    pub fn fill(&mut self, path: &Path, fill: impl Into<Fill>) {
        let is_even_odd = path.is_even_odd();
        self.draw_path(path, 0.0, is_even_odd, &fill.into(), 1.0, |scale, tiler| {
            for line in path.polylines(scale) {
                let points: Vec<_> = line.points.iter().map(|vertex| vertex.at).collect();
                tiler.outline(&points);
            }
        });
    }

    /// The lines of `path`. Where they cross, what shines through is not drawn twice.
    pub fn stroke(&mut self, path: &Path, stroke: &Stroke, fill: impl Into<Fill>) {
        let thickness = stroke.width * self.scale;
        if thickness.is_nan() || thickness <= 0.0 || thickness.is_infinite() {
            return;
        }
        let width = thickness.max(1.0);
        let reach = width / 2.0 * LONGEST_POINT;
        self.draw_path(
            path,
            reach,
            false,
            &fill.into(),
            thickness,
            |scale, tiler| {
                let mut add = |points: &[[f32; 2]]| tiler.outline(points);
                let mut outliner = Outliner::new(width, stroke, &mut add);
                let dashes = dashes(stroke, scale);
                for line in path.polylines(scale) {
                    match &dashes {
                        Some((dashes, offset)) => outliner.dashed(&line, dashes, *offset),
                        None => outliner.line(&line),
                    }
                }
            },
        );
    }

    /// Fills what `outline` gives the tiler, which is no further than `reach` pixels from `path`.
    fn draw_path(
        &mut self,
        path: &Path,
        reach: f32,
        is_even_odd: bool,
        fill: &Fill,
        thickness: f32,
        outline: impl FnOnce(f32, &mut Tiler),
    ) {
        let Some(around) = path.reach() else {
            return;
        };
        let [left, top, right, bottom] = around.map(|side| side * self.scale);
        let reached = [
            left - reach,
            top - reach,
            right - left + 2.0 * reach,
            bottom - top + 2.0 * reach,
        ];
        if self.hidden(reached) {
            return;
        }
        let mut tiler = Tiler::new(self.clip.bounds);
        outline(self.scale, &mut tiler);

        let gradients = self.gradients.len();
        let rect = match fill {
            Fill::Solid(_) => Rect::default(),
            Fill::Linear(_) => path.box_of_gradients(),
        };
        let corner = [rect.x * self.scale, rect.y * self.scale];
        // A line straight across or down has no size one way.
        let [width, height] = [rect.width, rect.height].map(|side| (side * self.scale).max(1.0));
        let (fill, fill_gradient) =
            self.paint(fill, [corner[0], corner[1], width, height], thickness);
        let covers = |winding: i32| match is_even_odd {
            true => winding % 2 != 0,
            false => winding != 0,
        };
        let before = self.tiles.len();
        let clip = self.clip.index;
        let tiles = &mut self.tiles;
        tiler.finish(&mut self.edges, covers, |tile| {
            let [x, y, ..] = tile.rect;
            tiles.push(TileInstance {
                rect: tile.rect,
                fill,
                from: [x - corner[0], y - corner[1]],
                fill_gradient,
                clip,
                first_edge: tile.first,
                edge_count: tile.count,
                winding: tile.winding,
                is_even_odd: is_even_odd.into(),
            });
        });
        if self.tiles.len() == before {
            self.gradients.truncate(gradients);
            return;
        }
        let rects = self.tiles[before..].iter().map(|tile| tile.rect);
        let around = rects.reduce(union).unwrap_or_default();
        let count = (self.tiles.len() - before) as u32;
        self.add_items(BatchKind::Tiles, before as u32, count, around);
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
            BatchKind::Yuv(Box::new(textures.clone())),
            rect,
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
        let bounds = outer.bounds.map_or(rect, |b| intersection(b, rect));
        self.bounds.push(bounds);
        self.clip = CurrentClip {
            index: self.clips.len() as u32 - 1,
            bounds: Some(bounds),
        };
        let result = draw(self);
        self.clip = outer;
        result
    }

    /// Notes that something is drawn in `rect`, and returns what of it shows.
    fn reaches(&mut self, rect: [f32; 4]) -> [f32; 4] {
        let rect = match self.clip.bounds {
            Some(bounds) => intersection(bounds, rect),
            None => rect,
        };
        if !is_empty(rect) {
            self.reach = Some(self.reach.map_or(rect, |reach| union(reach, rect)));
        }
        rect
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
    fn paint(&mut self, fill: &Fill, rect: [f32; 4], thickness: f32) -> ([f32; 4], u32) {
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
        let first = self.shapes.len() as u32 - 1;
        self.add_items(BatchKind::Shapes, first, 1, instance.rect);
    }

    /// Notes `count` shapes or tiles from `first` on, which are the last and reach `rect`.
    fn add_items(&mut self, kind: BatchKind, first: u32, count: u32, rect: [f32; 4]) {
        let reach = self.reaches(rect);
        match self.batches.last_mut() {
            Some(batch)
                if !self.is_cut
                    && std::mem::discriminant(&batch.kind) == std::mem::discriminant(&kind) =>
            {
                batch.count += count;
                batch.reach = union(batch.reach, reach);
            }
            _ => self.batches.push(Batch {
                kind,
                first,
                count,
                reach,
            }),
        }
        self.is_cut = false;
    }

    fn push_sprite(&mut self, texture: &Texture, instance: SpriteInstance) {
        let reach = self.reaches(instance.rect);
        if !self.is_cut
            && let Some(batch) = self.batches.last_mut()
            && let BatchKind::Sprites(last) = &batch.kind
            && last.is_same(texture)
        {
            batch.count += 1;
            batch.reach = union(batch.reach, reach);
            self.sprites.push(instance);
        } else {
            let kind = BatchKind::Sprites(texture.clone());
            self.push(kind, instance.rect, instance);
        }
    }

    /// Adds a sprite that reaches as far as `rect` in a batch of its own.
    fn push(&mut self, kind: BatchKind, rect: [f32; 4], instance: SpriteInstance) {
        let reach = self.reaches(rect);
        self.batches.push(Batch {
            kind,
            first: self.sprites.len() as u32,
            count: 1,
            reach,
        });
        self.sprites.push(instance);
        self.is_cut = false;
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
