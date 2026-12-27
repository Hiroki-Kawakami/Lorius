/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

use std::path::Path;

use lorius_gfx::os::macos::DeviceExt;
use lorius_gfx::{Device, Result as GpuResult, Texture, TextureFormat};
use lorius_media_interposer::os::macos::SurfaceExt;
use lorius_media_interposer::{Instance, Result, Surface};

pub(super) fn instance(domain: &Path, _: &Device) -> Result<Instance> {
    Instance::new(domain)
}

pub(super) fn whole(
    device: &Device,
    surface: &Surface,
    format: TextureFormat,
) -> GpuResult<Texture> {
    device.texture_from_io_surface(surface.io_surface(), format)
}

pub(super) fn plane(
    device: &Device,
    surface: &Surface,
    plane: usize,
    format: TextureFormat,
) -> GpuResult<Texture> {
    device.texture_from_io_surface_plane(surface.io_surface(), plane, format)
}
