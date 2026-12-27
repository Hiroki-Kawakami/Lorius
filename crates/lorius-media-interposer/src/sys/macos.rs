/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

use std::ffi::{CString, c_char, c_int, c_uint, c_void};
use std::fs::File;
use std::io;
use std::os::fd::{AsRawFd, FromRawFd};
use std::ptr::NonNull;
use std::sync::atomic::AtomicU32;
use std::time::Duration;

const O_RDWR: c_int = 0x0002;
const O_CREAT: c_int = 0x0200;
const O_EXCL: c_int = 0x0800;
const PROT_READ: c_int = 0x01;
const PROT_WRITE: c_int = 0x02;
const MAP_SHARED: c_int = 0x0001;
const MAP_FAILED: *mut c_void = !0 as *mut c_void;
const ENOENT: i32 = 2;
const OS_SYNC_WAIT_ON_ADDRESS_SHARED: u32 = 1;
const OS_SYNC_WAKE_BY_ADDRESS_SHARED: u32 = 1;
const OS_CLOCK_MACH_ABSOLUTE_TIME: u32 = 32;
const CLOCK_UPTIME_RAW: c_uint = 8;

unsafe extern "C" {
    fn shm_open(name: *const c_char, oflag: c_int, ...) -> c_int;
    fn shm_unlink(name: *const c_char) -> c_int;
    fn ftruncate(fd: c_int, length: i64) -> c_int;
    fn mmap(
        addr: *mut c_void,
        len: usize,
        prot: c_int,
        flags: c_int,
        fd: c_int,
        offset: i64,
    ) -> *mut c_void;
    fn munmap(addr: *mut c_void, len: usize) -> c_int;
    fn os_sync_wait_on_address_with_timeout(
        addr: *mut c_void,
        value: u64,
        size: usize,
        flags: u32,
        clockid: u32,
        timeout_ns: u64,
    ) -> c_int;
    fn os_sync_wake_by_address_all(addr: *mut c_void, size: usize, flags: u32) -> c_int;
    fn clock_gettime_nsec_np(clock_id: c_uint) -> u64;
}

/// That of `mach_absolute_time`, in nanoseconds.
pub(crate) fn host_nanos() -> u64 {
    unsafe { clock_gettime_nsec_np(CLOCK_UPTIME_RAW) }
}

/// A POSIX shared memory object mapped read-write. Names are at most 31 bytes including the
/// leading `/`.
pub(crate) struct SharedMemory {
    ptr: NonNull<u8>,
    len: usize,
}

// The mapping is plain memory; what is stored in it decides how it may be shared.
unsafe impl Send for SharedMemory {}
unsafe impl Sync for SharedMemory {}

impl SharedMemory {
    /// Fails if an object with the name exists. The new memory is zeroed.
    pub(crate) fn create(name: &str, len: usize) -> io::Result<Self> {
        let c_name = c_name(name)?;
        let fd = unsafe { shm_open(c_name.as_ptr(), O_RDWR | O_CREAT | O_EXCL, 0o600 as c_uint) };
        if fd < 0 {
            return Err(io::Error::last_os_error());
        }
        let file = unsafe { File::from_raw_fd(fd) };
        let mapped = if unsafe { ftruncate(fd, len as i64) } < 0 {
            Err(io::Error::last_os_error())
        } else {
            map(&file, len)
        };
        if mapped.is_err() {
            unsafe { shm_unlink(c_name.as_ptr()) };
        }
        mapped
    }

    /// Maps the whole object, which may be longer than the length it was created with.
    pub(crate) fn open(name: &str) -> io::Result<Self> {
        let c_name = c_name(name)?;
        let fd = unsafe { shm_open(c_name.as_ptr(), O_RDWR, 0 as c_uint) };
        if fd < 0 {
            return Err(io::Error::last_os_error());
        }
        let file = unsafe { File::from_raw_fd(fd) };
        let len = usize::try_from(file.metadata()?.len())
            .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "shared memory too large"))?;
        map(&file, len)
    }

    /// Mappings stay valid after the name is removed. A missing name is not an error.
    pub(crate) fn unlink(name: &str) -> io::Result<()> {
        let c_name = c_name(name)?;
        if unsafe { shm_unlink(c_name.as_ptr()) } < 0 {
            let err = io::Error::last_os_error();
            if err.raw_os_error() != Some(ENOENT) {
                return Err(err);
            }
        }
        Ok(())
    }

    pub(crate) fn as_ptr(&self) -> *mut u8 {
        self.ptr.as_ptr()
    }

    pub(crate) fn len(&self) -> usize {
        self.len
    }
}

impl Drop for SharedMemory {
    fn drop(&mut self) {
        unsafe { munmap(self.ptr.as_ptr().cast(), self.len) };
    }
}

fn c_name(name: &str) -> io::Result<CString> {
    CString::new(name).map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "nul in name"))
}

fn map(file: &File, len: usize) -> io::Result<SharedMemory> {
    if len == 0 {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "empty mapping"));
    }
    let ptr = unsafe {
        mmap(
            std::ptr::null_mut(),
            len,
            PROT_READ | PROT_WRITE,
            MAP_SHARED,
            file.as_raw_fd(),
            0,
        )
    };
    if ptr == MAP_FAILED {
        return Err(io::Error::last_os_error());
    }
    Ok(SharedMemory {
        ptr: NonNull::new(ptr.cast()).expect("mmap returned null"),
        len,
    })
}

/// Wakes readers. The word they wait on is all it takes.
pub(crate) struct Bell;

impl Bell {
    pub(crate) fn create(_: &str, _: usize) -> io::Result<Self> {
        Ok(Self)
    }

    pub(crate) fn open(_: &str, _: usize) -> Self {
        Self
    }

    /// Wakes every process waiting on `word`.
    pub(crate) fn ring(&self, word: &AtomicU32, _: impl Fn(usize) -> bool) {
        let word = word.as_ptr().cast();
        unsafe { os_sync_wake_by_address_all(word, 4, OS_SYNC_WAKE_BY_ADDRESS_SHARED) };
    }
}

/// How one reader waits, on any of its threads.
pub(crate) struct Listener;

impl Listener {
    pub(crate) fn open(_: &str, _: usize) -> io::Result<Self> {
        Ok(Self)
    }

    /// Blocks while `word` holds `expected`, for at most `timeout`. Returns early on a wake, a
    /// change of the word, an interrupt or spuriously, so callers check their condition again.
    pub(crate) fn wait(&self, word: &AtomicU32, expected: u32, timeout: Duration) {
        let timeout_ns = u64::try_from(timeout.as_nanos()).unwrap_or(u64::MAX).max(1);
        unsafe {
            os_sync_wait_on_address_with_timeout(
                word.as_ptr().cast(),
                u64::from(expected),
                4,
                OS_SYNC_WAIT_ON_ADDRESS_SHARED,
                OS_CLOCK_MACH_ABSOLUTE_TIME,
                timeout_ns,
            )
        };
    }
}
