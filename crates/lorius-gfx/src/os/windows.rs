/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

use windows::Win32::Foundation::HANDLE;
use windows::Win32::Graphics::Direct3D11::{ID3D11Device, ID3D11Texture2D};

use crate::{Device, Result, Texture, TextureFormat};

pub trait DeviceExt {
    fn d3d11(&self) -> &ID3D11Device;

    /// A texture that is `texture` itself, without a copy. It must be of this device, with one
    /// mip level and a format that [`TextureFormat`] has.
    fn texture_from_d3d11(&self, texture: &ID3D11Texture2D) -> Result<Texture>;

    /// As [`texture_from_d3d11`](Self::texture_from_d3d11), of the luma, which is plane 0, or the
    /// chroma, which is plane 1, of a texture that has both. `format` is what one pixel of the
    /// plane is. It can be shown but not written to.
    fn texture_from_d3d11_plane(
        &self,
        texture: &ID3D11Texture2D,
        plane: usize,
        format: TextureFormat,
    ) -> Result<Texture>;

    /// As [`texture_from_d3d11`](Self::texture_from_d3d11), of a texture that another device on
    /// the same GPU shares by an NT handle, which may be closed after. Nothing makes one device
    /// wait for the other, so what draws the texture must have finished before it is used here.
    /// One shared with a keyed mutex is refused.
    fn texture_from_shared_handle(&self, handle: HANDLE) -> Result<Texture>;
}

impl DeviceExt for Device {
    fn d3d11(&self) -> &ID3D11Device {
        Device::d3d11(self)
    }

    fn texture_from_d3d11(&self, texture: &ID3D11Texture2D) -> Result<Texture> {
        Device::texture_from_d3d11(self, texture)
    }

    fn texture_from_d3d11_plane(
        &self,
        texture: &ID3D11Texture2D,
        plane: usize,
        format: TextureFormat,
    ) -> Result<Texture> {
        Device::texture_from_d3d11_plane(self, texture, plane, format)
    }

    fn texture_from_shared_handle(&self, handle: HANDLE) -> Result<Texture> {
        Device::texture_from_shared_handle(self, handle)
    }
}
