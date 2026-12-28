/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

//! Scrolling, for `scroll` and `collection`.

use std::rc::Rc;
use std::time::Duration;

use lorius_gfx::{Point, Rect, Size};

use crate::core::collection::Goes;
use crate::core::component::ViewCx;
use crate::core::element::{Built, Common, Element, Interaction, Kind, Widget, impl_widget};
use crate::core::geometry::{Insets, RectExt};
use crate::core::layout::{Offer, Pass};
use crate::core::safe_area::Reach;
use crate::core::scrollbar::runs_past;
use crate::core::scrolling::{ScrollPosition, ScrolledBy};
use crate::core::style::{Direction, Look};
use crate::core::tree::{NodeKind, Tree};

#[derive(Debug, Clone, Default)]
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
    /// As [`bar_room`](Self::bar_room), when a [`scroll`] was last placed.
    had_bars: Insets,
    /// What of the padding at the top is for a header.
    pub(crate) header: f32,
    /// What scrolled it since the app was last told where it is.
    pub(crate) by: Option<ScrolledBy>,
    pub(crate) told: Option<Box<ScrollPosition>>,
}

impl ScrollState {
    fn turn_to(&mut self, offset: Point) {
        if self.offset != offset {
            self.offset = offset;
            self.turns = self.turns.wrapping_add(1);
        }
    }

