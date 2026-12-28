/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

//! CoreText shapes lines, falling back to other fonts for characters the chosen one lacks, and
//! Core Graphics rasterizes glyphs.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::ffi::c_void;
use std::ptr::NonNull;
use std::rc::Rc;

use block2::{DynBlock, RcBlock};
use lorius_gfx::Point;
use objc2::rc::Retained;
use objc2::runtime::Bool;
use objc2_app_kit::{
    NSFont, NSFontWeightBold, NSFontWeightMedium, NSFontWeightRegular, NSFontWeightSemibold,
};
use objc2_core_foundation::{
    CFAttributedString, CFData, CFDictionary, CFMutableAttributedString, CFNumber, CFRange,
    CFRetained, CFString, CFType, CGPoint, CGRect,
};
use objc2_core_graphics::{
    CGBitmapContextCreate, CGColorSpace, CGContext, CGImageAlphaInfo, kCGColorSpaceSRGB,
};
use objc2_core_text::{
    CTFont, CTFontDescriptor, CTFontManagerCreateFontDescriptorFromData, CTFontOrientation,
    CTFontSymbolicTraits, CTLine, CTRun, CTRunStatus, CTTypesetter, kCTFontAttributeName,
    kCTTrackingAttributeName,
};

use super::{
    Bitmap, FontId, Fonts, InFonts, Offsets, ShapedGlyph, ShapedText, Shaper, cluster, utf16_range,
};
use crate::core::style::{Family, TextStyle};

/// The weight axis of variable fonts, `wght`.
const WEIGHT_AXIS: i64 = 0x7767_6874;

struct Font {
    font: CFRetained<CTFont>,
    colored: bool,
}

pub(super) struct SystemFonts {
    /// By id, at the size text was shaped with.
    fonts: Vec<Font>,
    /// Keyed by PostScript name, size and variation, as instances of one variable font share
    /// their name.
    font_ids: HashMap<(String, u32, String), FontId>,
    families: HashMap<String, CFRetained<CTFontDescriptor>>,
    base_fonts: HashMap<(Family, u32, u16), CFRetained<CTFont>>,
    missing_warned: HashSet<&'static str>,
}

fn hundredths(value: f64) -> u32 {
    (value * 100.0).round() as u32
}

