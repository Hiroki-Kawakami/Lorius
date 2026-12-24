/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

//! CoreText shapes lines, falling back to other fonts for characters the chosen one lacks, and
//! Core Graphics rasterizes glyphs.

use std::collections::{HashMap, HashSet};
use std::ffi::c_void;
use std::ptr::NonNull;

use lorius_gfx::{Device, Rect, Texture, TextureFormat};
use objc2::rc::Retained;
use objc2_app_kit::{
    NSFont, NSFontWeightBold, NSFontWeightMedium, NSFontWeightRegular, NSFontWeightSemibold,
};
use objc2_core_foundation::{
    CFAttributedString, CFData, CFDictionary, CFNumber, CFRange, CFRetained, CFString, CFType,
    CGPoint, CGRect,
};
use objc2_core_graphics::{
    CGBitmapContextCreate, CGColorSpace, CGContext, CGImageAlphaInfo, kCGColorSpaceSRGB,
};
use objc2_core_text::{
    CTFont, CTFontDescriptor, CTFontManagerCreateFontDescriptorFromData, CTFontOrientation,
    CTFontSymbolicTraits, CTLine, CTRun, CTTypesetter, kCTFontAttributeName,
    kCTTrackingAttributeName,
};

use super::atlas::{Atlas, Frames, Tile};
use super::{FontId, GlyphImage, ShapedGlyph, ShapedText, Shaper, cluster};
use crate::core::style::{Family, TextStyle};

const COVERAGE_PAGE: u32 = 2048;
const COLOR_PAGE: u32 = 1024;

/// The weight axis of variable fonts, `wght`.
const WEIGHT_AXIS: i64 = 0x7767_6874;

struct Font {
    font: CFRetained<CTFont>,
    colored: bool,
}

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

struct Bitmap {
    width: u32,
    height: u32,
    left: f32,
    top: f32,
    pixels: Vec<u8>,
}

#[derive(Clone, Copy)]
struct Placed {
    tile: Tile,
    width: u32,
    height: u32,
    left: f32,
    top: f32,
}

pub(crate) struct TextSystem {
    /// By id, at the size text was shaped with.
    fonts: Vec<Font>,
    /// Keyed by PostScript name, size and variation, as instances of one variable font share
    /// their name.
    font_ids: HashMap<(String, u32, String), FontId>,
    /// `None` for those with no pixels, such as a space.
    glyphs: HashMap<(FontId, u16, u32), Option<Placed>>,
    coverage: Sheet,
    color: Sheet,
    frames: Frames,
    failure_warned: bool,
    families: HashMap<String, CFRetained<CTFontDescriptor>>,
    base_fonts: HashMap<(Family, u32, u16), CFRetained<CTFont>>,
    missing_warned: HashSet<&'static str>,
}

fn hundredths(value: f64) -> u32 {
    (value * 100.0).round() as u32
}

impl TextSystem {
    pub(crate) fn new() -> Self {
        Self {
            fonts: Vec::new(),
            font_ids: HashMap::new(),
            glyphs: HashMap::new(),
            coverage: Sheet::new(COVERAGE_PAGE, TextureFormat::R8),
            color: Sheet::new(COLOR_PAGE, TextureFormat::Rgba8),
            frames: Frames::default(),
            failure_warned: false,
            families: HashMap::new(),
            base_fonts: HashMap::new(),
            missing_warned: HashSet::new(),
        }
    }

    /// Makes the font in `data` the one `Family::Named` with its family name draws with, and
    /// returns that name.
    pub(crate) fn register_font(&mut self, data: &[u8]) -> Result<String, String> {
        let data = CFData::from_bytes(data);
        let descriptor =
            unsafe { CTFontManagerCreateFontDescriptorFromData(&data) }.ok_or("not a font")?;
        let font = unsafe { CTFont::with_font_descriptor(&descriptor, 12.0, std::ptr::null()) };
        let family = unsafe { font.family_name() }.to_string();
        self.families.insert(family.clone(), descriptor);
        self.base_fonts.clear();
        Ok(family)
    }

    /// Starts a picture to draw glyphs into. What is returned is to run once the GPU is done
    /// with it.
    pub(crate) fn begin_frame(&mut self) -> Box<dyn FnOnce() + Send> {
        self.frames.begin()
    }

