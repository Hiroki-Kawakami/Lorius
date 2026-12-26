/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

//! What comes with an app: in it, or as files beside it.

use std::borrow::Cow;
use std::io;
use std::path::PathBuf;

/// Where the files that come with an app are: `Contents/Resources` in the bundle on macOS, and
/// elsewhere `assets` beside the executable.
pub fn assets_dir() -> io::Result<PathBuf> {
    let executable = std::env::current_exe()?.canonicalize()?;
    let beside = executable.parent().ok_or(io::ErrorKind::NotFound)?;
    if cfg!(target_os = "macos") {
        let contents = beside.parent().ok_or(io::ErrorKind::NotFound)?;
        Ok(contents.join("Resources"))
    } else {
        Ok(beside.join("assets"))
    }
}

/// A file that comes with an app.
#[derive(Debug, Clone, Copy)]
pub struct AssetFile(Place);

#[derive(Debug, Clone, Copy)]
enum Place {
    Embedded(&'static [u8]),
    Bundled(&'static str),
    At(&'static str),
}

impl AssetFile {
    pub const fn embedded(data: &'static [u8]) -> Self {
        Self(Place::Embedded(data))
    }

    /// At `path` in [`assets_dir`].
    pub const fn bundled(path: &'static str) -> Self {
        Self(Place::Bundled(path))
    }

    pub const fn at(path: &'static str) -> Self {
        Self(Place::At(path))
    }

    pub fn read(&self) -> io::Result<Cow<'static, [u8]>> {
        match self.0 {
            Place::Embedded(data) => Ok(data.into()),
            Place::Bundled(path) => read(assets_dir()?.join(path)),
            Place::At(path) => read(path.into()),
        }
    }

    /// `None` where it is in the executable.
    pub fn path(&self) -> Option<PathBuf> {
        match self.0 {
            Place::Embedded(_) => None,
            Place::Bundled(path) => assets_dir().ok().map(|dir| dir.join(path)),
            Place::At(path) => Some(path.into()),
        }
    }
}

fn read(path: PathBuf) -> io::Result<Cow<'static, [u8]>> {
    let data = std::fs::read(&path);
    data.map(Cow::from)
        .map_err(|e| io::Error::new(e.kind(), format!("{}: {e}", path.display())))
}
