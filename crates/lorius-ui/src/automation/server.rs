/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

//! Takes operations from a socket of the file system, a line of JSON each, and answers each
//! with one. Only programs of the user that runs the app are served.

use std::fs;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::os::fd::AsRawFd;
use std::os::unix::fs::{FileTypeExt, PermissionsExt};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::thread;

use super::operation::{Operation, Operator, Reply};
use crate::core::app::Runtime;
use crate::platform::{Platform, Waker};

/// With this set, an app listens at the path it holds.
const PATH_VAR: &str = "LORIUS_AUTOMATION";
const LONGEST_LINE: u64 = 1 << 20;

struct Asked {
    operation: Operation,
    reply: Sender<Reply>,
}

pub(crate) struct Server {
    asked: Receiver<Asked>,
}

impl Server {
    /// Listens if the environment asks for it.
    pub(crate) fn from_env(waker: Waker) -> Option<Self> {
        let path = PathBuf::from(std::env::var_os(PATH_VAR)?);
        match Self::listen(&path, waker) {
            Ok(server) => Some(server),
            Err(e) => {
                eprintln!("[lorius] automation at {}: {e}", path.display());
                None
            }
        }
    }

    fn listen(path: &Path, waker: Waker) -> io::Result<Self> {
        // What an app that is gone left behind.
        if fs::symlink_metadata(path).is_ok_and(|found| found.file_type().is_socket())
            && UnixStream::connect(path).is_err()
        {
            fs::remove_file(path)?;
        }
        let listener = UnixListener::bind(path)?;
        fs::set_permissions(path, fs::Permissions::from_mode(0o600))?;
        let (sender, asked) = channel();
        thread::spawn(move || {
            for stream in listener.incoming() {
                let (sender, waker) = (sender.clone(), waker.clone());
                let served = stream.and_then(|stream| {
                    check_user(&stream)?;
                    thread::Builder::new().spawn(move || {
                        if let Err(e) = serve(&stream, &sender, &waker) {
                            eprintln!("[lorius] automation: {e}");
                        }
                    })
                });
                if let Err(e) = served {
                    eprintln!("[lorius] automation: {e}");
                }
            }
        });
        Ok(Self { asked })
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

fn serve(stream: &UnixStream, asked: &Sender<Asked>, waker: &Waker) -> io::Result<()> {
    let mut reader = BufReader::new(stream);
    let mut writer = stream;
    loop {
        let mut line = String::new();
        if reader.by_ref().take(LONGEST_LINE).read_line(&mut line)? == 0 {
            return Ok(());
        }
        let answer = match serde_json::from_str(&line) {
            Ok(operation) => {
                let (reply, answered) = channel();
                let gone = || io::Error::other("the app has ended");
                asked.send(Asked { operation, reply }).map_err(|_| gone())?;
                waker();
                answered.recv().map_err(|_| gone())?
            }
            Err(e) => Reply::Failed(format!("not an operation: {e}")),
        };
        let mut answer = serde_json::to_vec(&answer)?;
        answer.push(b'\n');
        writer.write_all(&answer)?;
    }
}

/// Does what was asked since the last time.
pub(crate) fn answer(runtime: &mut Runtime, platform: &dyn Platform) {
    while let Some(asked) = runtime
        .server
        .as_ref()
        .and_then(|s| s.asked.try_recv().ok())
    {
        let reply = Operator { runtime, platform }.run(&asked.operation);
        // The one who asked may have gone.
        let _ = asked.reply.send(reply);
    }
}
