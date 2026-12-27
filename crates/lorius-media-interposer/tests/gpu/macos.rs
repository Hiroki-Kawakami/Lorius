/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

use lorius_media_interposer::Surface;
use lorius_media_interposer::os::macos::SurfaceExt;
use objc2_io_surface::IOSurfaceLockOptions;

/// Reads or writes the surface through the platform object, honoring its row padding. `row` is
/// given where the row is in host memory.
fn with_rows(surface: &Surface, read_only: bool, mut row: impl FnMut(usize, &mut [u8])) {
    let io = surface.io_surface();
    let options = if read_only {
        IOSurfaceLockOptions::ReadOnly
    } else {
        IOSurfaceLockOptions::empty()
    };
    assert_eq!(unsafe { io.lock(options, std::ptr::null_mut()) }, 0);
    let planar = io.plane_count() > 0;
    for (i, plane) in surface.format().planes().iter().enumerate() {
        let (base, stride) = if planar {
            (io.base_address_of_plane(i), io.bytes_per_row_of_plane(i))
        } else {
            (io.base_address(), io.bytes_per_row())
        };
        let base = base.as_ptr().cast::<u8>();
        for y in 0..plane.height as usize {
            row(plane.offset + y * plane.bytes_per_row(), unsafe {
                std::slice::from_raw_parts_mut(base.add(y * stride), plane.bytes_per_row())
            });
        }
    }
    unsafe { io.unlock(options, std::ptr::null_mut()) };
}

pub fn surface_bytes(surface: &Surface) -> Vec<u8> {
    let mut bytes = Vec::new();
    with_rows(surface, true, |_, row| bytes.extend_from_slice(row));
    bytes
}

pub fn fill(surface: &Surface, image: &[u8]) {
    with_rows(surface, false, |at, row| {
        row.copy_from_slice(&image[at..at + row.len()])
    });
}
