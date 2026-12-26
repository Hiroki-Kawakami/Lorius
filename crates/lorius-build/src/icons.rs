/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

//! Makes a font of SVG files. Each is one shape in the color of text: what it paints, in any color.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use kurbo::{
    Affine, BezPath, CubicBez, ParamCurve, ParamCurveArclen, ParamCurveDeriv, PathEl, Point, Shape,
};
use resvg::tiny_skia::{self, Pixmap, Transform};
use resvg::usvg::{self, BlendMode, FillRule, Node, Options, Paint, Tree};
use write_fonts::FontBuilder;
use write_fonts::tables::cmap::Cmap;
use write_fonts::tables::glyf::{Bbox, GlyfLocaBuilder, Glyph, SimpleGlyph};
use write_fonts::tables::head::Head;
use write_fonts::tables::hhea::Hhea;
use write_fonts::tables::hmtx::{Hmtx, LongMetric};
use write_fonts::tables::loca::LocaFormat;
use write_fonts::tables::maxp::Maxp;
use write_fonts::tables::name::{Name, NameRecord};
use write_fonts::tables::os2::Os2;
use write_fonts::tables::post::Post;
use write_fonts::types::{FWord, GlyphId, NameId, UfWord};

use crate::Result;

/// The side of the square an icon is in.
const EM: u16 = 2048;
/// How far curves may be off, in units of the font.
const ACCURACY: f64 = 0.5;
/// Characters for private use.
const FIRST: u32 = 0xe000;
const MOST: usize = 0x1900;
/// The side an icon is drawn at to see whether its shape is right, and how far it may be off on
/// average of 255 where it paints.
const CHECKED: u32 = 96;
const TOLERANCE: f64 = 6.0;

/// Code for the value of each.
pub(crate) fn values(icons: &BTreeMap<String, PathBuf>, family: &str) -> BTreeMap<String, String> {
    let value = |(name, character): (&String, u32)| {
        let icon = format!("Icon::new({family:?}, '\\u{{{character:x}}}')");
        (name.clone(), icon)
    };
    icons.keys().zip(FIRST..).map(value).collect()
}

/// The font for the icons of [`values`].
pub(crate) fn font(icons: &BTreeMap<String, PathBuf>, family: &str) -> Result<Vec<u8>> {
    if icons.len() > MOST {
        return Err(format!("icons: a font holds no more than {MOST}"));
    }
    let mut outlines = Vec::new();
    for (name, file) in icons {
        let data = std::fs::read(file).map_err(|e| format!("{}: {e}", file.display()))?;
        outlines.push(outline(&data).map_err(|e| format!("icons.{name}: {e}"))?);
    }
    build(&outlines, family).map_err(|e| format!("icons: {e}"))
}

/// The shape of an icon from its top left, on a square with sides of [`EM`].
fn outline(svg: &[u8]) -> Result<BezPath> {
    let tree = Tree::from_data(svg, &Options::default(), &usvg::Resolvers::default())
        .map_err(|e| e.to_string())?;
    let mut whole = BezPath::new();
    collect(tree.root(), &mut whole)?;
    let size = tree.size();
    let (width, height) = (f64::from(size.width()), f64::from(size.height()));
    let side = width.max(height);
    let whole = Affine::translate(((side - width) / 2.0, (side - height) / 2.0)) * whole;
    let whole = Affine::scale(f64::from(EM) / side) * whole;
    if whole.elements().is_empty() {
        return Err("it paints nothing".into());
    }
    let whole = quadratic(&whole);
    check(&tree, &whole)?;
    Ok(whole)
}

fn collect(group: &usvg::Group, whole: &mut BezPath) -> Result<()> {
    if group.opacity().get() < 1.0 || group.blend_mode() != BlendMode::Normal {
        return Err("an icon has one color: it cannot be translucent in part".into());
    }
    if group.clip_path().is_some() || group.mask().is_some() || !group.filters().is_empty() {
        return Err("clips, masks and filters cannot be made a shape".into());
    }
    for node in group.children() {
        match node {
            Node::Group(group) => collect(group, whole)?,
            Node::Path(path) if path.is_visible() => add_path(path, whole)?,
            Node::Path(_) => {}
            Node::Image(_) => return Err("an image cannot be made a shape".into()),
            Node::Text(_) => return Err("text cannot be made a shape: turn it into paths".into()),
        }
    }
    Ok(())
}

