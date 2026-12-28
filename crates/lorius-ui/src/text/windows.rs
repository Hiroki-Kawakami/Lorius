/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

//! DirectWrite shapes lines, falling back to other fonts for characters the chosen one lacks,
//! and rasterizes glyphs.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::ffi::c_void;
use std::mem::ManuallyDrop;

use lorius_gfx::Point;
use windows::Win32::Foundation::RECT;
use windows::Win32::Globalization::GetUserDefaultLocaleName;
use windows::Win32::Graphics::DirectWrite::*;
use windows::core::{BOOL, HSTRING, IUnknown, Interface, Ref, Result, implement};

use super::{
    Bitmap, FontId, Fonts, InFonts, Offsets, ShapedGlyph, ShapedText, Shaper, cluster, utf16_range,
};
use crate::core::style::{Family, TextStyle};

/// In the order to look for.
const SYSTEM: [&str; 2] = ["Segoe UI Variable", "Segoe UI"];
const SYSTEM_MONO: [&str; 2] = ["Cascadia Mono", "Consolas"];
/// What the system draws the buttons of windows and scrollbars with.
const SYMBOLS: [&str; 2] = ["Segoe Fluent Icons", "Segoe MDL2 Assets"];
/// Names whichever of [`SYMBOLS`] is installed, in an [`Icon`](crate::Icon).
pub(crate) const SYMBOL_FAMILY: &str = SYMBOLS[0];

const LOCALE_LONGEST: usize = 85;

struct Font {
    face: IDWriteFontFace5,
    size: f32,
    colored: bool,
}

struct Factories {
    factory: IDWriteFactory6,
    memory: IDWriteInMemoryFontFileLoader,
    system: IDWriteFontCollection2,
    locale: HSTRING,
}

impl Factories {
    fn new() -> Result<Self> {
        unsafe {
            let factory: IDWriteFactory6 = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
            let memory = factory.CreateInMemoryFontFileLoader()?;
            factory.RegisterFontFileLoader(&memory)?;
            let system =
                factory.GetSystemFontCollection(false, DWRITE_FONT_FAMILY_MODEL_TYPOGRAPHIC)?;
            let mut locale = [0; LOCALE_LONGEST];
            let length = GetUserDefaultLocaleName(&mut locale).max(1) as usize - 1;
            Ok(Self {
                factory,
                memory,
                system,
                locale: HSTRING::from_wide(&locale[..length]),
            })
        }
    }

