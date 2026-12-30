/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

//! Pictures: where they come from, how they fit a box, and what decodes and keeps them.

pub(crate) mod decode;
mod export;
#[cfg(target_os = "macos")]
mod macos;
pub(crate) mod pixels;
pub(crate) mod png;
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
use crate::platform::Appearance;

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
    /// With the name of the file it was.
    Embedded(&'static str, &'static [u8]),
    /// Where it is among the assets of the app.
    Bundled(&'static str),
    Variants(Variants),
}

#[derive(Debug, Clone)]
pub(crate) enum Variants {
    Static(&'static [Variant]),
    Shared(Arc<[Variant]>),
}

impl Variants {
    fn all(&self) -> &[Variant] {
        match self {
            Self::Static(all) => all,
            Self::Shared(all) => all,
        }
    }
}

/// Tells pictures apart. What is in memory is known by where it is.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(crate) enum Key {
    File(Arc<Path>),
    Bundled(&'static str),
    Memory(usize, usize),
}

impl Origin {
    pub(crate) fn key(&self) -> Key {
        match self {
            Self::File(path) => Key::File(Arc::clone(path)),
            Self::Encoded(data) => Key::Memory(data.as_ptr().addr(), data.len()),
            Self::Pixels(pixels) => Key::Memory(Arc::as_ptr(pixels).addr(), 0),
            Self::Embedded(_, data) => Key::Memory(data.as_ptr().addr(), data.len()),
            Self::Bundled(path) => Key::Bundled(path),
            Self::Variants(variants) => {
                let all = variants.all();
                Key::Memory(all.as_ptr().addr(), all.len())
            }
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

    /// One of `variants`, by the window it shows in: those for the language of the app if there
    /// are any, of these those for the appearance, and of these the one with just enough pixels.
    /// Each call makes another picture: keep it rather than make it in a view.
    pub fn variants(variants: impl Into<Arc<[Variant]>>) -> Self {
        let variants = variants.into();
        assert!(!variants.is_empty(), "a variant");
        Self::new(Origin::Variants(Variants::Shared(variants)))
    }

    /// As [`variants`](Self::variants), for a constant.
    pub const fn from_static(variants: &'static [Variant]) -> Self {
        assert!(!variants.is_empty(), "a variant");
        Self::new(Origin::Variants(Variants::Static(variants)))
    }

    /// What the file `name` holds, for a constant. The name tells its kind, and what failed.
    pub const fn embedded(name: &'static str, data: &'static [u8]) -> Self {
        Self::new(Origin::Embedded(name, data))
    }

    /// The file at `path` in [`assets_dir`](crate::assets_dir).
    pub const fn bundled(path: &'static str) -> Self {
        Self::new(Origin::Bundled(path))
    }

    const fn new(origin: Origin) -> Self {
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

    /// The picture to show in a window with these `surroundings`.
    pub(crate) fn pick(&self, surroundings: Surroundings) -> Self {
        let Origin::Variants(variants) = &self.origin else {
            return self.clone();
        };
        let all: Vec<&Variant> = variants.all().iter().collect();
        let fitting = narrow(all, |variant| {
            variant.language.map(|l| l == surroundings.language)
        });
        let fitting = narrow(fitting, |variant| {
            variant.appearance.map(|a| a == surroundings.appearance)
        });
        let enough = fitting.iter().filter(|v| v.scale >= surroundings.scale);
        let least = enough.min_by(|a, b| a.scale.total_cmp(&b.scale));
        let most = || fitting.iter().max_by(|a, b| a.scale.total_cmp(&b.scale));
        let variant = least.or_else(most).expect("an image has a variant");
        let picked = variant.image.pick(surroundings);
        Self {
            density: picked.density * variant.scale * self.density,
            ..picked
        }
    }

    pub(crate) fn has_variants(&self) -> bool {
        matches!(self.origin, Origin::Variants(_))
    }

    pub(crate) fn points(&self, (width, height): Extent) -> Size {
        Size {
            width: width as f32 / self.density,
            height: height as f32 / self.density,
        }
    }
}

/// Those of `variants` that `fits` tells are for what there is, else those for anything, else all.
fn narrow(variants: Vec<&Variant>, fits: impl Fn(&Variant) -> Option<bool>) -> Vec<&Variant> {
    for wanted in [Some(true), None] {
        let some: Vec<_> = variants
            .iter()
            .copied()
            .filter(|v| fits(v) == wanted)
            .collect();
        if !some.is_empty() {
            return some;
        }
    }
    variants
}

/// What decides between variants.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Surroundings {
    /// Physical pixels per point.
    pub(crate) scale: f32,
    pub(crate) appearance: Appearance,
    pub(crate) language: &'static str,
}

/// An image and what it is for, to give to [`Image::variants`]. It is for anything until it is
/// told.
#[derive(Debug, Clone)]
pub struct Variant {
    image: Image,
    scale: f32,
    appearance: Option<Appearance>,
    language: Option<&'static str>,
}

impl Variant {
    pub const fn new(image: Image) -> Self {
        Self {
            image,
            scale: 1.0,
            appearance: None,
            language: None,
        }
    }

    /// For displays with `scale` pixels per point, of which it has as many. Without it, that is 1.
    pub const fn scale(mut self, scale: f32) -> Self {
        assert!(scale > 0.0, "a scale above 0");
        self.scale = scale;
        self
    }

    pub const fn appearance(mut self, appearance: Appearance) -> Self {
        self.appearance = Some(appearance);
        self
    }

    /// For a [`language`](crate::language) of the app.
    pub const fn language(mut self, language: &'static str) -> Self {
        self.language = Some(language);
        self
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

/// How a picture, or what is [`transformed`](crate::transformed), fills a box of another shape.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Fit {
    /// As large as fits, with all of it showing.
    #[default]
    Contain,
    /// As `Contain`, but never larger than its own size.
    ScaleDown,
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
        let least = across.min(down);
        let (across, down) = match self.fit {
            Fit::Contain => (least, least),
            Fit::ScaleDown => (least.min(1.0), least.min(1.0)),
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
    fn a_window_picks_what_is_made_for_it() {
        const fn variant(name: &'static str) -> Variant {
            Variant::new(Image::bundled(name))
        }
        static ALL: [Variant; 6] = [
            variant("plain"),
            variant("double").scale(2.0),
            variant("dark").appearance(Appearance::Dark),
            variant("triple").scale(3.0),
            variant("ja").language("ja"),
            variant("ja-dark-2")
                .language("ja")
                .appearance(Appearance::Dark)
                .scale(2.0),
        ];
        const IMAGE: Image = Image::from_static(&ALL);
        for (scale, appearance, language, name, density) in [
            (1.0, Appearance::Light, "en", "plain", 1.0),
            (1.25, Appearance::Light, "en", "double", 2.0),
            (2.0, Appearance::Light, "en", "double", 2.0),
            (4.0, Appearance::Light, "en", "triple", 3.0),
            (2.0, Appearance::Dark, "en", "dark", 1.0),
            (2.0, Appearance::Light, "ja", "ja", 1.0),
            (1.0, Appearance::Dark, "ja", "ja-dark-2", 2.0),
        ] {
            let picked = IMAGE.pick(Surroundings {
                scale,
                appearance,
                language,
            });
            assert_eq!(picked, Image::bundled(name).density(density));
        }
    }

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
        assert_eq!(
            place(Fit::ScaleDown, 0.0, 0.5),
            Rect::new(10.0, 40.0, 40.0, 20.0)
        );
        let placing = Placing {
            fit: Fit::ScaleDown,
            ..Placing::default()
        };
        assert_eq!(
            placing.place(size, Rect::new(0.0, 0.0, 20.0, 20.0)),
            Rect::new(0.0, 5.0, 20.0, 10.0)
        );
        assert_eq!(place(Fit::Stretch, 0.5, 0.5), into);
        assert_eq!(
            place(Fit::Natural, 1.0, 0.0),
            Rect::new(50.0, 10.0, 40.0, 20.0)
        );
    }
}
