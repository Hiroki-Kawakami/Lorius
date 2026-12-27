/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

//! Flex layout, as in CSS: a box offers each child what it has, the child says what it wants,
//! room left goes to `grow` children and room missing comes out of `shrink` ones.

use std::rc::Rc;

use lorius_gfx::{Rect, Size};

use crate::core::arrange::Children;
use crate::core::geometry::{Insets, RectExt};
use crate::core::safe_area::Reach;
use crate::core::scrolling::ScrolledBy;
use crate::core::style::{Align, Direction, Edges, Justify, Layout};
use crate::core::tree::{NodeKind, Tree};
use crate::text::Shaper;
use crate::text::lines::{Lines, Setting};

const ICON_TO_TEXT: f32 = 7.0 / 6.0;

/// The room a node is offered; `None` is no limit.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Offer {
    pub(crate) width: Option<f32>,
    pub(crate) height: Option<f32>,
}

impl Offer {
    pub(crate) fn within(size: Size) -> Self {
        Self {
            width: Some(size.width),
            height: Some(size.height),
        }
    }

    fn along(direction: Direction, main: Option<f32>, cross: Option<f32>) -> Self {
        match direction {
            Direction::Row => Self {
                width: main,
                height: cross,
            },
            Direction::Column => Self {
                width: cross,
                height: main,
            },
        }
    }
}

/// The sizes a node was measured at in one layout. Without them, each level of nesting would
/// double the work.
#[derive(Default)]
pub(crate) struct Measured {
    layout: u64,
    sizes: Vec<(Offer, Reach, Size)>,
}

fn clamp(value: f32, min: Option<f32>, max: Option<f32>) -> f32 {
    max.map_or(value, |max| value.min(max))
        .max(min.unwrap_or(0.0))
}

fn axes(direction: Direction, size: Size) -> (f32, f32) {
    match direction {
        Direction::Row => (size.width, size.height),
        Direction::Column => (size.height, size.width),
    }
}

fn size_of(direction: Direction, main: f32, cross: f32) -> Size {
    match direction {
        Direction::Row => Size {
            width: main,
            height: cross,
        },
        Direction::Column => Size {
            width: cross,
            height: main,
        },
    }
}

fn fixed(direction: Direction, layout: &Layout) -> (Option<f32>, Option<f32>) {
    match direction {
        Direction::Row => (layout.width, layout.height),
        Direction::Column => (layout.height, layout.width),
    }
}

/// The room for a picture of size `own` in its shape: as `layout` sets it, or else its own but
/// for the most `layout` allows.
fn image_size(own: Size, layout: &Layout, padding: Insets) -> Size {
    let inside = |side: Option<f32>, padding: f32| side.map(|side| (side - padding).max(0.0));
    let width = inside(layout.width, padding.horizontal());
    let height = inside(layout.height, padding.vertical());
    let most_width = inside(layout.max_width, padding.horizontal());
    let most_height = inside(layout.max_height, padding.vertical());
    let scale = match (width, height) {
        (Some(width), _) => width / own.width,
        (None, Some(height)) => height / own.height,
        (None, None) => 1.0,
    };
    let within = |most: Option<f32>, side: f32| most.map_or(f32::INFINITY, |most| most / side);
    let scale = scale
        .min(within(most_width, own.width))
        .min(within(most_height, own.height));
    Size {
        width: own.width * scale,
        height: own.height * scale,
    }
}

pub(crate) struct Pass<'a> {
    pub(crate) tree: &'a mut Tree,
    pub(crate) shaper: &'a mut dyn Shaper,
    /// Whether a scroller moved after it was placed.
    pub(crate) scrolled: bool,
}

impl Tree {
    pub(crate) fn lay_out(&mut self, shaper: &mut dyn Shaper) {
        self.layouts += 1;
        let size = self.metrics.size;
        let reach = Reach {
            area: self.metrics.safe_area,
            controls: self.metrics.controls,
            covered: self.metrics.covered_top,
        };
        self.lowered.clear();
        self.under_controls = None;
        let mut pass = Pass {
            tree: self,
            shaper,
            scrolled: false,
        };
        if let Some(root) = pass.tree.root {
            let frame = Rect::new(0.0, 0.0, size.width, size.height);
            pass.place(root, frame, reach);
        }
        pass.place_popovers(size);
        pass.follow_requests();
        if pass.scrolled {
            // What they go with may have moved.
            pass.place_popovers(size);
        }
        self.layout_dirty = false;
        self.paint_dirty = true;
    }
}

