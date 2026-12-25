/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

//! Scrolling, for `scroll` and `collection`.

use std::time::Duration;

use lorius_gfx::{Point, Rect, Size};

use crate::core::component::ViewCx;
use crate::core::element::{Built, Common, Element, Interaction, Kind, Widget, impl_widget};
use crate::core::focus::{ItemHash, ScrollTarget};
use crate::core::geometry::{Insets, RectExt};
use crate::core::layout::{Offer, Pass};
use crate::core::safe_area::Reach;
use crate::core::style::{Direction, Look};
use crate::core::tree::{NodeKind, Tree};

/// How long scrollbars show after their scroller moved, before they fade out.
const SCROLLBAR_SHOWN: Duration = Duration::from_millis(1000);
const SCROLLBAR_FADE: Duration = Duration::from_millis(300);
pub(crate) const SCROLLBAR_WIDTH: f32 = 6.0;

#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct ScrollState {
    pub(crate) offset: Point,
    /// With the padding around the content.
    pub(crate) content: Size,
    /// When it last moved, which shows the scrollbars for a while.
    pub(crate) moved: Option<Duration>,
}

pub struct Scroll {
    common: Common,
    look: Look,
    interaction: Interaction,
    way: Way,
    content: Element,
}

/// How a [`scroll`] scrolls.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Way {
    pub(crate) direction: Direction,
    /// Turning the wheel across the direction scrolls too.
    pub(crate) any_wheel: bool,
    /// The content shrinks as far as it can before it scrolls.
    pub(crate) shrinks: bool,
}

impl_widget!(Scroll);

/// `content` in a box that scrolls it along `direction` where it is longer than the box; across
/// it fills the box. Where nothing sets its length, the box is as long as its content, up to
/// the room it is given. Its padding scrolls with the content and keeps clear of the safe area.
pub fn scroll(direction: Direction, content: Element) -> Box<Scroll> {
    Box::new(Scroll {
        common: Common::default(),
        look: Look::default(),
        interaction: Interaction::default(),
        way: Way {
            direction,
            any_wheel: false,
            shrinks: false,
        },
        content,
    })
}

impl Scroll {
    pub(crate) fn any_wheel(mut self: Box<Self>) -> Box<Self> {
        self.way.any_wheel = true;
        self
    }

    pub(crate) fn shrinks(mut self: Box<Self>) -> Box<Self> {
        self.way.shrinks = true;
        self
    }
}

impl Widget for Scroll {
    fn common_mut(&mut self) -> &mut Common {
        &mut self.common
    }

    fn build(self: Box<Self>, _: &mut ViewCx) -> Built {
        let kind = Kind::Scroll {
            way: self.way,
            content: self.content,
        };
        Built::spec(kind, self.look, self.interaction)
    }
}

/// How far to move a view from `start` on, `room` long, to show what is from `at` on, `length`
/// long, or its start where it is longer than the view.
fn reveal(at: f32, length: f32, start: f32, room: f32) -> f32 {
    if at < start {
        at - start
    } else if at + length > start + room {
        (at + length - start - room).min(at - start)
    } else {
        0.0
    }
}

impl Tree {
    /// `offset` kept within the content of scroller `index`, and at 0 across its direction.
    fn within_content(&self, index: usize, offset: Point) -> Point {
        let node = self.node(index);
        let (view, content) = (node.frame, node.scroll.content);
        let (x, y) = match node.kind {
            NodeKind::Scroll(way) => (
                way.direction == Direction::Row,
                way.direction == Direction::Column,
            ),
            _ => (true, true),
        };
        let within = |on: bool, at: f32, end: f32| if on { at.min(end).max(0.0) } else { 0.0 };
        Point {
            x: within(x, offset.x, content.width - view.width),
            y: within(y, offset.y, content.height - view.height),
        }
    }

