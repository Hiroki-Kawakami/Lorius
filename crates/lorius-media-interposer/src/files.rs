/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

//! Files in a flow directory: `flow.json`, `shm` naming the shared memory of the current
//! writer, and `<shm>.readers/<n>.lock` held by the reader using reader entry `n`.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use crate::{Error, Result};

pub(crate) const DEFINITION_FILE: &str = "flow.json";
const SHM_FILE: &str = "shm";

pub(crate) fn new_shm_name() -> String {
    let mut bytes = [0u8; 8];
    getrandom::fill(&mut bytes).expect("OS random source");
    format!("/mi-{:016x}", u64::from_le_bytes(bytes))
}

pub(crate) fn read_shm_name(flow_dir: &Path) -> Result<Option<String>> {
    let path = flow_dir.join(SHM_FILE);
    match fs::read_to_string(&path) {
        Ok(name) => Ok(Some(name)),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(Error::io(format!("read {}", path.display()))(e)),
    }
}

pub(crate) fn write_shm_name(flow_dir: &Path, name: &str) -> Result<()> {
    write_atomically(&flow_dir.join(SHM_FILE), name)
}

pub(crate) fn remove_shm_name(flow_dir: &Path) {
    let _ = fs::remove_file(flow_dir.join(SHM_FILE));
}

pub(crate) fn readers_dir(flow_dir: &Path, shm_name: &str) -> PathBuf {
    flow_dir.join(format!("{}.readers", shm_name.trim_start_matches('/')))
}

pub(crate) fn reader_lock(readers_dir: &Path, entry: usize) -> PathBuf {
    readers_dir.join(format!("{entry}.lock"))
}

pub(crate) fn write_atomically(path: &Path, contents: &str) -> Result<()> {
    let temp = path.with_extension("tmp");
    fs::write(&temp, contents).map_err(Error::io(format!("write {}", temp.display())))?;
    fs::rename(&temp, path).map_err(Error::io(format!("rename to {}", path.display())))
}
