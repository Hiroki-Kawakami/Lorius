/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

use std::ffi::c_void;
use std::ptr::NonNull;
use std::sync::Mutex;

use block2::RcBlock;
use objc2::Message;
use objc2::rc::Retained;
use objc2::runtime::ProtocolObject;
use objc2_foundation::NSString;
use objc2_io_surface::IOSurfaceRef;
use objc2_metal::{
    MTLBlendFactor, MTLBuffer, MTLClearColor, MTLCommandBuffer, MTLCommandEncoder, MTLCommandQueue,
    MTLCreateSystemDefaultDevice, MTLDevice, MTLLibrary, MTLLoadAction, MTLOrigin, MTLPixelFormat,
    MTLPrimitiveType, MTLRegion, MTLRenderCommandEncoder, MTLRenderPassDescriptor,
    MTLRenderPipelineDescriptor, MTLRenderPipelineState, MTLResourceOptions, MTLSamplerDescriptor,
    MTLSamplerMinMagFilter, MTLSamplerMipFilter, MTLSamplerState, MTLScissorRect, MTLSize,
    MTLStorageMode, MTLStoreAction, MTLTexture, MTLTextureDescriptor, MTLTextureUsage,
};

use super::{ShaderSource, TextureFormat, level_size};
use crate::{Color, Error, Result};

/// The bindings do not mark Metal objects as thread-safe, but Metal allows using them from any
/// thread.
struct Shared<T: ?Sized>(Retained<T>);

unsafe impl<T: ?Sized> Send for Shared<T> {}
unsafe impl<T: ?Sized> Sync for Shared<T> {}

impl<T: Message> Clone for Shared<T> {
    fn clone(&self) -> Self {
        Self(self.0.clone())
    }
}

#[derive(Clone)]
pub struct Device {
    device: Shared<ProtocolObject<dyn MTLDevice>>,
    queue: Shared<ProtocolObject<dyn MTLCommandQueue>>,
    samplers: [Shared<ProtocolObject<dyn MTLSamplerState>>; 2],
}

impl Device {
    pub fn new() -> Result<Self> {
        let device = MTLCreateSystemDefaultDevice()
            .ok_or_else(|| Error::Failed("no Metal device".into()))?;
        let queue = device
            .newCommandQueue()
            .ok_or_else(|| Error::Failed("newCommandQueue failed".into()))?;
        let sampler = |filter: MTLSamplerMinMagFilter, between_levels: MTLSamplerMipFilter| {
            let descriptor = MTLSamplerDescriptor::new();
            descriptor.setMinFilter(filter);
            descriptor.setMagFilter(filter);
            descriptor.setMipFilter(between_levels);
            device
                .newSamplerStateWithDescriptor(&descriptor)
                .map(Shared)
                .ok_or_else(|| Error::Failed("newSamplerState failed".into()))
        };
        let samplers = [
            sampler(MTLSamplerMinMagFilter::Linear, MTLSamplerMipFilter::Linear)?,
            sampler(
                MTLSamplerMinMagFilter::Nearest,
                MTLSamplerMipFilter::Nearest,
            )?,
        ];
        Ok(Self {
            device: Shared(device),
            queue: Shared(queue),
            samplers,
        })
    }

    /// Whether textures made with one can be drawn with the other.
    pub fn is_same(&self, other: &Device) -> bool {
        Retained::as_ptr(&self.device.0) == Retained::as_ptr(&other.device.0)
    }

    /// A pipeline drawing into [`TextureFormat::Target`], blending premultiplied colors over
    /// what is there. `vertex` and `fragment` name functions of `source`.
    pub fn pipeline(
        &self,
        source: &ShaderSource,
        vertex: &str,
        fragment: &str,
    ) -> Result<Pipeline> {
        self.make_pipeline(source, vertex, fragment, true)
    }

    /// As [`pipeline`](Self::pipeline), but with the colors in the place of what is there.
    pub fn replacing_pipeline(
        &self,
        source: &ShaderSource,
        vertex: &str,
        fragment: &str,
    ) -> Result<Pipeline> {
        self.make_pipeline(source, vertex, fragment, false)
    }

