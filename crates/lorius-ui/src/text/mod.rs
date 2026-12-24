/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

//! Text shaped by the system and laid out in lines, and its glyphs rasterized into textures.

mod atlas;
pub(crate) mod cluster;
#[cfg(target_os = "macos")]
mod macos;
mod system;
#[cfg(windows)]
mod windows;

use lorius_gfx::{Point, Rect, Texture};
#[cfg(target_os = "macos")]
use macos::SystemFonts;
pub(crate) use system::TextSystem;
#[cfg(windows)]
use windows::SystemFonts;
#[cfg(windows)]
pub(crate) use windows::symbol;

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

#[derive(Debug, Default)]
pub(crate) struct Paragraph {
    pub(crate) lines: Vec<ShapedText>,
    pub(crate) width: f32,
}

impl Paragraph {
    pub(crate) fn height(&self, style: &TextStyle) -> f32 {
        self.lines.len() as f32 * style.line_height
    }

    /// From the top of the first line's capitals to the last line's baseline.
    pub(crate) fn trimmed_height(&self, style: &TextStyle) -> f32 {
        let cap_height = self.lines.first().map_or(0.0, |line| line.cap_height);
        cap_height + self.lines.len().saturating_sub(1) as f32 * style.line_height
    }
}

/// Lays `text` out in lines no wider than `width`, at most `max_lines` of them.
pub(crate) fn paragraph(
    shaper: &mut dyn Shaper,
    text: &str,
    style: &TextStyle,
    width: Option<f32>,
    max_lines: Option<usize>,
) -> Paragraph {
    let limit = max_lines.unwrap_or(usize::MAX);
    let mut lines = Vec::new();
    let mut hard_lines = text.split('\n').peekable();
    while let Some(line) = hard_lines.next() {
        let line = line.strip_suffix('\r').unwrap_or(line);
        let left = limit - lines.len();
        let ends = match width {
            Some(width) if !line.is_empty() => shaper.breaks(line, style, width, left),
            _ => vec![line.len()],
        };
        let complete = ends.last().is_none_or(|&end| end == line.len());
        let more = hard_lines.peek().is_some();
        let mut start = 0;
        for (i, &end) in ends.iter().enumerate() {
            let last = i + 1 == left && (!complete || more);
            lines.push(if last {
                ellipsized(shaper, &line[start..], style, width)
            } else if i + 1 < ends.len() {
                shaper.shape(line[start..end].trim_end(), style)
            } else {
                shaper.shape(&line[start..end], style)
            });
            start = end;
        }
        if lines.len() >= limit {
            break;
        }
    }
    let width = lines.iter().map(|line| line.width).fold(0.0, f32::max);
    Paragraph { lines, width }
}

/// As much of `text` as fits `width` together with the "…" that ends it.
fn ellipsized(
    shaper: &mut dyn Shaper,
    text: &str,
    style: &TextStyle,
    width: Option<f32>,
) -> ShapedText {
    let mut end = text.len();
    if let Some(width) = width {
        let room = width - shaper.shape("…", style).width;
        let shaped = shaper.shape(text, style);
        let fits = shaped.carets.iter().rfind(|(_, x)| *x <= room + 0.5);
        end = fits.map_or(0, |(at, _)| *at);
    }
    shaper.shape(&format!("{}…", text[..end].trim_end()), style)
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

#[cfg(test)]
mod tests {
    use super::*;

    /// 5 points a character.
    const STYLE: TextStyle = TextStyle {
        family: crate::core::style::Family::System,
        size: 10.0,
        weight: 400,
        line_height: 12.0,
        letter_spacing: 0.0,
    };

    fn widths(text: &str, width: Option<f32>, max_lines: Option<usize>) -> Vec<f32> {
        let paragraph = paragraph(&mut FixedShaper, text, &STYLE, width, max_lines);
        paragraph.lines.iter().map(|line| line.width).collect()
    }

    #[test]
    fn lines_break_at_words_and_line_breaks() {
        assert_eq!(widths("one two three", Some(40.0), None), [35.0, 25.0]);
        assert_eq!(widths("one\n\ntwo four", None, None), [15.0, 0.0, 40.0]);
        assert_eq!(widths("abcdef", Some(20.0), None), [20.0, 10.0]);
        assert_eq!(widths("", Some(20.0), None), [0.0]);
    }

    #[test]
    fn the_last_line_allowed_ends_with_an_ellipsis() {
        assert_eq!(widths("one two three", Some(40.0), Some(1)), [40.0]);
        assert_eq!(widths("one two three", Some(40.0), Some(2)), [35.0, 25.0]);
        assert_eq!(widths("one\ntwo", None, Some(1)), [20.0]);
        assert_eq!(widths("abc", Some(1.0), Some(1)), [5.0]);
    }
}