impl<'p> Pass<'p> {
    fn place_popovers(&mut self, window: Size) {
        for popover in self.tree.popovers() {
            self.place_popover(popover, window);
        }
    }

    /// Moves scrollers and the focus as handles and keys asked, now that everything is placed.
    fn follow_requests(&mut self) {
        let requests = std::mem::take(&mut *self.tree.requests.scroll.borrow_mut());
        for (handle, request) in requests {
            self.follow_scroll_request(handle, request);
        }
        self.go_on_scrolling();
        if let Some((collection, item)) = self.tree.focus_item.take()
            && self.tree.is_live(collection)
        {
            self.show_item(collection, item);
            if let NodeKind::Collection(node) = &self.tree.node(collection).kind
                && let Some(&(_, built)) = node.built.get(&node.key(item))
            {
                let target = self.tree.item_focus_target(built);
                self.tree.set_focus(Some(target), true);
            }
        }
        let mut caret = std::mem::take(&mut self.tree.reveal_caret);
        let reveal = self.tree.reveal.take();
        if let Some(index) = reveal.filter(|&index| self.tree.is_live(index)) {
            if self.tree.focus == Some(index) && self.tree.is_area(index) {
                caret = true;
            } else {
                self.reveal(index, false, ScrolledBy::User);
            }
        }
        if caret && let Some(index) = self.tree.focused_field() {
            self.reveal_caret(index);
        }
        for index in std::mem::take(&mut self.tree.newly_selected) {
            self.reveal(index, true, ScrolledBy::User);
        }
    }

    pub(crate) fn measure(&mut self, index: usize, offer: Offer, reach: Reach) -> Size {
        if let NodeKind::Component(_) = self.tree.node(index).kind {
            let child = self.tree.node(index).children.first().copied();
            return child.map_or_else(Size::default, |child| self.measure(child, offer, reach));
        }
        let layouts = self.tree.layouts;
        let measured = &mut self.tree.node_mut(index).measured;
        if measured.layout != layouts {
            measured.layout = layouts;
            measured.sizes.clear();
        }
        let known = measured
            .sizes
            .iter()
            .find(|(o, r, _)| *o == offer && *r == reach);
        if let Some(&(_, _, size)) = known {
            return size;
        }
        let size = self.measure_anew(index, offer, reach);
        let measured = &mut self.tree.node_mut(index).measured;
        measured.sizes.push((offer, reach, size));
        size
    }