    /// The style's font; CoreText finds other fonts for what it lacks.
    fn base_font(&mut self, style: &TextStyle) -> CFRetained<CTFont> {
        let size = f64::from(style.size);
        let key = (style.family, hundredths(size), style.weight);
        if let Some(font) = self.base_fonts.get(&key) {
            return font.clone();
        }
        let font = match style.family {
            Family::Named(name) => match self.families.get(name) {
                Some(descriptor) => unsafe {
                    let axis = CFNumber::new_i64(WEIGHT_AXIS);
                    let descriptor = descriptor.copy_with_variation(&axis, f64::from(style.weight));
                    CTFont::with_font_descriptor(&descriptor, size, std::ptr::null())
                },
                None => {
                    if self.missing_warned.insert(name) {
                        eprintln!(
                            "[lorius] font family {name} is not registered; using the system's"
                        );
                    }
                    system_font(false, size, style.weight)
                }
            },
            Family::System => system_font(false, size, style.weight),
            Family::SystemMono => system_font(true, size, style.weight),
        };
        self.base_fonts.insert(key, font.clone());
        font
    }

    fn font_id(&mut self, font: CFRetained<CTFont>) -> FontId {
        let name = unsafe { font.post_script_name() }.to_string();
        let variation = unsafe { font.variation() }
            .map(|v| format!("{v:?}"))
            .unwrap_or_default();
        let key = (name, hundredths(unsafe { font.size() }), variation);
        if let Some(&id) = self.font_ids.get(&key) {
            return id;
        }
        let id = FontId(self.fonts.len() as u32);
        let traits = unsafe { font.symbolic_traits() };
        let colored = traits.contains(CTFontSymbolicTraits::TraitColorGlyphs);
        self.fonts.push(Font { font, colored });
        self.font_ids.insert(key, id);
        id
    }

    /// The glyph at `scale` physical pixels per point; `None` for one with no pixels, or when
    /// it cannot be drawn.
    pub(crate) fn glyph(
        &mut self,
        device: &Device,
        font: FontId,
        glyph: u16,
        scale: f32,
    ) -> Option<GlyphImage> {
        let colored = self.fonts.get(font.0 as usize)?.colored;
        let key = (font, glyph, hundredths(f64::from(scale)));
        let sheet = if colored {
            &mut self.color
        } else {
            &mut self.coverage
        };
        let known = match self.glyphs.get(&key) {
            Some(None) => return None,
            Some(Some(placed)) if sheet.atlas.draw(&placed.tile, &self.frames) => Some(*placed),
            _ => None,
        };
        let placed = match known {
            Some(placed) => placed,
            None => {
                let font = &self.fonts[font.0 as usize];
                let Some(bitmap) = rasterize(font, glyph, scale) else {
                    self.glyphs.insert(key, None);
                    return None;
                };
                let tile = match sheet.add(device, &self.frames, &bitmap) {
                    Ok(tile) => tile,
                    Err(e) => {
                        if !std::mem::replace(&mut self.failure_warned, true) {
                            eprintln!(
                                "[lorius] glyph of {}x{} pixels is not drawn: {e}",
                                bitmap.width, bitmap.height
                            );
                        }
                        return None;
                    }
                };
                let placed = Placed {
                    tile,
                    width: bitmap.width,
                    height: bitmap.height,
                    left: bitmap.left,
                    top: bitmap.top,
                };
                self.glyphs.insert(key, Some(placed));
                placed
            }
        };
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
            colored,
        })
    }

    fn attributed(
        &mut self,
        text: &str,
        style: &TextStyle,
    ) -> Option<CFRetained<CFAttributedString>> {
        let font = self.base_font(style);
        // A kern attribute, even of 0, turns off the spacing the font has for its size.
        let tracking = CFNumber::new_f64(f64::from(style.letter_spacing));
        let keys: [&CFString; 2] = unsafe { [kCTFontAttributeName, kCTTrackingAttributeName] };
        let values: [&CFType; 2] = [&font, &tracking];
        let attributes = CFDictionary::<CFString, CFType>::from_slices(&keys, &values);
        let string = CFString::from_str(text);
        unsafe { CFAttributedString::new(None, Some(&string), Some(attributes.as_opaque())) }
    }
}

