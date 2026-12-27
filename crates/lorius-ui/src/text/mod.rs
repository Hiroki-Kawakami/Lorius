/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

//! Text shaped by the system and laid out in lines, and its glyphs rasterized into textures.

mod atlas;
pub(crate) mod cluster;
pub(crate) mod lines;
#[cfg(target_os = "macos")]
mod macos;
mod system;
#[cfg(windows)]
mod windows;

use lorius_gfx::{Point, Rect, Texture};
#[cfg(target_os = "macos")]
use macos::SystemFonts;
pub(crate) use system::{DrawnRow, TextSystem};
#[cfg(windows)]
use windows::SystemFonts;
#[cfg(windows)]
pub(crate) use windows::{SYMBOL_FAMILY, symbol};

use crate::core::style::TextStyle;

/// A font the text system has handed out, at one size.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct FontId(pub(crate) u32);

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct ShapedGlyph {
    pub(crate) font: FontId,
    pub(crate) glyph: u16,
    /// From the start of the line on its baseline, y downward.
    pub(crate) x: f32,
    pub(crate) y: f32,
}

/// One line of text, in points.
#[derive(Debug, Clone, PartialEq, Default)]
pub(crate) struct ShapedText {
    pub(crate) width: f32,
    pub(crate) ascent: f32,
    pub(crate) descent: f32,
    /// How far capitals reach above the baseline, in the style's font.
    pub(crate) cap_height: f32,
    pub(crate) glyphs: Vec<ShapedGlyph>,
    /// Where a caret can go: its byte offset in the text, and its distance from the start of
    /// the line.
    pub(crate) carets: Vec<(usize, f32)>,
}

impl ShapedText {
    pub(crate) fn caret_x(&self, at: usize) -> f32 {
        let caret = self.carets.iter().rfind(|(i, _)| *i <= at);
        caret.map_or(0.0, |(_, x)| *x)
    }

    /// The byte offset of the caret nearest to `x` along the line.
    pub(crate) fn offset_at(&self, x: f32) -> usize {
        self.carets
            .iter()
            .min_by(|a, b| (a.1 - x).abs().total_cmp(&(b.1 - x).abs()))
            .map_or(0, |(i, _)| *i)
    }

    /// From the top of a line `line_height` high to the baseline.
    pub(crate) fn baseline(&self, line_height: f32) -> f32 {
        (line_height - (self.ascent + self.descent)) / 2.0 + self.ascent
    }
}

pub(crate) trait Shaper {
    fn shape(&mut self, text: &str, style: &TextStyle) -> ShapedText;

    /// Where the lines of `text`, which has no line breaks of its own, end so that each fits
    /// `width`: byte offsets, the last being the end of the text, of at most `limit` lines.
    fn breaks(&mut self, text: &str, style: &TextStyle, width: f32, limit: usize) -> Vec<usize>;
}

/// What a system does with its fonts.
trait Fonts: Shaper {
    /// Makes the font in `data` the one `Family::Named` with its family name shapes with, and
    /// returns that name.
    fn register(&mut self, data: &[u8]) -> Result<String, String>;

    /// The glyph at `scale` physical pixels per point, with the pen `shift` of a pixel right of
    /// and below a whole one; `None` for one with no pixels.
    fn rasterize(&mut self, font: FontId, glyph: u16, scale: f32, shift: Point) -> Option<Bitmap>;
}

/// A glyph rasterized, rows packed: coverage, or if `colored`, premultiplied RGBA. `left` and
/// `top` place its top left corner from the pen's whole pixel on the baseline, y downward.
pub(crate) struct Bitmap {
    pub(crate) width: u32,
    pub(crate) height: u32,
    left: f32,
    top: f32,
    colored: bool,
    pub(crate) pixels: Vec<u8>,
}

/// A glyph in a texture, in physical pixels. `left` is where its left edge goes, and `top` its
/// top edge from the baseline, y downward.
pub(crate) struct GlyphImage {
    pub(crate) texture: Texture,
    pub(crate) source: Rect,
    pub(crate) left: f32,
    pub(crate) top: f32,
    /// It has colors of its own, premultiplied; otherwise the texture is coverage.
    pub(crate) colored: bool,
}

/// Shapes every character half as wide as the text is high.
#[cfg(test)]
pub(crate) struct FixedShaper;

#[cfg(test)]
impl Shaper for FixedShaper {
    fn shape(&mut self, text: &str, style: &TextStyle) -> ShapedText {
        let advance = style.size / 2.0;
        let boundaries = cluster::boundaries(text);
        let carets: Vec<_> = boundaries
            .into_iter()
            .enumerate()
            .map(|(i, at)| (at, i as f32 * advance))
            .collect();
        ShapedText {
            width: carets.last().map_or(0.0, |(_, x)| *x),
            ascent: style.size * 0.75,
            descent: style.size * 0.25,
            cap_height: style.size * 0.7,
            glyphs: Vec::new(),
            carets,
        }
    }

    fn breaks(&mut self, text: &str, style: &TextStyle, width: f32, limit: usize) -> Vec<usize> {
        let mut ends = Vec::new();
        let mut start = 0;
        while start < text.len() && ends.len() < limit {
            let carets = self.shape(&text[start..], style).carets;
            let fits = carets.iter().rfind(|(_, x)| *x <= width);
            let fits = start + fits.map_or(0, |(at, _)| *at).max(carets[1].0);
            let end = match text[start..fits].rfind(' ') {
                Some(space) if fits < text.len() => start + space + 1,
                _ => fits,
            };
            ends.push(end);
            start = end;
        }
        ends
    }
}