    fn measure_anew(&mut self, index: usize, offer: Offer, reach: Reach) -> Size {
        let layout = self.tree.node(index).layout.clone();
        let (padding, inner) = self.tree.insets(index, reach);
        let offer_w = layout
            .width
            .or(offer.width)
            .map(|w| clamp(w, None, layout.max_width));
        let offer_h = layout
            .height
            .or(offer.height)
            .map(|h| clamp(h, None, layout.max_height));
        let room = Offer {
            width: offer_w.map(|w| (w - padding.horizontal()).max(0.0)),
            height: offer_h.map(|h| (h - padding.vertical()).max(0.0)),
        };
        let mut min_height = layout.min_height;
        let content = match &self.tree.node(index).kind {
            NodeKind::Text(_) => {
                let lines = self.text_lines(index, room.width);
                Size {
                    width: lines.width,
                    height: match &self.tree.node(index).kind {
                        NodeKind::Text(text) if text.trim => lines.trimmed_height(),
                        _ => lines.height,
                    },
                }
            }
            NodeKind::Icon(_) => {
                let set = |side: Option<f32>, padding: f32| side.map(|side| side - padding);
                let side = set(layout.width, padding.horizontal())
                    .or(set(layout.height, padding.vertical()))
                    .unwrap_or_else(|| {
                        (self.tree.node(index).text_style.size * ICON_TO_TEXT).round()
                    });
                Size {
                    width: side,
                    height: side,
                }
            }
            NodeKind::Image(node) => {
                let shown = node.shown();
                let own = shown.entry.size().map(|size| shown.image.points(size));
                own.map_or_else(Size::default, |own| image_size(own, &layout, padding))
            }
            NodeKind::Field(_) => self.measure_field(index, room.width),
            &NodeKind::Flex {
                direction,
                title_bar,
            } => {
                if title_bar {
                    let height = reach.area.hidden.top;
                    min_height = Some(min_height.unwrap_or(0.0).max(height));
                }
                self.measure_children(index, direction, room, inner)
            }
            NodeKind::Arranged(arrange) => {
                let arrange = Rc::clone(arrange);
                let mut children = self.arranged_children(index, inner, Rect::default());
                arrange.measure(room.width, room.height, &mut children)
            }
            &NodeKind::Scroll(way) => self.measure_scroll(index, way, room),
            &NodeKind::Transformed(transform) => {
                self.measure_transformed(index, transform, room, inner)
            }
            NodeKind::Collection(_) => Size {
                width: room.width.unwrap_or(0.0),
                height: room.height.unwrap_or(0.0),
            },
            NodeKind::Empty | NodeKind::Popover(_) => return Size::default(),
            NodeKind::Canvas(_) | NodeKind::Surface(_) | NodeKind::Component(_) => Size::default(),
        };
        let mut width = layout.width.unwrap_or(content.width + padding.horizontal());
        let mut height = layout.height.unwrap_or(content.height + padding.vertical());
        if let Some(ratio) = layout.aspect_ratio {
            (width, height) = match (layout.width, layout.height) {
                (Some(w), None) => (w, w / ratio),
                (None, Some(h)) => (h * ratio, h),
                (Some(w), Some(h)) => (w, h),
                // As large as fits what is offered.
                (None, None) => match (offer_w, offer_h) {
                    (Some(w), Some(h)) => {
                        let w = w.min(h * ratio);
                        (w, w / ratio)
                    }
                    (Some(w), None) => (w, w / ratio),
                    (None, Some(h)) => (h * ratio, h),
                    (None, None) => (height * ratio, height),
                },
            };
        }
        Size {
            width: clamp(width, layout.min_width, layout.max_width),
            height: clamp(height, min_height, layout.max_height),
        }
    }

    fn text_lines(&mut self, index: usize, width: Option<f32>) -> Rc<Lines> {
        let node = self.tree.node_mut(index);
        let style = node.text_style;
        let NodeKind::Text(text) = &mut node.kind else {
            unreachable!("text node");
        };
        let setting = Setting {
            max_lines: text.max_lines,
            ..Setting::new(&style)
        };
        // What fits as it is needs no lines of its own for each width.
        let natural = match text.laid.first() {
            Some((None, natural)) => Rc::clone(natural),
            _ => {
                let natural = Rc::new(Lines::lay(self.shaper, &text.text, &setting, None));
                text.laid.insert(0, (None, Rc::clone(&natural)));
                natural
            }
        };
        let Some(width) = width.filter(|&w| natural.width > w + 0.5) else {
            return natural;
        };
        if let Some((_, known)) = text.laid.iter().find(|(w, _)| *w == Some(width)) {
            return Rc::clone(known);
        }
        let setting = Setting {
            width: Some(width),
            ..setting
        };
        let wrapped = Rc::new(Lines::lay(self.shaper, &text.text, &setting, None));
        // Resizing asks for a new width each time.
        text.laid.truncate(4);
        text.laid.push((Some(width), Rc::clone(&wrapped)));
        wrapped
    }

