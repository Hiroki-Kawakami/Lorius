/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

//! What makes pixels of files, and which of it takes which file.

use std::any::Any;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::Path;
use std::sync::Arc;

use super::Bytes;
#[cfg(target_os = "macos")]
use super::macos::System;
use super::pixels::Pixels;
use super::svg::Svg;
#[cfg(windows)]
use super::{webp::WebP, windows::System};

/// What a file holds. Clones refer to the same data.
#[derive(Clone)]
pub struct Encoded {
    data: Bytes,
    extension: Option<Arc<str>>,
}

impl Encoded {
    pub(crate) fn new(data: Bytes, path: Option<&Path>) -> Self {
        let extension = path.and_then(|path| path.extension());
        Self {
            data,
            extension: extension.map(|e| e.to_string_lossy().to_lowercase().into()),
        }
    }

    pub fn data(&self) -> &[u8] {
        &self.data
    }

    /// Of the name of the file, in lower case and without the dot. What does not come from a
    /// file has none.
    pub fn extension(&self) -> Option<&str> {
        self.extension.as_deref()
    }
}

/// Reads a kind of file. Register it with [`App::register_decoder`](crate::App::register_decoder).
/// It is called on threads of its own.
pub trait Decoder: Send + Sync + 'static {
    /// Whether this is of the kind, by what is in it and the extension. If so, no other decoder
    /// is tried.
    fn accepts(&self, encoded: &Encoded) -> bool;

    /// Fails with the reason.
    fn open(&self, encoded: Encoded) -> Result<Box<dyn Picture>, String>;
}

/// A picture a [`Decoder`] opened.
pub trait Picture: Send {
    /// Its own size in pixels.
    fn size(&self) -> (u32, u32);

    /// Its pixels, to show `wanted` large in pixels. They may be of another size: one that has
    /// pixels of its own gives those, or fewer where that is quicker, but not fewer than
    /// `wanted`. One that has none is drawn at `wanted` just so. It is called again as the size
    /// it shows at changes.
    fn draw(&mut self, wanted: (u32, u32)) -> Result<Pixels, String>;
}

/// Those that were registered, then those there always are.
#[derive(Clone, Default)]
pub(crate) struct Decoders(Vec<Arc<dyn Decoder>>);

impl Decoders {
    pub(crate) fn register(&mut self, decoder: impl Decoder) {
        self.0.push(Arc::new(decoder));
    }

    pub(crate) fn open(&self, encoded: &Encoded) -> Result<Box<dyn Picture>, String> {
        let known: &[&dyn Decoder] = &[
            &Svg,
            #[cfg(windows)]
            &WebP,
            &System,
        ];
        let registered = self.0.iter().rev().map(|decoder| &**decoder);
        guarded(|| {
            registered
                .chain(known.iter().copied())
                .find(|decoder| decoder.accepts(encoded))
                .ok_or("nothing decodes it")?
                .open(encoded.clone())
        })
    }
}

/// Runs `decode`, which may be the app's, and fails if it panics.
pub(crate) fn guarded<T>(decode: impl FnOnce() -> Result<T, String>) -> Result<T, String> {
    catch_unwind(AssertUnwindSafe(decode))
        .unwrap_or_else(|panic| Err(format!("the decoder panicked: {}", message(&*panic))))
}

fn message(panic: &(dyn Any + Send)) -> &str {
    panic
        .downcast_ref::<String>()
        .map(String::as_str)
        .or_else(|| panic.downcast_ref::<&str>().copied())
        .unwrap_or("no message")
}
