/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

//! Telling the app where scrollers are, and moving them to where it asks.

use std::hash::Hash;
use std::ops::Range;

use lorius_gfx::{Point, Rect, Size};

use crate::core::animation::{Motion, Run};
use crate::core::collection::{CollectionNode, Stays};
use crate::core::element::{ScrollHandler, hash_of};
use crate::core::focus::NodeHandle;
use crate::core::geometry::RectExt;
use crate::core::layout::Pass;
use crate::core::scroll::reveal;
use crate::core::tree::{NodeKind, Tree};

/// How many times what shows at once an animated way is at most. What is before that is
/// skipped, as it would pass too fast to see.
const LONGEST: f32 = 3.0;

#[derive(Debug, Clone, Copy, PartialEq)]
enum Goal {
    Start,
    End,
    Offset(Point),
    By(Point),
    Index(usize),
    /// By the hash of it.
    Key(u64),
    Place(ScrollPlace),
}

/// Where in the view [`ScrollTarget::align`] puts an item. One longer than the view shows from
/// its start.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScrollAlign {
    Start,
    Center,
    End,
}

/// Where [`NodeHandle::scroll_to`] moves a scroller, as far as its content goes.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ScrollTarget {
    goal: Goal,
    align: Option<ScrollAlign>,
    motion: Motion,
}

impl ScrollTarget {
    const fn new(goal: Goal) -> Self {
        Self {
            goal,
            align: None,
            motion: Motion::NONE,
        }
    }

    pub const fn start() -> Self {
        Self::new(Goal::Start)
    }

    pub const fn end() -> Self {
        Self::new(Goal::End)
    }

    /// So that `x` and `y` of the content are before the view. In a fitted collection, how far
    /// that is depends on what was measured.
    pub const fn offset(x: f32, y: f32) -> Self {
        Self::new(Goal::Offset(Point { x, y }))
    }

    /// To what is `x` further right and `y` further down.
    pub const fn by(x: f32, y: f32) -> Self {
        Self::new(Goal::By(Point { x, y }))
    }

    /// A collection's item, moving as little as shows it unless [aligned](Self::align).
    pub const fn index(index: usize) -> Self {
        Self::new(Goal::Index(index))
    }

    /// The item of a collection with `key`, if it has one; see [`index`](Self::index).
    pub fn key(key: impl Hash) -> Self {
        Self::new(Goal::Key(hash_of(key)))
    }

    /// Back to where a scroller was.
    pub const fn place(place: ScrollPlace) -> Self {
        Self::new(Goal::Place(place))
    }

    /// Puts an item there in the view even if it shows already.
    pub const fn align(self, align: ScrollAlign) -> Self {
        Self {
            align: Some(align),
            ..self
        }
    }

    /// Moves there bit by bit, until the user scrolls. Of a long way, only the end shows.
    pub const fn animate(self, motion: Motion) -> Self {
        Self { motion, ..self }
    }
}

pub(crate) enum ScrollRequest {
    To(ScrollTarget),
    /// Shows the node itself, in what is around it.
    Reveal,
}

/// Where a scroller was, for [`ScrollTarget::place`] to go back to. A collection finds the item
/// that was first in view again, also when others came before it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ScrollPlace {
    offset: Point,
    is_at_end: bool,
    /// The key of the first item in view and how far after the start of the view it was.
    item: Option<(u64, Point)>,
}

/// What moved a scroller last.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScrolledBy {
    /// The user, also by what came to have the focus or to be selected and is to show.
    User,
    /// A [`NodeHandle`].
    App,
    /// Nothing scrolled it: it showed for the first time, or its size or its content changed.
    Layout,
}

/// Where a scroller is, given to [`on_scroll`](crate::InteractExt::on_scroll).
#[derive(Debug, Clone, PartialEq)]
pub struct ScrollPosition {
    offset: Point,
    content: Size,
    view: Size,
    items: Range<usize>,
    place: ScrollPlace,
    by: ScrolledBy,
}

impl ScrollPosition {
    /// How much of the content is before the view.
    pub fn offset(&self) -> Point {
        self.offset
    }

    /// The size of the content with its padding. In a fitted collection it is about right.
    pub fn content(&self) -> Size {
        self.content
    }

    /// The size of the box that shows the content.
    pub fn view(&self) -> Size {
        self.view
    }

    /// The indices of the items of a collection that show, if only in part.
    pub fn items(&self) -> Range<usize> {
        self.items.clone()
    }

