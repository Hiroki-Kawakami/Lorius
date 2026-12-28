/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

//! Flex layout, as in CSS: a box offers each child what it has, the child says what it wants,
//! room left goes to `grow` children and room missing comes out of `shrink` ones.

use std::ops::Range;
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
    /// Whether the node will be as wide as `width` and not only at most.
    pub(crate) fills_width: bool,
    /// Whether it will be as high as `height`.
    pub(crate) fills_height: bool,
}

impl Offer {
    pub(crate) const UNLIMITED: Self = Self {
        width: None,
        height: None,
        fills_width: false,
        fills_height: false,
    };

    pub(crate) fn within(size: Size) -> Self {
        Self {
            width: Some(size.width),
            height: Some(size.height),
            ..Self::UNLIMITED
        }
    }

    pub(crate) fn filling(size: Size) -> Self {
        Self {
            fills_width: true,
            fills_height: true,
            ..Self::within(size)
        }
    }

    fn along(direction: Direction, main: Option<f32>, cross: Option<f32>) -> Self {
        match direction {
            Direction::Row => Self {
                width: main,
                height: cross,
                ..Self::UNLIMITED
            },
            Direction::Column => Self {
                width: cross,
                height: main,
                ..Self::UNLIMITED
            },
        }
    }
}

/// The sizes a node was measured at in one layout. Without them, each level of nesting would
/// double the work.
#[derive(Default)]
pub(crate) struct Measured {
    layout: u64,
    sizes: Vec<(Offer, Reach, Answer)>,
    /// How far below its top the first line of text has its baseline, at each size asked for.
    baselines: Vec<(Size, Reach, Option<f32>)>,
}

impl Measured {
    /// That of layout number `layout`.
    fn of(&mut self, layout: u64) -> &mut Self {
        if self.layout != layout {
            self.layout = layout;
            self.sizes.clear();
            self.baselines.clear();
        }
        self
    }
}

#[derive(Clone, Copy)]
struct Answer {
    size: Size,
    /// The height may be another once the width is settled.
    is_open: bool,
}