    fn make_pipeline(
        &self,
        source: &ShaderSource,
        vertex: &str,
        fragment: &str,
        blends: bool,
    ) -> Result<Pipeline> {
        let source = source
            .metal
            .ok_or_else(|| Error::Failed(format!("{vertex}/{fragment}: no Metal source")))?;
        let library = self
            .device
            .0
            .newLibraryWithSource_options_error(&NSString::from_str(source), None)
            .map_err(|e| {
                Error::Failed(format!(
                    "shader compile failed: {}",
                    e.localizedDescription()
                ))
            })?;
        let function = |name: &str| {
            library
                .newFunctionWithName(&NSString::from_str(name))
                .ok_or_else(|| Error::Failed(format!("missing shader function {name}")))
        };
        let descriptor = MTLRenderPipelineDescriptor::new();
        let (vertex_function, fragment_function) = (function(vertex)?, function(fragment)?);
        descriptor.setVertexFunction(Some(&vertex_function));
        descriptor.setFragmentFunction(Some(&fragment_function));
        let attachment = unsafe { descriptor.colorAttachments().objectAtIndexedSubscript(0) };
        attachment.setPixelFormat(MTLPixelFormat::BGRA8Unorm);
        attachment.setBlendingEnabled(blends);
        attachment.setSourceRGBBlendFactor(MTLBlendFactor::One);
        attachment.setSourceAlphaBlendFactor(MTLBlendFactor::One);
        attachment.setDestinationRGBBlendFactor(MTLBlendFactor::OneMinusSourceAlpha);
        attachment.setDestinationAlphaBlendFactor(MTLBlendFactor::OneMinusSourceAlpha);
        let state = self
            .device
            .0
            .newRenderPipelineStateWithDescriptor_error(&descriptor)
            .map_err(|e| {
                Error::Failed(format!(
                    "pipeline {vertex}/{fragment}: {}",
                    e.localizedDescription()
                ))
            })?;
        Ok(Pipeline(Shared(state)))
    }

    /// Tells with [`Error::DeviceLost`] once the GPU is gone or was reset.
    pub fn check(&self) -> Result<()> {
        // Metal keeps the device usable through resets.
        Ok(())
    }

    /// A buffer holding a copy of `bytes`, items of `stride` bytes each and at least one.
    pub fn buffer(&self, bytes: &[u8], stride: usize) -> Result<Buffer> {
        assert!(!bytes.is_empty() && bytes.len().is_multiple_of(stride));
        let pointer = NonNull::new(bytes.as_ptr() as *mut c_void).expect("slice pointer");
        let buffer = unsafe {
            self.device.0.newBufferWithBytes_length_options(
                pointer,
                bytes.len(),
                MTLResourceOptions::StorageModeShared,
            )
        }
        .ok_or_else(|| Error::Failed(format!("buffer of {} bytes failed", bytes.len())))?;
        Ok(Buffer(Shared(buffer)))
    }

    /// A texture with undefined contents until written or drawn into.
    pub fn texture(&self, width: u32, height: u32, format: TextureFormat) -> Result<Texture> {
        self.texture_with_levels(width, height, format, 1)
    }

    /// A texture that also holds itself at smaller sizes, for drawing it small. There are
    /// `levels` with the first, each of the size [`level_size`] tells.
    pub fn texture_with_levels(
        &self,
        width: u32,
        height: u32,
        format: TextureFormat,
        levels: u32,
    ) -> Result<Texture> {
        let texture = self
            .device
            .0
            .newTextureWithDescriptor(&texture_descriptor(width, height, format, levels))
            .ok_or_else(|| Error::Failed(format!("{width}x{height} texture failed")))?;
        Ok(Texture {
            texture: Shared(texture),
            format,
        })
    }

    pub(crate) fn texture_from_io_surface(
        &self,
        surface: &IOSurfaceRef,
        plane: usize,
        (width, height): (usize, usize),
        format: TextureFormat,
    ) -> Result<Texture> {
        let (width, height) = (width as u32, height as u32);
        let texture = self
            .device
            .0
            .newTextureWithDescriptor_iosurface_plane(
                &texture_descriptor(width, height, format, 1),
                surface,
                plane,
            )
            .ok_or_else(|| {
                Error::Failed(format!("{width}x{height} texture for IOSurface failed"))
            })?;
        Ok(Texture {
            texture: Shared(texture),
            format,
        })
    }

    pub fn commands(&self) -> Result<Commands> {
        let buffer = self
            .queue
            .0
            .commandBuffer()
            .ok_or_else(|| Error::Failed("commandBuffer failed".into()))?;
        Ok(Commands {
            buffer,
            samplers: self.samplers.clone(),
        })
    }
}

fn texture_descriptor(
    width: u32,
    height: u32,
    format: TextureFormat,
    levels: u32,
) -> Retained<MTLTextureDescriptor> {
    let (pixel_format, usage) = match format {
        TextureFormat::R8 => (MTLPixelFormat::R8Unorm, MTLTextureUsage::ShaderRead),
        TextureFormat::Rg8 => (MTLPixelFormat::RG8Unorm, MTLTextureUsage::ShaderRead),
        TextureFormat::R16 => (MTLPixelFormat::R16Unorm, MTLTextureUsage::ShaderRead),
        TextureFormat::Rg16 => (MTLPixelFormat::RG16Unorm, MTLTextureUsage::ShaderRead),
        TextureFormat::Rgba8 => (MTLPixelFormat::RGBA8Unorm, MTLTextureUsage::ShaderRead),
        TextureFormat::Target => (
            MTLPixelFormat::BGRA8Unorm,
            MTLTextureUsage::ShaderRead | MTLTextureUsage::RenderTarget,
        ),
    };
    let descriptor = unsafe {
        MTLTextureDescriptor::texture2DDescriptorWithPixelFormat_width_height_mipmapped(
            pixel_format,
            width as usize,
            height as usize,
            false,
        )
    };
    unsafe { descriptor.setMipmapLevelCount(levels as usize) };
    descriptor.setUsage(usage);
    descriptor.setStorageMode(MTLStorageMode::Shared);
    descriptor
}