    pub fn is_at_start(&self) -> bool {
        self.offset.x < 1.0 && self.offset.y < 1.0
    }

    pub fn is_at_end(&self) -> bool {
        self.place.is_at_end
    }

    pub fn by(&self) -> ScrolledBy {
        self.by
    }

    /// To go back there later, also in another collection of the same items.
    pub fn place(&self) -> ScrollPlace {
        self.place
    }
}

/// A scroller on its way to where the app asked for.
pub(crate) struct Scrolling {
    handle: NodeHandle,
    goal: Goal,
    /// Of the item it goes to.
    key: Option<u64>,
    align: Option<ScrollAlign>,
    /// From how far away it comes.
    run: Run<Point>,
    /// For a goal relative to where it was: how far its content had been shifted then.
    shift: Option<Point>,
}

/// Where a view `room` long starts to have what is from `at` on, `length` long, at `align`.
fn aligned(at: f32, length: f32, room: f32, align: ScrollAlign) -> f32 {
    let spare = (room - length).max(0.0);
    match align {
        ScrollAlign::Start => at,
        ScrollAlign::Center => at - spare / 2.0,
        ScrollAlign::End => at - spare,
    }
}

impl CollectionNode {
    fn index_of(&self, goal: Goal) -> Option<usize> {
        match goal {
            Goal::Index(index) => Some(index),
            Goal::Key(key) => self.position(key),
            Goal::Place(place) => place.item.and_then(|(key, _)| self.position(key)),
            _ => None,
        }
        .filter(|&index| index < self.count)
    }
}

impl Tree {
    fn collection_at(&self, index: usize) -> Option<&CollectionNode> {
        match &self.node(index).kind {
            NodeKind::Collection(collection) => Some(collection),
            _ => None,
        }
    }

    fn scroll_position(&self, index: usize) -> ScrollPosition {
        let node = self.node(index);
        let (offset, content, view) = (node.scroll.offset, node.scroll.content, node.frame.size());
        let room = node.frame.inset(node.padding);
        let shown = self.collection_at(index).map(|collection| {
            let across = collection.across(offset.x);
            let shows = Rect::new(across, offset.y, room.width, room.height);
            (collection, collection.layout.items_in(shows))
        });
        let (mut items, mut item) = (0..0, None);
        if let Some((collection, shown)) = shown
            && let Some(&(first, frame)) = shown.iter().min_by_key(|(i, _)| *i)
        {
            let last = shown.iter().map(|(i, _)| *i).max();
            items = first..last.unwrap_or(first) + 1;
            let within = Point {
                x: frame.x - offset.x,
                y: frame.y - offset.y,
            };
            item = Some((collection.key(first), within));
        }
        ScrollPosition {
            offset,
            content,
            view,
            items,
            place: ScrollPlace {
                offset,
                is_at_end: offset.x > content.width - view.width - 1.0
                    && offset.y > content.height - view.height - 1.0,
                item,
            },
            by: node.scroll.by.unwrap_or(ScrolledBy::Layout),
        }
    }

    /// The scrollers placed since this was last asked that are elsewhere than their handlers
    /// were told, with where.
    pub(crate) fn take_scrolled(&mut self) -> Vec<(usize, ScrollHandler, ScrollPosition)> {
        let mut scrolled = Vec::new();
        for index in std::mem::take(&mut self.placed_scrollers) {
            if !self.is_live(index) {
                continue;
            }
            let Some(handler) = self.node(index).on.on_scroll.clone() else {
                continue;
            };
            let position = self.scroll_position(index);
            let scroll = &mut self.node_mut(index).scroll;
            scroll.by = None;
            let is_told = scroll.told.as_ref().is_some_and(|told| {
                let by = told.by;
                **told
                    == ScrollPosition {
                        by,
                        ..position.clone()
                    }
            });
            if !is_told {
                scroll.told = Some(Box::new(position.clone()));
                scrolled.push((index, handler, position));
            }
        }
        scrolled
    }

    /// Ends the way that scroller `index` is on for the app.
    pub(crate) fn stop_scrolling(&mut self, index: usize) {
        self.scrolling
            .retain(|scrolling| scrolling.handle.index() != Some(index));
    }

