/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

use std::path::{Path, PathBuf};

use super::{Parts, copy};
use crate::Result;

/// `directory/Name.exe`, with all of the app in it.
pub(super) fn make(parts: &Parts, directory: &Path) -> Result<PathBuf> {
    let executable = directory.join(format!("{}.exe", parts.name));
    copy(parts.executable, &executable)?;
    Ok(executable)
}