/// Clones refer to the same texture.
#[derive(Clone)]
pub struct Texture {
    texture: Shared<ProtocolObject<dyn MTLTexture>>,
    format: TextureFormat,
}

impl Texture {
    pub fn width(&self) -> u32 {
        self.texture.0.width() as u32
    }

    pub fn height(&self) -> u32 {
        self.texture.0.height() as u32
    }

    pub fn format(&self) -> TextureFormat {
        self.format
    }

    pub fn levels(&self) -> u32 {
        self.texture.0.mipmapLevelCount() as u32
    }

    pub fn is_same(&self, other: &Texture) -> bool {
        Retained::as_ptr(&self.texture.0) == Retained::as_ptr(&other.texture.0)
    }

    /// Copies rows of pixels into the region at (`x`, `y`). Must not race with GPU work using
    /// the region.
    pub fn write(
        &self,
        x: u32,
        y: u32,
        width: u32,
        height: u32,
        bytes: &[u8],
        bytes_per_row: usize,
    ) {
        assert!(x + width <= self.width() && y + height <= self.height());
        self.replace(0, region(x, y, width, height), bytes, bytes_per_row);
    }

    /// Copies rows of pixels into all of level `level`, which has the size [`level_size`]
    /// tells. Must not race with GPU work using it.
    pub fn write_level(&self, level: u32, bytes: &[u8], bytes_per_row: usize) {
        assert!(level < self.levels());
        let (width, height) = level_size(self.width(), self.height(), level);
        self.replace(level, region(0, 0, width, height), bytes, bytes_per_row);
    }

    fn replace(&self, level: u32, region: MTLRegion, bytes: &[u8], bytes_per_row: usize) {
        let length = region.size.width * self.format.bytes_per_pixel();
        assert!(bytes_per_row >= length);
        assert!(bytes.len() >= bytes_per_row * region.size.height);
        let pointer = NonNull::new(bytes.as_ptr() as *mut c_void).expect("slice pointer");
        unsafe {
            self.texture
                .0
                .replaceRegion_mipmapLevel_withBytes_bytesPerRow(
                    region,
                    level as usize,
                    pointer,
                    bytes_per_row,
                )
        };
    }

    /// The pixels, rows packed, as stored: BGRA for a [`TextureFormat::Target`]. The GPU work
    /// writing them must have completed.
    pub fn read(&self) -> Vec<u8> {
        let (width, height) = (self.width(), self.height());
        let bytes_per_row = width as usize * self.format.bytes_per_pixel();
        let mut pixels = vec![0u8; bytes_per_row * height as usize];
        let pointer = NonNull::new(pixels.as_mut_ptr().cast::<c_void>()).expect("vec pointer");
        unsafe {
            self.texture.0.getBytes_bytesPerRow_fromRegion_mipmapLevel(
                pointer,
                bytes_per_row,
                region(0, 0, width, height),
                0,
            )
        };
        pixels
    }
}

fn region(x: u32, y: u32, width: u32, height: u32) -> MTLRegion {
    MTLRegion {
        origin: MTLOrigin {
            x: x as usize,
            y: y as usize,
            z: 0,
        },
        size: MTLSize {
            width: width as usize,
            height: height as usize,
            depth: 1,
        },
    }
}

pub struct Pipeline(Shared<ProtocolObject<dyn MTLRenderPipelineState>>);

pub struct Buffer(Shared<ProtocolObject<dyn MTLBuffer>>);

/// Work for the GPU, which starts once committed. Dropped uncommitted, it never runs.
pub struct Commands {
    buffer: Retained<ProtocolObject<dyn MTLCommandBuffer>>,
    samplers: [Shared<ProtocolObject<dyn MTLSamplerState>>; 2],
}

