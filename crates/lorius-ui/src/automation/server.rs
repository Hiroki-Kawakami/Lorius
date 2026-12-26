/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

//! Takes operations from those who connect, a line of JSON each, and answers each with one.

use std::io::{self, BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::thread;
use std::time::Duration;

use super::connection::{Connection, Listener};
use super::operation::{Operation, Operator, Reply};
use crate::core::app::Runtime;
use crate::platform::{Platform, Waker};

/// With this set, an app listens at the path it holds.
const PATH_VAR: &str = "LORIUS_AUTOMATION";
const LONGEST_LINE: u64 = 1 << 20;
/// Before listening again when that failed, which it may do each time.
const AFTER_FAILURE: Duration = Duration::from_millis(100);
/// Before asking again for a picture of what still moves.
const WHILE_MOVING: Duration = Duration::from_millis(10);

struct Asked {
    operation: Operation,
    /// Gets `None` when it has to be asked again later.
    reply: Sender<Option<Reply>>,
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
        let mut listener = Listener::new(path)?;
        let (sender, asked) = channel();
        thread::spawn(move || {
            loop {
                let (sender, waker) = (sender.clone(), waker.clone());
                let served = listener.accept().and_then(|connection| {
                    thread::Builder::new().spawn(move || {
                        if let Err(e) = serve(connection, &sender, &waker) {
                            eprintln!("[lorius] automation: {e}");
                        }
                    })
                });
                if let Err(e) = served {
                    eprintln!("[lorius] automation: {e}");
                    thread::sleep(AFTER_FAILURE);
                }
            }
        });
        Ok(Self { asked })
    }
}

fn serve(connection: Connection, asked: &Sender<Asked>, waker: &Waker) -> io::Result<()> {
    let mut reader = BufReader::new(connection);
    loop {
        let mut line = String::new();
        if reader.by_ref().take(LONGEST_LINE).read_line(&mut line)? == 0 {
            return Ok(());
        }
        let answer = match serde_json::from_str(&line) {
            Ok(operation) => ask(&operation, asked, waker)?,
            Err(e) => Reply::Failed(format!("not an operation: {e}")),
        };
        let mut answer = serde_json::to_vec(&answer)?;
        answer.push(b'\n');
        reader.get_mut().write_all(&answer)?;
    }
}

fn ask(operation: &Operation, asked: &Sender<Asked>, waker: &Waker) -> io::Result<Reply> {
    let gone = || io::Error::other("the app has ended");
    loop {
        let (reply, answered) = channel();
        let operation = operation.clone();
        asked.send(Asked { operation, reply }).map_err(|_| gone())?;
        waker();
        if let Some(reply) = answered.recv().map_err(|_| gone())? {
            return Ok(reply);
        }
        thread::sleep(WHILE_MOVING);
    }
}

/// Does what was asked since the last time.
pub(crate) fn answer(runtime: &mut Runtime, platform: &dyn Platform) {
    while let Some(asked) = runtime
        .server
        .as_ref()
        .and_then(|s| s.asked.try_recv().ok())
    {
        let mut operator = Operator { runtime, platform };
        let snapshot = matches!(asked.operation, Operation::Snapshot { .. });
        let waits = snapshot && (operator.is_moving() || operator.is_loading());
        let reply = (!waits).then(|| operator.run(&asked.operation));
        // Images are drawn for the size they show at only once they show.
        let reply = reply.filter(|_| !(snapshot && operator.is_loading()));
        // The one who asked may have gone.
        let _ = asked.reply.send(reply);
    }
}
