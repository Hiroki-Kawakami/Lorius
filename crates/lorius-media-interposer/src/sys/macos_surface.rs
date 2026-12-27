/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

use std::io;

use objc2_core_foundation::{
    CFArray, CFBoolean, CFDictionary, CFNumber, CFRetained, CFString, CFType,
};
use objc2_io_surface::{
    IOSurfaceLockOptions, IOSurfaceRef, kIOSurfaceAllocSize, kIOSurfaceBytesPerElement,
    kIOSurfaceBytesPerRow, kIOSurfaceHeight, kIOSurfacePixelFormat, kIOSurfacePlaneBytesPerElement,
    kIOSurfacePlaneBytesPerRow, kIOSurfacePlaneHeight, kIOSurfacePlaneInfo, kIOSurfacePlaneOffset,
    kIOSurfacePlaneSize, kIOSurfacePlaneWidth, kIOSurfaceWidth,
};

use crate::{PixelFormat, Plane, VideoFormat, YuvRange};

#[derive(Clone)]
pub(crate) struct Surface(CFRetained<IOSurfaceRef>);

// IOSurface objects may be used from any thread.
unsafe impl Send for Surface {}
unsafe impl Sync for Surface {}

type Properties = CFDictionary<CFString, CFType>;

fn numbers(entries: &[(&CFString, usize)]) -> CFRetained<Properties> {
    let values: Vec<_> = entries
        .iter()
        .map(|&(_, value)| CFNumber::new_i64(value as i64))
        .collect();
    let keys: Vec<&CFString> = entries.iter().map(|&(key, _)| key).collect();
    let values: Vec<&CFType> = values.iter().map(|value| value.as_ref()).collect();
    Properties::from_slices(&keys, &values)
}

/// Each plane as IOSurface takes it, and the bytes all of them take.
fn plane_info(planes: &[Plane]) -> (CFRetained<CFArray<Properties>>, usize) {
    let mut end = 0;
    let planes: Vec<_> = planes
        .iter()
        .map(|plane| {
            let aligned = |key, value| IOSurfaceRef::align_property(key, value);
            unsafe {
                let bytes_per_row = aligned(kIOSurfacePlaneBytesPerRow, plane.bytes_per_row());
                let offset = aligned(kIOSurfacePlaneOffset, end);
                let size = aligned(kIOSurfacePlaneSize, bytes_per_row * plane.height as usize);
                end = offset + size;
                numbers(&[
                    (kIOSurfacePlaneWidth, plane.width as usize),
                    (kIOSurfacePlaneHeight, plane.height as usize),
                    (kIOSurfacePlaneBytesPerElement, plane.bytes_per_pixel),
                    (kIOSurfacePlaneBytesPerRow, bytes_per_row),
                    (kIOSurfacePlaneOffset, offset),
                    (kIOSurfacePlaneSize, size),
                ])
            }
        })
        .collect();
    let size = IOSurfaceRef::align_property(unsafe { kIOSurfaceAllocSize }, end);
    (CFArray::from_retained_objects(&planes), size)
}

/// Surfaces are of no device and usable on every GPU.
#[derive(Clone, Default)]
pub(crate) struct Gpu(());

impl Gpu {
    pub(crate) fn adapter(&self) -> io::Result<u64> {
        Ok(0)
    }

    pub(crate) fn on(&self, _: u64) -> io::Result<Self> {
        Ok(self.clone())
    }

    pub(crate) fn is_same(&self, _: &Self) -> bool {
        true
    }
}

impl Surface {
    pub(crate) fn can_share(_: &VideoFormat) -> bool {
        true
    }

    pub(crate) fn create(_: &Gpu, format: &VideoFormat) -> io::Result<Self> {
        Self::make(format, false)
    }

    pub(crate) fn share(
        _: &Gpu,
        format: &VideoFormat,
        _: &str,
        _: usize,
    ) -> io::Result<(Self, u32)> {
        let surface = Self::make(format, true)?;
        let id = surface.0.id();
        Ok((surface, id))
    }

    pub(crate) fn open(
        _: &Gpu,
        format: &VideoFormat,
        _: &str,
        _: usize,
        id: u32,
    ) -> io::Result<Option<Self>> {
        let surface = IOSurfaceRef::lookup(id).map(Self);
        Ok(surface.filter(|surface| surface.matches(format)))
    }

    /// A `global` surface can be looked up by its ID from other processes. Global surfaces
    /// are deprecated, but passing a mach port instead needs a launchd service or XPC.
    fn make(format: &VideoFormat, global: bool) -> io::Result<Self> {
        let planes = format.planes();
        let mut entries = unsafe {
            vec![
                (kIOSurfaceWidth, format.width as usize),
                (kIOSurfaceHeight, format.height as usize),
                (kIOSurfacePixelFormat, four_cc(format) as usize),
            ]
        };
        let mut info = None;
        if let [plane] = planes[..] {
            unsafe {
                let row = plane.bytes_per_row();
                let bytes_per_row = IOSurfaceRef::align_property(kIOSurfaceBytesPerRow, row);
                entries.push((kIOSurfaceBytesPerElement, plane.bytes_per_pixel));
                entries.push((kIOSurfaceBytesPerRow, bytes_per_row));
            }
        } else {
            let (planes, size) = plane_info(&planes);
            entries.push((unsafe { kIOSurfaceAllocSize }, size));
            info = Some(planes);
        }
        let values: Vec<_> = entries
            .iter()
            .map(|&(_, value)| CFNumber::new_i64(value as i64))
            .collect();
        let mut keys: Vec<&CFString> = entries.iter().map(|&(key, _)| key).collect();
        let mut values: Vec<&CFType> = values.iter().map(|value| value.as_ref()).collect();
        if let Some(info) = &info {
            keys.push(unsafe { kIOSurfacePlaneInfo });
            values.push(info.as_ref());
        }
        if global {
            #[allow(deprecated)]
            keys.push(unsafe { objc2_io_surface::kIOSurfaceIsGlobal });
            values.push(CFBoolean::new(true));
        }
        let properties = Properties::from_slices(&keys, &values);
        unsafe { IOSurfaceRef::new(properties.as_opaque()) }
            .map(Self)
            .ok_or_else(|| io::Error::other("IOSurfaceCreate failed"))
    }

