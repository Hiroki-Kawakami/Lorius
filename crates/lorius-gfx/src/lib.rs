/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

//! 2D drawing on the GPU: a [`Canvas`] lists shapes, paths, shadows and images, and a
//! [`Renderer`] draws it into a texture. The layer below it, for shaders of one's own, is [`gpu`].

#[cfg(not(any(target_os = "macos", windows)))]
compile_error!("Lorius runs on macOS and Windows only");

mod canvas;
mod color;
mod error;
mod geometry;
pub mod gpu;
pub mod os;

pub use canvas::{
    Alpha, Area, Border, Canvas, Cap, Chroma, ChromaSiting, Clip, Fill, Filter, ImageStyle, Join,
    Layer, LayerPlace, LayerStyle, LinearGradient, Path, Position, Renderer, Shadow, Shape, Stroke,
    Yuv, YuvMatrix, YuvRange, YuvTextures,
};
pub use color::Color;
pub use error::{Error, Result};
pub use geometry::{Corners, Point, Rect, Size};
pub use gpu::{Device, Texture, TextureFormat};