    /// The offset that brings scroller `index` to `goal`, or `None` where there is no such item.
    fn offset_at(&self, index: usize, goal: Goal, align: Option<ScrollAlign>) -> Option<Point> {
        let node = self.node(index);
        let (from, content) = (node.scroll.offset, node.scroll.content);
        let end = Point {
            x: content.width,
            y: content.height,
        };
        let collection = self.collection_at(index);
        let item = || {
            let collection = collection?;
            collection.layout.frame_of(collection.index_of(goal)?)
        };
        let offset = match goal {
            Goal::Start => Point::default(),
            Goal::End => end,
            Goal::Offset(offset) => offset,
            Goal::By(by) => Point {
                x: from.x + by.x,
                y: from.y + by.y,
            },
            Goal::Index(_) | Goal::Key(_) => {
                let frame = item()?;
                // Clear of the padding, which the safe area is part of.
                let room = node.frame.inset(node.padding);
                let to = |at, length, from, room| match align {
                    Some(align) => aligned(at, length, room, align),
                    None => from + reveal(at, length, from, room),
                };
                Point {
                    x: if collection?.stays_across() {
                        from.x
                    } else {
                        to(frame.x, frame.width, from.x, room.width)
                    },
                    y: to(frame.y, frame.height, from.y, room.height),
                }
            }
            Goal::Place(place) => {
                if place.is_at_end && collection.is_some_and(|c| c.follows_end) {
                    end
                } else if let (Some((_, within)), Some(frame)) = (place.item, item()) {
                    Point {
                        x: frame.x - within.x,
                        y: frame.y - within.y,
                    }
                } else {
                    place.offset
                }
            }
        };
        Some(self.within_content(index, offset))
    }
}

