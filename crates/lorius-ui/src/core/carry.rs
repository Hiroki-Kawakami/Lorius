/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

//! Carrying a value with the pointer, from the element that gives it to one that takes its type.

use std::any::{Any, TypeId};
use std::rc::Rc;
use std::time::Duration;

use lorius_gfx::{Color, Point, Rect};

use crate::core::component::EventCx;
use crate::core::style::Direction;
use crate::core::tree::Tree;
use crate::core::window::Window;
use crate::platform::{Button, Pointer, PointerButton};

/// How far a mouse moves, in points, before it carries what it pressed.
const PICK_UP: f32 = 4.0;
/// How far a finger moves, in points, before what it held is carried rather than held.
const CARRIED: f32 = 10.0;
/// How near an end of what scrolls, in points, scrolls it, and how fast at most, in points per
/// second.
const EDGE: f32 = 24.0;
const SPEED: f32 = 600.0;

type DropHandler = dyn Fn(&dyn Any, Option<&dyn Any>, &mut EventCx);

/// Takes a value that is let go, at a place among the slots in the element.
pub(crate) struct Receive {
    pub(crate) takes: TypeId,
    /// Takes only what was picked up inside the element.
    pub(crate) own: bool,
    /// The way the slots follow each other.
    pub(crate) direction: Direction,
    /// Shows where the value would go: how thick it is, and its color.
    pub(crate) line: (f32, Color),
    /// Gets the value and the slot to put it before; without one, it goes after all.
    pub(crate) on_drop: Box<DropHandler>,
}

pub(crate) struct Carried {
    value: Rc<dyn Any>,
    pub(crate) source: usize,
    /// Where the pointer took hold, from the top left of the source.
    grab: Point,
    from: Point,
    pointer: Pointer,
    landing: Option<Landing>,
    /// When it last scrolled what it is over.
    then: Duration,
}

#[derive(Clone, Copy, PartialEq)]
struct Landing {
    target: usize,
    before: Option<usize>,
    /// As the frame of the target is.
    line: Rect,
}

impl Carried {
    pub(super) fn is_by(&self, pointer: &Pointer) -> bool {
        self.pointer.is(pointer)
    }

    fn moved(&self) -> bool {
        away(self.from, self.pointer.position) >= CARRIED
    }
}

pub(super) fn away(from: Point, to: Point) -> f32 {
    (to.x - from.x).hypot(to.y - from.y)
}

fn span(rect: Rect, direction: Direction) -> (f32, f32) {
    match direction {
        Direction::Row => (rect.x, rect.x + rect.width),
        Direction::Column => (rect.y, rect.y + rect.height),
    }
}

fn along(point: Point, direction: Direction) -> f32 {
    match direction {
        Direction::Row => point.x,
        Direction::Column => point.y,
    }
}

impl Tree {
    /// The node at or around node `index` that gives something to carry.
    pub(super) fn giver(&self, index: usize) -> Option<usize> {
        let mut at = Some(index);
        while let Some(index) = at {
            let node = self.node(index);
            if node.on.gives.is_some() && !node.is_disabled() {
                return Some(index);
            }
            at = node.parent.filter(|_| !self.is_popover(index));
        }
        None
    }

    fn slots(&self, index: usize) -> Vec<usize> {
        fn visit(tree: &Tree, index: usize, slots: &mut Vec<usize>) {
            for &child in &tree.node(index).children {
                if tree.node(child).on.slot.is_some() {
                    slots.push(child);
                } else if !tree.is_popover(child) {
                    visit(tree, child, slots);
                }
            }
        }
        let mut slots = Vec::new();
        visit(self, index, &mut slots);
        slots
    }

    /// The innermost scroller around node `index`, up to node `within`.
    fn scroller_in(&self, index: usize, within: usize) -> Option<usize> {
        let mut at = index;
        while at != within {
            at = self.node(at).parent?;
            if self.node(at).scrolls() {
                return Some(at);
            }
        }
        None
    }

    /// The node under the pointer that takes what it carries.
    fn taker(&self, carried: &Carried) -> Option<usize> {
        let from = self.path_to(carried.source);
        let path = self.path_at(carried.pointer.position);
        path.into_iter().rfind(|index| {
            let node = self.node(*index);
            node.on.receives.as_ref().is_some_and(|receives| {
                receives.takes == (*carried.value).type_id()
                    && (!receives.own || from.contains(index))
                    && !node.is_disabled()
            })
        })
    }

    fn landing(&self, carried: &Carried) -> Option<Landing> {
        let target = self.taker(carried)?;
        let node = self.node(target);
        let receives = node.on.receives.as_ref()?;
        let direction = receives.direction;
        let slots = self.slots(target);
        let scroller = slots.first().and_then(|&s| self.scroller_in(s, target));
        let of = |inside: usize| {
            let frame = self.rect_for(target, inside, self.node(inside).frame);
            span(frame, direction)
        };
        let (start, end) = of(scroller.unwrap_or(target));
        // Beside what scrolls, it goes to the end that shows, not to what is hidden there.
        let at = along(self.point_at(target, carried.pointer.position), direction)
            .min(end)
            .max(start);
        let before = slots.iter().copied().find(|&slot| {
            let (start, end) = of(slot);
            at < (start + end) / 2.0
        });
        let middle = match (before, slots.last()) {
            (Some(slot), _) => of(slot).0,
            (None, Some(&last)) => of(last).1,
            (None, None) => start,
        };
        let thick = receives.line.0;
        let from = (middle - thick / 2.0).min(end - thick).max(start);
        let line = match direction {
            Direction::Row => Rect::new(from, node.frame.y, thick, node.frame.height),
            Direction::Column => Rect::new(node.frame.x, from, node.frame.width, thick),
        };
        Some(Landing {
            target,
            before,
            line,
        })
    }

