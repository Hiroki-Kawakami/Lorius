/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

//! Carrying data with the pointer, from the element that gives it, or from another app, to one
//! that takes it.

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use lorius_gfx::{Point, Rect, Size};

use crate::core::component::EventCx;
use crate::core::element::EventHandler;
use crate::core::state::State;
use crate::core::style::Direction;
use crate::core::transfer::{DataOffer, DataReceived, Format, Outgoing};
use crate::core::tree::Tree;
use crate::core::window::{Shared, Window};
use crate::platform::{Button, Dragged, Lending, Modifiers, Pointer, PointerButton};

/// How far a mouse moves, in points, before it carries what it pressed.
const PICK_UP: f32 = 4.0;
/// How far a finger moves, in points, before what it held is carried rather than held.
const CARRIED: f32 = 10.0;
/// How near an end of what scrolls, in points, scrolls it, and how fast at most, in points per
/// second.
const EDGE: f32 = 24.0;
const SPEED: f32 = 600.0;

pub(crate) type GiveHandler = Rc<dyn Fn(&mut EventCx) -> DataOffer>;
pub(crate) type EffectHandler = Rc<dyn Fn(&DataReceived, &DropAt) -> DropEffect>;
pub(crate) type DropHandler = Rc<dyn Fn(&DataReceived, &DropAt, &mut EventCx)>;

/// What dropping something does, which the pointer shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DropEffect {
    /// It is taken away from where it was.
    Move,
    Copy,
    Link,
    /// It cannot be dropped there. What is around may still take it.
    Refuse,
}

/// Where something is held over an element that takes drops, or was dropped on it.
pub struct DropAt {
    /// From the top left of the element.
    pub position: Point,
    /// Of the element.
    pub size: Size,
    /// The place among the [`drop_slots`](crate::InteractExt::drop_slots) of the element that it
    /// would go to, counted with what is dragged still where it was: 0 is before the first.
    pub index: Option<usize>,
    /// The slot it was dragged from, if that is one of the same.
    pub from: Option<usize>,
    /// While it is held, what dropping it is to do by itself: `Move` for what is from this app,
    /// or `Copy` for what is [`copyable`](crate::InteractExt::copyable) with the key for that
    /// held, and `Copy` for what is from another app. In `on_drop`, what `drop_effect` said.
    pub effect: DropEffect,
    shown: RefCell<Vec<Shown>>,
}

struct Shown {
    state: *const (),
    show: Box<dyn Fn()>,
    clear: Rc<dyn Fn()>,
}

impl DropAt {
    /// In `drop_effect`, has `state` be `value` for as long as this goes on being said. It is
    /// `None` again once it is not, such as after the drop, or when this is refused.
    pub fn show<T: Clone + 'static>(&self, state: &State<Option<T>>, value: impl Into<Option<T>>) {
        let (to, clears) = (state.clone(), state.clone());
        let value = value.into();
        self.shown.borrow_mut().push(Shown {
            state: state.address(),
            show: Box::new(move || to.set(value.clone())),
            clear: Rc::new(move || clears.set(None)),
        });
    }
}

/// A node that something is held over and that takes it.
struct Over {
    target: usize,
    at: DropAt,
}

/// The node something was picked up from.
#[derive(Clone, Copy)]
pub(crate) struct Source {
    pub(crate) node: usize,
    /// Where the pointer took hold, from the top left of the node.
    grab: Point,
}

type Clear = Rc<dyn Fn()>;

pub(crate) struct Carried {
    data: DataReceived,
    /// `None` for what came into the window from outside.
    pub(crate) source: Option<Source>,
    from: Point,
    pointer: Pointer,
    copies: bool,
    over: Option<Over>,
    /// What clears the states that show something.
    clears: Vec<(*const (), Clear)>,
    /// When it last scrolled what it is over.
    then: Duration,
}

impl Carried {
    pub(super) fn is_by(&self, pointer: &Pointer) -> bool {
        self.pointer.is(pointer)
    }

    fn moved(&self) -> bool {
        away(self.from, self.pointer.position) >= CARRIED
    }

