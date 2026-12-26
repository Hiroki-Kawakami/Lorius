/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

use super::instance::{Plain, TargetConstants, bytes};
use super::{BatchKind, Canvas, Chroma};
use crate::gpu::{Buffer, Commands, Device, Pipeline, ShaderSource, Texture, TextureFormat};
use crate::{Color, Result};

const CLIPS: usize = 1;
const SHAPES: usize = 2;
const GRADIENTS: usize = 3;
const SPRITES: usize = 4;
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
    sprites: Pipeline,
    yuv: Pipeline,
}

impl Renderer {
    pub fn new(device: &Device) -> Result<Self> {
        Ok(Self {
            device: device.clone(),
            shapes: device.pipeline(&SHADER, "shape_vertex", "shape_fragment")?,
            sprites: device.pipeline(&SHADER, "sprite_vertex", "sprite_fragment")?,
            yuv: device.pipeline(&SHADER, "sprite_vertex", "yuv_fragment")?,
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
        let mut layers = Vec::new();
        for batch in &canvas.batches {
            if let BatchKind::Layer(inner, (width, height)) = &batch.kind {
                let layer = self
                    .device
                    .texture(*width, *height, TextureFormat::Target)?;
                self.draw(commands, &layer, Some(Color::TRANSPARENT), inner)?;
                layers.push(layer);
            }
        }
        let mut layers = layers.iter();

        let clips = self.buffer(&canvas.clips)?;
        let shapes = self.buffer(&canvas.shapes)?;
        let gradients = self.buffer(&canvas.gradients)?;
        let sprites = self.buffer(&canvas.sprites)?;

        let mut pass = commands.render_pass(target, clear)?;
        pass.set_buffer(CLIPS, &clips);
        pass.set_buffer(SHAPES, &shapes);
        pass.set_buffer(GRADIENTS, &gradients);
        pass.set_buffer(SPRITES, &sprites);
        for batch in &canvas.batches {
            match &batch.kind {
                BatchKind::Shapes => pass.set_pipeline(&self.shapes),
                BatchKind::Sprites(texture) => {
                    pass.set_pipeline(&self.sprites);
                    pass.set_texture(IMAGE, texture);
                }
                BatchKind::Yuv(textures) => {
                    let (chroma, apart) = match &textures.chroma {
                        Chroma::CbCr(both) | Chroma::CrCb(both) => (both, both),
                        Chroma::Apart(cb, cr) => (cb, cr),
                    };
                    pass.set_pipeline(&self.yuv);
                    pass.set_texture(IMAGE, &textures.luma);
                    pass.set_texture(CHROMA, chroma);
                    pass.set_texture(CHROMA_APART, apart);
                }
                BatchKind::Layer(..) => {
                    pass.set_pipeline(&self.sprites);
                    pass.set_texture(IMAGE, layers.next().expect("drawn above"));
                }
            }
            pass.set_constants(bytes(&[TargetConstants {
                size: [target.width() as f32, target.height() as f32],
                first: batch.first as u32,
                padding: 0,
            }]));
            pass.draw_triangle_strips(4, batch.count);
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
