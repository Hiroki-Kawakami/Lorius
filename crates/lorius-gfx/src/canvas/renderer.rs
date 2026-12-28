/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

use std::sync::{Mutex, PoisonError};

use super::instance::{
    ClipInstance, GradientInstance, Plain, SHAPE, ShapeInstance, SpriteInstance, TargetConstants,
    TileInstance, bytes,
};
use super::parts::empty;
use super::pixels::{intersection, is_empty};
use super::tiles::Edge;
use super::{Area, BatchKind, Canvas, Chroma, Layer, NONE, premultiplied};
use crate::gpu::{Buffer, Commands, Device, Pipeline, ShaderSource, Texture, TextureFormat};
use crate::{Color, Result};

const CLIPS: usize = 1;
const SHAPES: usize = 2;
const GRADIENTS: usize = 3;
const SPRITES: usize = 4;
const TILES: usize = 5;
const EDGES: usize = 6;
const IMAGE: usize = 8;
const CHROMA: usize = 9;
const CHROMA_APART: usize = 10;

const SHADER: ShaderSource = ShaderSource::new()
    .metal(include_str!("../generated/canvas.metal"))
    .hlsl(&[
        (
            "shape_vertex",
            include_str!("../generated/shape_vertex.hlsl"),
        ),
        (
            "shape_fragment",
            include_str!("../generated/shape_fragment.hlsl"),
        ),
        ("tile_vertex", include_str!("../generated/tile_vertex.hlsl")),
        (
            "tile_fragment",
            include_str!("../generated/tile_fragment.hlsl"),
        ),
        (
            "sprite_vertex",
            include_str!("../generated/sprite_vertex.hlsl"),
        ),
        (
            "sprite_fragment",
            include_str!("../generated/sprite_fragment.hlsl"),
        ),
        (
            "yuv_fragment",
            include_str!("../generated/yuv_fragment.hlsl"),
        ),
    ]);

/// Draws canvases. Making one compiles its shaders, so keep it.
pub struct Renderer {
    device: Device,
    shapes: Pipeline,
    /// Puts boxes in the place of what is there.
    clearing: Pipeline,
    tiles: Pipeline,
    sprites: Pipeline,
    yuv: Pipeline,
    /// Those not in use, for their room.
    packs: Mutex<Vec<Pack>>,
}

/// What of a canvas goes to the GPU.
#[derive(Default)]
struct Pack {
    clips: Vec<ClipInstance>,
    shapes: Vec<ShapeInstance>,
    gradients: Vec<GradientInstance>,
    sprites: Vec<SpriteInstance>,
    tiles: Vec<TileInstance>,
    edges: Vec<Edge>,
    draws: Vec<Draw>,
    /// Where each clip of the canvas went.
    moved: Vec<u32>,
    /// The last gradient of the canvas and where it went: the tiles of a path share one.
    last_gradient: Option<(u32, u32)>,
}

struct Draw {
    what: What,
    first: u32,
    count: u32,
}

#[derive(Clone, Copy)]
enum What {
    /// Lets only what is in the box show from here on.
    Within([u32; 4]),
    Clear,
    /// Of a batch, by its index.
    Batch(usize),
}

impl Pack {
    fn clear(&mut self, canvas: &Canvas) {
        empty(&mut self.clips);
        empty(&mut self.shapes);
        empty(&mut self.gradients);
        empty(&mut self.sprites);
        empty(&mut self.tiles);
        empty(&mut self.edges);
        self.last_gradient = None;
        empty(&mut self.draws);
        empty(&mut self.moved);
        self.moved.resize(canvas.clips.len(), NONE);
    }

    fn clip(&mut self, canvas: &Canvas, index: u32, by: [f32; 2]) -> u32 {
        if index == NONE {
            return NONE;
        }
        let known = self.moved[index as usize];
        if known != NONE {
            return known;
        }
        let mut clip = canvas.clips[index as usize];
        clip.parent = self.clip(canvas, clip.parent, by);
        shift(&mut clip.rect, by);
        self.clips.push(clip);
        let new = self.clips.len() as u32 - 1;
        self.moved[index as usize] = new;
        new
    }

    fn gradient(&mut self, canvas: &Canvas, index: u32) -> u32 {
        if index == NONE {
            return NONE;
        }
        if let Some((last, new)) = self.last_gradient
            && last == index
        {
            return new;
        }
        self.gradients.push(canvas.gradients[index as usize]);
        let new = self.gradients.len() as u32 - 1;
        self.last_gradient = Some((index, new));
        new
    }