    fn first_installed(&self, families: &[&'static str]) -> &'static str {
        let installed = families
            .iter()
            .find(|name| self.system.has(name).unwrap_or(false));
        installed.or(families.last()).expect("some family")
    }
}

impl Drop for Factories {
    fn drop(&mut self) {
        let _ = unsafe { self.factory.UnregisterFontFileLoader(&self.memory) };
    }
}

trait Collection {
    fn has(&self, family: &str) -> Result<bool>;
}

impl Collection for IDWriteFontCollection2 {
    fn has(&self, family: &str) -> Result<bool> {
        let (mut index, mut exists) = (0, BOOL::default());
        unsafe { self.FindFamilyName(&HSTRING::from(family), &mut index, &mut exists) }?;
        Ok(exists.as_bool())
    }
}

pub(super) struct SystemFonts {
    factories: Factories,
    /// By id, at the size text was shaped with.
    fonts: Vec<Font>,
    /// By the address of a face in `fonts`, which keep them alive, and hundredths of its size.
    font_ids: HashMap<(usize, u32), FontId>,
    families: HashMap<String, IDWriteFontCollection2>,
    formats: HashMap<(Family, u32, u16), IDWriteTextFormat3>,
    system: &'static str,
    system_mono: &'static str,
    symbols: &'static str,
    missing_warned: HashSet<&'static str>,
}

fn hundredths(value: f32) -> u32 {
    (value * 100.0).round() as u32
}

fn weight_axis(style: &TextStyle) -> DWRITE_FONT_AXIS_VALUE {
    DWRITE_FONT_AXIS_VALUE {
        axisTag: DWRITE_FONT_AXIS_TAG_WEIGHT,
        value: f32::from(style.weight),
    }
}

impl SystemFonts {
    pub(super) fn new() -> Self {
        let factories = Factories::new().expect("DirectWrite is part of the system");
        Self {
            fonts: Vec::new(),
            font_ids: HashMap::new(),
            families: HashMap::new(),
            formats: HashMap::new(),
            system: factories.first_installed(&SYSTEM),
            system_mono: factories.first_installed(&SYSTEM_MONO),
            symbols: factories.first_installed(&SYMBOLS),
            missing_warned: HashSet::new(),
            factories,
        }
    }

    /// What `family` is called, and in which collection.
    fn family(&mut self, family: Family) -> (&'static str, IDWriteFontCollection2) {
        let system = self.factories.system.clone();
        match family {
            Family::System => (self.system, system),
            Family::SystemMono => (self.system_mono, system),
            Family::Named(name) => match self.families.get(name) {
                Some(collection) => (name, collection.clone()),
                None if name == SYMBOL_FAMILY => (self.symbols, system),
                None => {
                    if self.missing_warned.insert(name) {
                        eprintln!(
                            "[lorius] font family {name} is not registered; using the system's"
                        );
                    }
                    (self.system, system)
                }
            },
        }
    }

    fn format(&mut self, style: &TextStyle) -> Result<IDWriteTextFormat3> {
        let key = (style.family, hundredths(style.size), style.weight);
        if let Some(format) = self.formats.get(&key) {
            return Ok(format.clone());
        }
        let (name, collection) = self.family(style.family);
        let format = unsafe {
            let format = self.factories.factory.CreateTextFormat(
                &HSTRING::from(name),
                &collection,
                &[weight_axis(style)],
                style.size,
                &self.factories.locale,
            )?;
            format.SetAutomaticFontAxes(DWRITE_AUTOMATIC_FONT_AXES_OPTICAL_SIZE)?;
            format
        };
        self.formats.insert(key, format.clone());
        Ok(format)
    }

    fn layout(
        &mut self,
        text: &[u16],
        style: &TextStyle,
        width: Option<f32>,
    ) -> Result<IDWriteTextLayout> {
        let format = self.format(style)?;
        unsafe {
            let layout = self.factories.factory.CreateTextLayout(
                text,
                &format,
                width.unwrap_or(f32::MAX),
                f32::MAX,
            )?;
            layout.SetWordWrapping(match width {
                Some(_) => DWRITE_WORD_WRAPPING_EMERGENCY_BREAK,
                None => DWRITE_WORD_WRAPPING_NO_WRAP,
            })?;
            if style.letter_spacing != 0.0 {
                let all = DWRITE_TEXT_RANGE {
                    startPosition: 0,
                    length: text.len() as u32,
                };
                let layout: IDWriteTextLayout1 = layout.cast()?;
                layout.SetCharacterSpacing(0.0, style.letter_spacing, 0.0, all)?;
            }
            Ok(layout)
        }
    }

    fn font_id(&mut self, face: &IDWriteFontFace, size: f32) -> Result<FontId> {
        let key = (face.as_raw() as usize, hundredths(size));
        if let Some(&id) = self.font_ids.get(&key) {
            return Ok(id);
        }
        let face: IDWriteFontFace5 = face.cast()?;
        let same = |font: &Font| {
            hundredths(font.size) == key.1 && unsafe { font.face.Equals(&face) }.as_bool()
        };
        if let Some(at) = self.fonts.iter().position(same) {
            return Ok(FontId(at as u32));
        }
        let id = FontId(self.fonts.len() as u32);
        let colored = unsafe { face.IsColorFont() }.as_bool();
        self.fonts.push(Font {
            face,
            size,
            colored,
        });
        self.font_ids.insert(key, id);
        Ok(id)
    }

    /// [`layout`](Self::layout) of `text`, which `units` is in UTF-16, with its runs.
    fn layout_in(
        &mut self,
        text: &str,
        units: &[u16],
        InFonts { style, runs }: InFonts,
        width: Option<f32>,
    ) -> Result<IDWriteTextLayout> {
        let layout = self.layout(units, style, width)?;
        if runs.is_empty() {
            return Ok(layout);
        }
        let layout: IDWriteTextLayout4 = layout.cast()?;
        for run in runs {
            let style = run.style(style);
            let (name, collection) = self.family(style.family);
            let (start, length) = utf16_range(text, run);
            let range = DWRITE_TEXT_RANGE {
                startPosition: start as u32,
                length: length as u32,
            };
            unsafe {
                layout.SetFontCollection(&collection, range)?;
                layout.SetFontFamilyName(&HSTRING::from(name), range)?;
                layout.SetFontAxisValues(&[weight_axis(&style)], range)?;
            }
        }
        layout.cast()
    }

    fn try_shape(&mut self, text: &str, fonts: InFonts) -> Result<ShapedText> {
        // Even without text, one character tells of the font.
        let units: Vec<u16> = if text.is_empty() {
            vec![u16::from(b' ')]
        } else {
            text.encode_utf16().collect()
        };
        let layout = self.layout_in(text, &units, fonts, None)?;
        let runs = runs_of(&layout)?;

        let mut shaped = ShapedText {
            cap_height: self.cap_height(fonts.style)?,
            ..ShapedText::default()
        };
        let offsets = Offsets::new(text);
        for run in runs {
            let mut metrics = DWRITE_FONT_METRICS::default();
            unsafe { run.face.GetMetrics(&mut metrics) };
            let points = |units: u16| {
                f32::from(units) * run.size / f32::from(metrics.designUnitsPerEm.max(1))
            };
            shaped.ascent = shaped.ascent.max(points(metrics.ascent));
            shaped.descent = shaped.descent.max(points(metrics.descent));
            if text.is_empty() {
                break;
            }
            let font = self.font_id(&run.face, run.size)?;
            let placed = run.glyphs.iter().zip(&run.units);
            let placed = placed.map(|(&(glyph, x, y), &unit)| ShapedGlyph {
                font,
                glyph,
                x,
                y,
                at: offsets.byte(unit),
            });
            shaped.glyphs.extend(placed);
        }
        if text.is_empty() {
            shaped.carets = vec![(0, 0.0)];
            return Ok(shaped);
        }
        let mut metrics = DWRITE_TEXT_METRICS::default();
        unsafe { layout.GetMetrics(&mut metrics) }?;
        shaped.width = metrics.widthIncludingTrailingWhitespace;
        let (mut utf16, mut from) = (0, 0);
        for at in cluster::boundaries(text) {
            utf16 += text[from..at].encode_utf16().count() as u32;
            from = at;
            let (mut x, mut y) = (0.0, 0.0);
            let mut metrics = DWRITE_HIT_TEST_METRICS::default();
            unsafe { layout.HitTestTextPosition(utf16, false, &mut x, &mut y, &mut metrics) }?;
            shaped.carets.push((at, x));
        }
        Ok(shaped)
    }

    /// How far capitals reach above the baseline in the style's own font.
    fn cap_height(&mut self, style: &TextStyle) -> Result<f32> {
        let layout = self.layout(&[u16::from(b'H')], style, None)?;
        let runs = runs_of(&layout)?;
        let Some(run) = runs.first() else {
            return Ok(0.0);
        };
        let mut metrics = DWRITE_FONT_METRICS::default();
        unsafe { run.face.GetMetrics(&mut metrics) };
        Ok(f32::from(metrics.capHeight) * run.size / f32::from(metrics.designUnitsPerEm.max(1)))
    }

    fn try_breaks(&mut self, text: &str, fonts: InFonts, width: f32) -> Result<Vec<usize>> {
        let units: Vec<u16> = text.encode_utf16().collect();
        let layout = self.layout_in(text, &units, fonts, Some(width.max(1.0)))?;
        let mut count = 0;
        // Fails for want of room, but tells how much is needed.
        let _ = unsafe { layout.GetLineMetrics(None, &mut count) };
        let mut lines = vec![DWRITE_LINE_METRICS::default(); count as usize];
        unsafe { layout.GetLineMetrics(Some(&mut lines), &mut count) }?;
        let mut ends = Vec::with_capacity(lines.len());
        let mut start = 0;
        for line in lines {
            let mut left = line.length as usize;
            let rest = &text[start..];
            let taken = rest.char_indices().find(|(_, c)| {
                let over = left == 0;
                left = left.saturating_sub(c.len_utf16());
                over
            });
            start += taken.map_or(rest.len(), |(at, _)| at);
            ends.push(start);
        }
        Ok(ends)
    }

    fn try_register(&mut self, data: &[u8]) -> Result<String> {
        let factory = &self.factories.factory;
        let memory = &self.factories.memory;
        let (start, length) = (data.as_ptr().cast::<c_void>(), data.len() as u32);
        unsafe {
            let container = factory.AnalyzeContainerType(start, length);
            let file = if container == DWRITE_CONTAINER_TYPE_UNKNOWN {
                memory.CreateInMemoryFontFileReference(factory, start, length, None)?
            } else {
                let unpacked = factory.UnpackFontFile(container, start, length)?;
                let size = unpacked.GetFileSize()?;
                let (mut start, mut fragment) = (std::ptr::null_mut(), std::ptr::null_mut());
                unpacked.ReadFileFragment(&mut start, 0, size, &mut fragment)?;
                // Without an owner, it makes a copy.
                let file =
                    memory.CreateInMemoryFontFileReference(factory, start, size as u32, None);
                unpacked.ReleaseFileFragment(fragment);
                file?
            };
            let builder: IDWriteFontSetBuilder1 = factory.CreateFontSetBuilder()?.cast()?;
            builder.AddFontFile(&file)?;
            let fonts = builder.CreateFontSet()?;
            let collection = factory
                .CreateFontCollectionFromFontSet(&fonts, DWRITE_FONT_FAMILY_MODEL_TYPOGRAPHIC)?;
            let names = collection.GetFontFamily(0)?.GetFamilyNames()?;
            let (mut index, mut exists) = (0, BOOL::default());
            names.FindLocaleName(windows::core::w!("en-us"), &mut index, &mut exists)?;
            let index = if exists.as_bool() { index } else { 0 };
            let mut name = vec![0; names.GetStringLength(index)? as usize + 1];
            names.GetString(index, &mut name)?;
            let name = String::from_utf16_lossy(&name[..name.len() - 1]);
            self.families.insert(name.clone(), collection);
            self.formats.clear();
            Ok(name)
        }
    }
}

impl Fonts for SystemFonts {
    fn register(&mut self, data: &[u8]) -> std::result::Result<String, String> {
        self.try_register(data)
            .map_err(|e| format!("not a font: {e}"))
    }

    fn rasterize(&mut self, font: FontId, glyph: u16, scale: f32, shift: Point) -> Option<Bitmap> {
        let font = self.fonts.get(font.0 as usize)?;
        let size = font.size * scale;
        let factory = &self.factories.factory;
        let face: IDWriteFontFace = font.face.cast().ok()?;
        let run = OneGlyph::new(&face, glyph, size);
        let drawn = if font.colored {
            color_layers(factory, &run, shift)
                .or_else(|| Some(coverage(factory, &run.run(), shift.x, shift.y)))
        } else {
            Some(coverage(factory, &run.run(), shift.x, shift.y))
        };
        drawn?.unwrap_or_else(|e| {
            eprintln!("[lorius] glyph {glyph} is not drawn: {e}");
            None
        })
    }
}

impl Shaper for SystemFonts {
    fn shape(&mut self, text: &str, fonts: InFonts) -> ShapedText {
        self.try_shape(text, fonts).unwrap_or_else(|e| {
            eprintln!("[lorius] text is not shaped: {e}");
            ShapedText {
                carets: vec![(0, 0.0)],
                ..ShapedText::default()
            }
        })
    }

    fn breaks(&mut self, text: &str, fonts: InFonts, width: f32, limit: usize) -> Vec<usize> {
        let mut ends = self.try_breaks(text, fonts, width).unwrap_or_else(|e| {
            eprintln!("[lorius] lines are not broken: {e}");
            vec![text.len()]
        });
        ends.truncate(limit);
        ends
    }
}

/// One of the pictures the system has for buttons, `pixels` high as a font is, as coverage.
pub(crate) fn symbol(symbol: char, pixels: f32) -> Option<Bitmap> {
    let find = || -> Result<Option<Bitmap>> {
        let factories = Factories::new()?;
        let name = HSTRING::from(factories.first_installed(&SYMBOLS));
        let (mut index, mut exists) = (0, BOOL::default());
        unsafe {
            factories
                .system
                .FindFamilyName(&name, &mut index, &mut exists)?;
            if !exists.as_bool() {
                return Ok(None);
            }
            let family: IDWriteFontFamily = factories.system.GetFontFamily(index)?.cast()?;
            let font = family.GetFirstMatchingFont(
                DWRITE_FONT_WEIGHT_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                DWRITE_FONT_STYLE_NORMAL,
            )?;
            let face = font.CreateFontFace()?;
            let (code, mut glyph) = (u32::from(symbol), 0);
            face.GetGlyphIndices(&code, 1, &mut glyph)?;
            let run = OneGlyph::new(&face, glyph, pixels);
            coverage(&factories.factory, &run.run(), 0.0, 0.0)
        }
    };
    find().unwrap_or_else(|e| {
        eprintln!("[lorius] symbol {:x}: {e}", u32::from(symbol));
        None
    })
}

/// What a run of one glyph points to.
struct OneGlyph<'a> {
    face: &'a IDWriteFontFace,
    glyph: u16,
    size: f32,
    advance: f32,
    offset: DWRITE_GLYPH_OFFSET,
}

impl<'a> OneGlyph<'a> {
    fn new(face: &'a IDWriteFontFace, glyph: u16, size: f32) -> Self {
        Self {
            face,
            glyph,
            size,
            advance: 0.0,
            offset: DWRITE_GLYPH_OFFSET::default(),
        }
    }

