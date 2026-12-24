/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

//! A socket of the file system.

use std::fs;
use std::io;
use std::os::fd::AsRawFd;
use std::os::unix::fs::{FileTypeExt, PermissionsExt};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::Path;

pub(in crate::automation) struct Connection(UnixStream);

impl Connection {
    pub(in crate::automation) fn connect(path: &Path) -> io::Result<Self> {
        UnixStream::connect(path).map(Self)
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

    fn flush(&mut self) -> io::Result<()> {
        self.0.flush()
    }
}

pub(in crate::automation) struct Listener(UnixListener);

impl Listener {
    pub(in crate::automation) fn new(path: &Path) -> io::Result<Self> {
        // What an app that is gone left behind.
        if fs::symlink_metadata(path).is_ok_and(|found| found.file_type().is_socket())
            && UnixStream::connect(path).is_err()
        {
            fs::remove_file(path)?;
        }
        let listener = UnixListener::bind(path)?;
        fs::set_permissions(path, fs::Permissions::from_mode(0o600))?;
        Ok(Self(listener))
    }

    pub(in crate::automation) fn accept(&mut self) -> io::Result<Connection> {
        let (stream, _) = self.0.accept()?;
        check_user(&stream)?;
        Ok(Connection(stream))
    }
}

/// The permissions of the socket are set only after others could connect.
fn check_user(stream: &UnixStream) -> io::Result<()> {
    unsafe extern "C" {
        fn getpeereid(socket: i32, user: *mut u32, group: *mut u32) -> i32;
        fn geteuid() -> u32;
    }
    let (mut user, mut group) = (0, 0);
    if unsafe { getpeereid(stream.as_raw_fd(), &mut user, &mut group) } != 0 {
        return Err(io::Error::last_os_error());
    }
    if user != unsafe { geteuid() } {
        return Err(io::Error::other("refused a program of another user"));
    }
    Ok(())
}
