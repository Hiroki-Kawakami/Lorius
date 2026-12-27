/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

//! Draws the tree: each node's box, then its content, then its children.

mod painter;

use std::cell::RefCell;
use std::ops::Range;

use lorius_gfx::{Border, Canvas, Color, Corners, Device, LayerStyle, Point, Rect, Shape};
pub use painter::Painter;

use crate::behavior::field::Field;
use crate::behavior::text_handles::HANDLE_RADIUS;
use crate::core::animation::Drawn;
use crate::core::geometry::RectExt;
use crate::core::style::{Condition, Direction, Visual};
use crate::core::tree::{ImageNode, NodeKind, Picked, Tree};
use crate::platform::Appearance;
use crate::text::TextSystem;
use crate::text::lines::Lines;

const SELECTION: Color = Color::rgb(0x3d7eff).alpha(0.35);
/// Of a placeholder, against the text.
const PLACEHOLDER: f32 = 0.45;
/// Of scrollbars, against the text.
const SCROLLBAR: f32 = 0.4;
/// How far the thumb of a scrollbar goes to the color of text under the pointer.
const POINTED: f32 = 0.4;
/// The icon on the buttons of scrollbars.
const ARROW: f32 = 8.0;
/// Of the copy of what the pointer carries.
const CARRIED: f32 = 0.7;

/// What is behind the content of a window.
pub(crate) fn ground(appearance: Appearance) -> Color {
    match appearance {
        Appearance::Light => Color::rgb(0xffffff),
        Appearance::Dark => Color::rgb(0x1e1e1e),
    }
}

fn text_color(appearance: Appearance) -> Color {
    match appearance {
        Appearance::Light => Color::rgb(0x000000),
        Appearance::Dark => Color::rgb(0xffffff),
    }
}

/// Of text right in the title bar under the window buttons at the end.
pub(crate) fn title_bar_color(tree: &Tree) -> Color {
    let title_bar = tree.under_controls.filter(|&index| tree.is_live(index));
    foreground_from(tree, title_bar.or(tree.root))
}

/// The first `color` that node `from` or one around it has.
fn color_from(
    tree: &Tree,
    from: Option<usize>,
    color: impl Fn(&Visual) -> Option<Color>,
) -> Option<Color> {
    let mut at = from;
    while let Some(index) = at {
        let node = tree.node(index);
        if let Some(color) = color(&node.look.at(node.condition)) {
            return Some(color);
        }
        at = node.parent;
    }
    None
}

/// The color of text in node `from`, or without one that of the system.
pub(crate) fn foreground_from(tree: &Tree, from: Option<usize>) -> Color {
    color_from(tree, from, |visual| visual.foreground)
        .unwrap_or_else(|| text_color(tree.metrics.appearance))
}

fn selection_from(tree: &Tree, from: Option<usize>) -> Color {
    color_from(tree, from, |visual| visual.selection).unwrap_or(SELECTION)
}

/// What a node takes from those around it.
#[derive(Clone, Copy)]
struct Inherited {
    opacity: f32,
    foreground: Color,
    /// Behind selected text.
    selection: Color,
    /// The conditions of the nearest state source.
    source: Condition,
}

/// What pictures of the tree are drawn with.
pub(crate) struct Drawer<'a> {
    pub(crate) tree: &'a Tree,
    pub(crate) text: &'a mut TextSystem,
    pub(crate) device: &'a Device,
}

