/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

//! Draws SVG at the size it shows at, with the fonts of the system. Files it refers to are not
//! read.

use std::sync::LazyLock;

use lorius_gfx::Alpha;
use resvg::tiny_skia::{Pixmap, Transform};
use resvg::usvg::{FontdbResolver, ImageHrefResolver, Options, Resolvers, Tree};

use super::decode::{Decoder, Encoded, Picture};
use super::pixels::{PixelFormat, Pixels, Plane};

/// How far into a file its root element is looked for.
const PREAMBLE: usize = 4096;
const GZIP: [u8; 2] = [0x1f, 0x8b];

static FONTS: LazyLock<FontdbResolver> = LazyLock::new(FontdbResolver::system);

pub(super) struct Svg;

impl Decoder for Svg {
    fn accepts(&self, encoded: &Encoded) -> bool {
        let data = encoded.data();
        if data.starts_with(&GZIP) {
            return true;
        }
        let text = data.strip_prefix(b"\xef\xbb\xbf").unwrap_or(data);
        let text = text.trim_ascii_start();
        let start = &text[..text.len().min(PREAMBLE)];
        start.starts_with(b"<")
            && (encoded.extension() == Some("svg") || start.windows(4).any(|part| part == b"<svg"))
    }

    fn open(&self, encoded: Encoded) -> Result<Box<dyn Picture>, String> {
        let resolvers = Resolvers {
            image_href: ImageHrefResolver {
                resolve_string: Box::new(|_, _, _| None),
                ..ImageHrefResolver::default()
            },
            font: &*FONTS,
        };
        let tree = Tree::from_data(encoded.data(), &Options::default(), &resolvers);
        Ok(Box::new(Drawing(tree.map_err(|e| e.to_string())?)))
    }
}

struct Drawing(Tree);

impl Picture for Drawing {
    fn size(&self) -> (u32, u32) {
        let size = self.0.size();
        let side = |side: f32| (side.round() as u32).max(1);
        (side(size.width()), side(size.height()))
    }

    fn draw(&mut self, (width, height): (u32, u32)) -> Result<Pixels, String> {
        let mut pixmap = Pixmap::new(width, height).ok_or("too large to draw")?;
        let size = self.0.size();
        let scale =
            Transform::from_scale(width as f32 / size.width(), height as f32 / size.height());
        resvg::render(&self.0, scale, &mut pixmap.as_mut());
        Ok(Pixels {
            format: PixelFormat::Rgba8,
            alpha: Alpha::Premultiplied,
            width,
            height,
            planes: vec![Plane {
                data: pixmap.take(),
                bytes_per_row: width as usize * 4,
            }],
        })
    }
}
