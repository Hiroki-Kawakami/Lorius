/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

use std::ffi::c_void;
use std::fs::File;
use std::io;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::path::Path;
use std::ptr::NonNull;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Condvar, Mutex, OnceLock};
use std::time::Duration;

use windows::Win32::Foundation::{
    ERROR_ALREADY_EXISTS, GetLastError, HANDLE, INVALID_HANDLE_VALUE, WIN32_ERROR,
};
use windows::Win32::Storage::FileSystem::{BY_HANDLE_FILE_INFORMATION, GetFileInformationByHandle};
use windows::Win32::System::Memory::{
    CreateFileMappingW, FILE_MAP_ALL_ACCESS, MEMORY_BASIC_INFORMATION, MEMORY_MAPPED_VIEW_ADDRESS,
    MapViewOfFile, OpenFileMappingW, PAGE_READWRITE, UnmapViewOfFile, VirtualQuery,
};
use windows::Win32::System::Performance::{QueryPerformanceCounter, QueryPerformanceFrequency};
use windows::Win32::System::Threading::{
    CreateEventW, EVENT_MODIFY_STATE, OpenEventW, SYNCHRONIZATION_SYNCHRONIZE, SetEvent,
    WaitForSingleObject,
};
use windows::core::HSTRING;

pub(super) fn io_error(e: windows::core::Error) -> io::Error {
    match WIN32_ERROR::from_error(&e) {
        Some(code) => io::Error::from_raw_os_error(code.0 as i32),
        None => io::Error::other(e),
    }
}

/// That of `QueryPerformanceCounter`, in nanoseconds.
pub(crate) fn host_nanos() -> u64 {
    static FREQUENCY: OnceLock<u64> = OnceLock::new();
    let frequency = *FREQUENCY.get_or_init(|| {
        let mut frequency = 0;
        // Neither call fails on systems since Windows XP.
        let _ = unsafe { QueryPerformanceFrequency(&mut frequency) };
        frequency.max(1) as u64
    });
    let mut count = 0;
    let _ = unsafe { QueryPerformanceCounter(&mut count) };
    (count as u128 * 1_000_000_000 / u128::from(frequency)) as u64
}

pub(super) fn owned(handle: HANDLE) -> OwnedHandle {
    unsafe { OwnedHandle::from_raw_handle(handle.0) }
}

fn raw(handle: &impl AsRawHandle) -> HANDLE {
    HANDLE(handle.as_raw_handle())
}

/// The name of an object that goes with the shared memory `name`, seen by all processes of the
/// login session.
pub(super) fn object_name(name: &str, suffix: &str) -> HSTRING {
    let name = name.trim_start_matches('/');
    HSTRING::from(format!("Local\\{name}{suffix}"))
}

/// Memory backed by the page file, mapped read-write.
pub(crate) struct SharedMemory {
    ptr: NonNull<u8>,
    len: usize,
    /// The name lasts as long as a handle does, not as long as a mapping.
    _handle: OwnedHandle,
}

// The mapping is plain memory; what is stored in it decides how it may be shared.
unsafe impl Send for SharedMemory {}
unsafe impl Sync for SharedMemory {}

impl SharedMemory {
    /// Fails if an object with the name exists. The new memory is zeroed.
    pub(crate) fn create(name: &str, len: usize) -> io::Result<Self> {
        let handle = unsafe {
            CreateFileMappingW(
                INVALID_HANDLE_VALUE,
                None,
                PAGE_READWRITE,
                (len as u64 >> 32) as u32,
                len as u32,
                &object_name(name, ""),
            )
        };
        let existed = unsafe { GetLastError() } == ERROR_ALREADY_EXISTS;
        let handle = owned(handle.map_err(io_error)?);
        if existed {
            return Err(io::ErrorKind::AlreadyExists.into());
        }
        map(handle)
    }

    /// Maps the whole object, which may be longer than the length it was created with.
    pub(crate) fn open(name: &str) -> io::Result<Self> {
        let name = object_name(name, "");
        let handle = unsafe { OpenFileMappingW(FILE_MAP_ALL_ACCESS.0, false, &name) };
        map(owned(handle.map_err(io_error)?))
    }

    /// Does nothing: the name goes with the last process that has the object open.
    pub(crate) fn unlink(_: &str) -> io::Result<()> {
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
        let view = MEMORY_MAPPED_VIEW_ADDRESS {
            Value: self.ptr.as_ptr().cast(),
        };
        let _ = unsafe { UnmapViewOfFile(view) };
    }
}