fn add_path(path: &usvg::Path, whole: &mut BezPath) -> Result<()> {
    let transform = affine(path.abs_transform());
    if let Some(fill) = path.fill() {
        check_paint(fill.paint(), fill.opacity())?;
        let all = contours(path.data());
        for contour in directed(all, fill.rule()) {
            whole.extend(transform * contour);
        }
    }
    if let Some(stroke) = path.stroke() {
        check_paint(stroke.paint(), stroke.opacity())?;
        let mut stroke = stroke.to_tiny_skia();
        let dash = stroke.dash.take();
        let dashed = match &dash {
            Some(dash) => &path.data().dash(dash, 1.0).ok_or("a dash is too short")?,
            None => path.data(),
        };
        // One by one, as the directions of what they become differ.
        for line in subpaths(dashed) {
            let scale = path.abs_transform().get_scale();
            let scale = scale.0.max(scale.1) * 64.0;
            let outline = line.stroke(&stroke, scale).ok_or("a line has no shape")?;
            let all = contours(&outline);
            let area: f64 = all.iter().map(Shape::area).sum();
            for contour in all {
                let contour = if area < 0.0 {
                    contour.reverse_subpaths()
                } else {
                    contour
                };
                whole.extend(transform * contour);
            }
        }
    }
    Ok(())
}

fn check_paint(paint: &Paint, opacity: usvg::Opacity) -> Result<()> {
    if !matches!(paint, Paint::Color(_)) {
        return Err("gradients and patterns cannot be in the color of text".into());
    }
    if opacity.get() < 1.0 {
        return Err("an icon has one color: it cannot be translucent in part".into());
    }
    Ok(())
}

fn affine(transform: Transform) -> Affine {
    let parts = [
        transform.sx,
        transform.ky,
        transform.kx,
        transform.sy,
        transform.tx,
        transform.ty,
    ];
    Affine::new(parts.map(f64::from))
}

fn subpaths(path: &tiny_skia::Path) -> Vec<tiny_skia::Path> {
    use tiny_skia::{PathBuilder, PathSegment};

    let mut all = Vec::new();
    let mut builder = PathBuilder::new();
    let mut finish = |builder: &mut PathBuilder| {
        let done = std::mem::take(builder);
        all.extend(done.finish());
    };
    for segment in path.segments() {
        match segment {
            PathSegment::MoveTo(p) => {
                finish(&mut builder);
                builder.move_to(p.x, p.y);
            }
            PathSegment::LineTo(p) => builder.line_to(p.x, p.y),
            PathSegment::QuadTo(a, p) => builder.quad_to(a.x, a.y, p.x, p.y),
            PathSegment::CubicTo(a, b, p) => builder.cubic_to(a.x, a.y, b.x, b.y, p.x, p.y),
            PathSegment::Close => builder.close(),
        }
    }
    finish(&mut builder);
    all
}

/// The closed outlines of `path`.
fn contours(path: &tiny_skia::Path) -> Vec<BezPath> {
    use tiny_skia::PathSegment;

    let point = |p: tiny_skia::Point| Point::new(p.x.into(), p.y.into());
    let mut all: Vec<BezPath> = Vec::new();
    for segment in path.segments() {
        let element = match segment {
            PathSegment::MoveTo(p) => {
                all.push(BezPath::new());
                PathEl::MoveTo(point(p))
            }
            PathSegment::LineTo(p) => PathEl::LineTo(point(p)),
            PathSegment::QuadTo(a, p) => PathEl::QuadTo(point(a), point(p)),
            PathSegment::CubicTo(a, b, p) => PathEl::CurveTo(point(a), point(b), point(p)),
            PathSegment::Close => continue,
        };
        if let Some(last) = all.last_mut() {
            last.push(element);
        }
    }
    all.retain(|contour| contour.elements().len() > 1);
    for contour in &mut all {
        contour.close_path();
    }
    all
}

