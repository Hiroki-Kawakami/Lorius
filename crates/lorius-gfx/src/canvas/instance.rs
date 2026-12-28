/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

//! What the shaders read, laid out as in shaders/.

pub(super) const NONE: u32 = u32::MAX;

pub(super) const SHAPE: u32 = 0;
pub(super) const DROP_SHADOW: u32 = 1;
pub(super) const INNER_SHADOW: u32 = 2;

pub(super) const MASK: u32 = 0;
pub(super) const STRAIGHT: u32 = 1;
pub(super) const PREMULTIPLIED: u32 = 2;
pub(super) const OPAQUE: u32 = 3;

pub(super) const BT601: u32 = 0;
pub(super) const BT709: u32 = 1;
pub(super) const BT2020: u32 = 2;
pub(super) const FULL_RANGE: u32 = 4;
pub(super) const WIDE: u32 = 8;
pub(super) const CR_FIRST: u32 = 16;
pub(super) const CR_APART: u32 = 32;
pub(super) const LEFT: u32 = 64;
pub(super) const TOP: u32 = 128;

/// The level of a sprite that is not filtered.
pub(super) const UNFILTERED: f32 = -1.0;

/// Can be viewed as bytes.
///
/// # Safety
///
/// Must be made of 32-bit values alone, without padding.
pub(super) unsafe trait Plain: Copy {}

unsafe impl Plain for TargetConstants {}
unsafe impl Plain for ClipInstance {}
unsafe impl Plain for ShapeInstance {}
unsafe impl Plain for GradientInstance {}
unsafe impl Plain for SpriteInstance {}
unsafe impl Plain for TileInstance {}
/// An edge of a tile.
unsafe impl Plain for [f32; 4] {}

pub(super) fn bytes<T: Plain>(items: &[T]) -> &[u8] {
    unsafe { std::slice::from_raw_parts(items.as_ptr().cast(), size_of_val(items)) }
}

#[repr(C)]
#[derive(Clone, Copy)]
pub(super) struct TargetConstants {
    pub(super) size: [f32; 2],
    pub(super) first: u32,
    pub(super) padding: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub(super) struct ClipInstance {
    pub(super) rect: [f32; 4],
    pub(super) radii: [f32; 4],
    pub(super) parent: u32,
    pub(super) padding: [u32; 3],
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub(super) struct ShapeInstance {
    pub(super) rect: [f32; 4],
    pub(super) radii: [f32; 4],
    pub(super) fill: [f32; 4],
    pub(super) border: [f32; 4],
    pub(super) caster: [f32; 4],
    pub(super) border_width: f32,
    pub(super) sigma: f32,
    pub(super) padding: [f32; 2],
    pub(super) fill_gradient: u32,
    pub(super) border_gradient: u32,
    pub(super) clip: u32,
    pub(super) kind: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub(super) struct GradientInstance {
    pub(super) colors: [[f32; 4]; 4],
    pub(super) stops: [f32; 4],
    pub(super) start: [f32; 2],
    pub(super) along: [f32; 2],
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub(super) struct SpriteInstance {
    pub(super) rect: [f32; 4],
    pub(super) uv: [f32; 4],
    pub(super) color: [f32; 4],
    pub(super) radii: [f32; 4],
    pub(super) clip: u32,
    pub(super) kind: u32,
    pub(super) level: f32,
    pub(super) turn: f32,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub(super) struct TileInstance {
    pub(super) rect: [f32; 4],
    pub(super) fill: [f32; 4],
    pub(super) from: [f32; 2],
    pub(super) fill_gradient: u32,
    pub(super) clip: u32,
    pub(super) first_edge: u32,
    pub(super) edge_count: u32,
    pub(super) winding: i32,
    pub(super) is_even_odd: u32,
}
