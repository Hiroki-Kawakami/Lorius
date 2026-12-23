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
}

impl DeviceExt for Device {
    fn texture_from_io_surface(
        &self,
        surface: &IOSurfaceRef,
        format: TextureFormat,
    ) -> Result<Texture> {
        Device::texture_from_io_surface(self, surface, format)
    }
}