    pub(crate) fn turn(&mut self, now: Duration, by: ScrolledBy) {
        self.turns = self.turns.wrapping_add(1);
        self.moved = Some(now);
        self.by = Some(by);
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
pub(crate) fn reveal(at: f32, length: f32, start: f32, room: f32) -> f32 {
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
    pub(crate) fn within_content(&self, index: usize, offset: Point) -> Point {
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

    /// Moves the content of node `index` as a wheel does that turned by `delta` in the window, if
    /// it scrolls. Returns whether it moved.
    pub(crate) fn scroll_by_wheel(&mut self, index: usize, delta: Point) -> bool {
        let node = self.node(index);
        if !node.scrolls() {
            return false;
        }
        let delta = self.way_at(index, delta);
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

    /// Moves the content of scroller `index` along with something that went by `way` in the
    /// window. Returns whether it moved.
    pub(crate) fn scroll_along_with(&mut self, index: usize, way: Point) -> bool {
        self.scroll_node(index, self.way_at(index, way))
    }

    /// Moves the content of scroller `index` by `delta` for the user. Returns whether it moved.
    pub(crate) fn scroll_node(&mut self, index: usize, delta: Point) -> bool {
        self.stop_scrolling(index);
        let to = self.scrolled(index, delta);
        let now = self.now;
        let scroll = &mut self.node_mut(index).scroll;
        if to == scroll.offset {
            return false;
        }
        scroll.offset = to;
        scroll.turn(now, ScrolledBy::User);
        self.layout_dirty = true;
        true
    }
}

impl Pass<'_> {
    pub(crate) fn settle_scroll(&mut self, index: usize, content: Size, view: Rect) {
        let node = self.tree.node_mut(index);
        node.frame = view;
        node.scroll.content = content;
        if node.on.on_scroll.is_some() {
            self.tree.placed_scrollers.push(index);
        }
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
                fills_height: false,
                ..room
            },
            Direction::Row => Offer {
                width: None,
                fills_width: false,
                ..room
            },
        };
        self.measure(child, offer, Reach::default())
    }

    /// The room for the bars that the last layout left in scroll `index`, where the content may
    /// depend on it. Trying without them first would make another content each time.
    fn bars_had(&self, index: usize) -> Insets {
        if self.tree.sizes_by_width || self.tree.sizes_by_height {
            self.tree.node(index).scroll.had_bars
        } else {
            Insets::ZERO
        }
    }

    /// What scroll `index` wants without its padding, up to `room`.
    pub(crate) fn measure_scroll(&mut self, index: usize, way: Way, room: Offer) -> Size {
        let past =
            |wanted: f32, room: Option<f32>| room.is_some_and(|room| runs_past(wanted, room));
        let within = |wanted: f32, room: Option<f32>| room.map_or(wanted, |room| wanted.min(room));
        let less = |room: Option<f32>, bar: f32| room.map(|room| (room - bar).max(0.0));
        let beside = |bars: Insets| Offer {
            width: less(room.width, bars.horizontal()),
            height: less(room.height, bars.vertical()),
            ..room
        };
        let needed = |tree: &Tree, wanted: Size| match way.direction {
            Direction::Column => tree.bar_room(index, false, past(wanted.height, room.height)),
            Direction::Row => tree.bar_room(index, past(wanted.width, room.width), false),
        };
        let mut bars = self.bars_had(index);
        let mut wanted = self.scrolled_size(index, way, beside(bars));
        if bars != Insets::ZERO && needed(self.tree, wanted) != bars {
            bars = Insets::ZERO;
            wanted = self.scrolled_size(index, way, room);
        }
        if bars == Insets::ZERO {
            bars = needed(self.tree, wanted);
            if bars != Insets::ZERO {
                wanted = self.scrolled_size(index, way, beside(bars));
            }
        }
        let wanted = Size {
            width: wanted.width + bars.horizontal(),
            height: wanted.height + bars.vertical(),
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
        let had = self.bars_had(index);
        let mut tries_had = had != Insets::ZERO;
        if tries_had {
            self.tree.set_bar_room(index, had);
        }
        let (inner, size, content) = loop {
            let padding = self.tree.node(index).padding;
            let inner = view.inset(padding);
            let wanted = self.scrolled_size(index, way, Offer::filling(inner.size()));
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
            if std::mem::take(&mut tries_had) && self.tree.bars_needed(index, content) != had {
                self.tree.set_bar_room(index, Insets::ZERO);
            } else if !self.tree.make_bar_room(index, content) {
                break (inner, size, content);
            }
        };
        let scroll = &mut self.tree.node_mut(index).scroll;
        scroll.had_bars = scroll.bar_room;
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

    pub(crate) fn scroll_by(&mut self, index: usize, way: Point, by: ScrolledBy) {
        let from = self.tree.node(index).scroll.offset;
        let to = Point {
            x: from.x + way.x,
            y: from.y + way.y,
        };
        let to = self.tree.within_content(index, to);
        if to != from {
            if by == ScrolledBy::User {
                self.tree.stop_scrolling(index);
            }
            let now = self.tree.now;
            let scroll = &mut self.tree.node_mut(index).scroll;
            scroll.offset = to;
            scroll.turn(now, by);
            self.scrolled = true;
            self.place_again(index);
        }
    }

    /// Moves each scroller around node `index`, innermost first, or only that one, as little as
    /// shows it. What a popover was opened from is not around it.
    pub(crate) fn reveal(&mut self, index: usize, innermost: bool, by: ScrolledBy) {
        let mut inner = index;
        while !self.tree.is_popover(inner)
            && let Some(scroller) = self.tree.node(inner).parent
        {
            inner = scroller;
            if self.tree.node(scroller).scrolls() {
                self.scroll_to_show(scroller, index, by, |tree| {
                    let shown = tree.node(index);
                    let margin = -shown.layout.scroll_margin.unwrap_or(0.0);
                    let frame = shown.frame.inset(Insets::all(margin));
                    Some(tree.rect_for(scroller, index, frame))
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
                self.scroll_to_show(scroller, index, ScrolledBy::User, |tree| {
                    let caret = tree.field(index)?.edit.caret();
                    Some(tree.rect_for(scroller, index, tree.caret_box(index, caret)))
                });
            }
            let node = self.tree.node(scroller);
            around = node.parent.filter(|_| !self.tree.is_popover(scroller));
        }
    }

    /// Moves scroller `index` as little as shows what `frame` gives of node `inside`, which is as
    /// its own frame.
    fn scroll_to_show(
        &mut self,
        index: usize,
        inside: usize,
        by: ScrolledBy,
        frame: impl Fn(&Tree) -> Option<Rect>,
    ) {
        // Far away in a collection, what is there is measured only once it shows, and moves.
        for _ in 0..2 {
            let Some(frame) = frame(self.tree) else {
                return;
            };
            let node = self.tree.node(index);
            let view = node.frame.inset(node.padding);
            let Goes { across, down } = self.tree.goes_with(index, inside);
            let way = Point {
                x: across.map_or(0.0, |left| {
                    reveal(frame.x, frame.width, view.x + left, view.width - left)
                }),
                y: if down {
                    reveal(frame.y, frame.height, view.y, view.height)
                } else {
                    0.0
                },
            };
            self.scroll_by(index, way, by);
        }
    }
}