impl Drawer<'_> {
    /// The window without its popovers, and what the topmost dialog covers it with.
    pub(crate) fn window(&mut self, scale: f32) -> Canvas {
        let mut canvas = Canvas::new(scale);
        if let Some(root) = self.tree.root {
            self.draw(&mut canvas, root, Point::default());
            if let Some(scrim) = self.tree.scrim() {
                let shape = Shape {
                    fill: scrim.into(),
                    ..Shape::default()
                };
                canvas.shape(self.tree.node(root).frame, &shape);
            }
        }
        canvas
    }

    /// What is in popover `index`, for a picture showing what lies from `from` on.
    pub(crate) fn popover(&mut self, index: usize, from: Point, scale: f32) -> Canvas {
        let mut canvas = Canvas::new(scale);
        let origin = Point {
            x: -from.x,
            y: -from.y,
        };
        self.draw(&mut canvas, index, origin);
        canvas
    }

    pub(crate) fn draw(&mut self, canvas: &mut Canvas, index: usize, origin: Point) {
        let showing = RefCell::default();
        let mut painter = Painter {
            canvas,
            text: self.text,
            device: self.device,
            images: &self.tree.images,
            surroundings: self.tree.surroundings.get(),
            showing: &showing,
            origin,
            opacity: 1.0,
        };
        let from = Inherited {
            opacity: 1.0,
            foreground: text_color(self.tree.metrics.appearance),
            selection: SELECTION,
            source: Condition::NONE,
        };
        visit(self.tree, index, &mut painter, from);
        draw_lowered(self.tree, index, &mut painter);
        draw_handles(self.tree, index, &mut painter);
        draw_carried(self.tree, index, &mut painter);
    }
}

/// Title bars that gave way to the system, over all else in the window.
fn draw_lowered(tree: &Tree, root: usize, painter: &mut Painter) {
    if tree.root != Some(root) {
        return;
    }
    for &bar in tree.lowered.iter().filter(|&&bar| tree.is_live(bar)) {
        let parent = tree.node(bar).parent;
        let from = Inherited {
            opacity: 1.0,
            foreground: foreground_from(tree, parent),
            selection: selection_from(tree, parent),
            source: Condition::NONE,
        };
        visit(tree, bar, painter, from);
    }
}

/// The line where what the pointer carries would go, and a copy of that at the pointer, over all
/// else in the window or popover `root`.
fn draw_carried(tree: &Tree, root: usize, painter: &mut Painter) {
    let Some(carried) = &tree.carried else {
        return;
    };
    let source = carried.source;
    if !tree.is_live(source) || tree.root_of(source) != root {
        return;
    }
    if let Some((line, color)) = tree.landing_line() {
        let shape = Shape {
            fill: color.into(),
            ..Shape::default()
        };
        painter.opacity = 1.0;
        painter.shape(line, &shape);
    }
    let (frame, to, origin) = (tree.node(source).frame, carried.origin(), painter.origin);
    painter.origin = Point {
        x: origin.x + to.x - frame.x,
        y: origin.y + to.y - frame.y,
    };
    let from = Inherited {
        opacity: CARRIED,
        foreground: foreground_from(tree, tree.node(source).parent),
        selection: selection_from(tree, tree.node(source).parent),
        source: Condition::NONE,
    };
    visit(tree, source, painter, from);
    let beside = tree.node(source).parent.map(|parent| tree.node(parent));
    let mark = beside.and_then(|parent| parent.children.last());
    if let Some(&mark) = mark.filter(|&&mark| tree.node(mark).marks == Some(source)) {
        visit(tree, mark, painter, from);
    }
    painter.origin = origin;
}

/// The handles of selected text, over all else in the window or popover `root`.
fn draw_handles(tree: &Tree, root: usize, painter: &mut Painter) {
    const STEM: f32 = 2.0;
    let Some((index, handles)) = tree.handles() else {
        return;
    };
    if tree.root_of(index) != root {
        return;
    }
    let fill = selection_from(tree, Some(index)).alpha(1.0);
    for handle in handles {
        let height = handle.bottom - handle.top;
        let stem = Rect::new(handle.x - STEM / 2.0, handle.top, STEM, height);
        for (rect, radius) in [(stem, 0.0), (handle.circle(), HANDLE_RADIUS)] {
            let shape = Shape {
                fill: fill.into(),
                radius: Corners::all(radius),
                ..Shape::default()
            };
            painter.shape(rect, &shape);
        }
    }
}

