/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

use crate::sys::{self, Gpu, HostView};
use crate::{Error, PixelFormat, Result, VideoFormat};

/// An image the GPU can use in place. Clones refer to the same image. The platform's object
/// is reached through the extension traits in [`crate::os`].
#[derive(Clone)]
pub struct Surface {
    pub(crate) inner: sys::Surface,
    format: VideoFormat,
}

fn creating(format: &VideoFormat) -> String {
    format!("create a {}x{} surface", format.width, format.height)
}

impl Surface {
    pub(crate) fn new(gpu: &Gpu, format: VideoFormat) -> Result<Self> {
        let inner = sys::Surface::create(gpu, &format).map_err(Error::io(creating(&format)))?;
        Ok(Self { inner, format })
    }

    /// One that other processes [`open`](Self::open) with the ID returned.
    pub(crate) fn share(
        gpu: &Gpu,
        format: VideoFormat,
        shm_name: &str,
        slot: usize,
    ) -> Result<(Self, u32)> {
        let (inner, id) = sys::Surface::share(gpu, &format, shm_name, slot)
            .map_err(Error::io(creating(&format)))?;
        Ok((Self { inner, format }, id))
    }

    /// `None` if there is none, or it is not shaped as given.
    pub(crate) fn open(
        gpu: &Gpu,
        format: VideoFormat,
        shm_name: &str,
        slot: usize,
        id: u32,
    ) -> Result<Option<Self>> {
        let inner = sys::Surface::open(gpu, &format, shm_name, slot, id)
            .map_err(Error::io(format!("open the surface of slot {slot}")))?;
        Ok(inner.map(|inner| Self { inner, format }))
    }

    pub fn width(&self) -> u32 {
        self.format.width
    }

    pub fn height(&self) -> u32 {
        self.format.height
    }

    pub fn pixel_format(&self) -> PixelFormat {
        self.format.pixel_format
    }

    pub fn format(&self) -> &VideoFormat {
        &self.format
    }

    /// Whether both refer to the same image.
    pub fn same_image(&self, other: &Surface) -> bool {
        self.inner.same_image(&other.inner)
    }

    /// Copies `src`, laid out as in host memory, into the surface.
    pub(crate) fn write_from(&self, src: &[u8]) -> Result<()> {
        debug_assert_eq!(src.len(), self.format.size());
        self.inner
            .write(&self.format, src)
            .map_err(Error::io("write a surface"))
    }

    /// The contents laid out as in host memory.
    pub(crate) fn read(&self) -> Result<HostView> {
        self.inner
            .read(&self.format)
            .map_err(Error::io("read a surface"))
    }
}
