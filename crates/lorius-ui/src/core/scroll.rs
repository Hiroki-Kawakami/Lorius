/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

//! Scrolling, for `scroll` and `collection`.

use std::rc::Rc;
use std::time::Duration;

use lorius_gfx::{Point, Rect, Size};

use crate::core::component::ViewCx;
use crate::core::element::{Built, Common, Element, Interaction, Kind, Widget, impl_widget};
use crate::core::focus::{ItemHash, ScrollTarget};
use crate::core::geometry::{Insets, RectExt};
use crate::core::layout::{Offer, Pass};
use crate::core::safe_area::Reach;
use crate::core::scrollbar::runs_past;
use crate::core::style::{Direction, Look};
use crate::core::tree::{NodeKind, Tree};

#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct ScrollState {
    pub(crate) offset: Point,
    /// How often it was scrolled. Keeping what shows in place does not count.
    pub(crate) turns: u32,
    /// How far the offset went in all to keep what shows in place.
    pub(crate) shift: Point,
    /// With the padding around the content.
    pub(crate) content: Size,
    /// When something last had its bars show, which they do for a while.
    pub(crate) moved: Option<Duration>,
    /// What of the padding is for the bars.
    pub(crate) bar_room: Insets,
}

impl ScrollState {
    fn turn_to(&mut self, offset: Point) {
        if self.offset != offset {
            self.offset = offset;
            self.turns = self.turns.wrapping_add(1);
        }
    }
}

#[derive(Clone)]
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
pub fn scroll(direction: Direction, content: Element) -> Rc<Scroll> {
    Rc::new(Scroll {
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
    pub(crate) fn any_wheel(mut self: Rc<Self>) -> Rc<Self> {
        Rc::make_mut(&mut self).way.any_wheel = true;
        self
    }

    pub(crate) fn shrinks(mut self: Rc<Self>) -> Rc<Self> {
        Rc::make_mut(&mut self).way.shrinks = true;
        self
    }
}

impl Widget for Scroll {
    fn common(&self) -> &Common {
        &self.common
    }

    fn common_mut(&mut self) -> &mut Common {
        &mut self.common
    }

    fn build(&self, _: &mut ViewCx) -> Built {
        let kind = Kind::Scroll {
            way: self.way,
            content: Rc::clone(&self.content),
        };
        Built::spec(kind, self.look.clone(), self.interaction.clone())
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

    /// Moves the content of node `index` as a wheel does, if it scrolls. Returns whether it moved.
    pub(crate) fn scroll_by_wheel(&mut self, index: usize, delta: Point) -> bool {
        let node = self.node(index);
        if !node.scrolls() {
            return false;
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
        self.scroll_node(index, delta)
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
        scroll.turn_to(to);
        scroll.moved = Some(now);
        self.layout_dirty = true;
        true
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
        self.tree.node_mut(index).scroll.turn_to(offset);
    }

    /// What the content of scroll `index` wants without its padding, unbounded along its
    /// direction unless it shrinks.
    fn scrolled_size(&mut self, index: usize, way: Way, room: Offer) -> Size {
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

    /// What scroll `index` wants without its padding, up to `room`.
    pub(crate) fn measure_scroll(&mut self, index: usize, way: Way, room: Offer) -> Size {
        let past =
            |wanted: f32, room: Option<f32>| room.is_some_and(|room| runs_past(wanted, room));
        let within = |wanted: f32, room: Option<f32>| room.map_or(wanted, |room| wanted.min(room));
        let wanted = self.scrolled_size(index, way, room);
        let bars = match way.direction {
            Direction::Column => self
                .tree
                .bar_room(index, false, past(wanted.height, room.height)),
            Direction::Row => self
                .tree
                .bar_room(index, past(wanted.width, room.width), false),
        };
        let wanted = if bars == Insets::ZERO {
            wanted
        } else {
            let less = |room: Option<f32>, bar: f32| room.map(|room| (room - bar).max(0.0));
            let beside = Offer {
                width: less(room.width, bars.horizontal()),
                height: less(room.height, bars.vertical()),
            };
            let wanted = self.scrolled_size(index, way, beside);
            Size {
                width: wanted.width + bars.horizontal(),
                height: wanted.height + bars.vertical(),
            }
        };
        match way.direction {
            Direction::Column => Size {
                height: within(wanted.height, room.height),
                ..wanted
            },
            Direction::Row => Size {
                width: within(wanted.width, room.width),
                ..wanted
            },
        }
    }

    pub(crate) fn place_scroll(&mut self, index: usize, way: Way, view: Rect) {
        let Some(&child) = self.tree.node(index).children.first() else {
            return;
        };
        let (inner, size, content) = loop {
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
            if !self.tree.make_bar_room(index, content) {
                break (inner, size, content);
            }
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
            scroll.turn_to(to);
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
                // Clear of the padding, which the safe area is part of.
                let room = node.frame.inset(node.padding);
                let now = self.tree.now;
                let node = self.tree.node_mut(index);
                let NodeKind::Collection(collection) = &mut node.kind else {
                    return;
                };
                let item = match target {
                    ScrollTarget::Key(ItemHash(key)) => collection.position(key),
                    ScrollTarget::Index(item) => Some(item),
                    _ => None,
                };
                let Some(item) = item else {
                    return;
                };
                if collection.aim_at(item, from) {
                    node.scroll.moved = Some(now);
                    node.scroll.turns = node.scroll.turns.wrapping_add(1);
                    self.scrolled = true;
                    self.place_again(index);
                    return;
                }
                let Some(frame) = collection.layout.frame_of(item) else {
                    return;
                };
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
                self.scroll_to_show(scroller, |tree| {
                    let shown = tree.node(index);
                    let margin = -shown.layout.scroll_margin.unwrap_or(0.0);
                    Some(shown.frame.inset(Insets::all(margin)))
                });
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
            if self.tree.node(scroller).scrolls() {
                self.scroll_to_show(scroller, |tree| {
                    let caret = tree.field(index)?.edit.caret();
                    Some(tree.caret_box(index, caret))
                });
            }
            let node = self.tree.node(scroller);
            around = node.parent.filter(|_| !self.tree.is_popover(scroller));
        }
    }

    /// Moves scroller `index` as little as shows what `frame` gives, which is in the window.
    fn scroll_to_show(&mut self, index: usize, frame: impl Fn(&Tree) -> Option<Rect>) {
        // Far away in a collection, what is there is measured only once it shows, and moves.
        for _ in 0..2 {
            let Some(frame) = frame(self.tree) else {
                return;
            };
            let node = self.tree.node(index);
            let view = node.frame.inset(node.padding);
            let by = Point {
                x: reveal(frame.x, frame.width, view.x, view.width),
                y: reveal(frame.y, frame.height, view.y, view.height),
            };
            self.scroll_by(index, by);
        }
    }
}
