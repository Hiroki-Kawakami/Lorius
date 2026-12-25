/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

//! Draws the tree: each node's box, then its content, then its children.

mod painter;

use lorius_gfx::{Border, Canvas, Color, Corners, Device, Point, Rect, Shape};
pub use painter::Painter;

use crate::behavior::text_handles::HANDLE_RADIUS;
use crate::behavior::text_input::Field;
use crate::core::geometry::RectExt;
use crate::core::scroll::{SCROLLBAR_FADE, SCROLLBAR_SHOWN};
use crate::core::style::{Condition, Visual};
use crate::core::tree::{Node, NodeKind, Tree};
use crate::platform::Appearance;
use crate::text::TextSystem;

const SELECTION: Color = Color::rgb(0x3d7eff).alpha(0.35);
/// Of a placeholder, against the text.
const PLACEHOLDER: f32 = 0.45;
/// Of scrollbars, against the text.
const SCROLLBAR: f32 = 0.4;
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

/// Of text right in the title bar.
pub(crate) fn title_bar_color(tree: &Tree) -> Color {
    let title_bar = tree.nodes.iter().position(|node| {
        let kind = node.as_ref().map(|node| &node.kind);
        matches!(
            kind,
            Some(NodeKind::Flex {
                title_bar: true,
                ..
            })
        )
    });
    foreground_from(tree, title_bar.or(tree.root))
}

/// The color of text in node `from`, or without one that of the system.
fn foreground_from(tree: &Tree, from: Option<usize>) -> Color {
    let mut at = from;
    while let Some(index) = at {
        let node = tree.node(index);
        if let Some(color) = node.look.at(node.condition).foreground {
            return color;
        }
        at = node.parent;
    }
    text_color(tree.metrics.appearance)
}

/// What a node takes from those around it.
#[derive(Clone, Copy)]
struct Inherited {
    opacity: f32,
    foreground: Color,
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
        let mut painter = Painter {
            canvas,
            text: self.text,
            device: self.device,
            origin,
            opacity: 1.0,
        };
        let from = Inherited {
            opacity: 1.0,
            foreground: text_color(self.tree.metrics.appearance),
            source: Condition::NONE,
        };
        visit(self.tree, index, &mut painter, from);
        draw_handles(self.tree, index, &mut painter);
        draw_carried(self.tree, index, &mut painter);
    }
}

/// The popover node `index` is in, or the root.
fn root_of(tree: &Tree, index: usize) -> usize {
    let mut over = index;
    while let Some(parent) = tree.node(over).parent.filter(|_| !tree.is_popover(over)) {
        over = parent;
    }
    over
}

/// The line where what the pointer carries would go, and a copy of that at the pointer, over all
/// else in the window or popover `root`.
fn draw_carried(tree: &Tree, root: usize, painter: &mut Painter) {
    let Some(carried) = &tree.carried else {
        return;
    };
    let source = carried.source;
    if !tree.is_live(source) || root_of(tree, source) != root {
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
        source: Condition::NONE,
    };
    visit(tree, source, painter, from);
    painter.origin = origin;
}

/// The handles of selected text, over all else in the window or popover `root`.
fn draw_handles(tree: &Tree, root: usize, painter: &mut Painter) {
    const STEM: f32 = 2.0;
    let Some((field, handles)) = tree.handles() else {
        return;
    };
    if root_of(tree, field) != root {
        return;
    }
    let node = tree.node(field);
    let color = node.look.at(node.condition).selection;
    let fill = color.unwrap_or(SELECTION).alpha(1.0);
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
    let condition = node.look_condition(from.source);
    let visual = node.look.at(condition);
    let inherited = Inherited {
        opacity: from.opacity * visual.opacity.unwrap_or(1.0),
        foreground: visual.foreground.unwrap_or(from.foreground),
        source: if node.on.state_source {
            condition
        } else {
            from.source
        },
    };
    if inherited.opacity <= 0.0 {
        return;
    }
    painter.opacity = inherited.opacity;
    draw_box(node, &visual, painter);

    let inside = |painter: &mut Painter| {
        draw_content(tree, node, &visual, inherited.foreground, painter);
        for &child in &node.children {
            if !tree.is_popover(child) {
                visit(tree, child, painter, inherited);
            }
        }
    };
    match node.clip_shape(&visual) {
        Some((rect, radius)) => painter.clip(rect, radius, inside),
        None => inside(painter),
    }
    painter.opacity = inherited.opacity;
    if node.scrolls() {
        let color = visual.scrollbar.unwrap_or_else(|| {
            let text = inherited.foreground;
            text.alpha(text.a * SCROLLBAR)
        });
        draw_scrollbars(tree, node, color, painter);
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
        let frame = node.frame;
        let ring = Rect::new(
            frame.x - grow,
            frame.y - grow,
            frame.width + 2.0 * grow,
            frame.height + 2.0 * grow,
        );
        painter.shape(ring, &shape);
    }
}

fn draw_box(node: &Node, visual: &Visual, painter: &mut Painter) {
    let radius = visual.radius.unwrap_or_default();
    if let Some(shadow) = &visual.shadow {
        painter.shadow(node.frame, radius, shadow);
    }
    if visual.background.is_some() || visual.border.is_some() {
        let shape = Shape {
            radius,
            fill: visual.background.unwrap_or_default(),
            border: visual.border,
        };
        painter.shape(node.frame, &shape);
    }
    if let Some(shadow) = &visual.inner_shadow {
        painter.inner_shadow(node.frame, radius, shadow);
    }
}

