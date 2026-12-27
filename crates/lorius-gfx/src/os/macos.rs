/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

use objc2_io_surface::IOSurfaceRef;

use crate::{Device, Result, Texture, TextureFormat};

pub trait DeviceExt {
    /// A texture that is `surface` itself, without a copy. The pixel format of `surface` must be
    /// the one `format` stands for.
    fn texture_from_io_surface(
        &self,
        surface: &IOSurfaceRef,
        format: TextureFormat,
    ) -> Result<Texture>;

    /// As [`texture_from_io_surface`](Self::texture_from_io_surface), of one plane of a surface
    /// that has several.
    fn texture_from_io_surface_plane(
        &self,
        surface: &IOSurfaceRef,
        plane: usize,
        format: TextureFormat,
    ) -> Result<Texture>;
}

impl DeviceExt for Device {
    fn texture_from_io_surface(
        &self,
        surface: &IOSurfaceRef,
        format: TextureFormat,
    ) -> Result<Texture> {
        let size = (surface.width(), surface.height());
        Device::texture_from_io_surface(self, surface, 0, size, format)
    }

    fn texture_from_io_surface_plane(
        &self,
        surface: &IOSurfaceRef,
        plane: usize,
        format: TextureFormat,
    ) -> Result<Texture> {
        assert!(plane < surface.plane_count());
        let size = (
            surface.width_of_plane(plane),
            surface.height_of_plane(plane),
        );
        Device::texture_from_io_surface(self, surface, plane, size, format)
    }
}
