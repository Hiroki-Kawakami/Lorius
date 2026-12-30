/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

//! Draws the tree: each node's box, then its content, then its children.

mod painter;
mod picture;
#[cfg(all(test, feature = "automation"))]
mod tests;

use std::cell::RefCell;
use std::ops::Range;

use lorius_gfx::{
    Border, Canvas, Color, Corners, Device, LayerPlace, LayerStyle, Point, Rect, Shape, Size,
};
pub use painter::Painter;
pub(crate) use picture::{Kept, Picture, Shows};
use picture::{LayerKey, Log, Over, Who};

use crate::behavior::field::Field;
use crate::behavior::text_handles::HANDLE_RADIUS;
use crate::core::animation::Drawn;
use crate::core::carry::{Carried, Source};
use crate::core::geometry::RectExt;
use crate::core::redraw::Redraw;
use crate::core::style::{Condition, Direction, Visual};
use crate::core::tree::{ImageNode, NodeKind, Picked, Tree};
use crate::platform::Appearance;
use crate::text::TextSystem;
use crate::text::content::Ink;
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
#[derive(Clone, Copy, PartialEq)]
struct Inherited {
    opacity: f32,
    foreground: Color,
    /// Behind selected text.
    selection: Color,
    /// The conditions of the nearest state source.
    source: Condition,
}

impl Inherited {
    fn outermost(tree: &Tree) -> Self {
        Self {
            opacity: 1.0,
            foreground: text_color(tree.metrics.appearance),
            selection: SELECTION,
            source: Condition::NONE,
        }
    }
}

/// What pictures of the tree are drawn with.
pub(crate) struct Drawer<'a> {
    pub(crate) tree: &'a Tree,
    pub(crate) text: &'a mut TextSystem,
    pub(crate) device: &'a Device,
}

impl Drawer<'_> {
    /// Draws node `index`, which is that of a window or popover, and what lies over it, on
    /// `canvas` moved by `origin`.
    #[cfg(feature = "automation")]
    pub(crate) fn draw(&mut self, canvas: &mut Canvas, index: usize, origin: Point) {
        let tree = self.tree;
        self.paint(canvas, None, |painter| {
            painter.origin = origin;
            visit(tree, index, painter, Inherited::outermost(tree));
            draw_over(tree, index, painter);
        });
    }

    /// Draws only node `index` with what is in it, as [`draw`](Self::draw) does.
    pub(crate) fn draw_part(&mut self, canvas: &mut Canvas, index: usize, origin: Point) {
        let tree = self.tree;
        self.paint(canvas, None, |painter| {
            painter.origin = origin;
            let parent = tree.node(index).parent;
            let from = Inherited {
                opacity: 1.0,
                foreground: foreground_from(tree, parent),
                selection: selection_from(tree, parent),
                source: Condition::NONE,
            };
            visit(tree, index, painter, from);
        });
    }

    fn paint(
        &mut self,
        canvas: &mut Canvas,
        log: Option<&mut Log>,
        draw: impl FnOnce(&mut Painter),
    ) {
        draw(&mut Painter {
            canvas,
            text: self.text,
            device: self.device,
            images: &self.tree.images,
            surroundings: self.tree.surroundings.get(),
            showing: &RefCell::default(),
            log,
            origin: Point::default(),
            opacity: 1.0,
        });
    }
}

/// What lies over all nodes of the window or popover `root` that are in their places.
fn draw_over(tree: &Tree, root: usize, painter: &mut Painter) {
    draw_lowered(tree, root, painter);
    let from = Inherited::outermost(tree);
    painter.open(Who::Handles, Redraw::NONE, from, Size::default());
    draw_handles(tree, root, painter);
    painter.close();
    draw_carried(tree, root, painter);
}

