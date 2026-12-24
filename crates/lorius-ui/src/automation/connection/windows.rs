/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

//! A named pipe.

use std::fs::{File, OpenOptions};
use std::io;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::{AsRawHandle, FromRawHandle};
use std::path::Path;

use windows::Win32::Foundation::{CloseHandle, ERROR_PIPE_CONNECTED, HANDLE, HLOCAL, LocalFree};
use windows::Win32::Security::Authorization::{
    ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1,
};
use windows::Win32::Security::{
    GetTokenInformation, PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES, TOKEN_QUERY, TOKEN_USER,
    TokenUser,
};
use windows::Win32::Storage::FileSystem::{
    FILE_FLAG_FIRST_PIPE_INSTANCE, PIPE_ACCESS_DUPLEX, SECURITY_IDENTIFICATION,
};
use windows::Win32::System::Pipes::{
    ConnectNamedPipe, CreateNamedPipeW, PIPE_REJECT_REMOTE_CLIENTS, PIPE_UNLIMITED_INSTANCES,
};
use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
use windows::core::{HSTRING, PCWSTR, PWSTR};

const BUFFER: u32 = 64 * 1024;

pub(in crate::automation) struct Connection(File);

impl Connection {
    pub(in crate::automation) fn connect(path: &Path) -> io::Result<Self> {
        let pipe = OpenOptions::new()
            .read(true)
            .write(true)
            // Whoever made the pipe does not get to act as this user.
            .security_qos_flags(SECURITY_IDENTIFICATION.0)
            .open(path)?;
        Ok(Self(pipe))
    }
}

impl io::Read for Connection {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        self.0.read(buffer)
    }
}

impl io::Write for Connection {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0.write(bytes)
    }

    // Flushing a pipe waits until the other end has read it all.
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

pub(in crate::automation) struct Listener {
    name: Vec<u16>,
    /// The end the next one to connect gets.
    next: File,
}

impl Listener {
    pub(in crate::automation) fn new(path: &Path) -> io::Result<Self> {
        let name: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
        let next = pipe(&name, true)?;
        Ok(Self { name, next })
    }

    pub(in crate::automation) fn accept(&mut self) -> io::Result<Connection> {
        let connected = unsafe { ConnectNamedPipe(HANDLE(self.next.as_raw_handle()), None) };
        let next = pipe(&self.name, false)?;
        let pipe = std::mem::replace(&mut self.next, next);
        match connected {
            Err(e) if e.code() != ERROR_PIPE_CONNECTED.to_hresult() => Err(e.into()),
            _ => Ok(Connection(pipe)),
        }
    }
}

fn pipe(name: &[u16], first: bool) -> io::Result<File> {
    let security = Security::of_this_user()?;
    let attributes = SECURITY_ATTRIBUTES {
        nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
        lpSecurityDescriptor: security.0.0,
        bInheritHandle: false.into(),
    };
    let mut open = PIPE_ACCESS_DUPLEX;
    if first {
        open |= FILE_FLAG_FIRST_PIPE_INSTANCE;
    }
    let pipe = unsafe {
        CreateNamedPipeW(
            PCWSTR(name.as_ptr()),
            open,
            PIPE_REJECT_REMOTE_CLIENTS,
            PIPE_UNLIMITED_INSTANCES,
            BUFFER,
            BUFFER,
            0,
            Some(&attributes),
        )
    };
    if pipe.is_invalid() {
        return Err(io::Error::last_os_error());
    }
    Ok(unsafe { File::from_raw_handle(pipe.0) })
}

struct Security(PSECURITY_DESCRIPTOR);

impl Security {
    /// Lets the user the app runs as do everything, and nobody else anything.
    fn of_this_user() -> io::Result<Self> {
        let rule = HSTRING::from(format!("D:P(A;;GA;;;{})", user()?));
        let mut descriptor = PSECURITY_DESCRIPTOR::default();
        unsafe {
            ConvertStringSecurityDescriptorToSecurityDescriptorW(
                &rule,
                SDDL_REVISION_1,
                &mut descriptor,
                None,
            )
        }?;
        Ok(Self(descriptor))
    }
}

impl Drop for Security {
    fn drop(&mut self) {
        unsafe { LocalFree(Some(HLOCAL(self.0.0))) };
    }
}

/// The security identifier of the user the app runs as.
fn user() -> io::Result<String> {
    let mut token = HANDLE::default();
    unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) }?;
    // Aligned for the pointers in it.
    let mut found = [0u64; 32];
    let mut length = 0;
    let read = unsafe {
        GetTokenInformation(
            token,
            TokenUser,
            Some(found.as_mut_ptr().cast()),
            size_of_val(&found) as u32,
            &mut length,
        )
    };
    let _ = unsafe { CloseHandle(token) };
    read?;
    let user = unsafe { &*found.as_ptr().cast::<TOKEN_USER>() };
    let mut text = PWSTR::null();
    unsafe { ConvertSidToStringSidW(user.User.Sid, &mut text) }?;
    let user = unsafe { text.to_string() };
    unsafe { LocalFree(Some(HLOCAL(text.0.cast()))) };
    user.map_err(io::Error::other)
}