impl Pass<'_> {
    pub(crate) fn follow_scroll_request(&mut self, handle: NodeHandle, request: ScrollRequest) {
        let Some(index) = handle.index() else {
            return;
        };
        match request {
            ScrollRequest::Reveal => self.reveal(index, false, ScrolledBy::App),
            ScrollRequest::To(_) if !self.tree.node(index).scrolls() => {}
            ScrollRequest::To(target) => {
                self.tree.stop_scrolling(index);
                if target.motion.moves() {
                    self.set_out(handle, index, target);
                } else {
                    self.go_to(index, target.goal, target.align, ScrolledBy::App);
                }
            }
        }
    }

    /// Shows item `item` of collection `index`, moving as little as that takes.
    pub(crate) fn show_item(&mut self, index: usize, item: usize) {
        self.go_to(index, Goal::Index(item), None, ScrolledBy::User);
    }

    fn go_to(&mut self, index: usize, goal: Goal, align: Option<ScrollAlign>, by: ScrolledBy) {
        let Some(to) = self.tree.offset_at(index, goal, align) else {
            return;
        };
        let from = self.tree.node(index).scroll.offset;
        if self.aim(index, goal, align) {
            self.place_again(index);
            self.scrolled = true;
            let now = self.tree.now;
            let scroll = &mut self.tree.node_mut(index).scroll;
            if scroll.offset != from {
                scroll.turn(now, by);
                if by == ScrolledBy::User {
                    self.tree.stop_scrolling(index);
                }
            }
            return;
        }
        let way = Point {
            x: to.x - from.x,
            y: to.y - from.y,
        };
        self.scroll_by(index, way, by);
    }

    /// Has collection `index` measure from the item of `goal` on, where the frame of that is only
    /// about right. Returns whether it is to be placed again for that.
    fn aim(&mut self, index: usize, goal: Goal, align: Option<ScrollAlign>) -> bool {
        let offset = self.tree.node(index).scroll.offset;
        let NodeKind::Collection(collection) = &mut self.tree.node_mut(index).kind else {
            return false;
        };
        if let Goal::Place(place) = goal
            && place.is_at_end
            && collection.follows_end
        {
            return false;
        }
        let Some(item) = collection.index_of(goal) else {
            return false;
        };
        let stays = match (goal, align) {
            (Goal::Place(place), _) => {
                let within = place.item.map_or(Point::default(), |(_, within)| within);
                Some(Stays::Start(collection.along(within).into()))
            }
            (_, Some(ScrollAlign::Start)) => Some(Stays::Start(0.0)),
            (_, Some(ScrollAlign::Center)) => Some(Stays::Center),
            (_, Some(ScrollAlign::End)) => Some(Stays::End),
            (_, None) => None,
        };
        collection.aim_at(item, stays, offset)
    }

    fn set_out(&mut self, handle: NodeHandle, index: usize, target: ScrollTarget) {
        let ScrollTarget {
            mut goal,
            mut align,
            motion,
        } = target;
        let Some(to) = self.tree.offset_at(index, goal, align) else {
            return;
        };
        let node = self.tree.node(index);
        let (from, view) = (node.scroll.offset, node.frame.size());
        if to == from {
            self.go_to(index, goal, align, ScrolledBy::App);
            return;
        }
        let mut shift = None;
        let mut key = None;
        match goal {
            Goal::By(_) => {
                goal = Goal::Offset(to);
                shift = Some(node.scroll.shift);
            }
            Goal::Index(_) | Goal::Key(_) => {
                // What shows it at last would change as it comes nearer.
                align.get_or_insert(if to.x > from.x || to.y > from.y {
                    ScrollAlign::End
                } else {
                    ScrollAlign::Start
                });
                let collection = self.tree.collection_at(index);
                let item = collection.and_then(|c| Some((c, c.index_of(goal)?)));
                if let Some((collection, item)) = item {
                    goal = Goal::Index(item);
                    key = Some(collection.key(item));
                }
            }
            _ => {}
        }
        let within = |way: f32, view: f32| way.clamp(-LONGEST * view, LONGEST * view);
        self.tree.scrolling.push(Scrolling {
            handle,
            goal,
            key,
            align,
            run: Run {
                from: Point {
                    x: within(from.x - to.x, view.width),
                    y: within(from.y - to.y, view.height),
                },
                since: self.tree.now,
                motion,
            },
            shift,
        });
    }

    /// Moves what is on its way for the app as far as it is to be by now.
    pub(crate) fn go_on_scrolling(&mut self) {
        for mut scrolling in std::mem::take(&mut self.tree.scrolling) {
            let index = scrolling.handle.index();
            let Some(index) = index.filter(|&index| self.tree.node(index).scrolls()) else {
                continue;
            };
            if let (Goal::Index(item), Some(key)) = (scrolling.goal, scrolling.key) {
                let collection = self.tree.collection_at(index);
                let item = collection.and_then(|collection| {
                    let is_there = item < collection.count && collection.key(item) == key;
                    if is_there {
                        Some(item)
                    } else {
                        collection.position(key)
                    }
                });
                let Some(item) = item else {
                    continue;
                };
                scrolling.goal = Goal::Index(item);
            }
            let node = self.tree.node(index);
            let goal = match (scrolling.goal, scrolling.shift) {
                (Goal::Offset(to), Some(before)) => Goal::Offset(Point {
                    x: to.x + node.scroll.shift.x - before.x,
                    y: to.y + node.scroll.shift.y - before.y,
                }),
                (goal, _) => goal,
            };
            let (now, run) = (self.tree.now, &scrolling.run);
            if run.is_over(now) {
                self.go_to(index, goal, scrolling.align, ScrolledBy::App);
                continue;
            }
            let from = node.scroll.offset;
            let Some(to) = self.tree.offset_at(index, goal, scrolling.align) else {
                continue;
            };
            let left = 1.0 - run.progress(now);
            let way = Point {
                x: to.x + left * run.from.x - from.x,
                y: to.y + left * run.from.y - from.y,
            };
            self.scroll_by(index, way, ScrolledBy::App);
            self.tree.scrolling.push(scrolling);
        }
    }
}

impl NodeHandle {
    /// Moves the [`scroll`](crate::scroll), [`collection`](crate::collection) or
    /// [`text_area`](crate::text_area) it names.
    pub fn scroll_to(&self, target: ScrollTarget) {
        self.ask_to_scroll(ScrollRequest::To(target));
    }

    /// Moves what scrolls around the element as little as shows it.
    pub fn reveal(&self) {
        self.ask_to_scroll(ScrollRequest::Reveal);
    }
}

#[cfg(all(test, feature = "automation"))]
mod tests {
    use super::*;

    #[test]
    fn what_is_aligned_shows_from_its_start_where_it_is_longer_than_the_view() {
        let all = [ScrollAlign::Start, ScrollAlign::Center, ScrollAlign::End];
        assert_eq!(
            all.map(|align| aligned(50.0, 20.0, 100.0, align)),
            [50.0, 10.0, -30.0]
        );
        assert_eq!(
            all.map(|align| aligned(50.0, 120.0, 100.0, align)),
            [50.0; 3]
        );
    }
}