/// [`draw_over`], with what covers a window.
fn draw_rest(tree: &Tree, shows: &Shows, over: Over, painter: &mut Painter) {
    let from = Inherited::outermost(tree);
    painter.open(Who::Rest, Redraw::NONE, from, shows.size);
    if let Some(root) = shows.root {
        draw_over(tree, root, painter);
        if let Some(scrim) = tree.scrim().filter(|_| shows.is_window) {
            painter.opacity = 1.0;
            fill(painter, tree.node(root).frame, scrim);
        }
    }
    over(painter.canvas);
    painter.close();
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

/// What the pointer carries, if that is from the window or popover `root`.
fn carried_from(tree: &Tree, root: usize) -> Option<(&Carried, Source)> {
    let carried = tree.carried.as_ref()?;
    let source = carried.source?;
    let is_from = tree.is_live(source.node) && tree.root_of(source.node) == root;
    is_from.then_some((carried, source))
}

/// Has `draw` draw where node `index` is, over all else.
fn beside(tree: &Tree, index: usize, painter: &mut Painter, draw: &mut dyn FnMut(&mut Painter)) {
    match tree.transformer_of(index) {
        Some(around) => beside(tree, around, painter, &mut |painter| {
            draw_transformed(tree, around, None, painter, &mut *draw);
        }),
        None => draw(painter),
    }
}

/// Has `draw` draw what is in node `index`, which transforms that, or what lies over it when it is
/// not `inherited` from the node.
fn draw_transformed(
    tree: &Tree,
    index: usize,
    inherited: Option<Inherited>,
    painter: &mut Painter,
    draw: impl FnOnce(&mut Painter),
) {
    let node = tree.node(index);
    let Some((transform, &content)) = node.transform().zip(node.children.first()) else {
        return;
    };
    let density = transform.density();
    if density == 0.0 {
        return;
    }
    let frame = tree.node(content).frame;
    let from = Point {
        x: frame.x,
        y: frame.y,
    };
    let place = LayerPlace {
        from: Point::default(),
        to: node.mapping().point(from),
        scale: transform.scale,
        rotation: transform.rotation,
    };
    let key = inherited.map(|inherited| LayerKey {
        visual: Visual::default(),
        size: Some(frame.size()),
        inherited,
        origin: Point::default(),
        density: Some(density),
    });
    painter.transformed(from, &place, density, key, node.redraw, draw);
}

/// A copy of what the pointer carries, over all else in the window or popover `root`.
fn draw_carried(tree: &Tree, root: usize, painter: &mut Painter) {
    let Some((carried, source)) = carried_from(tree, root) else {
        return;
    };
    let by = tree.carried_by(carried, source);
    let source = source.node;
    let from = Inherited {
        opacity: CARRIED,
        foreground: foreground_from(tree, tree.node(source).parent),
        selection: selection_from(tree, tree.node(source).parent),
        source: Condition::NONE,
    };
    let around = tree.node(source).parent.map(|parent| tree.node(parent));
    let mark = around.and_then(|parent| parent.children.last());
    let mark = mark.filter(|&&mark| tree.node(mark).marks == Some(source));
    beside(tree, source, painter, &mut |painter| {
        let origin = painter.origin;
        painter.origin = Point {
            x: origin.x + by.x,
            y: origin.y + by.y,
        };
        visit(tree, source, painter, from);
        if let Some(&mark) = mark {
            visit(tree, mark, painter, from);
        }
        painter.origin = origin;
    });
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
        beside(tree, handle.node, painter, &mut |painter| {
            for (rect, radius) in [(stem, 0.0), (handle.circle(), HANDLE_RADIUS)] {
                let shape = Shape {
                    fill: fill.into(),
                    radius: Corners::all(radius),
                    ..Shape::default()
                };
                painter.shape(rect, &shape);
            }
        });
    }
}

fn visit(tree: &Tree, index: usize, painter: &mut Painter, from: Inherited) {
    let node = tree.node(index);
    if let NodeKind::Empty = node.kind {
        return;
    }
    let who = Who::Node(tree.place(index));
    if !painter.open(who, node.redraw, from, node.frame.size()) {
        draw_placed(tree, index, painter, from);
        painter.close();
    }
}

fn draw_placed(tree: &Tree, index: usize, painter: &mut Painter, from: Inherited) {
    let node = tree.node(index);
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
        let key = LayerKey {
            visual: visual.clone(),
            size: drawn.size,
            inherited,
            origin: painter.origin,
            density: None,
        };
        painter.layer(&style, key, node.redraw, |painter| {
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

    let header = tree.header_of(index);
    let items = |painter: &mut Painter| {
        for (gone, by) in tree.leaving_in(index) {
            let origin = painter.origin;
            painter.origin = Point {
                x: origin.x + by.x,
                y: origin.y + by.y,
            };
            visit(tree, gone, painter, inherited);
            painter.origin = origin;
        }
        for &child in node.children.iter().filter(|&&i| Some(i) != header) {
            if !tree.is_popover(child) && !tree.is_hidden(child) && !tree.is_lowered(child) {
                visit(tree, child, painter, inherited);
            }
        }
    };
    let children = |painter: &mut Painter| {
        match tree.below_header(index) {
            Some(below) => painter.clip(below, Corners::default(), items),
            None => items(painter),
        }
        if let Some(header) = header {
            visit(tree, header, painter, inherited);
        }
    };
    let inside = |painter: &mut Painter| {
        draw_content(tree, index, frame, visual, inherited, painter);
        if node.transform().is_some() {
            draw_transformed(tree, index, Some(inherited), painter, children);
        } else {
            children(painter);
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
            let ink = text.ink(foreground);
            painter.behind_text(lines, origin, ink);
            let selection = tree.text_selection.as_ref();
            if let Some(selected) = selection.and_then(|s| s.range_in(index)) {
                for rect in lines.selection(selected) {
                    fill(painter, rect.moved(origin), from.selection);
                }
            }
            painter.lines(lines, origin, ink);
            if let Some(key) = text.access_key.clone()
                && tree.shows_access_keys()
            {
                let color = ink.at(key.start);
                underline(lines, key, origin, color, painter);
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
            // All of it that a painter lets the function see or that shows in what it draws.
            let inherited = Inherited {
                opacity: from.opacity,
                ..Inherited::outermost(tree)
            };
            let who = Who::Content(tree.place(index));
            if !painter.open(who, node.redraw, inherited, view.size()) {
                draw(painter, view.size());
                painter.close();
                node.images.replace(painter.showing.take());
            }
            painter.origin = origin;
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
            let ink = Ink::of(&*field.placeholder, color);
            painter.behind_text(placeholder, origin, ink);
            painter.lines(placeholder, origin, ink);
        }
    } else {
        for line in lines.between(top, bottom) {
            painter.line(&line, origin, Ink::new(foreground));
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