    /// Valid for as long as `self` is.
    fn run(&self) -> DWRITE_GLYPH_RUN {
        DWRITE_GLYPH_RUN {
            // Not counted as a reference, which the run would never let go of.
            fontFace: unsafe { std::mem::transmute_copy(self.face) },
            fontEmSize: self.size,
            glyphCount: 1,
            glyphIndices: &self.glyph,
            glyphAdvances: &self.advance,
            glyphOffsets: &self.offset,
            isSideways: false.into(),
            bidiLevel: 0,
        }
    }
}

/// How much of each pixel `run` covers, with its start at (`x`, `y`); `None` when nothing.
fn coverage(
    factory: &IDWriteFactory6,
    run: &DWRITE_GLYPH_RUN,
    x: f32,
    y: f32,
) -> Result<Option<Bitmap>> {
    let factory: IDWriteFactory3 = factory.cast()?;
    let analysis = unsafe {
        factory.CreateGlyphRunAnalysis(
            run,
            None,
            DWRITE_RENDERING_MODE1_NATURAL_SYMMETRIC,
            DWRITE_MEASURING_MODE_NATURAL,
            DWRITE_GRID_FIT_MODE_DEFAULT,
            DWRITE_TEXT_ANTIALIAS_MODE_GRAYSCALE,
            x,
            y,
        )
    }?;
    let bounds: RECT = unsafe { analysis.GetAlphaTextureBounds(DWRITE_TEXTURE_ALIASED_1x1) }?;
    let (width, height) = (bounds.right - bounds.left, bounds.bottom - bounds.top);
    if width <= 0 || height <= 0 {
        return Ok(None);
    }
    let mut pixels = vec![0; width as usize * height as usize];
    unsafe { analysis.CreateAlphaTexture(DWRITE_TEXTURE_ALIASED_1x1, &bounds, &mut pixels) }?;
    Ok(Some(Bitmap {
        width: width as u32,
        height: height as u32,
        left: bounds.left as f32,
        top: bounds.top as f32,
        colored: false,
        pixels,
    }))
}

/// The layers of a glyph with colors, one over the other; `None` for one without.
fn color_layers(
    factory: &IDWriteFactory6,
    glyph: &OneGlyph,
    shift: Point,
) -> Option<Result<Option<Bitmap>>> {
    let factory2: IDWriteFactory2 = factory.cast().ok()?;
    // Fails for a glyph without colors.
    let layers = unsafe {
        factory2.TranslateColorGlyphRun(
            shift.x,
            shift.y,
            &glyph.run(),
            None,
            DWRITE_MEASURING_MODE_NATURAL,
            None,
            0,
        )
    }
    .ok()?;
    Some(flatten(factory, &layers))
}

fn flatten(
    factory: &IDWriteFactory6,
    layers: &IDWriteColorGlyphRunEnumerator,
) -> Result<Option<Bitmap>> {
    let mut drawn = Vec::new();
    while unsafe { layers.MoveNext() }?.as_bool() {
        let layer = unsafe { &*layers.GetCurrentRun()? };
        let shape = coverage(
            factory,
            &layer.glyphRun,
            layer.baselineOriginX,
            layer.baselineOriginY,
        )?;
        drawn.extend(shape.map(|shape| (shape, layer.runColor)));
    }
    let edge = |of: fn(&Bitmap) -> f32| drawn.iter().map(move |(shape, _)| of(shape));
    let left = edge(|b| b.left).fold(f32::MAX, f32::min);
    let top = edge(|b| b.top).fold(f32::MAX, f32::min);
    let right = edge(|b| b.left + b.width as f32).fold(f32::MIN, f32::max);
    let bottom = edge(|b| b.top + b.height as f32).fold(f32::MIN, f32::max);
    if drawn.is_empty() {
        return Ok(None);
    }
    let (width, height) = ((right - left) as usize, (bottom - top) as usize);
    let mut pixels = vec![[0.0f32; 4]; width * height];
    for (shape, color) in &drawn {
        let (x, y) = ((shape.left - left) as usize, (shape.top - top) as usize);
        for (row, covered) in shape.pixels.chunks_exact(shape.width as usize).enumerate() {
            let start = (y + row) * width + x;
            for (pixel, covered) in pixels[start..].iter_mut().zip(covered) {
                let alpha = f32::from(*covered) / 255.0 * color.a;
                let over = [color.r * alpha, color.g * alpha, color.b * alpha, alpha];
                *pixel = std::array::from_fn(|i| over[i] + pixel[i] * (1.0 - alpha));
            }
        }
    }
    let bytes = pixels.iter().flatten().map(|v| (v * 255.0).round() as u8);
    Ok(Some(Bitmap {
        width: width as u32,
        height: height as u32,
        left,
        top,
        colored: true,
        pixels: bytes.collect(),
    }))
}

struct Run {
    face: IDWriteFontFace,
    size: f32,
    /// Each with its place from the start of the line on its baseline, y downward.
    glyphs: Vec<(u16, f32, f32)>,
    /// For each glyph, the first UTF-16 unit of the text that it shows.
    units: Vec<usize>,
}

/// The first unit that each of `count` glyphs shows, from where each unit has its glyphs.
fn units_of(clusters: &[u16], start: usize, count: usize) -> Vec<usize> {
    let mut units = vec![None; count];
    for (unit, &glyph) in clusters.iter().enumerate() {
        if let Some(of_glyph) = units.get_mut(usize::from(glyph)) {
            of_glyph.get_or_insert(start + unit);
        }
    }
    let mut before = start;
    let filled = units.into_iter().map(|unit| {
        before = unit.unwrap_or(before);
        before
    });
    filled.collect()
}

thread_local! {
    /// Here instead of in `Collector`, as COM objects have to be fit for any thread.
    static RUNS: RefCell<Vec<Run>> = const { RefCell::new(Vec::new()) };
}

/// Takes the glyphs of a layout instead of drawing them.
#[implement(IDWriteTextRenderer)]
struct Collector;

fn runs_of(layout: &IDWriteTextLayout) -> Result<Vec<Run>> {
    let renderer: IDWriteTextRenderer = Collector.into();
    RUNS.take();
    unsafe { layout.Draw(None, &renderer, 0.0, 0.0) }?;
    Ok(RUNS.take())
}

impl IDWritePixelSnapping_Impl for Collector_Impl {
    fn IsPixelSnappingDisabled(&self, _: *const core::ffi::c_void) -> Result<BOOL> {
        Ok(true.into())
    }