fn visit(tree: &Tree, index: usize, painter: &mut Painter, from: Inherited) {
    let node = tree.node(index);
    if let NodeKind::Empty = node.kind {
        return;
    }
    let source = tree.source_of(index, from.source);
    let condition = node.look_condition(source);
    let visual = node.look.at(condition);
    // The window of a dialog moves instead.
    let moving = node.moving.as_ref().filter(|_| !tree.is_dialog(index));
    let drawn = match moving {
        Some(moving) => moving.drawn(tree.now, visual, from.foreground),
        None => Drawn::still(visual),
    };
    let visual = &drawn.visual;
    let inherited = Inherited {
        opacity: from.opacity * visual.opacity.unwrap_or(1.0),
        foreground: visual.foreground.unwrap_or(from.foreground),
        selection: visual.selection.unwrap_or(from.selection),
        source: if node.on.state_source {
            condition
        } else {
            source
        },
    };
    if inherited.opacity <= 0.0 || drawn.opacity <= 0.0 {
        return;
    }
    let origin = painter.origin;
    painter.origin = Point {
        x: origin.x + drawn.offset.x,
        y: origin.y + drawn.offset.y,
    };
    if drawn.is_layer() {
        let style = LayerStyle {
            opacity: drawn.opacity,
            scale: drawn.scale,
            rotation: drawn.rotation,
            pivot: node.frame.center(),
        };
        painter.layer(&style, |painter| {
            draw_node(tree, index, &drawn, inherited, painter);
        });
    } else {
        draw_node(tree, index, &drawn, inherited, painter);
    }
    painter.origin = origin;
}

fn draw_node(
    tree: &Tree,
    index: usize,
    drawn: &Drawn,
    inherited: Inherited,
    painter: &mut Painter,
) {
    let node = tree.node(index);
    let visual = &drawn.visual;
    let frame = drawn.size.map_or(node.frame, |size| {
        Rect::new(node.frame.x, node.frame.y, size.width, size.height)
    });
    painter.opacity = inherited.opacity;
    draw_box(frame, visual, painter);

    let inside = |painter: &mut Painter| {
        draw_content(tree, index, frame, visual, inherited, painter);
        for (gone, by) in tree.leaving_in(index) {
            let origin = painter.origin;
            painter.origin = Point {
                x: origin.x + by.x,
                y: origin.y + by.y,
            };
            visit(tree, gone, painter, inherited);
            painter.origin = origin;
        }
        for &child in &node.children {
            if !tree.is_popover(child) && !tree.is_hidden(child) && !tree.is_lowered(child) {
                visit(tree, child, painter, inherited);
            }
        }
    };
    match node.clip_shape(visual, frame) {
        Some((rect, radius)) => painter.clip(rect, radius, inside),
        None => inside(painter),
    }
    painter.opacity = inherited.opacity;
    if node.scrolls() {
        let color = visual.scrollbar.unwrap_or_else(|| {
            let text = inherited.foreground;
            text.alpha(text.a * SCROLLBAR)
        });
        let pointed = color.mix(inherited.foreground, POINTED);
        draw_scrollbars(tree, index, [color, pointed], painter);
    }
    if let Some(outline) = visual.outline {
        let grow = outline.offset + outline.width;
        let radius = visual.radius.unwrap_or_default();
        let grown = |radius: f32| if radius > 0.0 { radius + grow } else { 0.0 };
        let shape = Shape {
            radius: Corners {
                top_left: grown(radius.top_left),
                top_right: grown(radius.top_right),
                bottom_right: grown(radius.bottom_right),
                bottom_left: grown(radius.bottom_left),
            },
            border: Some(Border {
                width: outline.width,
                fill: outline.color.into(),
            }),
            ..Shape::default()
        };
        let ring = Rect::new(
            frame.x - grow,
            frame.y - grow,
            frame.width + 2.0 * grow,
            frame.height + 2.0 * grow,
        );
        painter.shape(ring, &shape);
    }
}

