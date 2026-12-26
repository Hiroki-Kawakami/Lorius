/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

//! Pictures: where they come from, how they fit a box, and what decodes and keeps them.

pub(crate) mod decode;
#[cfg(target_os = "macos")]
mod macos;
pub(crate) mod pixels;
pub(crate) mod store;
mod svg;
#[cfg(all(test, feature = "automation"))]
mod tests;
#[cfg(windows)]
mod webp;
#[cfg(windows)]
mod windows;

use std::borrow::Cow;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;

use lorius_gfx::{Point, Rect, Size};

use self::pixels::Pixels;

pub(crate) type Bytes = Arc<Cow<'static, [u8]>>;
/// A width and height in pixels.
pub(crate) type Extent = (u32, u32);

/// Where a picture comes from, to show with [`image`](crate::image()). Clones are the same
/// picture, which is read once however often it shows.
#[derive(Debug, Clone)]
pub struct Image {
    pub(crate) origin: Origin,
    pub(crate) density: f32,
}

#[derive(Debug, Clone)]
pub(crate) enum Origin {
    File(Arc<Path>),
    Encoded(Bytes),
    Pixels(Arc<Pixels>),
}

/// Tells pictures apart. What is in memory is known by where it is.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(crate) enum Key {
    File(Arc<Path>),
    Memory(usize, usize),
}

impl Origin {
    pub(crate) fn key(&self) -> Key {
        match self {
            Self::File(path) => Key::File(Arc::clone(path)),
            Self::Encoded(data) => Key::Memory(data.as_ptr().addr(), data.len()),
            Self::Pixels(pixels) => Key::Memory(Arc::as_ptr(pixels).addr(), 0),
        }
    }
}

impl Image {
    /// The file at `path`, as it is when it first shows.
    pub fn file(path: impl Into<PathBuf>) -> Self {
        Self::new(Origin::File(path.into().into()))
    }

    /// What a file holds. Unless it is `'static`, each call makes another picture: keep it
    /// rather than make it in a view.
    pub fn encoded(data: impl Into<Cow<'static, [u8]>>) -> Self {
        Self::new(Origin::Encoded(Arc::new(data.into())))
    }

    /// Each call makes another picture: keep it rather than make it in a view.
    pub fn pixels(pixels: Pixels) -> Self {
        Self::new(Origin::Pixels(Arc::new(pixels)))
    }

    fn new(origin: Origin) -> Self {
        Self {
            origin,
            density: 1.0,
        }
    }

    /// How many pixels of it make up a point at its own size, such as 2 for one made for displays
    /// with twice the pixels. Without it, that is 1.
    pub fn density(self, density: f32) -> Self {
        assert!(density > 0.0, "a density above 0");
        Self { density, ..self }
    }

    pub(crate) fn points(&self, (width, height): Extent) -> Size {
        Size {
            width: width as f32 / self.density,
            height: height as f32 / self.density,
        }
    }
}

impl PartialEq for Image {
    fn eq(&self, other: &Self) -> bool {
        self.origin.key() == other.origin.key() && self.density == other.density
    }
}

/// How far a picture has come.
#[derive(Debug, Clone, PartialEq)]
pub enum ImageStatus {
    Loading,
    /// With its own size, in points.
    Ready(Size),
    /// With the reason.
    Failed(Rc<str>),
}

/// How a picture fills a box of another shape.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Fit {
    /// As large as fits, with all of it showing.
    #[default]
    Contain,
    /// As small as covers the box, with what goes beyond cut off.
    Cover,
    /// To the shape of the box.
    Stretch,
    /// At its own size, with what goes beyond the box cut off.
    Natural,
}

/// How a picture lies in a box.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Placing {
    pub(crate) fit: Fit,
    pub(crate) anchor: Point,
    pub(crate) pixelated: bool,
}

impl Default for Placing {
    fn default() -> Self {
        Self {
            fit: Fit::Contain,
            anchor: Point { x: 0.5, y: 0.5 },
            pixelated: false,
        }
    }
}

impl Placing {
    /// Where all of a picture of `size` goes for `into`, which it may go beyond.
    pub(crate) fn place(&self, size: Size, into: Rect) -> Rect {
        let (across, down) = (into.width / size.width, into.height / size.height);
        let (across, down) = match self.fit {
            Fit::Contain => (across.min(down), across.min(down)),
            Fit::Cover => (across.max(down), across.max(down)),
            Fit::Stretch => (across, down),
            Fit::Natural => (1.0, 1.0),
        };
        let (width, height) = (size.width * across, size.height * down);
        Rect::new(
            into.x + (into.width - width) * self.anchor.x,
            into.y + (into.height - height) * self.anchor.y,
            width,
            height,
        )
    }
}

#[cfg(test)]
mod placing_tests {
    use super::*;

    #[test]
    fn pictures_are_the_same_by_where_they_come_from() {
        static DATA: [u8; 3] = [1, 2, 3];
        assert_eq!(Image::file("a.png"), Image::file("a.png"));
        assert_ne!(Image::file("a.png"), Image::file("b.png"));
        assert_ne!(Image::file("a.png"), Image::file("a.png").density(2.0));
        assert_eq!(Image::encoded(&DATA), Image::encoded(&DATA));
        let (one, other) = (Image::encoded(vec![1]), Image::encoded(vec![1]));
        assert_eq!(one, one.clone());
        assert_ne!(one, other);
    }

    #[test]
    fn pictures_fit_as_they_say() {
        let size = Size {
            width: 40.0,
            height: 20.0,
        };
        let into = Rect::new(10.0, 10.0, 80.0, 80.0);
        let place = |fit, x, y| {
            let placing = Placing {
                fit,
                anchor: Point { x, y },
                pixelated: false,
            };
            placing.place(size, into)
        };
        assert_eq!(
            place(Fit::Contain, 0.5, 0.5),
            Rect::new(10.0, 30.0, 80.0, 40.0)
        );
        assert_eq!(
            place(Fit::Contain, 0.0, 1.0),
            Rect::new(10.0, 50.0, 80.0, 40.0)
        );
        assert_eq!(
            place(Fit::Cover, 0.5, 0.5),
            Rect::new(-30.0, 10.0, 160.0, 80.0)
        );
        assert_eq!(place(Fit::Stretch, 0.5, 0.5), into);
        assert_eq!(
            place(Fit::Natural, 1.0, 0.0),
            Rect::new(50.0, 10.0, 40.0, 20.0)
        );
    }
}