fn rasterize(font: &Font, glyph: u16, scale: f32) -> Option<Bitmap> {
    let base = &font.font;
    let sized = unsafe {
        base.copy_with_attributes(base.size() * f64::from(scale), std::ptr::null(), None)
    };
    let mut glyph = glyph;
    let mut bounds = CGRect::default();
    unsafe {
        sized.bounding_rects_for_glyphs(
            CTFontOrientation::Default,
            NonNull::from(&mut glyph),
            &mut bounds,
            1,
        )
    };
    if bounds.size.width <= 0.0 || bounds.size.height <= 0.0 {
        return None;
    }
    let left = bounds.origin.x.floor() - 1.0;
    let bottom = bounds.origin.y.floor() - 1.0;
    let width = ((bounds.origin.x + bounds.size.width).ceil() + 1.0 - left) as u32;
    let height = ((bounds.origin.y + bounds.size.height).ceil() + 1.0 - bottom) as u32;
    let (space, bytes_per_pixel, alpha) = if font.colored {
        let srgb = CGColorSpace::with_name(Some(unsafe { kCGColorSpaceSRGB }))?;
        (srgb, 4, CGImageAlphaInfo::PremultipliedLast)
    } else {
        (CGColorSpace::new_device_gray()?, 1, CGImageAlphaInfo::None)
    };
    let mut pixels = vec![0u8; (width * height) as usize * bytes_per_pixel];
    let context = unsafe {
        CGBitmapContextCreate(
            pixels.as_mut_ptr().cast::<c_void>(),
            width as usize,
            height as usize,
            8,
            width as usize * bytes_per_pixel,
            Some(&space),
            alpha.0,
        )
    }?;
    if !font.colored {
        CGContext::set_gray_fill_color(Some(&context), 1.0, 1.0);
    }
    CGContext::set_allows_font_smoothing(Some(&context), false);
    CGContext::set_should_antialias(Some(&context), true);
    let mut position = CGPoint::new(-left, -bottom);
    unsafe {
        sized.draw_glyphs(
            NonNull::from(&mut glyph),
            NonNull::from(&mut position),
            1,
            &context,
        )
    };
    drop(context);
    Some(Bitmap {
        width,
        height,
        left: left as f32,
        top: -(bottom as f32 + height as f32),
        pixels,
    })
}

fn system_font(mono: bool, size: f64, weight: u16) -> CFRetained<CTFont> {
    let weight = unsafe {
        match weight {
            0..=449 => NSFontWeightRegular,
            450..=549 => NSFontWeightMedium,
            550..=649 => NSFontWeightSemibold,
            _ => NSFontWeightBold,
        }
    };
    let font: Retained<NSFont> = if mono {
        NSFont::monospacedSystemFontOfSize_weight(size, weight)
    } else {
        NSFont::systemFontOfSize_weight(size, weight)
    };
    // NSFont and CTFont are the same objects.
    let pointer = NonNull::from(&*font).cast::<CTFont>();
    unsafe { CFRetained::retain(pointer) }
}

const ALL: CFRange = CFRange {
    location: 0,
    length: 0,
};

impl Shaper for TextSystem {
    fn shape(&mut self, text: &str, style: &TextStyle) -> ShapedText {
        let font = self.base_font(style);
        let cap_height = unsafe { font.cap_height() } as f32;
        let attributed = if text.is_empty() {
            None
        } else {
            self.attributed(text, style)
        };
        let Some(attributed) = attributed else {
            return ShapedText {
                ascent: unsafe { font.ascent() } as f32,
                descent: unsafe { font.descent() } as f32,
                cap_height,
                carets: vec![(0, 0.0)],
                ..ShapedText::default()
            };
        };
        let line = unsafe { CTLine::with_attributed_string(&attributed) };
        let (mut ascent, mut descent, mut leading) = (0.0, 0.0, 0.0);
        let width = unsafe { line.typographic_bounds(&mut ascent, &mut descent, &mut leading) };
        let runs = unsafe { line.glyph_runs() };
        let mut glyphs = Vec::new();
        for i in 0..runs.count() {
            let run = unsafe { &*(runs.value_at_index(i) as *const CTRun) };
            let attributes = unsafe { run.attributes() };
            let run_font =
                unsafe { attributes.value((kCTFontAttributeName as *const CFString).cast()) };
            let run_font = match NonNull::new(run_font as *mut CTFont) {
                Some(pointer) => unsafe { CFRetained::retain(pointer) },
                None => font.clone(),
            };
            let id = self.font_id(run_font);
            let count = unsafe { run.glyph_count() } as usize;
            let mut run_glyphs = vec![0u16; count];
            let mut positions = vec![CGPoint::default(); count];
            unsafe {
                run.glyphs(ALL, NonNull::new(run_glyphs.as_mut_ptr()).expect("vec"));
                run.positions(ALL, NonNull::new(positions.as_mut_ptr()).expect("vec"));
            }
            let placed = run_glyphs.into_iter().zip(positions);
            glyphs.extend(placed.map(|(glyph, position)| ShapedGlyph {
                font: id,
                glyph,
                x: position.x as f32,
                y: -position.y as f32,
            }));
        }
        let mut utf16 = 0;
        let mut from = 0;
        let mut carets = Vec::with_capacity(text.len() + 1);
        for at in cluster::boundaries(text) {
            utf16 += text[from..at].encode_utf16().count() as isize;
            from = at;
            let x = unsafe { line.offset_for_string_index(utf16, std::ptr::null_mut()) };
            carets.push((at, x as f32));
        }
        ShapedText {
            width: width as f32,
            ascent: ascent as f32,
            descent: descent as f32,
            cap_height,
            glyphs,
            carets,
        }
    }

