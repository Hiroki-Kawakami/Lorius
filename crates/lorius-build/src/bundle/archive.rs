/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

use std::fs::File;
use std::io::{BufWriter, Write};
use std::path::Path;

use zip::ZipWriter;
use zip::write::SimpleFileOptions;

use super::at;
use crate::Result;

/// Makes the archive `to` of `from`, which is at the top of it.
pub(super) fn zip(from: &Path, to: &Path) -> Result<()> {
    let mut archive = ZipWriter::new(BufWriter::new(at(to, File::create(to))?));
    let name = from.file_name().unwrap_or_default().to_string_lossy();
    add(&mut archive, from, &name)?;
    let file = archive.finish().map_err(|e| e.to_string())?;
    at(to, file.into_inner().map_err(|e| e.into_error()))?;
    Ok(())
}

fn add(archive: &mut ZipWriter<BufWriter<File>>, from: &Path, name: &str) -> Result<()> {
    let told = at(from, std::fs::metadata(from))?;
    let options = SimpleFileOptions::default().unix_permissions(mode(&told));
    if told.is_dir() {
        let added = archive.add_directory(name, options);
        added.map_err(|e| format!("{name}: {e}"))?;
        let entries = at(from, std::fs::read_dir(from))?;
        let paths = entries.map(|entry| entry.map(|entry| entry.path()));
        let mut paths = at(from, paths.collect::<std::io::Result<Vec<_>>>())?;
        paths.sort();
        for path in paths {
            let own = path.file_name().unwrap_or_default().to_string_lossy();
            add(archive, &path, &format!("{name}/{own}"))?;
        }
    } else {
        let data = at(from, std::fs::read(from))?;
        let added = archive.start_file(name, options);
        added.map_err(|e| format!("{name}: {e}"))?;
        at(from, archive.write_all(&data))?;
    }
    Ok(())
}

#[cfg(unix)]
fn mode(told: &std::fs::Metadata) -> u32 {
    use std::os::unix::fs::PermissionsExt;

    told.permissions().mode()
}

#[cfg(not(unix))]
fn mode(told: &std::fs::Metadata) -> u32 {
    if told.is_dir() { 0o755 } else { 0o644 }
}
