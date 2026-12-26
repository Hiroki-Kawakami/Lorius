/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

//! What the standard library leaves to Win32.

use std::ffi::OsString;
use std::fs::{self, File, OpenOptions};
use std::io;
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::AsRawHandle;
use std::path::{Path, PathBuf};

use windows::Win32::Foundation::HANDLE;
use windows::Win32::Storage::FileSystem::{
    FILE_FLAG_BACKUP_SEMANTICS, FILE_ID_INFO, FileIdInfo, GetFileInformationByHandleEx,
};

/// The longest path, with the 0 at its end, that every app takes.
const MAX_PATH: usize = 260;

pub(super) fn canonicalize(path: &Path) -> io::Result<PathBuf> {
    let path = fs::canonicalize(path)?;
    Ok(without_prefix(&path).unwrap_or(path))
}

/// `path` without the `\\?\` that many apps do not take, or `None` where it would then name
/// something else.
fn without_prefix(path: &Path) -> Option<PathBuf> {
    let units: Vec<u16> = path.as_os_str().encode_wide().collect();
    let starts = |start: &str| {
        let start: Vec<u16> = start.encode_utf16().collect();
        units.strip_prefix(&start[..])
    };
    let plain = match starts(r"\\?\UNC\") {
        Some(share) => {
            let start: Vec<u16> = r"\\".encode_utf16().collect();
            [&start, share].concat()
        }
        None => starts(r"\\?\")
            .filter(|disk| disk.get(1) == Some(&u16::from(b':')))?
            .to_vec(),
    };
    if plain.len() >= MAX_PATH {
        return None;
    }
    let plain = OsString::from_wide(&plain);
    // It changes names such as `NUL` and those that end with a dot.
    let read = std::path::absolute(&plain).ok()?;
    (read.as_os_str() == plain).then(|| plain.into())
}

pub(super) fn is_same(one: &Path, two: &Path) -> io::Result<bool> {
    // Another file can have the number of one that is not open.
    let (one, two) = (open(one)?, open(two)?);
    let (one, two) = (number(&one)?, number(&two)?);
    let same = one.VolumeSerialNumber == two.VolumeSerialNumber;
    Ok(same && one.FileId.Identifier == two.FileId.Identifier)
}

fn open(path: &Path) -> io::Result<File> {
    OpenOptions::new()
        .access_mode(0)
        // Else folders do not open.
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS.0)
        .open(path)
}

fn number(file: &File) -> io::Result<FILE_ID_INFO> {
    let mut info = FILE_ID_INFO::default();
    unsafe {
        GetFileInformationByHandleEx(
            HANDLE(file.as_raw_handle()),
            FileIdInfo,
            (&raw mut info).cast(),
            size_of::<FILE_ID_INFO>() as u32,
        )?;
    }
    Ok(info)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_prefix_goes_only_where_the_path_stays_the_same() {
        let plain = |path: &str| without_prefix(Path::new(path));
        assert_eq!(plain(r"\\?\C:\a\b.txt"), Some(r"C:\a\b.txt".into()));
        assert_eq!(
            plain(r"\\?\UNC\server\share\a"),
            Some(r"\\server\share\a".into())
        );
        assert_eq!(plain(r"\\?\C:\a."), None);
        assert_eq!(plain(&format!(r"\\?\C:\{}", "a".repeat(300))), None);
        assert_eq!(plain(r"\\?\Volume{0}\a"), None);
        assert_eq!(plain(r"C:\a"), None);
    }
}