    /// Adds what shows in `rect` of `canvas`, or all, moved by `by`.
    fn add(&mut self, canvas: &Canvas, rect: Option<[f32; 4]>, by: [f32; 2]) {
        let misses = |reach| rect.is_some_and(|rect| is_empty(intersection(rect, reach)));
        for (index, batch) in canvas.batches.iter().enumerate() {
            if misses(batch.reach) {
                continue;
            }
            for at in batch.first as usize..(batch.first + batch.count) as usize {
                if misses(canvas.reach_of(&batch.kind, at)) {
                    continue;
                }
                let first = match batch.kind {
                    BatchKind::Shapes => {
                        let mut shape = canvas.shapes[at];
                        shift(&mut shape.rect, by);
                        shift(&mut shape.caster, by);
                        shape.clip = self.clip(canvas, shape.clip, by);
                        shape.fill_gradient = self.gradient(canvas, shape.fill_gradient);
                        shape.border_gradient = self.gradient(canvas, shape.border_gradient);
                        self.shapes.push(shape);
                        self.shapes.len() - 1
                    }
                    BatchKind::Tiles => {
                        let mut tile = canvas.tiles[at];
                        let edges = canvas.edges_of(&tile);
                        tile.first_edge = self.edges.len() as u32;
                        self.edges.extend_from_slice(edges);
                        shift(&mut tile.rect, by);
                        tile.clip = self.clip(canvas, tile.clip, by);
                        tile.fill_gradient = self.gradient(canvas, tile.fill_gradient);
                        self.tiles.push(tile);
                        self.tiles.len() - 1
                    }
                    _ => {
                        let mut sprite = canvas.sprites[at];
                        shift(&mut sprite.rect, by);
                        sprite.clip = self.clip(canvas, sprite.clip, by);
                        self.sprites.push(sprite);
                        self.sprites.len() - 1
                    }
                };
                self.draw(canvas, index, first as u32);
            }
        }
    }

    /// Draws item `first` as batch `index` is, together with the one before if that is alike.
    fn draw(&mut self, canvas: &Canvas, index: usize, first: u32) {
        if let Some(last) = self.draws.last_mut()
            && let What::Batch(before) = last.what
        {
            let kinds = (&canvas.batches[before].kind, &canvas.batches[index].kind);
            let alike = match kinds {
                (BatchKind::Shapes, BatchKind::Shapes) => true,
                (BatchKind::Tiles, BatchKind::Tiles) => true,
                (BatchKind::Sprites(a), BatchKind::Sprites(b)) => a.is_same(b),
                _ => false,
            };
            if alike {
                last.count += 1;
                return;
            }
        }
        self.draws.push(Draw {
            what: What::Batch(index),
            first,
            count: 1,
        });
    }

    /// Has all in `rect` be `color` alone.
    fn clear_to(&mut self, rect: [f32; 4], color: Color) {
        self.shapes.push(ShapeInstance {
            rect,
            fill: premultiplied(color),
            fill_gradient: NONE,
            border_gradient: NONE,
            clip: NONE,
            kind: SHAPE,
            ..ShapeInstance::default()
        });
        self.draws.push(Draw {
            what: What::Clear,
            first: self.shapes.len() as u32 - 1,
            count: 1,
        });
    }
}

fn shift(rect: &mut [f32; 4], [x, y]: [f32; 2]) {
    rect[0] += x;
    rect[1] += y;
}

impl Renderer {
    pub fn new(device: &Device) -> Result<Self> {
        Ok(Self {
            device: device.clone(),
            shapes: device.pipeline(&SHADER, "shape_vertex", "shape_fragment")?,
            clearing: device.replacing_pipeline(&SHADER, "shape_vertex", "shape_fragment")?,
            tiles: device.pipeline(&SHADER, "tile_vertex", "tile_fragment")?,
            sprites: device.pipeline(&SHADER, "sprite_vertex", "sprite_fragment")?,
            yuv: device.pipeline(&SHADER, "sprite_vertex", "yuv_fragment")?,
            packs: Mutex::default(),
        })
    }

    /// Adds drawing `canvas` to `commands`, its top left at that of `target`, over what is there
    /// or, if given, over `clear`.
    pub fn draw(
        &self,
        commands: &mut Commands,
        target: &Texture,
        clear: Option<Color>,
        canvas: &Canvas,
    ) -> Result<()> {
        self.with_pack(canvas, |pack| {
            pack.add(canvas, None, [0.0; 2]);
            self.encode(commands, target, clear, canvas, pack)
        })
    }

    /// As [`draw`](Self::draw) over `clear`, but only in `area`: `target` holds what is right for
    /// the rest.
    pub fn draw_in(
        &self,
        area: &Area,
        commands: &mut Commands,
        target: &Texture,
        clear: Color,
        canvas: &Canvas,
    ) -> Result<()> {
        let (width, height) = (target.width(), target.height());
        let sizes = area.within(width, height).map(|[_, _, w, h]| w * h);
        // Some GPUs clear all at once for next to nothing, but fill boxes pixel by pixel.
        if sizes.sum::<u32>() > width * height / 2 {
            return self.draw(commands, target, Some(clear), canvas);
        }
        if area.is_empty() {
            return Ok(());
        }
        self.with_pack(canvas, |pack| {
            for pixels in area.within(width, height) {
                let rect = pixels.map(|side| side as f32);
                pack.draws.push(Draw {
                    what: What::Within(pixels),
                    first: 0,
                    count: 0,
                });
                pack.clear_to(rect, clear);
                pack.add(canvas, Some(rect), [0.0; 2]);
            }
            self.encode(commands, target, None, canvas, pack)
        })
    }

