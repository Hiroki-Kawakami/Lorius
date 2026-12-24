/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

use std::io::{self, BufRead, BufReader, Write};
use std::path::Path;
use std::thread;
use std::time::{Duration, Instant};

use super::connection::Connection;
use super::operation::{Operation, Reply};

const POLL: Duration = Duration::from_millis(50);

/// Drives an app that runs with the feature `automation` and the environment variable
/// `LORIUS_AUTOMATION`, which holds the path it listens at.
pub struct Client {
    reader: BufReader<Connection>,
}

impl Client {
    /// Connects to the app at `path`, waiting up to `timeout` for it to start.
    pub fn connect(path: impl AsRef<Path>, timeout: Duration) -> io::Result<Self> {
        let until = Instant::now() + timeout;
        loop {
            match Connection::connect(path.as_ref()) {
                Ok(connection) => {
                    return Ok(Self {
                        reader: BufReader::new(connection),
                    });
                }
                Err(e) if Instant::now() >= until => return Err(e),
                Err(_) => thread::sleep(POLL),
            }
        }
    }

    /// Has the app do `operation`, and returns once it has.
    pub fn run(&mut self, operation: &Operation) -> io::Result<Reply> {
        let mut line = serde_json::to_vec(operation)?;
        line.push(b'\n');
        self.reader.get_mut().write_all(&line)?;
        let mut answer = String::new();
        if self.reader.read_line(&mut answer)? == 0 {
            return Err(io::Error::other("the app has ended"));
        }
        Ok(serde_json::from_str(&answer)?)
    }

    /// Waits until exactly one element is `target`, and tells of it, or why it was not to be
    /// found in time.
    pub fn wait(&mut self, target: &str, timeout: Duration) -> io::Result<Reply> {
        let until = Instant::now() + timeout;
        let find = Operation::Find {
            target: target.into(),
        };
        loop {
            match self.run(&find)? {
                Reply::Failed(_) if Instant::now() < until => thread::sleep(POLL),
                reply => return Ok(reply),
            }
        }
    }
}
