/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

//! The system's fonts together with the textures that hold the glyphs drawn lately.

use std::collections::HashMap;

use lorius_gfx::{Device, Point, Rect, Texture, TextureFormat};

use super::atlas::{Atlas, Frames, RowUse, Tile};
use super::{Bitmap, FontId, Fonts, GlyphImage, InFonts, ShapedText, Shaper, SystemFonts};
use crate::core::style::{Family, Icon, TextStyle};

const COVERAGE_PAGE: u32 = 2048;
const COLOR_PAGE: u32 = 1024;

/// Below this many physical pixels per point, moving each glyph to a whole pixel would show as
/// uneven spacing.
const WHOLE_PIXELS_FROM: f32 = 2.0;

struct Sheet {
    atlas: Atlas,
    pages: Vec<Texture>,
    size: u32,
    format: TextureFormat,
}

impl Sheet {
    fn new(size: u32, format: TextureFormat) -> Self {
        Self {
            atlas: Atlas::new(size),
            pages: Vec::new(),
            size,
            format,
        }
    }

    fn add(&mut self, device: &Device, frames: &Frames, bitmap: &Bitmap) -> Result<Tile, String> {
        let tile = self
            .atlas
            .allocate(bitmap.width, bitmap.height, frames)
            .ok_or("no room in the atlas")?;
        while self.pages.len() <= tile.page {
            let page = device.texture(self.size, self.size, self.format);
            self.pages.push(page.map_err(|e| e.to_string())?);
        }
        self.pages[tile.page].write(
            tile.x,
            tile.y,
            bitmap.width,
            bitmap.height,
            &bitmap.pixels,
            bitmap.width as usize * self.format.bytes_per_pixel(),
        );
        Ok(tile)
    }
}

/// The glyphs that were drawn, in textures of one device.
struct Sheets {
    coverage: Sheet,
    color: Sheet,
    frames: Frames,
    /// `None` for those with no pixels, such as a space.
    placed: HashMap<GlyphKey, Option<Placed>>,
}

impl Sheets {
    fn new() -> Self {
        Self {
            coverage: Sheet::new(COVERAGE_PAGE, TextureFormat::R8),
            color: Sheet::new(COLOR_PAGE, TextureFormat::Rgba8),
            frames: Frames::default(),
            placed: HashMap::new(),
        }
    }