    /// Moves the innermost scroller at `point` that the wheel turning by `delta` can move.
    pub(crate) fn scroll_at(&mut self, point: Point, delta: Point) {
        for index in self.path_at(point).into_iter().rev() {
            let node = self.node(index);
            if !node.scrolls() {
                continue;
            }
            let delta = match node.kind {
                NodeKind::Scroll(way) if way.any_wheel => {
                    let more = if delta.x.abs() >= delta.y.abs() {
                        delta.x
                    } else {
                        delta.y
                    };
                    Point { x: more, y: more }
                }
                _ => delta,
            };
            if self.scroll_node(index, delta) {
                return;
            }
        }
    }

    /// The offset of scroller `index` once its content moved by `delta`, as far as that goes.
    pub(crate) fn scrolled(&self, index: usize, delta: Point) -> Point {
        let from = self.node(index).scroll.offset;
        let to = Point {
            x: from.x - delta.x,
            y: from.y - delta.y,
        };
        self.within_content(index, to)
    }

    /// Moves the content of scroller `index` by `delta`. Returns whether it moved.
    pub(crate) fn scroll_node(&mut self, index: usize, delta: Point) -> bool {
        let to = self.scrolled(index, delta);
        let now = self.now;
        let scroll = &mut self.node_mut(index).scroll;
        if to == scroll.offset {
            return false;
        }
        scroll.offset = to;
        scroll.moved = Some(now);
        self.layout_dirty = true;
        true
    }

    /// Whether a scrollbar looks different from the last time this was asked.
    pub(crate) fn fade_scrollbars(&mut self) -> bool {
        let mut changed = false;
        for node in self.nodes.iter_mut().flatten() {
            if let Some(at) = node.scroll.moved {
                let since = self.now.saturating_sub(at);
                changed |= since > SCROLLBAR_SHOWN;
                if since >= SCROLLBAR_SHOWN + SCROLLBAR_FADE {
                    node.scroll.moved = None;
                }
            }
        }
        changed
    }

    /// The bars of node `index`, down and across, with how much of them shows: while it moves,
    /// and fading out after.
    pub(crate) fn scrollbars(&self, index: usize) -> Option<(f32, [Option<Rect>; 2])> {
        const MARGIN: f32 = 3.0;
        const SHORTEST: f32 = 24.0;
        let node = self.node(index);
        let since = self.now.saturating_sub(node.scroll.moved?);
        let fading = since.saturating_sub(SCROLLBAR_SHOWN);
        let shown = 1.0 - fading.as_secs_f32() / SCROLLBAR_FADE.as_secs_f32();
        if shown <= 0.0 {
            return None;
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
        let down = bar(view.height, content.height, offset.y).map(|(at, length)| {
            let x = view.x + view.width - MARGIN - SCROLLBAR_WIDTH;
            Rect::new(x, view.y + at, SCROLLBAR_WIDTH, length)
        });
        let across = bar(view.width, content.width, offset.x).map(|(at, length)| {
            let y = view.y + view.height - MARGIN - SCROLLBAR_WIDTH;
            Rect::new(view.x + at, y, length, SCROLLBAR_WIDTH)
        });
        Some((shown, [down, across]))
    }
}

impl Pass<'_> {
    pub(crate) fn settle_scroll(&mut self, index: usize, content: Size, view: Rect) {
        let node = self.tree.node_mut(index);
        node.frame = view;
        node.scroll.content = content;
        let offset = self
            .tree
            .within_content(index, self.tree.node(index).scroll.offset);
        self.tree.node_mut(index).scroll.offset = offset;
    }

    /// What the content of scroll `index` wants without its padding, unbounded along its
    /// direction unless it shrinks.
    pub(crate) fn scrolled_size(&mut self, index: usize, way: Way, room: Offer) -> Size {
        let Some(&child) = self.tree.node(index).children.first() else {
            return Size::default();
        };
        let offer = match way.direction {
            _ if way.shrinks => room,
            Direction::Column => Offer {
                height: None,
                ..room
            },
            Direction::Row => Offer {
                width: None,
                ..room
            },
        };
        self.measure(child, offer, Reach::default())
    }

