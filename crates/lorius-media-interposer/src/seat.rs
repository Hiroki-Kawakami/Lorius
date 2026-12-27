/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

use std::fs::{File, OpenOptions, TryLockError};
use std::io;
use std::path::Path;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use crate::files;
use crate::lock::Lock;
use crate::ring::{NO_CURSOR, READER_ACTIVE, READER_DETACHED, READER_FREE, ReaderEntry, Ring};
use crate::sys::Listener;
use crate::{Error, FlowDefinition, FlowId, Result};

/// A writer that ends without closing its ring wakes nobody, so waits are cut into pieces this
/// long to notice it.
const WRITER_CHECK_INTERVAL: Duration = Duration::from_millis(100);

/// The entry of one reader in the ring of a writer.
pub(crate) struct Seat {
    pub(crate) ring: Ring,
    flow: FlowId,
    listener: Listener,
    entry: usize,
    writer_lock: File,
    _lock: Lock,
}

impl Seat {
    pub(crate) fn take(
        definition: &FlowDefinition,
        flow_dir: &Path,
        shm_name: &str,
        writer_lock: &Path,
    ) -> Result<Self> {
        let inactive = || Error::FlowInactive(definition.id.clone());
        let writer_lock = match File::open(writer_lock) {
            Ok(lock) => lock,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Err(inactive()),
            Err(e) => return Err(Error::io(format!("open {}", writer_lock.display()))(e)),
        };
        if !writer_alive(&writer_lock) {
            return Err(inactive());
        }
        let ring = match Ring::open(shm_name, definition) {
            Ok(ring) => ring,
            Err(Error::Io { source, .. }) if source.kind() == io::ErrorKind::NotFound => {
                return Err(inactive());
            }
            Err(e) => return Err(e),
        };
        if ring.is_closed() {
            return Err(inactive());
        }
        let readers_dir = files::readers_dir(flow_dir, shm_name);
        for i in 0..ring.reader_count() {
            let path = files::reader_lock(&readers_dir, i);
            let file = match OpenOptions::new()
                .create(true)
                .truncate(false)
                .write(true)
                .open(&path)
            {
                Ok(file) => file,
                Err(e) if e.kind() == io::ErrorKind::NotFound => return Err(inactive()),
                Err(e) => return Err(Error::io(format!("open {}", path.display()))(e)),
            };
            let lock = match Lock::try_exclusive(file) {
                Ok(lock) => lock,
                Err(TryLockError::WouldBlock) => continue,
                Err(TryLockError::Error(e)) => {
                    return Err(Error::io(format!("lock {}", path.display()))(e));
                }
            };
            let listener = match Listener::open(shm_name, i) {
                Ok(listener) => listener,
                Err(e) if e.kind() == io::ErrorKind::NotFound => return Err(inactive()),
                Err(e) => return Err(Error::io(format!("wait for grains of {shm_name}"))(e)),
            };
            let entry = ring.reader(i);
            entry.cursor.store(NO_CURSOR, Ordering::SeqCst);
            entry.state.store(READER_ACTIVE, Ordering::SeqCst);
            return Ok(Self {
                ring,
                flow: definition.id.clone(),
                listener,
                entry: i,
                writer_lock,
                _lock: lock,
            });
        }
        Err(Error::ReadersFull(definition.id.clone()))
    }

    pub(crate) fn entry(&self) -> &ReaderEntry {
        self.ring.reader(self.entry)
    }

    pub(crate) fn is_detached(&self) -> bool {
        self.entry().state.load(Ordering::SeqCst) == READER_DETACHED
    }

    pub(crate) fn is_active(&self) -> bool {
        !self.ring.is_closed() && writer_alive(&self.writer_lock)
    }

    pub(crate) fn inactive(&self) -> Error {
        Error::FlowInactive(self.flow.clone())
    }

    /// Runs `attempt` after each commit until it has something, for up to `timeout`.
    pub(crate) fn wait<T>(
        &self,
        timeout: Duration,
        mut attempt: impl FnMut() -> Result<Option<T>>,
    ) -> Result<T> {
        let header = self.ring.header();
        let deadline = Instant::now().checked_add(timeout);
        loop {
            let seen = header.notify.load(Ordering::SeqCst);
            if let Some(value) = attempt()? {
                return Ok(value);
            }
            if !self.is_active() {
                return Err(self.inactive());
            }
            let remaining = match deadline {
                Some(deadline) => deadline.saturating_duration_since(Instant::now()),
                None => Duration::MAX,
            };
            if remaining.is_zero() {
                return Err(Error::Timeout);
            }
            header.waiting.fetch_add(1, Ordering::SeqCst);
            self.listener
                .wait(&header.notify, seen, remaining.min(WRITER_CHECK_INTERVAL));
            header.waiting.fetch_sub(1, Ordering::SeqCst);
        }
    }
}

impl Drop for Seat {
    fn drop(&mut self) {
        let entry = self.entry();
        entry.cursor.store(NO_CURSOR, Ordering::SeqCst);
        entry.state.store(READER_FREE, Ordering::SeqCst);
    }
}

/// The writer holds its lock exclusively, so a shared lock is granted only once it has ended,
/// even if it crashed without closing its ring. Holding the shared lock for a moment makes a
/// starting writer retry, which it does.
fn writer_alive(writer_lock: &File) -> bool {
    match writer_lock.try_lock_shared() {
        Ok(()) => {
            let _ = writer_lock.unlock();
            false
        }
        Err(TryLockError::WouldBlock) => true,
        Err(TryLockError::Error(e)) => {
            eprintln!("[media-interposer] checking the writer lock failed: {e}");
            true
        }
    }
}
