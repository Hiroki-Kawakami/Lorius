/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

use std::os::windows::io::OwnedHandle;

use windows::Win32::Graphics::Direct3D11::{ID3D11Device, ID3D11Texture2D};

use crate::sys::Gpu;
use crate::{Error, Instance, Result, Surface};

pub trait InstanceExt: Sized {
    /// Has the surfaces of writers and readers opened from now on be of `device`, which is made
    /// safe to use from several threads. Without this, they are of one the instance makes.
    fn with_device(self, device: &ID3D11Device) -> Result<Self>;
}

impl InstanceExt for Instance {
    fn with_device(mut self, device: &ID3D11Device) -> Result<Self> {
        self.gpu = Gpu::with(device).map_err(Error::io("use a device"))?;
        Ok(self)
    }
}

pub trait SurfaceExt {
    /// One of the pixel format's own, or two where luma and chroma are apart: for
    /// [`P210`](crate::PixelFormat::P210), and for grains of host flows with an odd side.
    fn textures(&self) -> &[ID3D11Texture2D];

    /// A new NT handle to each of [`textures`](Self::textures), to open with other devices on
    /// the same GPU. Those of a grain that the library copied with the device given to it show
    /// the grain only once that device has finished.
    fn shared_handles(&self) -> Result<Vec<OwnedHandle>>;
}

impl SurfaceExt for Surface {
    fn textures(&self) -> &[ID3D11Texture2D] {
        self.inner.textures()
    }

    fn shared_handles(&self) -> Result<Vec<OwnedHandle>> {
        self.inner
            .shared_handles()
            .map_err(Error::io("share a surface"))
    }
}