    pub(crate) fn place_scroll(&mut self, index: usize, way: Way, view: Rect) {
        let Some(&child) = self.tree.node(index).children.first() else {
            return;
        };
        let padding = self.tree.node(index).padding;
        let inner = view.inset(padding);
        let wanted = self.scrolled_size(index, way, Offer::within(inner.size()));
        let size = match way.direction {
            Direction::Column => Size {
                width: inner.width,
                height: wanted.height.max(inner.height),
            },
            Direction::Row => Size {
                width: wanted.width.max(inner.width),
                height: inner.height,
            },
        };
        let content = Size {
            width: size.width + padding.horizontal(),
            height: size.height + padding.vertical(),
        };
        self.settle_scroll(index, content, view);
        let offset = self.tree.node(index).scroll.offset;
        let frame = Rect::new(
            inner.x - offset.x,
            inner.y - offset.y,
            size.width,
            size.height,
        );
        self.place(child, frame, Reach::default());
    }

    fn scroll_by(&mut self, index: usize, by: Point) {
        let from = self.tree.node(index).scroll.offset;
        let to = Point {
            x: from.x + by.x,
            y: from.y + by.y,
        };
        let to = self.tree.within_content(index, to);
        if to != from {
            let now = self.tree.now;
            let scroll = &mut self.tree.node_mut(index).scroll;
            scroll.offset = to;
            scroll.moved = Some(now);
            self.scrolled = true;
            self.place_again(index);
        }
    }

    /// Moves scroller `index` to `target` within the content it was just laid out with.
    pub(crate) fn scroll_to(&mut self, index: usize, target: ScrollTarget) {
        let node = self.tree.node(index);
        if !node.scrolls() {
            return;
        }
        let from = node.scroll.offset;
        let by = match target {
            ScrollTarget::Start => Point {
                x: -from.x,
                y: -from.y,
            },
            ScrollTarget::End => Point {
                x: node.scroll.content.width,
                y: node.scroll.content.height,
            },
            ScrollTarget::Index(_) | ScrollTarget::Key(_) => {
                let NodeKind::Collection(collection) = &node.kind else {
                    return;
                };
                let item = match target {
                    ScrollTarget::Key(ItemHash(key)) => collection.position(key),
                    ScrollTarget::Index(item) => Some(item),
                    _ => None,
                };
                let Some(frame) = item.and_then(|item| collection.layout.frame_of(item)) else {
                    return;
                };
                // Clear of the padding, which the safe area is part of.
                let room = node.frame.inset(node.padding);
                Point {
                    x: reveal(frame.x, frame.width, from.x, room.width),
                    y: reveal(frame.y, frame.height, from.y, room.height),
                }
            }
        };
        self.scroll_by(index, by);
    }

    /// Moves each scroller around node `index`, innermost first, or only that one, as little as
    /// shows it. What a popover was opened from is not around it.
    pub(crate) fn reveal(&mut self, index: usize, innermost: bool) {
        let mut inner = index;
        while !self.tree.is_popover(inner)
            && let Some(scroller) = self.tree.node(inner).parent
        {
            inner = scroller;
            if self.tree.node(scroller).scrolls() {
                let shown = self.tree.node(index);
                let margin = -shown.layout.scroll_margin.unwrap_or(0.0);
                let frame = shown.frame.inset(Insets::all(margin));
                self.scroll_to_show(scroller, frame);
                if innermost {
                    return;
                }
            }
        }
    }

    /// Moves field `index` and each scroller around it as little as shows the line of its caret.
    pub(crate) fn reveal_caret(&mut self, index: usize) {
        let mut around = Some(index);
        while let Some(scroller) = around {
            if self.tree.node(scroller).scrolls()
                && let Some(field) = self.tree.field(index)
            {
                let caret = self.tree.caret_box(index, field.edit.caret());
                self.scroll_to_show(scroller, caret);
            }
            let node = self.tree.node(scroller);
            around = node.parent.filter(|_| !self.tree.is_popover(scroller));
        }
    }

    /// Moves scroller `index` as little as shows `frame`, which is in the window.
    fn scroll_to_show(&mut self, index: usize, frame: Rect) {
        let node = self.tree.node(index);
        let view = node.frame.inset(node.padding);
        let by = Point {
            x: reveal(frame.x, frame.width, view.x, view.width),
            y: reveal(frame.y, frame.height, view.y, view.height),
        };
        self.scroll_by(index, by);
    }
}
