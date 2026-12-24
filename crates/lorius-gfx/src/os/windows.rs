/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

use windows::Win32::Graphics::Direct3D11::{ID3D11Device, ID3D11Texture2D};

use crate::{Device, Result, Texture};

pub trait DeviceExt {
    fn d3d11(&self) -> &ID3D11Device;

    /// A texture that is `texture` itself, without a copy. It must be of this device, with one
    /// mip level and a format that [`TextureFormat`](crate::TextureFormat) has.
    fn texture_from_d3d11(&self, texture: &ID3D11Texture2D) -> Result<Texture>;
}

impl DeviceExt for Device {
    fn d3d11(&self) -> &ID3D11Device {
        Device::d3d11(self)
    }

    fn texture_from_d3d11(&self, texture: &ID3D11Texture2D) -> Result<Texture> {
        Device::texture_from_d3d11(self, texture)
    }
}
