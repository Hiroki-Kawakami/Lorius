/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

use std::fs;
use std::path::PathBuf;

use crate::files;
use crate::lock::Lock;
use crate::ring::Ring;
use crate::sys::{Bell, SharedMemory};
use crate::{Error, FlowDefinition, Result};

/// The ring of a writer, for readers to find until this is dropped, which closes it.
pub(crate) struct Published {
    pub(crate) ring: Ring,
    pub(crate) bell: Bell,
    shm_name: String,
    flow_dir: PathBuf,
    readers_dir: PathBuf,
    _lock: Lock,
}

impl Published {
    /// Starts a new ring for the flow in `flow_dir`, whose writer lock is `lock`, once `prepare`
    /// has made what goes with it. Readers of an earlier writer keep their mappings of its ring,
    /// which is closed if that writer ended without closing it.
    pub(crate) fn start<T>(
        definition: &FlowDefinition,
        flow_dir: PathBuf,
        lock: Lock,
        prepare: impl FnOnce(&Ring, &str) -> Result<T>,
    ) -> Result<(Self, T)> {
        if let Some(old) = files::read_shm_name(&flow_dir)? {
            Ring::close_abandoned(&old);
            SharedMemory::unlink(&old).map_err(Error::io(format!("remove shared memory {old}")))?;
            let _ = fs::remove_dir_all(files::readers_dir(&flow_dir, &old));
        }
        let shm_name = files::new_shm_name();
        let ring = Ring::create(&shm_name, definition)?;
        let bell = Bell::create(&shm_name, ring.reader_count()).map_err(Error::io(format!(
            "create what wakes readers of {shm_name}"
        )));
        let prepared = prepare(&ring, &shm_name);
        let (bell, prepared) = match bell.and_then(|bell| Ok((bell, prepared?))) {
            Ok(made) => made,
            Err(e) => {
                let _ = SharedMemory::unlink(&shm_name);
                return Err(e);
            }
        };
        let readers_dir = files::readers_dir(&flow_dir, &shm_name);
        let published = Self {
            ring,
            bell,
            shm_name,
            flow_dir,
            readers_dir,
            _lock: lock,
        };
        fs::create_dir_all(&published.readers_dir).map_err(Error::io(format!(
            "create {}",
            published.readers_dir.display()
        )))?;
        files::write_shm_name(&published.flow_dir, &published.shm_name)?;
        Ok((published, prepared))
    }
}

impl Drop for Published {
    fn drop(&mut self) {
        self.ring.close(&self.bell);
        let _ = SharedMemory::unlink(&self.shm_name);
        if files::read_shm_name(&self.flow_dir)
            .ok()
            .flatten()
            .as_deref()
            == Some(&self.shm_name)
        {
            files::remove_shm_name(&self.flow_dir);
        }
        let _ = fs::remove_dir_all(&self.readers_dir);
    }
}