    fn arranged_children<'s>(
        &'s mut self,
        index: usize,
        inner: Reach,
        content: Rect,
    ) -> Children<'s, 'p> {
        let NodeKind::Arranged(arrange) = &self.tree.node(index).kind else {
            unreachable!("arranged node");
        };
        let arrange = Rc::clone(arrange);
        let flow = self.flow_children(index);
        let count = flow.len();
        let nodes = flow
            .into_iter()
            .enumerate()
            .map(|(i, node)| (node, inner.only(arrange.reaches(i, count))))
            .collect();
        Children {
            pass: self,
            nodes,
            inner,
            content,
        }
    }

    /// The size of the children together, taking what they want, shrunk to fit.
    fn measure_children(
        &mut self,
        index: usize,
        direction: Direction,
        room: Offer,
        inner: Reach,
    ) -> Size {
        let children = self.flow_children(index);
        let reaches = self.tree.child_reaches(index, direction, &children, inner);
        let (main_room, cross_room) = match direction {
            Direction::Row => (room.width, room.height),
            Direction::Column => (room.height, room.width),
        };
        let line = Line {
            index,
            direction,
            main_room,
            cross_room,
        };
        let (mains, _) = self.main_sizes(&line, &children, &reaches, false);
        let (mut main, mut cross) = (0.0f32, 0.0f32);
        for ((&child, &reach), &wanted) in children.iter().zip(&reaches).zip(&mains) {
            let (child_main, child_cross) = self.cross_size(&line, child, reach, wanted);
            main += child_main;
            cross = cross.max(child_cross);
        }
        let gap = self.tree.node(index).layout.gap.unwrap_or(0.0);
        main += gap * children.len().saturating_sub(1) as f32;
        size_of(direction, main, cross)
    }

    /// The main sizes of children, as in CSS flex: what each wants, then room left shared by
    /// `grow` (if `grow`) and room missing taken by `shrink`, down to their minimums. Also the
    /// room left over.
    fn main_sizes(
        &mut self,
        line: &Line,
        children: &[usize],
        reaches: &[Reach],
        grow: bool,
    ) -> (Vec<f32>, f32) {
        let direction = line.direction;
        let (align, gap) = {
            let layout = &self.tree.node(line.index).layout;
            (layout.align.unwrap_or_default(), layout.gap.unwrap_or(0.0))
        };
        let mut mains = Vec::with_capacity(children.len());
        for (&child, &reach) in children.iter().zip(reaches) {
            let layout = &self.tree.node(child).layout;
            if let Some(basis) = layout.basis {
                mains.push(basis);
                continue;
            }
            // An aspect ratio takes its main size from the cross size only once that is
            // settled, which stretching does; otherwise it starts from its content.
            let stretched = layout.align_self.unwrap_or(align) == Align::Stretch;
            let cross = if layout.aspect_ratio.is_some() && !stretched {
                None
            } else {
                line.cross_room
            };
            let size = self.measure(child, Offer::along(direction, None, cross), reach);
            mains.push(axes(direction, size).0);
        }
        let Some(room) = line.main_room else {
            return (mains, 0.0);
        };
        let gaps = gap * children.len().saturating_sub(1) as f32;
        let mut free = room - mains.iter().sum::<f32>() - gaps;
        let of = |child: usize| &self.tree.node(child).layout;
        let grows: f32 = children.iter().map(|&c| of(c).grow.unwrap_or(0.0)).sum();
        if free > 0.0 && grow && grows > 0.0 {
            for (main, &child) in mains.iter_mut().zip(children) {
                *main += free * of(child).grow.unwrap_or(0.0) / grows;
            }
            free = 0.0;
        } else if free < 0.0 {
            let mut weights: Vec<f32> = children
                .iter()
                .zip(&mains)
                .map(|(&child, main)| of(child).shrink.unwrap_or(0.0) * main)
                .collect();
            // What one cannot give for its minimum, the others do.
            while free < 0.0 {
                let shrinks: f32 = weights.iter().sum();
                if shrinks <= 0.0 {
                    break;
                }
                let missing = std::mem::take(&mut free);
                for ((main, &child), weight) in mains.iter_mut().zip(children).zip(&mut weights) {
                    let min = match direction {
                        Direction::Row => of(child).min_width,
                        Direction::Column => of(child).min_height,
                    };
                    let wanted = *main + missing * *weight / shrinks;
                    *main = clamp(wanted, min, None);
                    if *main > wanted {
                        free += wanted - *main;
                        *weight = 0.0;
                    }
                }
            }
        }
        (mains, free)
    }

    /// The main and cross size of `child` once its main size is `main`. An aspect ratio that
    /// would exceed the cross room narrows the main size too.
    fn cross_size(&mut self, line: &Line, child: usize, reach: Reach, main: f32) -> (f32, f32) {
        let direction = line.direction;
        let layout = &self.tree.node(child).layout;
        let (fixed_main, fixed_cross) = fixed(direction, layout);
        if let Some(cross) = fixed_cross {
            return (main, cross);
        }
        if let Some(ratio) = layout.aspect_ratio.filter(|_| fixed_main.is_none()) {
            let to_cross = match direction {
                Direction::Row => 1.0 / ratio,
                Direction::Column => ratio,
            };
            let cross = main * to_cross;
            return match line.cross_room {
                Some(room) if cross > room => (room / to_cross, room),
                _ => (main, cross),
            };
        }
        let offer = Offer::along(direction, Some(main), line.cross_room);
        let size = self.measure(child, offer, reach);
        (main, axes(direction, size).1)
    }

    pub(crate) fn place(&mut self, index: usize, mut frame: Rect, reach: Reach) {
        let (padding, inner) = self.tree.insets(index, reach);
        if let NodeKind::Flex {
            title_bar: true, ..
        } = self.tree.node(index).kind
        {
            if reach.covered > 0.0 {
                frame.y += reach.covered;
                self.tree.lowered.push(index);
            }
            if reach.controls.trailing > 0.0 {
                self.tree.under_controls.get_or_insert(index);
            }
        }
        let node = self.tree.node_mut(index);
        node.frame = frame;
        node.padding = padding;
        node.scroll.bar_room = Insets::ZERO;
        node.scroll.header = 0.0;
        let content = frame.inset(padding);
        match &node.kind {
            NodeKind::Component(_) => {
                if let Some(&child) = node.children.first() {
                    self.place(child, frame, reach);
                    self.tree.node_mut(index).padding = padding;
                }
            }
            NodeKind::Text(_) => {
                let lines = self.text_lines(index, Some(content.width));
                if let NodeKind::Text(text) = &mut self.tree.node_mut(index).kind {
                    text.lines = Some(lines);
                }
            }
            NodeKind::Arranged(arrange) => {
                let arrange = Rc::clone(arrange);
                self.place_absolute(index, content, inner);
                let mut children = self.arranged_children(index, inner, content);
                arrange.place(content.size(), &mut children);
            }
            &NodeKind::Scroll(way) => self.place_scroll(index, way, frame),
            &NodeKind::Transformed(transform) => {
                self.place_transformed(index, transform, content, inner);
            }
            NodeKind::Collection(_) => self.place_collection(index, frame),
            NodeKind::Field(_) => self.place_field(index, content),
            &NodeKind::Flex { direction, .. } => {
                self.place_absolute(index, content, inner);
                self.place_children(index, direction, content, inner);
                self.place_mark(index);
            }
            NodeKind::Empty
            | NodeKind::Icon(_)
            | NodeKind::Image(_)
            | NodeKind::Canvas(_)
            | NodeKind::Surface(_)
            | NodeKind::Popover(_) => {}
        }
    }

    /// Places a scroller again where it is, after its offset changed.
    pub(crate) fn place_again(&mut self, index: usize) {
        let frame = self.tree.node(index).frame;
        match self.tree.node(index).kind {
            NodeKind::Scroll(way) => self.place_scroll(index, way, frame),
            NodeKind::Collection(_) => self.place_collection(index, frame),
            NodeKind::Field(_) => self.place_area(index),
            _ => {}
        }
    }

    fn place_children(&mut self, index: usize, direction: Direction, content: Rect, inner: Reach) {
        let children = self.flow_children(index);
        if children.is_empty() {
            return;
        }
        let reaches = self.tree.child_reaches(index, direction, &children, inner);
        let (content_main, content_cross) = axes(direction, content.size());
        let line = Line {
            index,
            direction,
            main_room: Some(content_main),
            cross_room: Some(content_cross),
        };
        let (align, justify, gap) = {
            let layout = &self.tree.node(index).layout;
            (
                layout.align.unwrap_or_default(),
                layout.justify.unwrap_or_default(),
                layout.gap.unwrap_or(0.0),
            )
        };
        let (mut mains, mut free) = self.main_sizes(&line, &children, &reaches, true);
        let mut crosses = Vec::with_capacity(children.len());
        for ((&child, &reach), main) in children.iter().zip(&reaches).zip(mains.iter_mut()) {
            let node = self.tree.node(child);
            let layout = &node.layout;
            let (fixed_main, fixed_cross) = fixed(direction, layout);
            let sized = fixed_cross.is_some()
                || (layout.aspect_ratio.is_some() && fixed_main.is_none())
                || self.tree.keeps_size(child);
            let align = layout.align_self.unwrap_or(align);
            let (min, max) = match direction {
                Direction::Row => (layout.min_height, layout.max_height),
                Direction::Column => (layout.min_width, layout.max_width),
            };
            let cross = if align == Align::Stretch && !sized {
                content_cross
            } else {
                let (fitted, cross) = self.cross_size(&line, child, reach, *main);
                free += *main - fitted;
                *main = fitted;
                cross.min(content_cross)
            };
            crosses.push((clamp(cross, min, max), align));
        }

        let free = free.max(0.0);
        let between = children.len() - 1;
        let (mut position, spacing) = match justify {
            Justify::Start => (0.0, gap),
            Justify::Center => (free / 2.0, gap),
            Justify::End => (free, gap),
            Justify::SpaceBetween if between > 0 => (0.0, gap + free / between as f32),
            Justify::SpaceBetween => (0.0, gap),
        };
        for (i, &child) in children.iter().enumerate() {
            let (main, (cross, align)) = (mains[i], crosses[i]);
            let offset = match align {
                Align::Start | Align::Stretch => 0.0,
                Align::Center => (content_cross - cross) / 2.0,
                Align::End => content_cross - cross,
            };
            let size = size_of(direction, main, cross);
            let (x, y) = match direction {
                Direction::Row => (position, offset),
                Direction::Column => (offset, position),
            };
            let frame = Rect::new(content.x + x, content.y + y, size.width, size.height);
            self.place(child, frame, reaches[i]);
            position += main + spacing;
        }
    }

    fn flow_children(&self, index: usize) -> Vec<usize> {
        let children = self.tree.node(index).children.iter().copied();
        children.filter(|&c| !self.tree.out_of_flow(c)).collect()
    }

    fn place_absolute(&mut self, index: usize, content: Rect, inner: Reach) {
        let children = self.tree.node(index).children.clone();
        for child in children {
            let node = self.tree.node(child);
            if let Some(edges) = node.layout.absolute.filter(|_| node.marks.is_none()) {
                self.place_within(child, edges, content, inner);
            }
        }
    }

    fn place_mark(&mut self, index: usize) {
        let Some(&mark) = self.tree.node(index).children.last() else {
            return;
        };
        let node = self.tree.node(mark);
        if let Some(marked) = node.marks {
            let all = Edges {
                left: Some(0.0),
                top: Some(0.0),
                right: Some(0.0),
                bottom: Some(0.0),
            };
            let edges = node.layout.absolute.unwrap_or(all);
            let frame = self.tree.node(marked).frame;
            self.place_within(mark, edges, frame, Reach::default());
        }
    }

    fn place_within(&mut self, child: usize, edges: Edges, content: Rect, inner: Reach) {
        let layout = &self.tree.node(child).layout;
        let (fixed_width, fixed_height) = (layout.width, layout.height);
        let reach = self.tree.absolute_reach(child, inner);
        let between = |start: Option<f32>, end: Option<f32>, room: f32| {
            start.zip(end).map(|(s, e)| (room - s - e).max(0.0))
        };
        let width = between(edges.left, edges.right, content.width).or(fixed_width);
        let height = between(edges.top, edges.bottom, content.height).or(fixed_height);
        let offer = Offer {
            width: width.or(Some(content.width)),
            height: height.or(Some(content.height)),
        };
        let wanted = self.measure(child, offer, reach);
        let width = width.unwrap_or(wanted.width);
        let height = height.unwrap_or(wanted.height);
        let at = |start: Option<f32>, end: Option<f32>, room: f32, size: f32| match (start, end) {
            (Some(start), _) => start,
            (None, Some(end)) => room - end - size,
            (None, None) => (room - size) / 2.0,
        };
        let frame = Rect::new(
            content.x + at(edges.left, edges.right, content.width, width),
            content.y + at(edges.top, edges.bottom, content.height, height),
            width,
            height,
        );
        self.place(child, frame, reach);
    }
}

/// The line the children of `index` are laid out in.
struct Line {
    index: usize,
    direction: Direction,
    main_room: Option<f32>,
    cross_room: Option<f32>,
}