    fn GetCurrentTransform(
        &self,
        _: *const core::ffi::c_void,
        transform: *mut DWRITE_MATRIX,
    ) -> Result<()> {
        unsafe {
            transform.write(DWRITE_MATRIX {
                m11: 1.0,
                m22: 1.0,
                ..DWRITE_MATRIX::default()
            });
        }
        Ok(())
    }

    fn GetPixelsPerDip(&self, _: *const core::ffi::c_void) -> Result<f32> {
        Ok(1.0)
    }
}

impl IDWriteTextRenderer_Impl for Collector_Impl {
    fn DrawGlyphRun(
        &self,
        _: *const core::ffi::c_void,
        start: f32,
        _: f32,
        _: DWRITE_MEASURING_MODE,
        run: *const DWRITE_GLYPH_RUN,
        description: *const DWRITE_GLYPH_RUN_DESCRIPTION,
        _: Ref<IUnknown>,
    ) -> Result<()> {
        let run = unsafe { &*run };
        let Some(face) = ManuallyDrop::into_inner(run.fontFace.clone()) else {
            return Ok(());
        };
        let count = run.glyphCount as usize;
        if count == 0 {
            return Ok(());
        }
        let (glyphs, advances) = unsafe {
            (
                std::slice::from_raw_parts(run.glyphIndices, count),
                std::slice::from_raw_parts(run.glyphAdvances, count),
            )
        };
        let offsets = (!run.glyphOffsets.is_null())
            .then(|| unsafe { std::slice::from_raw_parts(run.glyphOffsets, count) });
        let leftward = run.bidiLevel % 2 == 1;
        let mut pen = start;
        let mut placed = Vec::with_capacity(count);
        for i in 0..count {
            let offset = offsets.map(|offsets| offsets[i]).unwrap_or_default();
            if leftward {
                pen -= advances[i];
                placed.push((
                    glyphs[i],
                    pen - offset.advanceOffset,
                    -offset.ascenderOffset,
                ));
            } else {
                placed.push((
                    glyphs[i],
                    pen + offset.advanceOffset,
                    -offset.ascenderOffset,
                ));
                pen += advances[i];
            }
        }
        let units = match unsafe { description.as_ref() } {
            Some(of) if !of.clusterMap.is_null() => {
                let length = of.stringLength as usize;
                let clusters = unsafe { std::slice::from_raw_parts(of.clusterMap, length) };
                units_of(clusters, of.textPosition as usize, count)
            }
            _ => vec![0; count],
        };
        RUNS.with_borrow_mut(|runs| {
            runs.push(Run {
                face,
                size: run.fontEmSize,
                glyphs: placed,
                units,
            });
        });
        Ok(())
    }

    fn DrawUnderline(
        &self,
        _: *const core::ffi::c_void,
        _: f32,
        _: f32,
        _: *const DWRITE_UNDERLINE,
        _: Ref<IUnknown>,
    ) -> Result<()> {
        Ok(())
    }

    fn DrawStrikethrough(
        &self,
        _: *const core::ffi::c_void,
        _: f32,
        _: f32,
        _: *const DWRITE_STRIKETHROUGH,
        _: Ref<IUnknown>,
    ) -> Result<()> {
        Ok(())
    }

    fn DrawInlineObject(
        &self,
        _: *const core::ffi::c_void,
        _: f32,
        _: f32,
        _: Ref<IDWriteInlineObject>,
        _: BOOL,
        _: BOOL,
        _: Ref<IUnknown>,
    ) -> Result<()> {
        Ok(())
    }
}