impl SystemFonts {
    pub(super) fn new() -> Self {
        Self {
            fonts: Vec::new(),
            font_ids: HashMap::new(),
            families: HashMap::new(),
            base_fonts: HashMap::new(),
            missing_warned: HashSet::new(),
        }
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

    fn attributed(
        &mut self,
        text: &str,
        InFonts { style, runs }: InFonts,
    ) -> Option<CFRetained<CFAttributedString>> {
        let font = self.base_font(style);
        // A kern attribute, even of 0, turns off the spacing the font has for its size.
        let tracking = CFNumber::new_f64(f64::from(style.letter_spacing));
        let keys: [&CFString; 2] = unsafe { [kCTFontAttributeName, kCTTrackingAttributeName] };
        let values: [&CFType; 2] = [&font, &tracking];
        let attributes = CFDictionary::<CFString, CFType>::from_slices(&keys, &values);
        let string = CFString::from_str(text);
        let whole =
            unsafe { CFAttributedString::new(None, Some(&string), Some(attributes.as_opaque())) }?;
        if runs.is_empty() {
            return Some(whole);
        }
        let changed = CFMutableAttributedString::new_copy(None, 0, Some(&whole))?;
        for run in runs {
            let font = self.base_font(&run.style(style));
            let (location, length) = utf16_range(text, run);
            let range = CFRange {
                location: location as isize,
                length: length as isize,
            };
            let font: &CFType = &font;
            unsafe {
                CFMutableAttributedString::set_attribute(
                    Some(&changed),
                    range,
                    Some(kCTFontAttributeName),
                    Some(font),
                );
            }
        }
        Some(CFRetained::from(&**changed))
    }
}

fn rasterize(font: &Font, glyph: u16, scale: f32, shift: Point) -> Option<Bitmap> {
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
    // Here, y is upward.
    let pen = CGPoint::new(f64::from(shift.x), -f64::from(shift.y));
    let (start, lowest) = (bounds.origin.x + pen.x, bounds.origin.y + pen.y);
    let left = start.floor() - 1.0;
    let bottom = lowest.floor() - 1.0;
    let width = ((start + bounds.size.width).ceil() + 1.0 - left) as u32;
    let height = ((lowest + bounds.size.height).ceil() + 1.0 - bottom) as u32;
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
    CGContext::set_should_subpixel_position_fonts(Some(&context), true);
    CGContext::set_should_subpixel_quantize_fonts(Some(&context), false);
    let mut position = CGPoint::new(pen.x - left, pen.y - bottom);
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
        colored: font.colored,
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

/// Whether some of `line` goes from right to left.
fn turns(line: &CTLine) -> bool {
    let runs = unsafe { line.glyph_runs() };
    (0..runs.count()).any(|i| {
        let run = unsafe { &*(runs.value_at_index(i) as *const CTRun) };
        unsafe { run.status() }.contains(CTRunStatus::RightToLeft)
    })
}

/// Where carets go in `text`, which `line` is of. `at_once` takes them all in one pass, which
/// only works from left to right; asking for each goes through the line every time.
fn carets(line: &CTLine, text: &str, at_once: bool) -> Vec<(usize, f32)> {
    let mut edges = HashMap::new();
    if at_once {
        let found = Rc::new(RefCell::new(HashMap::new()));
        let block = RcBlock::new({
            let found = Rc::clone(&found);
            move |x: f64, index: isize, leading: Bool, _: NonNull<Bool>| {
                if leading.as_bool() {
                    found.borrow_mut().insert(index, x);
                }
            }
        });
        // SAFETY: a `Bool` is passed as a `bool` is, but closures can only take that.
        unsafe {
            let block = RcBlock::as_ptr(&block);
            line.enumerate_caret_offsets(&*(block as *const DynBlock<_>));
        }
        edges = found.take();
    }
    let (mut utf16, mut from) = (0, 0);
    let place = |at: usize| {
        utf16 += text[from..at].encode_utf16().count() as isize;
        from = at;
        let edge = edges.get(&utf16).copied();
        let ask = || unsafe { line.offset_for_string_index(utf16, std::ptr::null_mut()) };
        (at, edge.unwrap_or_else(ask) as f32)
    };
    cluster::boundaries(text).into_iter().map(place).collect()
}

impl Fonts for SystemFonts {
    fn register(&mut self, data: &[u8]) -> Result<String, String> {
        let data = CFData::from_bytes(data);
        let descriptor =
            unsafe { CTFontManagerCreateFontDescriptorFromData(&data) }.ok_or("not a font")?;
        let font = unsafe { CTFont::with_font_descriptor(&descriptor, 12.0, std::ptr::null()) };
        let family = unsafe { font.family_name() }.to_string();
        self.families.insert(family.clone(), descriptor);
        self.base_fonts.clear();
        Ok(family)
    }

    fn rasterize(&mut self, font: FontId, glyph: u16, scale: f32, shift: Point) -> Option<Bitmap> {
        rasterize(self.fonts.get(font.0 as usize)?, glyph, scale, shift)
    }
}

impl Shaper for SystemFonts {
    fn shape(&mut self, text: &str, fonts: InFonts) -> ShapedText {
        let font = self.base_font(fonts.style);
        let cap_height = unsafe { font.cap_height() } as f32;
        let attributed = if text.is_empty() {
            None
        } else {
            self.attributed(text, fonts)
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
        let offsets = Offsets::new(text);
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
            let mut units = vec![0isize; count];
            unsafe {
                run.glyphs(ALL, NonNull::new(run_glyphs.as_mut_ptr()).expect("vec"));
                run.positions(ALL, NonNull::new(positions.as_mut_ptr()).expect("vec"));
                run.string_indices(ALL, NonNull::new(units.as_mut_ptr()).expect("vec"));
            }
            let placed = run_glyphs.into_iter().zip(positions).zip(units);
            glyphs.extend(placed.map(|((glyph, position), unit)| ShapedGlyph {
                font: id,
                glyph,
                x: position.x as f32,
                y: -position.y as f32,
                at: offsets.byte(unit as usize),
            }));
        }
        ShapedText {
            width: width as f32,
            ascent: ascent as f32,
            descent: descent as f32,
            cap_height,
            glyphs,
            carets: carets(&line, text, !turns(&line)),
        }
    }

    fn breaks(&mut self, text: &str, fonts: InFonts, width: f32, limit: usize) -> Vec<usize> {
        let Some(attributed) = self.attributed(text, fonts) else {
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

    #[test]
    fn carets_taken_at_once_are_where_each_is() {
        let mut fonts = SystemFonts::new();
        let texts = [
            "office fi ffl AVATAR ",
            "日本語、か\u{3099}と👨‍👩‍👧と🍎。",
            "abc שלום def",
        ];
        for text in texts {
            let attributed = fonts.attributed(text, (&TextStyle::default()).into());
            let attributed = attributed.unwrap();
            let line = unsafe { CTLine::with_attributed_string(&attributed) };
            let each = carets(&line, text, false);
            let taken = carets(&line, text, !turns(&line));
            for ((at, x), (_, expected)) in taken.into_iter().zip(each) {
                assert!(
                    (x - expected).abs() < 0.01,
                    "{text} at {at}: {x} {expected}"
                );
            }
        }
    }
}