fn draw_content(
    tree: &Tree,
    node: &Node,
    visual: &Visual,
    foreground: Color,
    painter: &mut Painter,
) {
    let view = node.frame.inset(node.padding);
    match &node.kind {
        NodeKind::Text(text) => {
            let Some(paragraph) = &text.shown else {
                return;
            };
            let line_height = node.text_style.line_height;
            for (i, line) in paragraph.lines.iter().enumerate() {
                let first = if text.trim {
                    line.cap_height
                } else {
                    line.baseline(line_height)
                };
                let start = Point {
                    x: view.x,
                    y: view.y + first + i as f32 * line_height,
                };
                painter.line(line, start, foreground);
            }
        }
        &NodeKind::Icon(icon) => painter.icon(icon, view, foreground),
        NodeKind::Canvas(draw) => {
            let origin = painter.origin;
            painter.origin = Point {
                x: origin.x + view.x,
                y: origin.y + view.y,
            };
            draw(painter, view.size());
            painter.origin = origin;
        }
        NodeKind::TextInput(field) => {
            painter.clip(view, Corners::SQUARE, |painter| {
                draw_field(tree, node, field, visual, foreground, painter);
            });
        }
        _ => {}
    }
}

/// The text of a field or its placeholder, and with the focus or its menu open its selection,
/// the line under composed text, and the caret.
fn draw_field(
    tree: &Tree,
    node: &Node,
    field: &Field,
    visual: &Visual,
    foreground: Color,
    painter: &mut Painter,
) {
    let Some(shaped) = &field.shaped else {
        return;
    };
    let view = node.frame.inset(node.padding);
    let focused = node.condition.contains(Condition::FOCUSED);
    let edit = &field.edit;
    let left = view.x - field.scroll;
    let baseline = view.y + shaped.baseline(view.height);
    let fill = |painter: &mut Painter, rect: Rect, color: Color| {
        let shape = Shape {
            fill: color.into(),
            ..Shape::default()
        };
        painter.shape(rect, &shape);
    };
    let around = |from: usize, to: usize| {
        let (start, end) = (shaped.caret_x(from), shaped.caret_x(to));
        Rect::new(
            left + start,
            baseline - shaped.ascent,
            end - start,
            shaped.ascent + shaped.descent,
        )
    };
    let selection = edit.selection();
    let selects = (focused || node.condition.contains(Condition::OPEN)) && !selection.is_empty();
    if selects {
        let color = visual.selection.unwrap_or(SELECTION);
        fill(painter, around(selection.start, selection.end), color);
    }
    if edit.text().is_empty() {
        if let Some(placeholder) = &field.placeholder_shaped {
            let color = visual
                .placeholder
                .unwrap_or(foreground.alpha(foreground.a * PLACEHOLDER));
            let start = Point {
                x: view.x,
                y: baseline,
            };
            painter.line(placeholder, start, color);
        }
    } else {
        let start = Point {
            x: left,
            y: baseline,
        };
        painter.line(shaped, start, foreground);
    }
    if let Some(marked) = edit.marked() {
        let under = Rect {
            y: baseline + 2.0,
            height: 1.0,
            ..around(marked.start, marked.end)
        };
        fill(painter, under, foreground);
    }
    if focused && !selects && tree.caret_on() {
        let caret = Rect {
            width: 1.0,
            ..around(edit.caret(), edit.caret())
        };
        fill(painter, caret, foreground);
    }
}

/// The bars of a scroller whose content runs past it, while it moves and fading out after.
fn draw_scrollbars(tree: &Tree, node: &Node, color: Color, painter: &mut Painter) {
    const THICKNESS: f32 = 6.0;
    const MARGIN: f32 = 3.0;
    const SHORTEST: f32 = 24.0;
    let Some(moved) = node.scroll.moved else {
        return;
    };
    let fading = tree
        .now
        .saturating_sub(moved)
        .saturating_sub(SCROLLBAR_SHOWN);
    let shown = 1.0 - fading.as_secs_f32() / SCROLLBAR_FADE.as_secs_f32();
    if shown <= 0.0 {
        return;
    }
    let view = node.frame;
    let (content, offset) = (node.scroll.content, node.scroll.offset);
    // Where the bar starts and how long it is, along a view of `room`.
    let bar = |room: f32, content: f32, offset: f32| {
        (content > room + 0.5).then(|| {
            let track = room - 2.0 * MARGIN;
            let length = (track * room / content).max(SHORTEST).min(track);
            let at = offset / (content - room) * (track - length);
            (MARGIN + at, length)
        })
    };
    let shape = Shape {
        radius: Corners::all(THICKNESS / 2.0),
        fill: color.alpha(color.a * shown).into(),
        border: None,
    };
    if let Some((at, length)) = bar(view.height, content.height, offset.y) {
        let x = view.x + view.width - MARGIN - THICKNESS;
        painter.shape(Rect::new(x, view.y + at, THICKNESS, length), &shape);
    }
    if let Some((at, length)) = bar(view.width, content.width, offset.x) {
        let y = view.y + view.height - MARGIN - THICKNESS;
        painter.shape(Rect::new(view.x + at, y, length, THICKNESS), &shape);
    }
}
