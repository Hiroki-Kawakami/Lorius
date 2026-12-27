/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

use lorius_media_interposer::Surface;
use lorius_media_interposer::os::macos::SurfaceExt;
use objc2_io_surface::IOSurfaceLockOptions;

use super::check::{Result, STAMP_LEN};

const CLOCK_UPTIME_RAW: u32 = 8;

unsafe extern "C" {
    fn clock_gettime_nsec_np(clock_id: u32) -> u64;
}

pub fn now_ns() -> u64 {
    unsafe { clock_gettime_nsec_np(CLOCK_UPTIME_RAW) }
}

pub fn write_stamp(surface: &Surface, stamp: &[u8; STAMP_LEN]) -> Result<()> {
    with_surface(surface, false, |bytes| bytes.copy_from_slice(stamp))
}

pub fn read_stamp(surface: &Surface) -> Result<[u8; STAMP_LEN]> {
    let mut stamp = [0; STAMP_LEN];
    with_surface(surface, true, |bytes| stamp.copy_from_slice(bytes))?;
    Ok(stamp)
}

/// Runs `f` on the stamp bytes at the start of the surface, through the CPU.
fn with_surface(surface: &Surface, read_only: bool, f: impl FnOnce(&mut [u8])) -> Result<()> {
    let io = surface.io_surface();
    let options = if read_only {
        IOSurfaceLockOptions::ReadOnly
    } else {
        IOSurfaceLockOptions::empty()
    };
    let locked = unsafe { io.lock(options, std::ptr::null_mut()) };
    if locked != 0 {
        return Err(format!("IOSurfaceLock returned {locked}").into());
    }
    f(unsafe { std::slice::from_raw_parts_mut(io.base_address().as_ptr().cast(), STAMP_LEN) });
    unsafe { io.unlock(options, std::ptr::null_mut()) };
    Ok(())
}
