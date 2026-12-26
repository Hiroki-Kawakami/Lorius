/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

use std::path::{Path, PathBuf};

use super::{Parts, copy, copy_assets, empty};
use crate::{Result, libraries};

/// `directory/Name`, with the executable and the libraries in it, and the assets in `assets`.
pub(super) fn make(parts: &Parts, directory: &Path) -> Result<PathBuf> {
    let folder = directory.join(parts.name);
    empty(&folder)?;
    copy(
        parts.executable,
        &folder.join(format!("{}.exe", parts.name)),
    )?;
    copy_assets(parts, &folder.join("assets"))?;
    libraries::bundle(&parts.definition.bundle.libraries, parts.target, &folder)?;
    Ok(folder)
}
