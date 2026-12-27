/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

use crate::sys;
use crate::{Error, PixelFormat, Result, VideoFormat};

/// An image the GPU can use in place. Clones refer to the same image. The platform's object
/// is reached through the extension traits in [`crate::os`].
#[derive(Clone)]
pub struct Surface {
    pub(crate) inner: sys::Surface,
    format: VideoFormat,
}

impl Surface {
    pub(crate) fn new(format: VideoFormat, global: bool) -> Result<Self> {
        let (width, height) = (format.width, format.height);
        let inner = sys::Surface::create(&format, global)
            .map_err(Error::io(format!("create a {width}x{height} surface")))?;
        Ok(Self { inner, format })
    }

    /// `None` if no global surface has the ID, or it is not shaped as given.
    pub(crate) fn lookup(id: u32, format: VideoFormat) -> Option<Self> {
        let inner = sys::Surface::lookup(id)?;
        inner.matches(&format).then_some(Self { inner, format })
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

    pub(crate) fn id(&self) -> u32 {
        self.inner.id()
    }

    /// Whether both refer to the same image.
    pub fn same_image(&self, other: &Surface) -> bool {
        self.id() == other.id()
    }

    /// Copies `src`, laid out as in host memory, into the surface.
    pub(crate) fn write_from(&self, src: &[u8]) -> Result<()> {
        debug_assert_eq!(src.len(), self.format.size());
        self.inner
            .lock(false)
            .map_err(Error::io("lock a surface for writing"))?;
        for (i, plane) in self.format.planes().iter().enumerate() {
            let (base, stride) = self.inner.plane(i);
            let row = plane.bytes_per_row();
            let bytes = &src[plane.offset..plane.offset + plane.size()];
            for (y, line) in bytes.chunks_exact(row).enumerate() {
                unsafe { std::ptr::copy_nonoverlapping(line.as_ptr(), base.add(y * stride), row) };
            }
        }
        self.inner.unlock(false);
        Ok(())
    }

    /// The contents laid out as in host memory: the surface's own memory where it is laid out
    /// so too, a copy otherwise.
    pub(crate) fn read(&self) -> Result<HostView> {
        self.inner
            .lock(true)
            .map_err(Error::io("lock a surface for reading"))?;
        let planes = self.format.planes();
        let len = self.format.size();
        let (start, _) = self.inner.plane(0);
        let packed = planes.iter().enumerate().all(|(i, plane)| {
            let (base, stride) = self.inner.plane(i);
            stride == plane.bytes_per_row() && base.addr() == start.addr() + plane.offset
        });
        if packed {
            return Ok(HostView::Mapped {
                surface: self.inner.clone(),
                ptr: start,
                len,
            });
        }
        let mut copy = vec![0u8; len];
        for (i, plane) in planes.iter().enumerate() {
            let (base, stride) = self.inner.plane(i);
            let row = plane.bytes_per_row();
            let bytes = &mut copy[plane.offset..plane.offset + plane.size()];
            for (y, line) in bytes.chunks_exact_mut(row).enumerate() {
                unsafe {
                    std::ptr::copy_nonoverlapping(base.add(y * stride), line.as_mut_ptr(), row)
                };
            }
        }
        self.inner.unlock(true);
        Ok(HostView::Copied(copy))
    }
}

/// Contents of a surface as bytes; a mapping stays locked until dropped.
pub(crate) enum HostView {
    Mapped {
        surface: sys::Surface,
        ptr: *mut u8,
        len: usize,
    },
    Copied(Vec<u8>),
}

// The mapping points into the surface, which the view keeps alive and locked.
unsafe impl Send for HostView {}
unsafe impl Sync for HostView {}

impl HostView {
    pub(crate) fn bytes(&self) -> &[u8] {
        match self {
            HostView::Mapped { ptr, len, .. } => unsafe { std::slice::from_raw_parts(*ptr, *len) },
            HostView::Copied(copy) => copy,
        }
    }
}

impl Drop for HostView {
    fn drop(&mut self) {
        if let HostView::Mapped { surface, .. } = self {
            surface.unlock(true);
        }
    }
}