/// Has every outline of `contours` go around what is painted in the same direction, and around
/// holes in the other. A font fills whatever is gone around, unlike paths that say otherwise,
/// and another direction would make a hole where two paths overlap.
fn directed(contours: Vec<BezPath>, rule: FillRule) -> Vec<BezPath> {
    let whole: BezPath = contours.iter().flat_map(BezPath::iter).collect();
    let bounds = whole.bounding_box();
    let near = bounds.width().max(bounds.height()) * 1e-4;
    let is_filled = |at: Point| {
        let winding = whole.winding(at);
        match rule {
            FillRule::NonZero => winding != 0,
            FillRule::EvenOdd => winding % 2 != 0,
        }
    };
    let flip = whole.area() < 0.0;
    let direct = |contour: BezPath| {
        let is_forward = contour.area() > 0.0;
        // Whether it is painted inside and outside of the outline, along it.
        let sides: Vec<(bool, bool)> = contour
            .segments()
            .map(|segment| {
                let segment = match segment {
                    kurbo::PathSeg::Line(line) => CubicBez::new(
                        line.p0,
                        line.p0.lerp(line.p1, 1.0 / 3.0),
                        line.p0.lerp(line.p1, 2.0 / 3.0),
                        line.p1,
                    ),
                    segment => segment.to_cubic(),
                };
                (segment, segment.arclen(near))
            })
            .filter(|(_, length)| *length > near)
            .map(|(segment, _)| {
                let along = segment.deriv().eval(0.5).to_vec2().normalize() * near;
                let left = kurbo::Vec2::new(-along.y, along.x);
                let at = segment.eval(0.5);
                let inward = if is_forward { left } else { -left };
                (is_filled(at + inward), is_filled(at - inward))
            })
            .collect();
        let all = |inside, outside| {
            !sides.is_empty() && sides.iter().all(|side| *side == (inside, outside))
        };
        let forward = if all(true, false) {
            true
        } else if all(false, true) {
            false
        } else {
            is_forward != flip
        };
        if forward == is_forward {
            contour
        } else {
            contour.reverse_subpaths()
        }
    };
    contours.into_iter().map(direct).collect()
}

fn quadratic(path: &BezPath) -> BezPath {
    let mut out = BezPath::new();
    let mut last = Point::ZERO;
    for element in path.elements() {
        match *element {
            PathEl::CurveTo(a, b, end) => {
                for (_, _, quad) in CubicBez::new(last, a, b, end).to_quads(ACCURACY) {
                    out.quad_to(quad.p1, quad.p2);
                }
            }
            other => out.push(other),
        }
        last = element.end_point().unwrap_or(last);
    }
    out
}

/// Fails if `outline`, filled as fonts are, looks unlike what `tree` paints.
fn check(tree: &Tree, outline: &BezPath) -> Result<()> {
    let make = || Pixmap::new(CHECKED, CHECKED).expect("a size");
    let mut painted = make();
    let size = tree.size();
    let side = size.width().max(size.height());
    let scale = CHECKED as f32 / side;
    let middle =
        Transform::from_translate((side - size.width()) / 2.0, (side - size.height()) / 2.0);
    let to_middle = middle.post_scale(scale, scale);
    resvg::render(tree, to_middle, &mut painted.as_mut());

    let mut builder = tiny_skia::PathBuilder::new();
    let to_pixels = f64::from(CHECKED) / f64::from(EM);
    for element in (Affine::scale(to_pixels) * outline.clone()).elements() {
        let at = |p: Point| (p.x as f32, p.y as f32);
        match *element {
            PathEl::MoveTo(p) => builder.move_to(at(p).0, at(p).1),
            PathEl::LineTo(p) => builder.line_to(at(p).0, at(p).1),
            PathEl::QuadTo(a, p) => builder.quad_to(at(a).0, at(a).1, at(p).0, at(p).1),
            PathEl::CurveTo(..) => unreachable!("curves were made quadratic"),
            PathEl::ClosePath => builder.close(),
        }
    }
    let mut filled = make();
    if let Some(path) = builder.finish() {
        filled.fill_path(
            &path,
            &tiny_skia::Paint::default(),
            tiny_skia::FillRule::Winding,
            Transform::identity(),
            None,
        );
    }
    let alphas =
        |pixmap: &Pixmap| -> Vec<u8> { pixmap.pixels().iter().map(|p| p.alpha()).collect() };
    let (painted, filled) = (alphas(&painted), alphas(&filled));
    let pairs = painted.iter().zip(&filled);
    let off: f64 = pairs.clone().map(|(a, b)| f64::from(a.abs_diff(*b))).sum();
    let some = pairs.filter(|(a, b)| **a > 0 || **b > 0).count();
    if some == 0 {
        return Err("it paints nothing within its view box".into());
    }
    if off / some as f64 > TOLERANCE {
        return Err("its paths cross so that they cannot be made one shape: unite them".into());
    }
    Ok(())
}