    /// Finds again where what is carried would go, now that something moved.
    pub(super) fn aim(&mut self) {
        let Some(mut carried) = self.carried.take() else {
            return;
        };
        let landing = self.landing(&carried);
        self.paint_dirty |= std::mem::replace(&mut carried.landing, landing) != landing;
        self.carried = Some(carried);
    }

    /// How far the copy of what is carried is from its source, as the frame of that is.
    pub(crate) fn carried_by(&self, carried: &Carried) -> Point {
        let at = self.point_at(carried.source, carried.pointer.position);
        let frame = self.node(carried.source).frame;
        Point {
            x: at.x - carried.grab.x - frame.x,
            y: at.y - carried.grab.y - frame.y,
        }
    }

    /// Where the line goes that shows where what is carried would go, as the frame of the node it
    /// is with, and its color.
    pub(crate) fn landing_line(&self) -> Option<(usize, Rect, Color)> {
        let landing = self.carried.as_ref()?.landing?;
        let target = self.nodes.get(landing.target)?.as_ref()?;
        let receives = target.on.receives.as_ref()?;
        Some((landing.target, landing.line, receives.line.1))
    }

    /// Forgets what is carried. Returns whether anything was.
    pub(super) fn drop_nowhere(&mut self) -> bool {
        let carried = self.carried.take().is_some();
        self.paint_dirty |= carried;
        carried
    }
}

impl Window {
    /// Whether moving a mouse to `to` picks up what it pressed on node `index`, as `down`.
    pub(super) fn picks_up(&self, index: usize, down: &PointerButton, to: Point) -> bool {
        down.button == Button::Primary
            && !down.pointer.is_touch()
            && self.tree.node(index).on.gives.is_some()
            && away(down.pointer.position, to) >= PICK_UP
    }

    /// Has `pointer`, which went down at `from`, carry what node `source` gives.
    pub(super) fn pick_up(&mut self, source: usize, from: Point, pointer: Pointer) {
        let node = self.tree.node(source);
        let Some(value) = node.on.gives.clone() else {
            return;
        };
        let frame = node.frame;
        let hold = self.tree.point_at(source, from);
        self.tree.carried = Some(Carried {
            value,
            source,
            // What scrolled since then may have moved the source.
            grab: Point {
                x: (hold.x - frame.x).clamp(0.0, frame.width),
                y: (hold.y - frame.y).clamp(0.0, frame.height),
            },
            from,
            pointer,
            landing: None,
            then: self.tree.now,
        });
        self.tree.paint_dirty = true;
        self.tree.aim();
        self.hover();
    }

    /// Returns whether `pointer` carries something.
    pub(super) fn carry(&mut self, pointer: Pointer) -> bool {
        let Some(carried) = &mut self.tree.carried else {
            return false;
        };
        if !carried.is_by(&pointer) {
            return false;
        }
        carried.pointer = pointer;
        self.tree.paint_dirty = true;
        self.tree.aim();
        true
    }

    /// Whether a finger holds something that it has not moved yet.
    pub(super) fn only_holds(&self) -> bool {
        let carried = self.tree.carried.as_ref();
        carried.is_some_and(|carried| carried.pointer.is_touch() && !carried.moved())
    }

    /// Lets go of what is carried. Returns false when a handler asked to close the window.
    pub(super) fn let_go(&mut self) -> bool {
        let Some(carried) = self.tree.carried.take() else {
            return true;
        };
        self.tree.paint_dirty = true;
        let landing = self.tree.landing(&carried);
        self.hover();
        let Some(Landing { target, before, .. }) = landing else {
            return true;
        };
        let Some(receives) = self.tree.node(target).on.receives.clone() else {
            return true;
        };
        let before = before.and_then(|slot| self.tree.node(slot).on.slot.clone());
        let mut cx = self.tree.event_cx(Some(target));
        (receives.on_drop)(&*carried.value, before.as_deref(), &mut cx);
        self.tree.follow(&mut cx);
        self.tree.apply_focus_request(true);
        !cx.close_window
    }

    /// Scrolls what is under the pointer while it carries something near an end of that.
    pub(super) fn carry_time(&mut self) {
        let now = self.tree.now;
        let Some(carried) = &mut self.tree.carried else {
            return;
        };
        let time = now.saturating_sub(carried.then).as_secs_f32().min(0.1);
        carried.then = now;
        let (source, at) = (carried.source, carried.pointer.position);
        if !self.tree.is_live(source) {
            self.tree.drop_nowhere();
            return;
        }
        let carried = self.tree.carried.as_ref();
        let target = carried.and_then(|carried| self.tree.taker(carried));
        let Some((target, receives)) =
            target.and_then(|t| Some((t, self.tree.node(t).on.receives.as_ref()?)))
        else {
            return;
        };
        let direction = receives.direction;
        let slot = self.tree.slots(target).first().copied();
        let inside = slot.and_then(|slot| self.tree.scroller_in(slot, target));
        let inside = inside.map(|scroller| (scroller, scroller));
        let Some((scroller, shown)) =
            inside.or_else(|| Some((self.tree.goes_across_in(target)?, target)))
        else {
            return;
        };
        let (start, end) = span(self.tree.node(shown).frame, direction);
        let at = along(self.tree.point_at(shown, at), direction);
        let near = |inside: f32| ((EDGE - inside) / EDGE).clamp(0.0, 1.0);
        let by = SPEED * time * (near(at - start) - near(end - at));
        if by != 0.0 {
            let by = match direction {
                Direction::Row => Point { x: by, y: 0.0 },
                Direction::Column => Point { x: 0.0, y: by },
            };
            self.tree.scroll_node(scroller, by);
        }
    }
}