fn map(handle: OwnedHandle) -> io::Result<SharedMemory> {
    let view = unsafe { MapViewOfFile(raw(&handle), FILE_MAP_ALL_ACCESS, 0, 0, 0) };
    let ptr = NonNull::new(view.Value.cast::<u8>()).ok_or_else(io::Error::last_os_error)?;
    let mut memory = SharedMemory {
        ptr,
        len: 0,
        _handle: handle,
    };
    let mut region = MEMORY_BASIC_INFORMATION::default();
    let found = unsafe {
        VirtualQuery(
            Some(ptr.as_ptr().cast::<c_void>()),
            &mut region,
            size_of::<MEMORY_BASIC_INFORMATION>(),
        )
    };
    if found == 0 {
        return Err(io::Error::last_os_error());
    }
    memory.len = region.RegionSize;
    Ok(memory)
}

fn event_name(name: &str, reader: usize) -> HSTRING {
    object_name(name, &format!("-r{reader}"))
}

/// Wakes readers. Waiting on an address does not reach other processes, so there is an event
/// for each reader entry.
pub(crate) struct Bell(Vec<Option<OwnedHandle>>);

impl Bell {
    pub(crate) fn create(name: &str, readers: usize) -> io::Result<Self> {
        let events = (0..readers).map(|i| {
            let event = unsafe { CreateEventW(None, false, false, &event_name(name, i)) };
            event.map(|event| Some(owned(event))).map_err(io_error)
        });
        events.collect::<io::Result<_>>().map(Self)
    }

    /// That of a writer that ended, as far as readers still have it open.
    pub(crate) fn open(name: &str, readers: usize) -> Self {
        let events = (0..readers).map(|i| {
            let event = unsafe { OpenEventW(EVENT_MODIFY_STATE, false, &event_name(name, i)) };
            event.ok().map(owned)
        });
        Self(events.collect())
    }

    /// Wakes the readers waiting on `word`, all of which have an entry that `is_used`.
    pub(crate) fn ring(&self, _: &AtomicU32, is_used: impl Fn(usize) -> bool) {
        for (i, event) in self.0.iter().enumerate() {
            if let Some(event) = event
                && is_used(i)
                && let Err(e) = unsafe { SetEvent(raw(event)) }
            {
                eprintln!("[media-interposer] waking reader {i} failed: {e}");
            }
        }
    }
}

/// How one reader waits, on any of its threads. An event wakes only one of them, which then
/// wakes the others.
pub(crate) struct Listener {
    event: OwnedHandle,
    is_led: Mutex<bool>,
    others: Condvar,
}

impl Listener {
    pub(crate) fn open(name: &str, reader: usize) -> io::Result<Self> {
        let access = SYNCHRONIZATION_SYNCHRONIZE;
        let event = unsafe { OpenEventW(access, false, &event_name(name, reader)) };
        Ok(Self {
            event: owned(event.map_err(io_error)?),
            is_led: Mutex::new(false),
            others: Condvar::new(),
        })
    }

    /// Blocks while `word` holds `expected`, for at most about `timeout`. Returns early on a
    /// wake or spuriously, so callers check their condition again.
    pub(crate) fn wait(&self, word: &AtomicU32, expected: u32, timeout: Duration) {
        let mut is_led = self.is_led.lock().unwrap();
        // The word changes before the event is set, so whoever still finds it unchanged here is
        // woken by the one that waits for the event.
        if word.load(Ordering::SeqCst) != expected {
            return;
        }
        if *is_led {
            let _ = self.others.wait_timeout(is_led, timeout).unwrap();
            return;
        }
        *is_led = true;
        drop(is_led);
        // `u32::MAX` would stand for no limit.
        let milliseconds = timeout.as_micros().div_ceil(1000).min(u32::MAX as u128 - 1);
        unsafe { WaitForSingleObject(raw(&self.event), milliseconds as u32) };
        *self.is_led.lock().unwrap() = false;
        self.others.notify_all();
    }
}

/// Whether `file` is still the file at `path`, rather than one unlinked since it was opened.
pub(crate) fn is_file_at(file: &File, path: &Path) -> io::Result<bool> {
    let identity = |file: &File| {
        let mut info = BY_HANDLE_FILE_INFORMATION::default();
        unsafe { GetFileInformationByHandle(raw(file), &mut info) }.map_err(io_error)?;
        let index = (info.nFileIndexHigh, info.nFileIndexLow);
        io::Result::Ok((info.dwVolumeSerialNumber, index))
    };
    match File::open(path) {
        Ok(current) => Ok(identity(file)? == identity(&current)?),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(e),
    }
}