fn build(outlines: &[BezPath], family: &str) -> Result<Vec<u8>> {
    // From the baseline up.
    let upward = Affine::new([1.0, 0.0, 0.0, -1.0, 0.0, EM.into()]);
    let mut glyphs = GlyfLocaBuilder::new();
    let mut metrics = vec![LongMetric::new(EM, 0)];
    let mut whole: Option<Bbox> = None;
    let (mut points, mut contours) = (0, 0);
    glyphs.add_glyph(&Glyph::Empty).map_err(|e| e.to_string())?;
    for outline in outlines {
        let glyph =
            SimpleGlyph::from_bezpath(&(upward * outline.clone())).map_err(|e| format!("{e:?}"))?;
        metrics.push(LongMetric::new(EM, glyph.bbox.x_min));
        whole = Some(whole.map_or(glyph.bbox, |whole| whole.union(glyph.bbox)));
        points = points.max(glyph.contours.iter().map(|c| c.len()).sum::<usize>());
        contours = contours.max(glyph.contours.len());
        glyphs.add_glyph(&glyph).map_err(|e| e.to_string())?;
    }
    let (glyf, loca, format) = glyphs.build();
    let whole = whole.unwrap_or_default();
    let count = metrics.len() as u16;
    let head = Head {
        units_per_em: EM,
        lowest_rec_ppem: 8,
        x_min: whole.x_min,
        y_min: whole.y_min,
        x_max: whole.x_max,
        y_max: whole.y_max,
        index_to_loc_format: i16::from(format == LocaFormat::Long),
        ..Head::default()
    };
    let hhea = Hhea {
        ascender: FWord::new(EM as i16),
        advance_width_max: UfWord::new(EM),
        min_left_side_bearing: FWord::new(whole.x_min),
        min_right_side_bearing: FWord::new(EM as i16 - whole.x_max),
        x_max_extent: FWord::new(whole.x_max),
        caret_slope_rise: 1,
        number_of_h_metrics: count,
        ..Hhea::default()
    };
    let maxp = Maxp {
        num_glyphs: count,
        max_points: Some(points as u16),
        max_contours: Some(contours as u16),
        max_composite_points: Some(0),
        max_composite_contours: Some(0),
        max_zones: Some(2),
        max_twilight_points: Some(0),
        max_storage: Some(0),
        max_function_defs: Some(0),
        max_instruction_defs: Some(0),
        max_stack_elements: Some(0),
        max_size_of_instructions: Some(0),
        max_component_elements: Some(0),
        max_component_depth: Some(0),
    };
    let last = FIRST + outlines.len().saturating_sub(1) as u32;
    let os2 = Os2 {
        x_avg_char_width: EM as i16,
        us_weight_class: 400,
        us_width_class: 5,
        us_first_char_index: FIRST as u16,
        us_last_char_index: last as u16,
        s_typo_ascender: EM as i16,
        us_win_ascent: EM,
        ..Os2::default()
    };
    let named = |id: NameId, text: String| NameRecord::new(3, 1, 0x409, id, text.into());
    let compact: String = family
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .collect();
    let name = Name::new(vec![
        named(NameId::FAMILY_NAME, family.into()),
        named(NameId::SUBFAMILY_NAME, "Regular".into()),
        named(NameId::UNIQUE_ID, format!("{compact}-Regular")),
        named(NameId::FULL_NAME, family.into()),
        named(NameId::VERSION_STRING, "Version 1.000".into()),
        named(NameId::POSTSCRIPT_NAME, format!("{compact}-Regular")),
    ]);
    let characters = (FIRST..=last).filter_map(char::from_u32).zip(1..);
    let cmap = Cmap::from_mappings(characters.map(|(c, glyph)| (c, GlyphId::new(glyph))))
        .map_err(|e| e.to_string())?;
    let mut font = FontBuilder::new();
    let added = font
        .add_table(&head)
        .and_then(|font| font.add_table(&hhea))
        .and_then(|font| font.add_table(&maxp))
        .and_then(|font| font.add_table(&os2))
        .and_then(|font| font.add_table(&Hmtx::new(metrics, Vec::new())))
        .and_then(|font| font.add_table(&cmap))
        .and_then(|font| font.add_table(&loca))
        .and_then(|font| font.add_table(&glyf))
        .and_then(|font| font.add_table(&name))
        .and_then(|font| font.add_table(&Post::default()));
    added.map_err(|e| e.to_string())?;
    Ok(font.build())
}