fn draw_box(frame: Rect, visual: &Visual, painter: &mut Painter) {
    let radius = visual.radius.unwrap_or_default();
    if let Some(shadow) = &visual.shadow {
        painter.shadow(frame, radius, shadow);
    }
    if visual.background.is_some() || visual.border.is_some() {
        let shape = Shape {
            radius,
            fill: visual.background.unwrap_or_default(),
            border: visual.border,
        };
        painter.shape(frame, &shape);
    }
    if let Some(shadow) = &visual.inner_shadow {
        painter.inner_shadow(frame, radius, shadow);
    }
}

fn fill(painter: &mut Painter, rect: Rect, color: Color) {
    let shape = Shape {
        fill: color.into(),
        ..Shape::default()
    };
    painter.shape(rect, &shape);
}

/// What is in node `index` itself, whose box is at `frame` now.
fn draw_content(
    tree: &Tree,
    index: usize,
    frame: Rect,
    visual: &Visual,
    from: Inherited,
    painter: &mut Painter,
) {
    let node = tree.node(index);
    let foreground = from.foreground;
    let view = node.frame.inset(node.padding);
    match &node.kind {
        NodeKind::Text(text) => {
            let Some((lines, origin)) = node.lines() else {
                return;
            };
            let selection = tree.text_selection.as_ref();
            if let Some(selected) = selection.and_then(|s| s.range_in(index)) {
                for rect in lines.selection(selected) {
                    fill(painter, rect.moved(origin), from.selection);
                }
            }
            for line in lines.all() {
                painter.line(&line, origin, foreground);
            }
            if let Some(key) = text.access_key.clone()
                && tree.shows_access_keys()
            {
                underline(lines, key, origin, foreground, painter);
            }
        }
        &NodeKind::Icon(icon) => painter.icon(icon, view, foreground),
        NodeKind::Image(image_node @ ImageNode { placing, .. }) => {
            let Picked { image, entry } = image_node.shown();
            let view = frame.inset(node.padding);
            if visual.border.is_some() || visual.radius.is_some() {
                let (inside, radius) = visual.inside_border(frame);
                painter.clip(inside, radius, |painter| {
                    painter.picture_of(entry, image, view, placing);
                });
            } else {
                painter.picture_of(entry, image, view, placing);
            }
            node.images.replace(painter.showing.take());
        }
        NodeKind::Surface(surface) => {
            let view = frame.inset(node.padding);
            if visual.border.is_some() || visual.radius.is_some() {
                let (inside, radius) = visual.inside_border(frame);
                painter.clip(inside, radius, |painter| painter.surface(surface, view));
            } else {
                painter.surface(surface, view);
            }
        }
        NodeKind::Canvas(draw) => {
            let origin = painter.origin;
            painter.origin = Point {
                x: origin.x + view.x,
                y: origin.y + view.y,
            };
            draw(painter, view.size());
            painter.origin = origin;
            node.images.replace(painter.showing.take());
        }
        // What scrolls is clipped already.
        NodeKind::Field(field) if field.is_area() => {
            draw_field(tree, index, field, visual, from, painter);
        }
        NodeKind::Field(field) => {
            painter.clip(view, Corners::SQUARE, |painter| {
                draw_field(tree, index, field, visual, from, painter);
            });
        }
        _ => {}
    }
}

fn underline(
    lines: &Lines,
    range: Range<usize>,
    origin: Point,
    color: Color,
    painter: &mut Painter,
) {
    for (rect, baseline) in lines.underlines(range) {
        let under = Rect {
            y: baseline + 2.0,
            height: 1.0,
            ..rect
        };
        fill(painter, under.moved(origin), color);
    }
}