    fn breaks(&mut self, text: &str, style: &TextStyle, width: f32, limit: usize) -> Vec<usize> {
        let Some(attributed) = self.attributed(text, style) else {
            return vec![text.len()];
        };
        let typesetter = unsafe { CTTypesetter::with_attributed_string(&attributed) };
        let mut ends = Vec::new();
        let mut utf16 = 0;
        let mut start = 0;
        while start < text.len() && ends.len() < limit {
            let count = unsafe { typesetter.suggest_line_break(utf16, f64::from(width.max(1.0))) };
            let mut left = count.max(1);
            let rest = &text[start..];
            let taken = rest.char_indices().find(|(_, c)| {
                let over = left <= 0;
                left -= c.len_utf16() as isize;
                over
            });
            let taken = taken.map_or(rest.len(), |(at, _)| at);
            utf16 += rest[..taken].encode_utf16().count() as isize;
            start += taken;
            ends.push(start);
        }
        ends
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::text::paragraph;

    #[test]
    fn missing_families_fall_back_to_the_system_font() {
        let style = TextStyle {
            family: Family::Named("No Such Family"),
            ..TextStyle::default()
        };
        assert!(TextSystem::new().shape("Text", &style).width > 0.0);
    }

    #[test]
    fn heavier_text_is_wider() {
        let mut text = TextSystem::new();
        let bold = TextStyle {
            weight: 700,
            ..TextStyle::default()
        };
        let regular = text.shape("Divertimento", &TextStyle::default());
        assert!(text.shape("Divertimento", &bold).width > regular.width);
    }

    #[test]
    fn letter_spacing_adds_to_that_of_the_font() {
        let mut text = TextSystem::new();
        let spaced = TextStyle {
            letter_spacing: 1.0,
            ..TextStyle::default()
        };
        let plain = text.shape("AVATAR", &TextStyle::default()).width;
        let added = text.shape("AVATAR", &spaced).width - plain;
        assert!((added - 6.0).abs() < 0.01, "{added}");
    }

    #[test]
    fn carets_do_not_go_inside_characters() {
        let shaped = TextSystem::new().shape("a👨‍👩‍👧か\u{3099}", &TextStyle::default());
        assert_eq!(shaped.carets.len(), 4);
        assert!(shaped.carets.is_sorted_by(|a, b| a.1 < b.1));
    }

    #[test]
    fn lines_fit_and_hold_all_of_the_text() {
        let mut system = TextSystem::new();
        let style = TextStyle::default();
        let text = "日本語の文章は単語の間でなくても折り返す。Words do not. 👨‍👩‍👧";
        let ends = system.breaks(text, &style, 90.0, usize::MAX);
        assert_eq!(ends.last(), Some(&text.len()));
        let lines = paragraph(&mut system, text, &style, Some(90.0), None);
        assert_eq!(lines.lines.len(), ends.len());
        assert!(lines.width <= 90.5, "{}", lines.width);
        let two = paragraph(&mut system, text, &style, Some(90.0), Some(2));
        assert_eq!(two.lines.len(), 2);
        assert!(two.width <= 90.5);
    }

    #[test]
    fn emoji_have_colors_and_letters_do_not() {
        let device = Device::new().unwrap();
        let mut text = TextSystem::new();
        let _done = text.begin_frame();
        let shaped = text.shape("a🍎", &TextStyle::default());
        let images: Vec<GlyphImage> = shaped
            .glyphs
            .iter()
            .filter_map(|g| text.glyph(&device, g.font, g.glyph, 2.0))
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
}