    fn with_pack<R>(&self, canvas: &Canvas, run: impl FnOnce(&mut Pack) -> R) -> R {
        let packs = || self.packs.lock().unwrap_or_else(PoisonError::into_inner);
        let mut pack = packs().pop().unwrap_or_default();
        pack.clear(canvas);
        let result = run(&mut pack);
        packs().push(pack);
        result
    }

    /// The picture of `layer`, which is drawn unless it is there from before.
    fn texture_of(&self, commands: &mut Commands, layer: &Layer) -> Result<Texture> {
        let mut shown = layer.shown();
        if let Some(texture) = &shown.texture {
            return Ok(texture.clone());
        }
        let [left, top, width, height] = shown.rect;
        let format = TextureFormat::Target;
        let texture = self.device.texture(width as u32, height as u32, format)?;
        let canvas = layer.canvas();
        self.with_pack(canvas, |pack| {
            pack.add(canvas, Some(shown.rect), [-left, -top]);
            let clear = Some(Color::TRANSPARENT);
            self.encode(commands, &texture, clear, canvas, pack)
        })?;
        shown.texture = Some(texture.clone());
        Ok(texture)
    }

    fn encode(
        &self,
        commands: &mut Commands,
        target: &Texture,
        clear: Option<Color>,
        canvas: &Canvas,
        pack: &Pack,
    ) -> Result<()> {
        let mut layers = Vec::new();
        for draw in &pack.draws {
            if let What::Batch(index) = draw.what
                && let BatchKind::Layer(layer) = &canvas.batches[index].kind
            {
                layers.push(self.texture_of(commands, layer)?);
            }
        }
        let mut layers = layers.iter();

        let clips = self.buffer(&pack.clips)?;
        let shapes = self.buffer(&pack.shapes)?;
        let gradients = self.buffer(&pack.gradients)?;
        let sprites = self.buffer(&pack.sprites)?;
        let tiles = self.buffer(&pack.tiles)?;
        let edges = self.buffer(&pack.edges)?;

        let mut pass = commands.render_pass(target, clear)?;
        pass.set_buffer(CLIPS, &clips);
        pass.set_buffer(SHAPES, &shapes);
        pass.set_buffer(GRADIENTS, &gradients);
        pass.set_buffer(SPRITES, &sprites);
        pass.set_buffer(TILES, &tiles);
        pass.set_buffer(EDGES, &edges);
        for draw in &pack.draws {
            let index = match draw.what {
                What::Within([x, y, width, height]) => {
                    pass.set_scissor(x, y, width, height);
                    continue;
                }
                What::Clear => None,
                What::Batch(index) => Some(index),
            };
            match index.map(|index| &canvas.batches[index].kind) {
                None => pass.set_pipeline(&self.clearing),
                Some(BatchKind::Shapes) => pass.set_pipeline(&self.shapes),
                Some(BatchKind::Tiles) => pass.set_pipeline(&self.tiles),
                Some(BatchKind::Sprites(texture)) => {
                    pass.set_pipeline(&self.sprites);
                    pass.set_texture(IMAGE, texture);
                }
                Some(BatchKind::Yuv(textures)) => {
                    let (chroma, apart) = match &textures.chroma {
                        Chroma::CbCr(both) | Chroma::CrCb(both) => (both, both),
                        Chroma::Apart(cb, cr) => (cb, cr),
                    };
                    pass.set_pipeline(&self.yuv);
                    pass.set_texture(IMAGE, &textures.luma);
                    pass.set_texture(CHROMA, chroma);
                    pass.set_texture(CHROMA_APART, apart);
                }
                Some(BatchKind::Layer(..)) => {
                    pass.set_pipeline(&self.sprites);
                    pass.set_texture(IMAGE, layers.next().expect("drawn above"));
                }
            }
            pass.set_constants(bytes(&[TargetConstants {
                size: [target.width() as f32, target.height() as f32],
                first: draw.first,
                padding: 0,
            }]));
            pass.draw_triangle_strips(4, draw.count as usize);
        }
        Ok(())
    }

    /// Shaders must have the buffer even if there is nothing in it.
    fn buffer<T: Plain + Default>(&self, items: &[T]) -> Result<Buffer> {
        if items.is_empty() {
            self.device.buffer(bytes(&[T::default()]), size_of::<T>())
        } else {
            self.device.buffer(bytes(items), size_of::<T>())
        }
    }
}
