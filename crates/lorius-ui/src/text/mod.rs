/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

//! Text shaped by the system and laid out in lines, and its glyphs rasterized into textures.

mod atlas;
pub(crate) mod cluster;
pub(crate) mod content;
pub(crate) mod lines;
#[cfg(target_os = "macos")]
mod macos;
mod system;
#[cfg(windows)]
mod windows;

use content::FontRun;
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
    /// The byte offset in the text of what it shows, or of the first of it.
    pub(crate) at: usize,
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

/// The fonts of a text: that of `style`, but for `runs`.
#[derive(Debug, Clone, Copy)]
pub(crate) struct InFonts<'a> {
    pub(crate) style: &'a TextStyle,
    pub(crate) runs: &'a [FontRun],
}

impl<'a> From<&'a TextStyle> for InFonts<'a> {
    fn from(style: &'a TextStyle) -> Self {
        Self { style, runs: &[] }
    }
}

pub(crate) trait Shaper {
    fn shape(&mut self, text: &str, fonts: InFonts) -> ShapedText;

    /// Where the lines of `text`, which has no line breaks of its own, end so that each fits
    /// `width`: byte offsets, the last being the end of the text, of at most `limit` lines.
    fn breaks(&mut self, text: &str, fonts: InFonts, width: f32, limit: usize) -> Vec<usize>;
}

/// Finds the byte offsets of those in UTF-16, asked for in any order.
struct Offsets(Option<Vec<usize>>);

impl Offsets {
    fn new(text: &str) -> Self {
        let from_units = || {
            let units = text
                .char_indices()
                .flat_map(|(at, c)| std::iter::repeat_n(at, c.len_utf16()));
            units.chain([text.len()]).collect()
        };
        Self((!text.is_ascii()).then(from_units))
    }

    fn byte(&self, utf16: usize) -> usize {
        match &self.0 {
            Some(offsets) => offsets[utf16.min(offsets.len() - 1)],
            None => utf16,
        }
    }
}

/// `run` of `text` in UTF-16: its start and its length.
fn utf16_range(text: &str, run: &FontRun) -> (usize, usize) {
    let units = |part: &str| part.encode_utf16().count();
    (
        units(&text[..run.range.start]),
        units(&text[run.range.clone()]),
    )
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

/// Shapes every character half as wide as the text is high, and those of a bold run as wide as
/// that.
#[cfg(test)]
pub(crate) struct FixedShaper;

#[cfg(test)]
impl Shaper for FixedShaper {
    fn shape(&mut self, text: &str, InFonts { style, runs }: InFonts) -> ShapedText {
        let advance = |at: usize| {
            let run = runs.iter().find(|run| run.range.contains(&at));
            match run.is_some_and(|run| run.style(style).weight >= 700) {
                true => style.size,
                false => style.size / 2.0,
            }
        };
        let (mut x, mut before) = (0.0, None);
        let mut glyphs = Vec::new();
        let carets = cluster::boundaries(text).into_iter().map(|at| {
            if let Some(before) = before.replace(at) {
                glyphs.push(ShapedGlyph {
                    font: FontId(0),
                    glyph: 0,
                    x,
                    y: 0.0,
                    at: before,
                });
                x += advance(before);
            }
            (at, x)
        });
        let carets: Vec<_> = carets.collect();
        ShapedText {
            width: x,
            ascent: style.size * 0.75,
            descent: style.size * 0.25,
            cap_height: style.size * 0.7,
            glyphs,
            carets,
        }
    }

    fn breaks(&mut self, text: &str, fonts: InFonts, width: f32, limit: usize) -> Vec<usize> {
        let mut ends = Vec::new();
        let mut start = 0;
        while start < text.len() && ends.len() < limit {
            let runs = content::runs_in(fonts.runs, &(start..text.len()));
            let rest = InFonts {
                runs: &runs,
                ..fonts
            };
            let carets = self.shape(&text[start..], rest).carets;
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
