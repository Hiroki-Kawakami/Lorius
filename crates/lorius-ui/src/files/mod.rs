/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

//! Files and folders: handles to them, what other threads do with them, and what has the user
//! pick them.

pub(crate) mod picker;
#[cfg(all(test, feature = "automation"))]
mod tests;
#[cfg(windows)]
mod windows;
pub(crate) mod work;

use std::fs::{self, File, Metadata};
use std::io::{self, Read, Seek, SeekFrom};
use std::ops::Range;
use std::path::{Component, Path, PathBuf};
use std::time::SystemTime;

use self::work::Ask;
use crate::core::component::EventCx;

/// Names a file or a folder, as the user picked it or as made from a path, when nothing is
/// checked: it may name what is not there. What reads or writes does so on another thread, and
/// hands what came of it to its closure if the window is still open then, even when the dialog
/// it began in is closed. What is done to one path happens in the order it was asked for.
///
/// Equal handles name the same file. Others may too, by another path: see
/// [`is_same`](Self::is_same).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct FileHandle(PathBuf);

impl From<PathBuf> for FileHandle {
    fn from(path: PathBuf) -> Self {
        Self(path)
    }
}

impl From<&Path> for FileHandle {
    fn from(path: &Path) -> Self {
        Self(path.into())
    }
}

/// What [`FileHandle::stat`] tells.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Stat {
    pub kind: FileKind,
    /// In bytes.
    pub size: u64,
    pub modified: Option<SystemTime>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FileKind {
    File,
    Folder,
    /// Such as a device, or a link to nothing.
    Other,
}

impl FileKind {
    fn of(metadata: &Metadata) -> Self {
        if metadata.is_file() {
            Self::File
        } else if metadata.is_dir() {
            Self::Folder
        } else {
            Self::Other
        }
    }
}

impl FileHandle {
    /// To show to the user: the last part of the path, once each `..` in it took away the part
    /// before.
    pub fn name(&self) -> String {
        let mut parts: Vec<Component> = Vec::new();
        for part in self.0.components() {
            match (part, parts.last()) {
                (Component::CurDir, _) | (Component::ParentDir, Some(Component::RootDir)) => {}
                (Component::ParentDir, Some(Component::Normal(_))) => {
                    parts.pop();
                }
                _ => parts.push(part),
            }
        }
        match parts.last() {
            Some(Component::RootDir | Component::Prefix(_)) => {
                parts.iter().collect::<PathBuf>().display().to_string()
            }
            Some(part) => part.as_os_str().to_string_lossy().into_owned(),
            None => ".".into(),
        }
    }

    /// The path as it was given. `None` where the system does not tell apps of paths, as
    /// browsers do not: leave out what needs one there.
    pub fn path(&self) -> Option<&Path> {
        Some(&self.0)
    }

    /// Names what is called `name` in this folder, or further down with a path such as
    /// `"images/a.png"`. Do not lead out of the folder with it: not every system goes along.
    pub fn join(&self, name: impl AsRef<Path>) -> Self {
        Self(self.0.join(name))
    }

    /// The same from the root of the disk, if this is relative to the current directory. It does
    /// not look at the disk.
    pub fn absolute(&self) -> io::Result<Self> {
        std::path::absolute(&self.0).map(Self)
    }

    /// Finds the one path there is for it, without links and `..`. It fails if nothing is there.
    pub fn canonicalize(
        &self,
        cx: &mut EventCx,
        then: impl FnOnce(io::Result<Self>, &mut EventCx) + 'static,
    ) {
        self.ask(cx, false, |path| canonicalize(path).map(Self), then);
    }

    /// Finds out whether both name the same file or folder, also by links or in another case.
    /// It fails if one of them is not there.
    pub fn is_same(
        &self,
        other: &Self,
        cx: &mut EventCx,
        then: impl FnOnce(io::Result<bool>, &mut EventCx) + 'static,
    ) {
        let (one, two) = (self.0.clone(), other.0.clone());
        let paths = vec![one.clone(), two.clone()];
        let run = move || is_same(&one, &two);
        cx.files.push(Ask::new(paths, false, run, then));
    }

    /// Finds out about it, or about what it leads to if it is a link. It fails if nothing is
    /// there.
    pub fn stat(
        &self,
        cx: &mut EventCx,
        then: impl FnOnce(io::Result<Stat>, &mut EventCx) + 'static,
    ) {
        let stat = |path: &Path| {
            let metadata = fs::metadata(path)?;
            Ok(Stat {
                kind: FileKind::of(&metadata),
                size: metadata.len(),
                modified: metadata.modified().ok(),
            })
        };
        self.ask(cx, false, stat, then);
    }

    /// Reads all of the file.
    pub fn read(
        &self,
        cx: &mut EventCx,
        then: impl FnOnce(io::Result<Vec<u8>>, &mut EventCx) + 'static,
    ) {
        self.ask(cx, false, |path| fs::read(path), then);
    }

    /// Reads those bytes of the file, fewer where it ends before them.
    pub fn read_range(
        &self,
        range: Range<u64>,
        cx: &mut EventCx,
        then: impl FnOnce(io::Result<Vec<u8>>, &mut EventCx) + 'static,
    ) {
        let read = move |path: &Path| {
            let mut file = File::open(path)?;
            file.seek(SeekFrom::Start(range.start))?;
            let mut bytes = Vec::new();
            let count = range.end.saturating_sub(range.start);
            file.take(count).read_to_end(&mut bytes)?;
            Ok(bytes)
        };
        self.ask(cx, false, read, then);
    }

    /// Has the file hold `bytes` and nothing else, making it if there is none. The app does not
    /// end before that is done.
    pub fn write(
        &self,
        bytes: impl Into<Vec<u8>>,
        cx: &mut EventCx,
        then: impl FnOnce(io::Result<()>, &mut EventCx) + 'static,
    ) {
        let bytes = bytes.into();
        self.ask(cx, true, move |path| fs::write(path, bytes), then);
    }

    /// Lists what is right in the folder, in no order, with the kind of what links lead to.
    pub fn entries(
        &self,
        cx: &mut EventCx,
        then: impl FnOnce(io::Result<Vec<(Self, FileKind)>>, &mut EventCx) + 'static,
    ) {
        let list = |path: &Path| {
            let entries = fs::read_dir(path)?.map(|entry| {
                let path = entry?.path();
                let kind = fs::metadata(&path).map_or(FileKind::Other, |m| FileKind::of(&m));
                Ok((Self(path), kind))
            });
            entries.collect()
        };
        self.ask(cx, false, list, then);
    }

    fn ask<T: Send + 'static>(
        &self,
        cx: &mut EventCx,
        writes: bool,
        run: impl FnOnce(&Path) -> io::Result<T> + Send + 'static,
        then: impl FnOnce(io::Result<T>, &mut EventCx) + 'static,
    ) {
        let path = self.0.clone();
        let paths = vec![path.clone()];
        cx.files
            .push(Ask::new(paths, writes, move || run(&path), then));
    }
}

#[cfg(windows)]
use self::windows::{canonicalize, is_same};

#[cfg(unix)]
fn canonicalize(path: &Path) -> io::Result<PathBuf> {
    fs::canonicalize(path)
}

#[cfg(unix)]
fn is_same(one: &Path, two: &Path) -> io::Result<bool> {
    use std::os::unix::fs::MetadataExt;

    let (one, two) = (fs::metadata(one)?, fs::metadata(two)?);
    Ok((one.dev(), one.ino()) == (two.dev(), two.ino()))
}