/// The text of a field or its placeholder, and with the focus or its menu open its selection,
/// the line under composed text, and the caret.
fn draw_field(
    tree: &Tree,
    index: usize,
    field: &Field,
    visual: &Visual,
    from: Inherited,
    painter: &mut Painter,
) {
    let node = tree.node(index);
    let Some((lines, origin)) = node.lines() else {
        return;
    };
    let foreground = from.foreground;
    let focused = node.condition.contains(Condition::FOCUSED);
    // A menu bar has the focus meanwhile.
    let waits = tree.bar.and_then(|bar| bar.back) == Some(index);
    let edit = &field.edit;
    let (top, bottom) = (
        node.frame.y - origin.y,
        node.frame.y + node.frame.height - origin.y,
    );
    let shows = |rect: &Rect| rect.y < bottom && top < rect.y + rect.height;
    let selection = edit.selection();
    let shows_selection = focused || waits || node.condition.contains(Condition::OPEN);
    let selects = shows_selection && !selection.is_empty();
    if selects {
        let boxes = if field.is_area() {
            lines.selection(selection)
        } else {
            lines.letters(selection)
        };
        for rect in boxes.into_iter().filter(shows) {
            fill(painter, rect.moved(origin), from.selection);
        }
    }
    if edit.shown().is_empty() {
        if let Some(placeholder) = &field.placeholder_lines {
            let color = visual
                .placeholder
                .unwrap_or(foreground.alpha(foreground.a * PLACEHOLDER));
            for line in placeholder.between(top, bottom) {
                painter.line(&line, origin, color);
            }
        }
    } else {
        for line in lines.between(top, bottom) {
            painter.line(&line, origin, foreground);
        }
    }
    if let Some(marked) = edit.marked() {
        underline(lines, marked, origin, foreground, painter);
    }
    if focused && !selects && tree.caret_on() {
        let caret = Rect {
            width: 1.0,
            ..lines.caret(edit.caret())
        };
        fill(painter, caret.moved(origin), foreground);
    }
}

/// `colors` are those of a thumb, and of one under the pointer.
fn draw_scrollbars(tree: &Tree, index: usize, colors: [Color; 2], painter: &mut Painter) {
    let Some((shown, bars)) = tree.scrollbars(index) else {
        return;
    };
    let [color, pointed] = colors.map(|color| color.alpha(color.a * shown));
    let (scale, origin) = (painter.scale(), painter.origin);
    // In whole pixels, so that all bars are as thick, wherever they are.
    let whole = |middle: f32, length: f32| {
        let length = (length * scale).round().max(1.0);
        ((middle * scale - length / 2.0).round(), length)
    };
    for bar in bars.into_iter().flatten() {
        let mut thumb = bar.thumb();
        let middle = thumb.moved(origin).center();
        // Where the icons have their middle too, be that between pixels.
        let across = match bar.direction {
            Direction::Column => {
                let (left, width) = whole(middle.x, thumb.width);
                (thumb.x, thumb.width) = (left / scale - origin.x, width / scale);
                left + width / 2.0
            }
            Direction::Row => {
                let (top, height) = whole(middle.y, thumb.height);
                (thumb.y, thumb.height) = (top / scale - origin.y, height / scale);
                top + height / 2.0
            }
        };
        if let Some((places, look)) = bar.buttons().zip(tree.metrics.scroll_buttons) {
            let icons = match bar.direction {
                Direction::Column => look.down,
                Direction::Row => look.across,
            };
            for (rect, icon) in places.into_iter().zip(icons) {
                let at = rect.moved(origin).center();
                let ((x, side), (y, _)) = (whole(at.x, ARROW), whole(at.y, ARROW));
                let beside = across - side / 2.0;
                let corner = match bar.direction {
                    Direction::Column => Point { x: beside, y },
                    Direction::Row => Point { x, y: beside },
                };
                painter.icon_from(icon, side, corner, painter.faded(color));
            }
        }
        let shape = Shape {
            radius: Corners::all(thumb.width.min(thumb.height) / 2.0),
            fill: if bar.on_thumb { pointed } else { color }.into(),
            border: None,
        };
        painter.shape(thumb, &shape);
    }
}