impl Commands {
    /// Draws into `target`, a [`TextureFormat::Target`], cleared to `clear` first if given. The
    /// pass ends when dropped.
    pub fn render_pass(
        &mut self,
        target: &Texture,
        clear: Option<Color>,
    ) -> Result<RenderPass<'_>> {
        assert_eq!(target.format, TextureFormat::Target);
        let descriptor = MTLRenderPassDescriptor::new();
        let attachment = unsafe { descriptor.colorAttachments().objectAtIndexedSubscript(0) };
        attachment.setTexture(Some(&target.texture.0));
        attachment.setStoreAction(MTLStoreAction::Store);
        match clear {
            Some(c) => {
                attachment.setLoadAction(MTLLoadAction::Clear);
                attachment.setClearColor(MTLClearColor {
                    red: f64::from(c.r * c.a),
                    green: f64::from(c.g * c.a),
                    blue: f64::from(c.b * c.a),
                    alpha: f64::from(c.a),
                });
            }
            None => attachment.setLoadAction(MTLLoadAction::Load),
        }
        let encoder = self
            .buffer
            .renderCommandEncoderWithDescriptor(&descriptor)
            .ok_or_else(|| Error::Failed("renderCommandEncoder failed".into()))?;
        for (index, sampler) in self.samplers.iter().enumerate() {
            unsafe { encoder.setFragmentSamplerState_atIndex(Some(&sampler.0), index) };
        }
        Ok(RenderPass {
            encoder,
            _commands: self,
        })
    }

    /// Returns without waiting for the work to run. Whether it failed is not reported.
    pub fn commit(self) {
        self.buffer.commit();
    }

    /// Returns without waiting for the work to run, and calls `done` with how it went once it
    /// has, on a thread of the system's.
    pub fn commit_then(self, done: impl FnOnce(Result<()>) + Send + 'static) {
        let done = Mutex::new(Some(done));
        let handler = RcBlock::new(
            move |buffer: NonNull<ProtocolObject<dyn MTLCommandBuffer>>| {
                let done = done.lock().ok().and_then(|mut done| done.take());
                if let Some(done) = done {
                    done(outcome(unsafe { buffer.as_ref() }));
                }
            },
        );
        unsafe { self.buffer.addCompletedHandler(RcBlock::as_ptr(&handler)) };
        self.buffer.commit();
    }

    /// Blocks until the work has run.
    pub fn commit_and_wait(self) -> Result<()> {
        self.buffer.commit();
        self.buffer.waitUntilCompleted();
        outcome(&self.buffer)
    }
}

fn outcome(completed: &ProtocolObject<dyn MTLCommandBuffer>) -> Result<()> {
    match completed.error() {
        Some(e) => Err(Error::Failed(format!(
            "GPU work failed: {}",
            e.localizedDescription()
        ))),
        None => Ok(()),
    }
}

/// Resources set on a pass stay alive until its commands have run.
pub struct RenderPass<'a> {
    encoder: Retained<ProtocolObject<dyn MTLRenderCommandEncoder>>,
    _commands: &'a mut Commands,
}

impl RenderPass<'_> {
    /// Has only what is in the box show from here on, which must lie within the target.
    pub fn set_scissor(&mut self, x: u32, y: u32, width: u32, height: u32) {
        self.encoder.setScissorRect(MTLScissorRect {
            x: x as usize,
            y: y as usize,
            width: width as usize,
            height: height as usize,
        });
    }

    pub fn set_pipeline(&mut self, pipeline: &Pipeline) {
        self.encoder.setRenderPipelineState(&pipeline.0.0);
    }

    /// At most 4 KiB.
    pub fn set_constants(&mut self, bytes: &[u8]) {
        assert!(bytes.len() <= 4096);
        let pointer = NonNull::new(bytes.as_ptr() as *mut c_void).expect("slice pointer");
        unsafe {
            self.encoder
                .setVertexBytes_length_atIndex(pointer, bytes.len(), 0);
            self.encoder
                .setFragmentBytes_length_atIndex(pointer, bytes.len(), 0);
        }
    }

    pub fn set_buffer(&mut self, index: usize, buffer: &Buffer) {
        assert!((1..8).contains(&index));
        unsafe {
            self.encoder
                .setVertexBuffer_offset_atIndex(Some(&buffer.0.0), 0, index);
            self.encoder
                .setFragmentBuffer_offset_atIndex(Some(&buffer.0.0), 0, index);
        }
    }

    pub fn set_texture(&mut self, index: usize, texture: &Texture) {
        assert!((8..16).contains(&index));
        unsafe {
            self.encoder
                .setFragmentTexture_atIndex(Some(&texture.texture.0), index)
        };
    }

    pub fn draw_triangle_strips(&mut self, vertices: usize, instances: usize) {
        unsafe {
            self.encoder
                .drawPrimitives_vertexStart_vertexCount_instanceCount(
                    MTLPrimitiveType::TriangleStrip,
                    0,
                    vertices,
                    instances,
                )
        };
    }
}

impl Drop for RenderPass<'_> {
    fn drop(&mut self) {
        self.encoder.endEncoding();
    }
}