/// The font of icons for the app or library called `name`.
pub(crate) fn family(name: &str) -> String {
    format!("{name} icons")
}

pub(crate) fn write(icons: &BTreeMap<String, PathBuf>, family: &str, to: &Path) -> Result<()> {
    let font = font(icons, family)?;
    std::fs::write(to, font).map_err(|e| format!("{}: {e}", to.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn svg(content: &str) -> Vec<u8> {
        format!(r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24">{content}</svg>"##)
            .into_bytes()
    }

    #[test]
    fn what_svg_paints_becomes_one_shape() {
        for content in [
            // Lines, some closed and in both directions, that cross.
            r##"<g fill="none" stroke="#000" stroke-width="2" stroke-linecap="round"
                stroke-linejoin="round"><path d="M4 12h16"/><path d="M12 20V4"/>
                <path d="M5 5h14v14h-14z"/><path d="M5 5v14h14v-14z"/></g>"##,
            r##"<circle cx="12" cy="12" r="9" fill="none" stroke="red" stroke-width="3"/>"##,
            r##"<path d="M2 12h20" stroke="#000" stroke-width="2" stroke-dasharray="3 2"/>"##,
            // A hole by either rule.
            r##"<path fill-rule="evenodd" d="M2 2h20v20H2zM6 6h12v12H6zM9 9h6v6H9z"/>"##,
            r##"<path d="M2 2h20v20H2zM6 6v12h12V6z"/>"##,
            // Shapes in opposite directions that overlap.
            r##"<path d="M2 2h12v12H2z"/><path d="M8 8v12h12V8z"/>"##,
            r##"<g transform="rotate(30 12 12) scale(-1 1) translate(-24 0)">
                <path d="M4 4h10v6H4z"/><circle cx="14" cy="12" r="5"/></g>"##,
        ] {
            outline(&svg(content)).unwrap_or_else(|e| panic!("{content}: {e}"));
        }
    }

    #[test]
    fn any_view_box_is_put_in_the_middle_of_a_square() {
        let wide = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="10 10 40 20">
            <path d="M10 10h40v20H10z"/></svg>"#;
        let bounds = outline(wide).unwrap().bounding_box();
        assert_eq!(bounds, kurbo::Rect::new(0.0, 512.0, 2048.0, 1536.0));
    }

    #[test]
    fn what_has_no_shape_is_refused() {
        for (content, told) in [
            ("", "it paints nothing"),
            (r#"<path d="M0 0h9v9z" opacity="0.5"/>"#, "translucent"),
            (r#"<path d="M0 0h9v9z" fill-opacity="0.5"/>"#, "translucent"),
            (
                r##"<linearGradient id="g"><stop stop-color="red"/><stop offset="1"/>
                </linearGradient><path d="M0 0h9v9z" fill="url(#g)"/>"##,
                "gradients",
            ),
            (
                r##"<clipPath id="c"><path d="M0 0h5v5z"/></clipPath>
                <path d="M0 0h9v9z" clip-path="url(#c)"/>"##,
                "clips",
            ),
            (
                r##"<path fill-rule="evenodd" d="M12 1L18 21 2 8H22L6 21z"/>"##,
                "paths cross",
            ),
        ] {
            let error = outline(&svg(content)).unwrap_err();
            assert!(error.contains(told), "{content}: {error}");
        }
    }
}
