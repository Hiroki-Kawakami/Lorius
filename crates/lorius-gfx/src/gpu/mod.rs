/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

//! The GPU layer: devices, textures and command submission, with one implementation per
//! platform graphics API. What is drawn is up to the user.
//!
//! Shaders find what is bound by number, the same in every API: the constants are at 0, buffers
//! at 1 to 7 and textures at 8 to 15. Sampler 0 is linear and 1 nearest, both clamping to the
//! edge, and always there.

#[cfg(target_os = "macos")]
mod metal;

#[cfg(target_os = "macos")]
pub use metal::{Buffer, Commands, Device, Pipeline, RenderPass, Texture};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TextureFormat {
    /// One 8-bit channel, such as coverage.
    R8,
    Rgba8,
    /// 8-bit BGRA that can also be drawn into: what pipelines draw to.
    Target,
}

impl TextureFormat {
    pub const fn bytes_per_pixel(self) -> usize {
        match self {
            Self::R8 => 1,
            Self::Rgba8 | Self::Target => 4,
        }
    }
}

/// A shader in the language of each graphics API it is for.
#[derive(Debug, Clone, Copy, Default)]
pub struct ShaderSource<'a> {
    pub(crate) metal: Option<&'a str>,
}

impl<'a> ShaderSource<'a> {
    pub const fn new() -> Self {
        Self { metal: None }
    }

    /// Metal Shading Language.
    pub const fn metal(self, source: &'a str) -> Self {
        Self {
            metal: Some(source),
        }
    }
}