    fn sheet(&mut self, colored: bool) -> &mut Sheet {
        if colored {
            &mut self.color
        } else {
            &mut self.coverage
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct GlyphKey {
    font: FontId,
    glyph: u16,
    /// Hundredths.
    scale: u32,
    quarter: u8,
    /// How far below a whole pixel the pen is, in hundredths.
    below: u8,
}

/// The glyph of an icon in a square.
#[derive(Clone, Copy)]
struct IconGlyph {
    font: FontId,
    glyph: u16,
    /// Where the pen goes from the square's top left, in physical pixels.
    pen: Point,
}

#[derive(Clone, Copy)]
struct Placed {
    tile: Tile,
    width: u32,
    height: u32,
    left: f32,
    top: f32,
    colored: bool,
}

pub(crate) struct TextSystem {
    fonts: SystemFonts,
    sheets: Sheets,
    /// Keyed by the side of the square in physical pixels and hundredths of the scale too.
    icons: HashMap<(Icon, u32, u32), Option<IconGlyph>>,
    /// Those drawn from since the picture began, once for each part of it.
    rows: Vec<DrawnRow>,
    /// Where those of the part being drawn start.
    part: usize,
    failure_warned: bool,
}

/// A row of glyphs a picture draws from, which must be kept for as long as the picture is.
#[derive(Clone, Copy, PartialEq)]
pub(crate) struct DrawnRow {
    row: RowUse,
    colored: bool,
}

/// `x` in physical pixels as a whole pixel and how many quarters of one after it.
fn split(x: f32, scale: f32) -> (f32, u8) {
    if scale >= WHOLE_PIXELS_FROM {
        return (x.round(), 0);
    }
    split_in_quarters(x)
}

fn split_in_quarters(x: f32) -> (f32, u8) {
    let quarters = (x * 4.0).round();
    let pixel = (quarters / 4.0).floor();
    (pixel, (quarters - pixel * 4.0) as u8)
}

fn hundredths(scale: f32) -> u32 {
    (scale * 100.0).round() as u32
}

/// The square is as high as the font's lines, and the glyph in the middle of it.
fn find_icon(fonts: &mut SystemFonts, icon: Icon, side: f32, scale: f32) -> Option<IconGlyph> {
    let style = TextStyle {
        family: Family::Named(icon.family),
        size: side / scale,
        ..TextStyle::default()
    };
    let shaped = fonts.shape(icon.character.encode_utf8(&mut [0; 4]), (&style).into());
    let glyph = shaped.glyphs.first()?;
    Some(IconGlyph {
        font: glyph.font,
        glyph: glyph.glyph,
        pen: Point {
            x: (side - shaped.width * scale) / 2.0 + glyph.x * scale,
            y: shaped.baseline(side / scale) * scale,
        },
    })
}

impl TextSystem {
    pub(crate) fn new() -> Self {
        Self {
            fonts: SystemFonts::new(),
            sheets: Sheets::new(),
            icons: HashMap::new(),
            rows: Vec::new(),
            part: 0,
            failure_warned: false,
        }
    }

    /// Makes the font in `data` the one `Family::Named` with its family name draws with, and
    /// returns that name.
    pub(crate) fn register_font(&mut self, data: &[u8]) -> Result<String, String> {
        self.icons.clear();
        self.fonts.register(data)
    }

    /// Starts a picture to draw glyphs into. What is returned is to run once the GPU is done
    /// with it.
    pub(crate) fn begin_frame(&mut self) -> Box<dyn FnOnce() + Send> {
        self.rows.clear();
        self.part = 0;
        self.sheets.frames.begin()
    }

    /// Begins another part of the picture, and returns how many rows those before it take.
    pub(crate) fn begin_part(&mut self) -> usize {
        self.part = self.rows.len();
        self.part
    }

    /// Takes the rows drawn from so far for `rows`, which are then the ones so far.
    pub(crate) fn swap_rows(&mut self, rows: &mut Vec<DrawnRow>) {
        std::mem::swap(&mut self.rows, rows);
        self.part = self.rows.len();
    }

    /// Notes that the picture draws again what was drawn from `rows`.
    pub(crate) fn add_rows(&mut self, rows: &[DrawnRow]) {
        self.rows.extend_from_slice(rows);
    }

    /// Keeps `rows` for the picture being made. Returns false when what was drawn from them is
    /// no longer there.
    pub(crate) fn keep_rows(&mut self, rows: &[DrawnRow]) -> bool {
        let Sheets {
            coverage,
            color,
            frames,
            ..
        } = &mut self.sheets;
        rows.iter().all(|drawn| {
            let sheet = if drawn.colored {
                &mut *color
            } else {
                &mut *coverage
            };
            sheet.atlas.keep(drawn.row, frames)
        })
    }

    /// Lets go of what was made with a device, before another is drawn with.
    pub(crate) fn forget_device(&mut self) {
        self.sheets = Sheets::new();
    }

    /// The glyph at `scale` physical pixels per point, for a pen at `x` physical pixels; `None`
    /// for one with no pixels, or when it cannot be drawn.
    pub(crate) fn glyph(
        &mut self,
        device: &Device,
        font: FontId,
        glyph: u16,
        scale: f32,
        x: f32,
    ) -> Option<GlyphImage> {
        let (pixel, quarter) = split(x, scale);
        let key = GlyphKey {
            font,
            glyph,
            scale: hundredths(scale),
            quarter,
            below: 0,
        };
        let image = self.image(device, key, scale)?;
        Some(GlyphImage {
            left: pixel + image.left,
            ..image
        })
    }

    /// `icon` for a square with sides of `side` physical pixels, `scale` of them per point. It
    /// is placed from the whole pixel that the square's top left is `off` from.
    pub(crate) fn icon(
        &mut self,
        device: &Device,
        icon: Icon,
        side: f32,
        scale: f32,
        off: Point,
    ) -> Option<GlyphImage> {
        let key = (icon, side as u32, hundredths(scale));
        let found = match self.icons.get(&key) {
            Some(known) => *known,
            None => {
                let found = find_icon(&mut self.fonts, icon, side, scale);
                self.icons.insert(key, found);
                found
            }
        };
        let IconGlyph { font, glyph, pen } = found?;
        let (left, quarter) = if off.x == 0.0 {
            split(pen.x, scale)
        } else {
            split_in_quarters(pen.x + off.x)
        };
        let down = ((pen.y + off.y) * 100.0).round();
        let top = (down / 100.0).floor();
        let key = GlyphKey {
            font,
            glyph,
            scale: hundredths(scale),
            quarter,
            below: (down - top * 100.0) as u8,
        };
        let image = self.image(device, key, scale)?;
        Some(GlyphImage {
            left: left + image.left,
            top: top + image.top,
            ..image
        })
    }

    /// The glyph of `key`, placed from the whole pixel its pen is after.
    fn image(&mut self, device: &Device, key: GlyphKey, scale: f32) -> Option<GlyphImage> {
        let known = match self.sheets.placed.get(&key) {
            Some(None) => return None,
            Some(Some(placed)) => Some(*placed),
            None => None,
        };
        let known = known.filter(|placed| {
            let sheets = &mut self.sheets;
            let sheet = if placed.colored {
                &mut sheets.color
            } else {
                &mut sheets.coverage
            };
            sheet.atlas.draw(&placed.tile, &sheets.frames)
        });
        let placed = match known {
            Some(placed) => placed,
            None => {
                let shift = Point {
                    x: f32::from(key.quarter) / 4.0,
                    y: f32::from(key.below) / 100.0,
                };
                let Some(bitmap) = self.fonts.rasterize(key.font, key.glyph, scale, shift) else {
                    self.sheets.placed.insert(key, None);
                    return None;
                };
                let placed = self.place(device, &bitmap)?;
                self.sheets.placed.insert(key, Some(placed));
                placed
            }
        };
        let drawn = DrawnRow {
            row: placed.tile.row(),
            colored: placed.colored,
        };
        if !self.rows[self.part..].contains(&drawn) {
            self.rows.push(drawn);
        }
        let sheet = self.sheets.sheet(placed.colored);
        Some(GlyphImage {
            texture: sheet.pages[placed.tile.page].clone(),
            source: Rect::new(
                placed.tile.x as f32,
                placed.tile.y as f32,
                placed.width as f32,
                placed.height as f32,
            ),
            left: placed.left,
            top: placed.top,
            colored: placed.colored,
        })
    }

    fn place(&mut self, device: &Device, bitmap: &Bitmap) -> Option<Placed> {
        let sheets = &mut self.sheets;
        let sheet = if bitmap.colored {
            &mut sheets.color
        } else {
            &mut sheets.coverage
        };
        match sheet.add(device, &sheets.frames, bitmap) {
            Ok(tile) => Some(Placed {
                tile,
                width: bitmap.width,
                height: bitmap.height,
                left: bitmap.left,
                top: bitmap.top,
                colored: bitmap.colored,
            }),
            Err(e) => {
                if !std::mem::replace(&mut self.failure_warned, true) {
                    eprintln!(
                        "[lorius] glyph of {}x{} pixels is not drawn: {e}",
                        bitmap.width, bitmap.height
                    );
                }
                None
            }
        }
    }
}

impl Shaper for TextSystem {
    fn shape(&mut self, text: &str, fonts: InFonts) -> ShapedText {
        self.fonts.shape(text, fonts)
    }

    fn breaks(&mut self, text: &str, fonts: InFonts, width: f32, limit: usize) -> Vec<usize> {
        self.fonts.breaks(text, fonts, width, limit)
    }
}

#[cfg(test)]
mod tests {
    use lorius_gfx::Color;

    use super::*;
    use crate::core::style::Family;
    use crate::text::ShapedGlyph;
    use crate::text::content::{Span, TextContent, rich_text, span};
    use crate::text::lines::{Lines, Setting};

    #[test]
    fn pens_land_on_quarters_where_pixels_are_large() {
        assert_eq!(split(10.3, 1.0), (10.0, 1));
        assert_eq!(split(10.9, 1.0), (11.0, 0));
        assert_eq!(split(-0.3, 1.5), (-1.0, 3));
        assert_eq!(split(10.3, 2.0), (10.0, 0));
    }

    #[test]
    fn missing_families_fall_back_to_the_system_font() {
        let style = TextStyle {
            family: Family::Named("No Such Family"),
            ..TextStyle::default()
        };
        assert!(TextSystem::new().shape("Text", (&style).into()).width > 0.0);
    }

    #[test]
    fn heavier_text_is_wider() {
        let mut text = TextSystem::new();
        let bold = TextStyle {
            weight: 700,
            ..TextStyle::default()
        };
        let regular = text.shape("Divertimento", (&TextStyle::default()).into());
        assert!(text.shape("Divertimento", (&bold).into()).width > regular.width);
    }

    /// The width of `content` and the glyphs in it, laid out in one line.
    fn laid(text: &mut TextSystem, content: &dyn TextContent) -> (f32, Vec<ShapedGlyph>) {
        let lines = Lines::of(text, content, &Setting::new(&TextStyle::default()));
        let line = lines.all().next().unwrap();
        (lines.width, line.shaped.glyphs.clone())
    }

    #[test]
    fn parts_of_a_text_have_fonts_of_their_own() {
        let mut text = TextSystem::new();
        let (plain, regular) = laid(&mut text, &"日本 if mm".to_owned());
        let parts = |second: Span| rich_text([span("日本 "), second, span("mm")]);
        let bold = parts(span("if ").weight(700));
        let (wide, glyphs) = laid(&mut text, &bold);
        assert!(wide > plain);
        let changed: Vec<_> = glyphs
            .iter()
            .zip(&regular)
            .filter(|(now, was)| now.font != was.font)
            .map(|(now, _)| now.at)
            .collect();
        assert_eq!(changed, [7, 8, 9]);
        let mono = parts(span("if ").family(Family::SystemMono));
        assert!(laid(&mut text, &mono).0 > plain);
        let colored = parts(span("if ").foreground(Color::rgb(0xff0000)));
        assert_eq!(laid(&mut text, &colored).0, plain);
    }

    #[test]
    fn glyphs_tell_what_they_show() {
        let mut text = TextSystem::new();
        let shaped = text.shape("aあ🍎b", (&TextStyle::default()).into());
        let at: Vec<_> = shaped.glyphs.iter().map(|glyph| glyph.at).collect();
        assert_eq!(at, [0, 1, 4, 8]);
    }

    #[test]
    fn letter_spacing_adds_to_that_of_the_font() {
        let mut text = TextSystem::new();
        let spaced = TextStyle {
            letter_spacing: 1.0,
            ..TextStyle::default()
        };
        let plain = text.shape("AVATAR", (&TextStyle::default()).into()).width;
        let added = text.shape("AVATAR", (&spaced).into()).width - plain;
        assert!((added - 6.0).abs() < 0.01, "{added}");
    }

    #[test]
    fn carets_do_not_go_inside_characters() {
        let shaped = TextSystem::new().shape("a👨‍👩‍👧か\u{3099}", (&TextStyle::default()).into());
        assert_eq!(shaped.carets.len(), 4);
        assert!(shaped.carets.is_sorted_by(|a, b| a.1 < b.1));
    }

    #[test]
    fn lines_fit_and_hold_all_of_the_text() {
        let mut system = TextSystem::new();
        let style = TextStyle::default();
        let text = "日本語の文章は単語の間でなくても折り返す。Words do not. 👨‍👩‍👧";
        let ends = system.breaks(text, (&style).into(), 90.0, usize::MAX);
        assert_eq!(ends.last(), Some(&text.len()));
        let setting = Setting {
            width: Some(90.0),
            ..Setting::new(&style)
        };
        let lines = Lines::lay(&mut system, text, &setting, None);
        assert_eq!(lines.all().count(), ends.len());
        assert!(lines.width <= 90.5, "{}", lines.width);
        let setting = Setting {
            max_lines: Some(2),
            ..setting
        };
        let two = Lines::lay(&mut system, text, &setting, None);
        assert_eq!(two.all().count(), 2);
        assert!(two.width <= 90.5);
    }

    #[test]
    fn emoji_have_colors_and_letters_do_not() {
        let device = Device::new().unwrap();
        let mut text = TextSystem::new();
        let _done = text.begin_frame();
        let shaped = text.shape("a🍎", (&TextStyle::default()).into());
        let images: Vec<GlyphImage> = shaped
            .glyphs
            .iter()
            .filter_map(|g| text.glyph(&device, g.font, g.glyph, 2.0, 0.0))
            .collect();
        assert_eq!(images.len(), 2);
        assert!(!images[0].colored && images[1].colored);
        let apple = &images[1];
        let pixels = apple.texture.read();
        let (x, y) = (
            (apple.source.x + apple.source.width / 2.0) as usize,
            (apple.source.y + apple.source.height / 2.0) as usize,
        );
        let at = (y * apple.texture.width() as usize + x) * 4;
        let [r, _, b, a] = pixels[at..at + 4].try_into().unwrap();
        assert!(a == 255 && r > b + 60, "an apple is red: {r} {b} {a}");
    }

    #[test]
    fn a_quarter_of_a_pixel_moves_the_coverage() {
        let device = Device::new().unwrap();
        let mut text = TextSystem::new();
        let _done = text.begin_frame();
        let shaped = text.shape("l", (&TextStyle::default()).into());
        let glyph = shaped.glyphs[0];
        // The middle of what is covered, from the pen's whole pixel.
        let mut middle = |x: f32| {
            let image = text.glyph(&device, glyph.font, glyph.glyph, 1.0, x);
            let image = image.unwrap();
            let pixels = image.texture.read();
            let (mut total, mut weighted) = (0.0, 0.0);
            for row in 0..image.source.height as usize {
                for column in 0..image.source.width as usize {
                    let (x, y) = (
                        image.source.x as usize + column,
                        image.source.y as usize + row,
                    );
                    let covered = f32::from(pixels[y * image.texture.width() as usize + x]);
                    total += covered;
                    weighted += covered * (image.left + column as f32);
                }
            }
            weighted / total
        };
        let moved = middle(0.5) - middle(0.0);
        // The middle of a stem not much wider than a pixel moves in uneven steps.
        assert!((moved - 0.5).abs() < 0.15, "{moved}");
    }

    #[test]
    fn icons_go_between_pixels_where_asked() {
        let device = Device::new().unwrap();
        let mut text = TextSystem::new();
        let _done = text.begin_frame();
        let font = include_bytes!("../../tests/fonts/square.woff2");
        text.register_font(font).unwrap();
        let square = Icon::new("Square", 'a');
        for scale in [1.75, 2.5] {
            let off = Point { x: 0.5, y: 0.5 };
            let image = text.icon(&device, square, 24.0, scale, off).unwrap();
            let pixels = image.texture.read();
            let (mut total, mut across, mut down) = (0.0, 0.0, 0.0);
            for row in 0..image.source.height as usize {
                for column in 0..image.source.width as usize {
                    let (x, y) = (
                        image.source.x as usize + column,
                        image.source.y as usize + row,
                    );
                    let covered = f32::from(pixels[y * image.texture.width() as usize + x]);
                    total += covered;
                    across += covered * (image.left + column as f32 + 0.5);
                    down += covered * (image.top + row as f32 + 0.5);
                }
            }
            for middle in [across / total, down / total] {
                assert!((middle - 12.5).abs() < 0.05, "{middle} at {scale}");
            }
        }
    }

    #[test]
    fn icons_keep_to_the_pixels_they_are_drawn_for() {
        let device = Device::new().unwrap();
        let mut text = TextSystem::new();
        let _done = text.begin_frame();
        let font = include_bytes!("../../tests/fonts/square.woff2");
        assert_eq!(text.register_font(font).unwrap(), "Square");
        // A box from 3 to 21 of 24 pixels, with lines 2 wide.
        let square = Icon::new("Square", 'a');
        for scale in [1.0, 1.75, 2.0] {
            let image = text.icon(&device, square, 24.0, scale, Point::default());
            let image = image.unwrap();
            let pixels = image.texture.read();
            let covered = |x: f32, y: f32| {
                let (x, y) = (x - image.left, y - image.top);
                let (width, height) = (image.source.width, image.source.height);
                if !(0.0..width).contains(&x) || !(0.0..height).contains(&y) {
                    return 0;
                }
                let (x, y) = (image.source.x + x, image.source.y + y);
                pixels[y as usize * image.texture.width() as usize + x as usize]
            };
            let across = [1.0, 2.0, 3.0, 4.0, 12.0, 19.0, 20.0, 21.0, 22.0];
            let expected = [0, 255, 255, 0, 0, 0, 255, 255, 0];
            for (at, expected) in across.into_iter().zip(expected) {
                for found in [covered(at, 12.0), covered(12.0, at)] {
                    let off = i16::from(found) - expected;
                    assert!(off.abs() < 12, "{found} at {at} for a scale of {scale}");
                }
            }
        }
    }
}
