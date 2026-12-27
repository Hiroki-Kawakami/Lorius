/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

use std::fs::{File, TryLockError};

/// A lock on a file, which ends when this is dropped.
pub(crate) struct Lock(File);

impl Lock {
    pub fn try_exclusive(file: File) -> Result<Self, TryLockError> {
        file.try_lock()?;
        Ok(Self(file))
    }

    pub fn try_shared(file: File) -> Result<Self, TryLockError> {
        file.try_lock_shared()?;
        Ok(Self(file))
    }

    pub fn file(&self) -> &File {
        &self.0
    }
}

impl Drop for Lock {
    /// Closing the file is not enough: a process being started by another thread has a copy of
    /// it for a moment, which would keep the lock.
    fn drop(&mut self) {
        let _ = self.0.unlock();
    }
}