    fn effect(&self) -> DropEffect {
        match self.data.own() {
            Some(offer) if !(offer.copyable && self.copies) => DropEffect::Move,
            _ => DropEffect::Copy,
        }
    }

    pub(crate) fn over_effect(&self) -> DropEffect {
        let over = self.over.as_ref();
        over.map_or(DropEffect::Refuse, |over| over.at.effect)
    }
}

pub(super) fn away(from: Point, to: Point) -> f32 {
    (to.x - from.x).hypot(to.y - from.y)
}

/// Whether the keys are held that have a drag copy.
fn asks_to_copy(modifiers: Modifiers) -> bool {
    if cfg!(target_os = "macos") {
        modifiers.alt
    } else {
        modifiers.control
    }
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

fn across(direction: Direction) -> Direction {
    match direction {
        Direction::Row => Direction::Column,
        Direction::Column => Direction::Row,
    }
}

/// The places in an element that something can go between.
struct Slots {
    /// The node they are in.
    within: usize,
    direction: Direction,
    /// With their indices, in order.
    all: Vec<(usize, usize)>,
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

    /// The slots of node `index`, or of the first in it that has any.
    fn slots(&self, index: usize) -> Option<Slots> {
        let node = self.node(index);
        if let Some(collection) = self.collection_of(index) {
            let mut all: Vec<_> = collection.built.values().copied().collect();
            all.sort_unstable();
            let top = |&(_, node): &(usize, usize)| self.node(node).frame.y;
            let beside = all.windows(2).any(|pair| top(&pair[0]) == top(&pair[1]));
            return Some(Slots {
                within: index,
                direction: if beside {
                    Direction::Row
                } else {
                    Direction::Column
                },
                all,
            });
        }
        if let Some(direction) = node.on.slots {
            let is_slot = |&child: &usize| {
                let node = self.node(child);
                !self.is_popover(child)
                    && node.marks.is_none()
                    && node.layout.absolute.is_none()
                    && !node.on.no_slot
            };
            let slots = node.children.iter().copied().filter(is_slot);
            return Some(Slots {
                within: index,
                direction,
                all: slots.enumerate().collect(),
            });
        }
        let mut inside = node.children.iter().filter(|&&i| !self.is_popover(i));
        inside.find_map(|&child| self.slots(child))
    }

    /// The innermost scroller around node `index`, up to node `within`.
    fn scroller_in(&self, index: usize, within: usize) -> Option<usize> {
        let mut at = index;
        loop {
            if self.node(at).scrolls() {
                return Some(at);
            }
            if at == within {
                return None;
            }
            at = self.node(at).parent?;
        }
    }

    /// The index of the slot in `slots` before which `point`, seen from node `target`, is.
    fn place_among(&self, slots: &Slots, target: usize, point: Point) -> usize {
        let Slots {
            within, direction, ..
        } = *slots;
        let frame_of = |node: usize| self.rect_for(target, node, self.node(node).frame);
        let shown = self.scroller_in(within, target).unwrap_or(target);
        let (start, end) = span(frame_of(shown), direction);
        // Beside what scrolls, it goes to the end that shows, not to what is hidden there.
        let at = along(point, direction).min(end).max(start);

        let side = across(direction);
        let beside = along(point, side);
        let off = |&(_, node): &(usize, usize)| {
            let (start, end) = span(frame_of(node), side);
            (start - beside).max(beside - end).max(0.0)
        };
        let nearest = slots.all.iter().min_by(|a, b| off(a).total_cmp(&off(b)));
        let Some(&(_, nearest)) = nearest else {
            return 0;
        };
        let line = span(frame_of(nearest), side);
        let in_line = slots.all.iter().filter(|(_, node)| {
            let (start, end) = span(frame_of(*node), side);
            start < line.1 && end > line.0 || (start, end) == line
        });
        let mut last = 0;
        for &(index, node) in in_line {
            let (start, end) = span(frame_of(node), direction);
            if at < (start + end) / 2.0 {
                return index;
            }
            last = index + 1;
        }
        last
    }

    fn drop_at(&self, carried: &Carried, target: usize) -> DropAt {
        let frame = self.node(target).frame;
        let point = self.point_at(target, carried.pointer.position);
        let slots = self.slots(target);
        let source = carried
            .source
            .or(self.lent.as_ref().map(|lent| lent.source));
        let from = slots.as_ref().zip(source).and_then(|(slots, source)| {
            let path = self.path_to(source.node);
            let slot = slots.all.iter().find(|(_, node)| path.contains(node));
            slot.map(|&(index, _)| index)
        });
        DropAt {
            position: Point {
                x: point.x - frame.x,
                y: point.y - frame.y,
            },
            size: frame.size(),
            index: slots.map(|slots| self.place_among(&slots, target, point)),
            from: from.filter(|_| carried.data.own().is_some()),
            effect: carried.effect(),
            shown: RefCell::default(),
        }
    }

    /// The innermost node under the pointer that takes what it carries.
    fn over(&self, carried: &Carried) -> Option<Over> {
        let path = self.path_at(carried.pointer.position);
        path.into_iter().rev().find_map(|target| {
            let node = self.node(target);
            if node.is_disabled() {
                return None;
            }
            if node.on.on_drop.is_none() {
                let takes = self.is_field(target) && carried.data.has(Format::Text);
                return takes.then(|| {
                    let mut at = self.drop_at(carried, target);
                    at.effect = DropEffect::Copy;
                    Over { target, at }
                });
            }
            let mut at = self.drop_at(carried, target);
            if let Some(effect) = &node.on.drop_effect {
                at.effect = effect(&carried.data, &at);
            }
            (at.effect != DropEffect::Refuse).then_some(Over { target, at })
        })
    }

    /// Finds again where what is carried would go, now that something moved.
    pub(super) fn aim(&mut self) {
        let Some(mut carried) = self.carried.take() else {
            return;
        };
        carried.over = self.over(&carried);
        let shown = carried.over.as_ref().map(|over| over.at.shown.take());
        let shown = shown.unwrap_or_default();
        for (state, clear) in std::mem::take(&mut carried.clears) {
            if !shown.iter().any(|shown| shown.state == state) {
                clear();
            }
        }
        for Shown { state, show, clear } in shown {
            show();
            carried.clears.push((state, clear));
        }
        self.carried = Some(carried);
    }

    /// How far the copy of what is carried is from its source, as the frame of that is.
    pub(crate) fn carried_by(&self, carried: &Carried, source: Source) -> Point {
        let at = self.point_at(source.node, carried.pointer.position);
        let frame = self.node(source.node).frame;
        Point {
            x: at.x - source.grab.x - frame.x,
            y: at.y - source.grab.y - frame.y,
        }
    }

    /// Forgets what is carried. Returns whether anything was.
    pub(super) fn drop_nowhere(&mut self) -> bool {
        let Some(carried) = self.carried.take() else {
            return false;
        };
        for (_, clear) in carried.clears {
            clear();
        }
        self.paint_dirty = true;
        true
    }

    /// Forgets what is carried from node `index`, which goes away.
    pub(super) fn drop_from(&mut self, index: usize) {
        let is_from = |source: Source| source.node == index;
        let carried = self.carried.as_ref().and_then(|carried| carried.source);
        if carried.is_some_and(is_from) {
            self.drop_nowhere();
        }
        self.lent.take_if(|lent| is_from(lent.source));
    }
}

/// What the window picked up and the system carries now.
pub(crate) struct Lent {
    source: Source,
    on_taken: Option<EventHandler>,
}

impl Window {
    /// The node that moving a mouse to `to` picks something up from, having pressed node `index`
    /// as `down`.
    pub(super) fn picks_up(&self, index: usize, down: &PointerButton, to: Point) -> Option<usize> {
        let picks = down.button == Button::Primary
            && !down.pointer.is_touch()
            && away(down.pointer.position, to) >= PICK_UP
            && !self.tree.holds_text(index);
        let giver = self.tree.giver(index).filter(|_| picks)?;
        let drags = self.tree.node(index).on.on_drag.is_some();
        (giver == index || !drags).then_some(giver)
    }

    /// Has `pointer`, which went down at `from`, carry what node `source` gives.
    pub(super) fn pick_up(&mut self, source: usize, from: Point, pointer: Pointer) {
        let Some(gives) = self.tree.node(source).on.gives.clone() else {
            return;
        };
        let mut cx = self.tree.event_cx(Some(source));
        let mut offer = gives(&mut cx);
        self.tree.follow(&mut cx);
        if !self.tree.is_live(source) {
            return;
        }
        let node = self.tree.node(source);
        offer.copyable = node.on.copyable;
        let frame = node.frame;
        let hold = self.tree.point_at(source, from);
        self.tree.keep_built(source);
        self.tree.carried = Some(Carried {
            data: DataReceived::own_offer(offer),
            source: Some(Source {
                node: source,
                // What scrolled since then may have moved the source.
                grab: Point {
                    x: (hold.x - frame.x).clamp(0.0, frame.width),
                    y: (hold.y - frame.y).clamp(0.0, frame.height),
                },
            }),
            from,
            pointer,
            copies: asks_to_copy(self.gestures.modifiers),
            over: None,
            clears: Vec::new(),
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

    pub(super) fn carry_with(&mut self, modifiers: Modifiers) {
        if let Some(carried) = &mut self.tree.carried {
            carried.copies = asks_to_copy(modifiers);
            self.tree.aim();
        }
    }

    /// Leaves what the mouse carries to the system once it is out of the window.
    pub(super) fn lend(&mut self, shared: &mut Shared) {
        let Some(carried) = &self.tree.carried else {
            return;
        };
        let Some((source, offer)) = carried.source.zip(carried.data.own()) else {
            return;
        };
        let at = carried.pointer.position;
        if carried.pointer.is_touch() || self.covers(at) || !self.tree.is_live(source.node) {
            return;
        }
        let outgoing = Outgoing {
            offer: offer.clone(),
            decoders: shared.drawing.images.decoders(),
        };
        if offer.is_empty() {
            return;
        }
        let on = &self.tree.node(source.node).on;
        let (moves, on_taken) = (on.moves_out, on.on_taken.clone());
        let size = self.tree.node(source.node).frame.size();
        let picture = self.picture_of(source.node, shared.drawing);
        let picture = picture.inspect_err(|e| eprintln!("[lorius] a picture of a drag: {e}"));
        let surface = if self.owns(self.pointed) {
            self.pointed
        } else {
            self.id
        };
        let scale = self.tree.metrics.scale;
        let start = self.in_window(surface, Point::default());
        let frame = Rect::new(
            at.x - source.grab.x - start.x,
            at.y - source.grab.y - start.y,
            size.width,
            size.height,
        );
        self.tree.drop_nowhere();
        self.pointer = None;
        self.hover();
        self.tree.lent = Some(Lent { source, on_taken });
        let lending = Lending {
            outgoing,
            moves,
            picture: picture.ok(),
            frame,
            hold: Point {
                x: source.grab.x * scale,
                y: source.grab.y * scale,
            },
        };
        shared.platform.lend(surface, lending);
    }

    /// Carries what the system drags over the window, at `position` in that.
    pub(super) fn dragged_over(&mut self, dragged: &Dragged, position: Point) {
        self.tree.carried = Some(match self.tree.carried.take() {
            Some(carried) if carried.source.is_none() => Carried {
                pointer: Pointer::mouse(position),
                copies: asks_to_copy(dragged.modifiers),
                ..carried
            },
            _ => Carried {
                data: DataReceived::on_board(&dragged.board),
                source: None,
                from: position,
                pointer: Pointer::mouse(position),
                copies: asks_to_copy(dragged.modifiers),
                over: None,
                clears: Vec::new(),
                then: self.tree.now,
            },
        });
        self.tree.paint_dirty = true;
        self.tree.aim();
        dragged.effect.set(self.carried_effect());
    }

    /// What letting go now would do.
    pub(super) fn carried_effect(&self) -> DropEffect {
        let carried = self.tree.carried.as_ref();
        carried.map_or(DropEffect::Refuse, Carried::over_effect)
    }

    /// Ends what the system carried for the window. Returns false when a handler asked to close
    /// the window.
    pub(super) fn drag_ended(&mut self, effect: DropEffect) -> bool {
        let lent = self.tree.lent.take();
        let Some(lent) = lent.filter(|_| effect == DropEffect::Move) else {
            return true;
        };
        let Some(on_taken) = lent.on_taken else {
            return true;
        };
        let mut cx = self.tree.event_cx(Some(lent.source.node));
        on_taken(&mut cx);
        self.tree.follow(&mut cx);
        !cx.close_window
    }

    /// Whether a finger holds something that it has not moved yet.
    pub(super) fn only_holds(&self) -> bool {
        let carried = self.tree.carried.as_ref();
        carried.is_some_and(|carried| carried.pointer.is_touch() && !carried.moved())
    }

    /// Lets go of what is carried. Returns false when a handler asked to close the window.
    pub(super) fn let_go(&mut self) -> bool {
        self.tree.aim();
        let Some(mut carried) = self.tree.carried.take() else {
            return true;
        };
        self.tree.paint_dirty = true;
        for (_, clear) in std::mem::take(&mut carried.clears) {
            clear();
        }
        self.hover();
        let Some(Over { target, at }) = carried.over.take() else {
            return true;
        };
        // What moved among the slots of one element is still there.
        let taken = at.effect == DropEffect::Move && at.from.is_none();
        let source = carried.source.map(|source| source.node);
        let on_taken = source.filter(|_| taken);
        let on_taken = on_taken.and_then(|node| {
            let handler = self.tree.node(node).on.on_taken.clone()?;
            Some((node, handler))
        });
        if !taken && let Some(lent) = &mut self.tree.lent {
            lent.on_taken = None;
        }

        let mut cx = self.tree.event_cx(Some(target));
        if let Some(on_drop) = self.tree.node(target).on.on_drop.clone() {
            on_drop(&carried.data, &at, &mut cx);
        } else if let Some(text) = carried.data.text() {
            self.tree.set_focus(Some(target), false);
            self.tree
                .field_press(target, carried.pointer.position, 1, false);
            self.tree.paste_text(target, &text, &mut cx);
        }
        self.tree.follow(&mut cx);
        if let Some((node, on_taken)) = on_taken {
            cx.from = Some(node);
            on_taken(&mut cx);
            self.tree.follow(&mut cx);
        }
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
        let at = carried.pointer.position;
        let Some(target) = carried.over.as_ref().map(|over| over.target) else {
            return;
        };
        if !self.tree.is_live(target) {
            return;
        }
        let slots = self.tree.slots(target);
        let inside = slots.as_ref().and_then(|slots| {
            let scroller = self.tree.scroller_in(slots.within, target)?;
            Some((scroller, scroller))
        });
        let around = || Some((self.tree.goes_across_in(target)?, target));
        let under = || {
            let path = self.tree.path_at(at);
            let scroller = path.into_iter().rfind(|&i| self.tree.node(i).scrolls())?;
            Some((scroller, scroller))
        };
        let Some((scroller, shown)) = inside.or_else(around).or_else(under) else {
            return;
        };
        let point = self.tree.point_at(shown, at);
        let pull = |direction| {
            let (start, end) = span(self.tree.node(shown).frame, direction);
            let at = along(point, direction);
            let near = |inside: f32| ((EDGE - inside) / EDGE).clamp(0.0, 1.0);
            SPEED * time * (near(at - start) - near(end - at))
        };
        // Around the element, something scrolls that goes on beyond it the other way.
        let only = slots.filter(|_| scroller != shown);
        let pull = |direction| match only.as_ref().map(|slots| slots.direction) {
            Some(only) if only != direction => 0.0,
            _ => pull(direction),
        };
        let by = Point {
            x: pull(Direction::Row),
            y: pull(Direction::Column),
        };
        if by != Point::default() {
            self.tree.scroll_node(scroller, by);
        }
    }
}