    pub(crate) fn same_image(&self, other: &Self) -> bool {
        self.0.id() == other.0.id()
    }

    pub(crate) fn write(&self, format: &VideoFormat, src: &[u8]) -> io::Result<()> {
        self.lock(false)?;
        for (i, plane) in format.planes().iter().enumerate() {
            let (base, stride) = self.plane(i);
            let row = plane.bytes_per_row();
            let bytes = &src[plane.offset..plane.offset + plane.size()];
            for (y, line) in bytes.chunks_exact(row).enumerate() {
                unsafe { std::ptr::copy_nonoverlapping(line.as_ptr(), base.add(y * stride), row) };
            }
        }
        self.unlock(false);
        Ok(())
    }

    /// The surface's own memory where it is laid out as host memory is, a copy otherwise.
    pub(crate) fn read(&self, format: &VideoFormat) -> io::Result<HostView> {
        self.lock(true)?;
        let planes = format.planes();
        let len = format.size();
        let (start, _) = self.plane(0);
        let packed = planes.iter().enumerate().all(|(i, plane)| {
            let (base, stride) = self.plane(i);
            stride == plane.bytes_per_row() && base.addr() == start.addr() + plane.offset
        });
        if packed {
            return Ok(HostView::Mapped {
                surface: self.clone(),
                ptr: start,
                len,
            });
        }
        let mut copy = vec![0u8; len];
        for (i, plane) in planes.iter().enumerate() {
            let (base, stride) = self.plane(i);
            let row = plane.bytes_per_row();
            let bytes = &mut copy[plane.offset..plane.offset + plane.size()];
            for (y, line) in bytes.chunks_exact_mut(row).enumerate() {
                unsafe {
                    std::ptr::copy_nonoverlapping(base.add(y * stride), line.as_mut_ptr(), row)
                };
            }
        }
        self.unlock(true);
        Ok(HostView::Copied(copy))
    }

    fn matches(&self, format: &VideoFormat) -> bool {
        let surface = &self.0;
        let planes = format.planes();
        let planes_match = if let [plane] = planes[..] {
            surface.plane_count() == 0 && surface.bytes_per_element() == plane.bytes_per_pixel
        } else {
            surface.plane_count() == planes.len()
                && planes.iter().enumerate().all(|(i, plane)| {
                    surface.width_of_plane(i) == plane.width as usize
                        && surface.height_of_plane(i) == plane.height as usize
                        && surface.bytes_per_element_of_plane(i) == plane.bytes_per_pixel
                })
        };
        surface.width() == format.width as usize
            && surface.height() == format.height as usize
            && surface.pixel_format() == four_cc(format)
            && planes_match
    }

    /// Makes the memory coherent for the CPU until [`Self::unlock`] with the same `read_only`.
    fn lock(&self, read_only: bool) -> io::Result<()> {
        let result = unsafe { self.0.lock(lock_options(read_only), std::ptr::null_mut()) };
        if result != 0 {
            return Err(io::Error::other(format!("IOSurfaceLock returned {result}")));
        }
        Ok(())
    }

    fn unlock(&self, read_only: bool) {
        unsafe { self.0.unlock(lock_options(read_only), std::ptr::null_mut()) };
    }

    /// Where plane `i` starts, valid while locked, and its bytes per row.
    fn plane(&self, i: usize) -> (*mut u8, usize) {
        let surface = &self.0;
        let (base, bytes_per_row) = if surface.plane_count() == 0 {
            (surface.base_address(), surface.bytes_per_row())
        } else {
            (
                surface.base_address_of_plane(i),
                surface.bytes_per_row_of_plane(i),
            )
        };
        (base.as_ptr().cast(), bytes_per_row)
    }

    pub(crate) fn io_surface(&self) -> &IOSurfaceRef {
        &self.0
    }
}

/// Contents of a surface as bytes; a mapping stays locked until dropped.
pub(crate) enum HostView {
    Mapped {
        surface: Surface,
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

fn lock_options(read_only: bool) -> IOSurfaceLockOptions {
    if read_only {
        IOSurfaceLockOptions::ReadOnly
    } else {
        IOSurfaceLockOptions::empty()
    }
}

/// As Core Video names them.
fn four_cc(format: &VideoFormat) -> u32 {
    let full = format.yuv.is_some_and(|yuv| yuv.range == YuvRange::Full);
    let name = match (format.pixel_format, full) {
        (PixelFormat::Rgba8, _) => b"RGBA",
        (PixelFormat::Bgra8, _) => b"BGRA",
        (PixelFormat::Nv12, false) => b"420v",
        (PixelFormat::Nv12, true) => b"420f",
        (PixelFormat::P010, false) => b"x420",
        (PixelFormat::P010, true) => b"xf20",
        (PixelFormat::P210, false) => b"x422",
        (PixelFormat::P210, true) => b"xf22",
    };
    u32::from_be_bytes(*name)
}
