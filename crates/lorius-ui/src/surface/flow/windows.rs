/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

use std::path::Path;

use lorius_gfx::os::windows::DeviceExt;
use lorius_gfx::{Device, Result as GpuResult, Texture, TextureFormat};
use lorius_media_interposer::os::windows::{InstanceExt, SurfaceExt};
use lorius_media_interposer::{Instance, Result, Surface};

pub(super) fn instance(domain: &Path, device: &Device) -> Result<Instance> {
    Instance::new(domain)?.with_device(device.d3d11())
}

pub(super) fn whole(device: &Device, surface: &Surface, _: TextureFormat) -> GpuResult<Texture> {
    device.texture_from_d3d11(&surface.textures()[0])
}

pub(super) fn plane(
    device: &Device,
    surface: &Surface,
    plane: usize,
    format: TextureFormat,
) -> GpuResult<Texture> {
    match surface.textures() {
        [both] => device.texture_from_d3d11_plane(both, plane, format),
        apart => device.texture_from_d3d11(&apart[plane]),
    }
}