pub(crate) fn clamp(value: f32, min: Option<f32>, max: Option<f32>) -> f32 {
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

/// Where a child laid out as `child` goes across a line of `direction` in a box laid out as
/// `layout`.
pub(crate) fn align_across(direction: Direction, layout: &Layout, child: &Layout) -> Align {
    let (own, given) = match direction {
        Direction::Row => (child.align_self_y, layout.align_y),
        Direction::Column => (child.align_self_x, layout.align_x),
    };
    own.or(given).unwrap_or_default()
}

/// How far from the start of `room` something of `size` is. Baselines come on top.
pub(crate) fn aligned(align: Align, room: f32, size: f32) -> f32 {
    match align {
        Align::Start | Align::Stretch | Align::Baseline => 0.0,
        Align::Center => (room - size) / 2.0,
        Align::End => room - size,
    }
}

/// How large a line is across, for all of its children.
#[derive(Clone, Copy, Default)]
pub(crate) struct Across {
    largest: f32,
    /// How far down the baseline is that children share, and how far they go on below it.
    pub(crate) above: f32,
    below: f32,
}

impl Across {
    /// Takes in a child of `size`, with the baseline it shares, if it does, `above` below its top.
    pub(crate) fn add(&mut self, size: f32, above: Option<f32>) {
        if let Some(above) = above {
            self.above = self.above.max(above);
            self.below = self.below.max(size - above);
        } else {
            self.largest = self.largest.max(size);
        }
    }

    pub(crate) fn size(&self) -> f32 {
        self.largest.max(self.above + self.below)
    }
}

/// The room between children in a line of `direction`, and between lines.
fn gaps(direction: Direction, layout: &Layout) -> (f32, f32) {
    let (x, y) = (layout.gap_x.unwrap_or(0.0), layout.gap_y.unwrap_or(0.0));
    match direction {
        Direction::Row => (x, y),
        Direction::Column => (y, x),
    }
}

/// A child in a line that takes some of the room left.
pub(crate) struct Growing {
    pub(crate) at: usize,
    pub(crate) base: f32,
    pub(crate) weight: f32,
    pub(crate) limits: (Option<f32>, Option<f32>),
}

impl Growing {
    fn within_limits(&self, main: f32) -> f32 {
        clamp(main, self.limits.0, self.limits.1)
    }
}

/// Makes those that are `growing` fill `room` with the others in `mains`, and returns what is
/// left of it. What one cannot take for its limits, the others do.
pub(crate) fn share(room: f32, mut growing: Vec<Growing>, mains: &mut [f32]) -> f32 {
    while !growing.is_empty() {
        let (mut taken, mut weights) = (mains.iter().sum::<f32>(), 0.0);
        for one in &growing {
            taken += one.base - mains[one.at];
            weights += one.weight;
        }
        let left = (room - taken).max(0.0);
        let shared = |one: &Growing| one.base + left * one.weight / weights;
        let past = |one: &Growing| one.within_limits(shared(one)) - shared(one);
        let off: f32 = growing.iter().map(past).sum();
        for one in &growing {
            mains[one.at] = one.within_limits(shared(one));
        }
        if off == 0.0 {
            return 0.0;
        }
        let count = growing.len();
        // Those at the other limit may leave it once these are settled.
        growing.retain(|one| past(one) == 0.0 || (past(one) > 0.0) != (off > 0.0));
        if growing.len() == count {
            break;
        }
    }
    room - mains.iter().sum::<f32>()
}

/// Takes the room that is missing, which `free` is below zero by, out of `mains` by `weights`,
/// each down to its `least`, and returns what is still missing. What one cannot give, the others
/// do.
pub(crate) fn give(
    mut free: f32,
    mut weights: Vec<f32>,
    least: impl Fn(usize) -> Option<f32>,
    mains: &mut [f32],
) -> f32 {
    while free < 0.0 {
        let all: f32 = weights.iter().sum();
        if all <= 0.0 {
            break;
        }
        let missing = std::mem::take(&mut free);
        for (at, (main, weight)) in mains.iter_mut().zip(&mut weights).enumerate() {
            let wanted = *main + missing * *weight / all;
            *main = clamp(wanted, least(at), None);
            if *main > wanted {
                free += wanted - *main;
                *weight = 0.0;
            }
        }
    }
    free
}

/// The room for what is of size `own` in its shape: as `layout` sets it, or else its own but
/// for the most `layout` allows.
pub(crate) fn in_shape(own: Size, layout: &Layout, padding: Insets) -> Size {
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
    /// Whether anything measured since this was last cleared has a height that is open.
    is_open: bool,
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
            is_open: false,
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
        let mut offer = offer;
        // Where nothing depends on it, the same would be measured twice, for either.
        offer.fills_height &= self.tree.sizes_by_height;
        let layouts = self.tree.layouts;
        let measured = self.tree.node_mut(index).measured.of(layouts);
        let known = measured
            .sizes
            .iter()
            .find(|(o, r, _)| *o == offer && *r == reach);
        if let Some(&(_, _, answer)) = known {
            self.is_open |= answer.is_open;
            return answer.size;
        }
        let around = std::mem::take(&mut self.is_open);
        let size = self.measure_anew(index, offer, reach);
        let node = self.tree.node_mut(index);
        let is_open = self.is_open && !offer.fills_width && node.layout.width.is_none();
        node.measured
            .sizes
            .push((offer, reach, Answer { size, is_open }));
        self.is_open = around | is_open;
        size
    }

    /// How high node `index`, which is measured with `offer`, is once it is `width` wide.
    pub(crate) fn height_at(
        &mut self,
        index: usize,
        width: f32,
        offer: Offer,
        reach: Reach,
    ) -> f32 {
        let around = std::mem::take(&mut self.is_open);
        let mut height = self.measure(index, offer, reach).height;
        if self.is_open {
            let settled = Offer {
                width: Some(width),
                fills_width: true,
                ..offer
            };
            height = self.measure(index, settled, reach).height;
        }
        self.is_open = around;
        height
    }

    /// As [`measure`](Self::measure), for what will be as wide as it wants to be.
    pub(crate) fn measure_alone(&mut self, index: usize, offer: Offer, reach: Reach) -> Size {
        let around = self.is_open;
        let width = self.measure(index, offer, reach).width;
        self.is_open = around;
        Size {
            width,
            height: self.height_at(index, width, offer, reach),
        }
    }

    /// Says that what is measured may have another height once its width is settled.
    pub(crate) fn leave_open(&mut self) {
        self.is_open = true;
    }

    /// How far below the top of node `index`, once it is of `size`, the first line of text in it
    /// has its baseline.
    pub(crate) fn baseline(&mut self, index: usize, size: Size, reach: Reach) -> Option<f32> {
        let layouts = self.tree.layouts;
        let measured = self.tree.node_mut(index).measured.of(layouts);
        let known = measured.baselines.iter();
        if let Some(&(.., known)) = known.clone().find(|(s, r, _)| *s == size && *r == reach) {
            return known;
        }
        let around = self.is_open;
        let baseline = self.find_baseline(index, size, reach);
        self.is_open = around;
        let measured = &mut self.tree.node_mut(index).measured;
        measured.baselines.push((size, reach, baseline));
        baseline
    }

    fn find_baseline(&mut self, index: usize, size: Size, reach: Reach) -> Option<f32> {
        let (padding, inner) = self.tree.insets(index, reach);
        let content = Rect::new(0.0, 0.0, size.width, size.height).inset(padding);
        let frames = match &self.tree.node(index).kind {
            NodeKind::Component(_) => {
                let child = self.tree.node(index).children.first().copied()?;
                return self.baseline(child, size, reach);
            }
            NodeKind::Text(text) => {
                let trims = text.trim;
                let lines = self.text_lines(index, Some(content.width));
                let above = if trims { lines.above_capitals() } else { 0.0 };
                return Some(content.y + lines.first_baseline() - above);
            }
            NodeKind::Field(_) => {
                return Some(content.y + self.field_baseline(index, content.size()));
            }
            &NodeKind::Flex {
                direction, wraps, ..
            } => self.child_frames(index, direction, wraps, content, inner),
            NodeKind::Arranged(arrange, _) => {
                let arrange = Rc::clone(arrange);
                let mut children = self.arranged_children(index, inner, content);
                children.frames = Some(Vec::new());
                arrange.place(content.size(), &mut children);
                children.frames.take().unwrap_or_default()
            }
            NodeKind::Sized(_) => {
                let child = self.sized_content(index, content)?;
                vec![(child, content, inner)]
            }
            _ => return None,
        };
        frames.into_iter().find_map(|(child, frame, reach)| {
            let baseline = self.baseline(child, frame.size(), reach)?;
            Some(frame.y + baseline)
        })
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
            fills_width: offer.fills_width || layout.width.is_some(),
            fills_height: offer.fills_height || layout.height.is_some(),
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
                own.map_or_else(Size::default, |own| in_shape(own, &layout, padding))
            }
            NodeKind::Field(_) => self.measure_field(index, room.width),
            &NodeKind::Flex {
                direction,
                wraps,
                title_bar,
            } => {
                if title_bar {
                    let height = reach.area.hidden.top;
                    min_height = Some(min_height.unwrap_or(0.0).max(height));
                }
                self.measure_children(index, direction, wraps, room, inner)
            }
            NodeKind::Arranged(arrange, _) => {
                let arrange = Rc::clone(arrange);
                let mut children = self.arranged_children(index, inner, Rect::default());
                children.fills_width = room.fills_width;
                children.fills_height = room.fills_height;
                arrange.measure(room.width, room.height, &mut children)
            }
            &NodeKind::Scroll(way) => self.measure_scroll(index, way, room),
            NodeKind::Transformed(node) if node.fits() => {
                self.measure_fitted(index, room, &layout, padding)
            }
            NodeKind::Transformed(node) => {
                self.measure_transformed(index, node.asked(), room, inner)
            }
            NodeKind::Sized(_) => self.measure_sized(index, room, &layout, padding, inner),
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
                let natural = Rc::new(Lines::of(self.shaper, &*text.text, &setting));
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
        let wrapped = Rc::new(Lines::of(self.shaper, &*text.text, &setting));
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
        let NodeKind::Arranged(arrange, _) = &self.tree.node(index).kind else {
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
            index,
            nodes,
            inner,
            content,
            fills_width: true,
            fills_height: true,
            frames: None,
        }
    }

    /// The size of the children together, taking what they want, shrunk to fit. In a row that
    /// fills its room, the height is with the room left shared.
    fn measure_children(
        &mut self,
        index: usize,
        direction: Direction,
        wraps: bool,
        room: Offer,
        inner: Reach,
    ) -> Size {
        let children = self.flow_children(index);
        let reaches = self
            .tree
            .child_reaches(index, direction, wraps, &children, inner);
        let (main_room, cross_room) = match direction {
            Direction::Row => (room.width, room.height),
            Direction::Column => (room.height, room.width),
        };
        let line = Line {
            index,
            direction,
            wraps,
            main_room,
            cross_room,
            fills_across: !wraps
                && match direction {
                    Direction::Row => room.fills_height,
                    Direction::Column => room.fills_width,
                },
        };
        let grow = direction == Direction::Row && room.fills_width;
        let (gap, between) = gaps(direction, &self.tree.node(index).layout);
        let mut wanted = self.wanted_sizes(&line, &children, &reaches);
        let runs = self.runs(&line, &wanted);
        let (mut main, mut cross) = (0.0f32, between * runs.len().saturating_sub(1) as f32);
        for run in runs {
            let (children, reaches) = (&children[run.clone()], &reaches[run.clone()]);
            let mains = &mut wanted[run];
            let free = self.fit(&line, children, mains, grow);
            let grows = |&child: &usize| self.tree.node(child).layout.grow.unwrap_or(0.0) > 0.0;
            if direction == Direction::Row && !grow && free > 0.0 && children.iter().any(grows) {
                self.is_open = true;
            }
            let mut length = gap * children.len().saturating_sub(1) as f32;
            let mut across = Across::default();
            for ((&child, &reach), &wanted) in children.iter().zip(reaches).zip(&*mains) {
                let (child_main, child_cross) = self.cross_size(&line, child, reach, wanted);
                length += child_main;
                let above = self.above_baseline(&line, child, reach, child_main, child_cross);
                across.add(child_cross, above);
            }
            main = main.max(length);
            cross += across.size();
        }
        size_of(direction, main, cross)
    }

    /// Which children are in a line together: those that fit as large as they want to be, or all
    /// where it does not wrap.
    fn runs(&self, line: &Line, wanted: &[f32]) -> Vec<Range<usize>> {
        let whole = 0..wanted.len();
        let Some(room) = line.main_room.filter(|_| line.wraps) else {
            return vec![whole];
        };
        let (gap, _) = gaps(line.direction, &self.tree.node(line.index).layout);
        let mut runs = Vec::new();
        let (mut start, mut length) = (0, 0.0);
        for (at, wanted) in wanted.iter().enumerate() {
            let with = length + gap + wanted;
            // Offered the length it was measured at, sums of it may be off by a little.
            if at > start && with > room + 0.01 {
                runs.push(start..at);
                (start, length) = (at, *wanted);
            } else {
                length = if at > start { with } else { *wanted };
            }
        }
        runs.push(start..whole.end);
        runs
    }

    /// How far below its top `child` has the baseline that it is aligned by, if it is.
    fn above_baseline(
        &mut self,
        line: &Line,
        child: usize,
        reach: Reach,
        main: f32,
        cross: f32,
    ) -> Option<f32> {
        let around = &self.tree.node(line.index).layout;
        let align = align_across(line.direction, around, &self.tree.node(child).layout);
        if line.direction != Direction::Row || align != Align::Baseline {
            return None;
        }
        let size = size_of(line.direction, main, cross);
        Some(self.baseline(child, size, reach).unwrap_or(cross))
    }

    fn wanted_sizes(&mut self, line: &Line, children: &[usize], reaches: &[Reach]) -> Vec<f32> {
        let direction = line.direction;
        let mut mains = Vec::with_capacity(children.len());
        for (&child, &reach) in children.iter().zip(reaches) {
            let layout = &self.tree.node(child).layout;
            if let Some(basis) = layout.basis {
                mains.push(basis);
                continue;
            }
            // An aspect ratio takes its main size from the cross size only once that is
            // settled, which stretching does; otherwise it starts from its content.
            let align = align_across(direction, &self.tree.node(line.index).layout, layout);
            let stretched = align == Align::Stretch && !line.wraps;
            let cross = if layout.aspect_ratio.is_some() && !stretched {
                None
            } else {
                line.cross_room
            };
            let fills = self.stretches_across(line, child);
            let offer = Offer {
                fills_width: direction == Direction::Column && fills,
                fills_height: direction == Direction::Row && fills,
                ..Offer::along(direction, None, cross)
            };
            mains.push(if direction == Direction::Column && !stretched {
                self.measure_alone(child, offer, reach).height
            } else {
                axes(direction, self.measure(child, offer, reach)).0
            });
        }
        for (main, &child) in mains.iter_mut().zip(children) {
            let (min, max) = self.main_limits(line, child);
            *main = clamp(*main, min, max);
        }
        mains
    }

    fn main_limits(&self, line: &Line, child: usize) -> (Option<f32>, Option<f32>) {
        let layout = &self.tree.node(child).layout;
        match line.direction {
            Direction::Row => (layout.min_width, layout.max_width),
            Direction::Column => (layout.min_height, layout.max_height),
        }
    }

    /// Fits `mains`, what `children` want, into one line, as in CSS flex: room left is shared by
    /// `grow` (if `grow`) and room missing taken by `shrink`, within their limits. Returns the
    /// room left over.
    fn fit(&self, line: &Line, children: &[usize], mains: &mut [f32], grow: bool) -> f32 {
        let Some(room) = line.main_room else {
            return 0.0;
        };
        let of = |child: usize| &self.tree.node(child).layout;
        let (gap, _) = gaps(line.direction, of(line.index));
        let gaps = gap * children.len().saturating_sub(1) as f32;
        let free = room - mains.iter().sum::<f32>() - gaps;
        if free > 0.0 && grow {
            let growing = children.iter().enumerate().filter_map(|(at, &child)| {
                let weight = of(child).grow.filter(|&weight| weight > 0.0)?;
                Some(Growing {
                    at,
                    base: of(child).basis.unwrap_or(mains[at]),
                    weight,
                    limits: self.main_limits(line, child),
                })
            });
            let growing: Vec<Growing> = growing.collect();
            if !growing.is_empty() {
                return share(room - gaps, growing, mains);
            }
        } else if free < 0.0 {
            let weights = children.iter().zip(&*mains);
            let weights = weights.map(|(&child, main)| of(child).shrink.unwrap_or(0.0) * main);
            let least = |at: usize| self.main_limits(line, children[at]).0;
            return give(free, weights.collect(), least, mains);
        }
        free
    }

    /// Whether `child` is as large across as `line`, and that as its room.
    fn stretches_across(&self, line: &Line, child: usize) -> bool {
        let layout = &self.tree.node(child).layout;
        let align = align_across(line.direction, &self.tree.node(line.index).layout, layout);
        line.fills_across && align == Align::Stretch && layout.aspect_ratio.is_none()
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
        let fills = self.stretches_across(line, child);
        let offer = Offer {
            fills_width: direction == Direction::Row || fills,
            fills_height: direction == Direction::Column || fills,
            ..Offer::along(direction, Some(main), line.cross_room)
        };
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
            NodeKind::Arranged(arrange, _) => {
                let arrange = Rc::clone(arrange);
                self.place_absolute(index, content, inner);
                let mut children = self.arranged_children(index, inner, content);
                arrange.place(content.size(), &mut children);
            }
            &NodeKind::Scroll(way) => self.place_scroll(index, way, frame),
            NodeKind::Transformed(node) if node.fits() => self.place_fitted(index, content),
            NodeKind::Transformed(node) => {
                let asked = node.asked();
                self.place_transformed(index, asked, content, inner);
            }
            NodeKind::Sized(_) => self.place_sized(index, content, inner),
            NodeKind::Collection(_) => self.place_collection(index, frame),
            NodeKind::Field(_) => self.place_field(index, content),
            &NodeKind::Flex {
                direction, wraps, ..
            } => {
                self.place_absolute(index, content, inner);
                for (child, frame, reach) in
                    self.child_frames(index, direction, wraps, content, inner)
                {
                    self.place(child, frame, reach);
                }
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

    /// Where the children in the flow of `index` go when its content is in `content`.
    fn child_frames(
        &mut self,
        index: usize,
        direction: Direction,
        wraps: bool,
        content: Rect,
        inner: Reach,
    ) -> Vec<(usize, Rect, Reach)> {
        let children = self.flow_children(index);
        let mut frames = Vec::with_capacity(children.len());
        if children.is_empty() {
            return frames;
        }
        let reaches = self
            .tree
            .child_reaches(index, direction, wraps, &children, inner);
        let (content_main, content_cross) = axes(direction, content.size());
        let line = Line {
            index,
            direction,
            wraps,
            main_room: Some(content_main),
            cross_room: Some(content_cross),
            fills_across: !wraps,
        };
        let (_, between) = gaps(direction, &self.tree.node(index).layout);
        let mut wanted = self.wanted_sizes(&line, &children, &reaches);
        let mut start = 0.0;
        for run in self.runs(&line, &wanted) {
            let (children, reaches) = (&children[run.clone()], &reaches[run.clone()]);
            let mains = &mut wanted[run];
            let at = match direction {
                Direction::Row => (content.x, content.y + start),
                Direction::Column => (content.x + start, content.y),
            };
            start += self.run_frames(&line, children, reaches, mains, at, &mut frames) + between;
        }
        frames
    }

    /// Adds to `frames` where the children of one line go, which starts at `at` and of which
    /// `mains` are the sizes they want. Returns the size of the line across.
    fn run_frames(
        &mut self,
        line: &Line,
        children: &[usize],
        reaches: &[Reach],
        mains: &mut [f32],
        at: (f32, f32),
        frames: &mut Vec<(usize, Rect, Reach)>,
    ) -> f32 {
        let direction = line.direction;
        let content_cross = line.cross_room.unwrap_or(0.0);
        let mut free = self.fit(line, children, mains, true);
        let mut crosses = Vec::with_capacity(children.len());
        let mut across = Across::default();
        for ((&child, &reach), main) in children.iter().zip(reaches).zip(mains.iter_mut()) {
            let node = self.tree.node(child);
            let layout = &node.layout;
            let (fixed_main, fixed_cross) = fixed(direction, layout);
            let sized = fixed_cross.is_some()
                || (layout.aspect_ratio.is_some() && fixed_main.is_none())
                || self.tree.keeps_size(child);
            let align = align_across(direction, &self.tree.node(line.index).layout, layout);
            let stretches = align == Align::Stretch && !sized;
            let (min, max) = match direction {
                Direction::Row => (layout.min_height, layout.max_height),
                Direction::Column => (layout.min_width, layout.max_width),
            };
            let cross = if stretches && !line.wraps {
                content_cross
            } else {
                let (fitted, cross) = self.cross_size(line, child, reach, *main);
                free += *main - fitted;
                *main = fitted;
                cross.min(content_cross)
            };
            let cross = clamp(cross, min, max);
            let above = self.above_baseline(line, child, reach, *main, cross);
            across.add(cross, above);
            crosses.push((cross, align, above, stretches.then_some((min, max))));
        }
        let line_cross = if line.wraps {
            across.size()
        } else {
            content_cross
        };

        let (justify, gap) = {
            let layout = &self.tree.node(line.index).layout;
            (
                layout.justify.unwrap_or_default(),
                gaps(direction, layout).0,
            )
        };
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
            let (main, (cross, align, above, stretches)) = (mains[i], crosses[i]);
            let cross = stretches.map_or(cross, |(min, max)| clamp(line_cross, min, max));
            let offset = above.map_or_else(
                || aligned(align, line_cross, cross),
                |above| across.above - above,
            );
            let size = size_of(direction, main, cross);
            let (x, y) = match direction {
                Direction::Row => (position, offset),
                Direction::Column => (offset, position),
            };
            let frame = Rect::new(at.0 + x, at.1 + y, size.width, size.height);
            frames.push((child, frame, reaches[i]));
            position += main + spacing;
        }
        line_cross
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
            fills_width: width.is_some(),
            fills_height: height.is_some(),
        };
        let wanted = self.measure_alone(child, offer, reach);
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
    /// Whether there are others for what has no room in it.
    wraps: bool,
    main_room: Option<f32>,
    cross_room: Option<f32>,
    /// Whether the line is as large across as the room.
    fills_across: bool,
}
