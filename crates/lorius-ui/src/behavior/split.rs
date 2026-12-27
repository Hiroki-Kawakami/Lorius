/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

//! Regions side by side with lines between them that the user can move.

use std::cell::RefCell;
use std::rc::Rc;

use lorius_gfx::{Point, Rect, Size};

use crate::core::arrange::{Arrange, Children, arranged};
use crate::core::component::{Component, EventCx, InitCx, ViewCx, component};
use crate::core::cursor::Cursor;
use crate::core::element::{
    Built, Common, Element, ElementExt, Interact, InteractExt, Interaction, IntoElement, Paint,
    Widget, hash_of,
};
use crate::core::events::{Drag, DragPhase};
use crate::core::geometry::Sides;
use crate::core::state::{State, state};
use crate::core::style::{Direction, Look, PaintExt};
use crate::platform::Button;

/// How wide the part around a line is that takes hold of it, in points.
const GRAB: f32 = 7.0;

type ChangeHandler = Rc<dyn Fn(&[PaneState], &mut EventCx)>;

/// How large a [`pane`] is along the [`split`] it is in, and whether it is closed.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PaneState {
    /// In points, from which the pane grows and shrinks to fill the split. Among panes that grow,
    /// only the ratio counts: 1 and 2 make the second one twice as large. While the pane is
    /// closed, it is the size to open with.
    pub size: f32,
    /// Only for a pane with [`when_collapsed`](Pane::when_collapsed).
    pub closed: bool,
}

impl PaneState {
    /// Of a pane that is not closed.
    pub fn new(size: f32) -> Self {
        Self {
            size,
            closed: false,
        }
    }
}

/// How a pane takes to other sizes.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Limits {
    min: Option<f32>,
    max: Option<f32>,
    grow: f32,
    shrink: f32,
    reset: Option<f32>,
    collapses: bool,
}

/// A region of a [`split`].
#[derive(Clone)]
pub struct Pane {
    content: Element,
    collapsed: Option<Element>,
    limits: Limits,
}

/// `content` as a region of a [`split`], which it fills. It keeps its state by its position, or
/// by the [`key`](ElementExt::key) of `content`.
pub fn pane(content: impl IntoElement) -> Pane {
    Pane {
        content: content.into_element(),
        collapsed: None,
        limits: Limits {
            min: None,
            max: None,
            grow: 1.0,
            shrink: 1.0,
            reset: None,
            collapses: false,
        },
    }
}

impl Pane {
    /// The least size, in points.
    pub fn min(mut self, size: f32) -> Self {
        self.limits.min = Some(size.max(0.0));
        self
    }

    /// The largest size, in points. The last pane goes beyond it where nothing else fills the
    /// split.
    pub fn max(mut self, size: f32) -> Self {
        self.limits.max = Some(size.max(0.0));
        self
    }

    /// The share of the room left that the pane takes, times its size: panes with the same
    /// weight keep their ratio. It is 1 unless set; with 0, the pane keeps its size.
    pub fn grow(mut self, weight: f32) -> Self {
        self.limits.grow = weight.max(0.0);
        self
    }

    /// The share of the room missing that the pane gives, times its size. It is 1 unless set.
    /// With 0, the pane gives some only once the others are at their least size.
    pub fn shrink(mut self, weight: f32) -> Self {
        self.limits.shrink = weight.max(0.0);
        self
    }

    /// The size a double click on a line beside the pane brings back. Where the panes on both
    /// sides grow and have one, they share their room in that ratio.
    pub fn reset_to(mut self, size: f32) -> Self {
        self.limits.reset = Some(size.max(0.0));
        self
    }

    /// Lets the pane be closed, also by pushing a line on where nothing can shrink any more, and
    /// shows `element` in its place then, as large as that wants to be. With
    /// [`empty`](crate::empty()) or another one without a size, there is no line to open the pane
    /// again: the app is to offer something else. The content keeps its state meanwhile.
    pub fn when_collapsed(mut self, element: impl IntoElement) -> Self {
        self.collapsed = Some(element.into_element());
        self.limits.collapses = true;
        self
    }
}

#[derive(Clone)]
pub struct Split {
    common: Common,
    look: Look,
    interaction: Interaction,
    direction: Direction,
    states: Vec<PaneState>,
    panes: Vec<Pane>,
    line: Option<(f32, Element)>,
    on_change: Option<ChangeHandler>,
}

/// `panes` in a line along `direction`, each as `states` says at the same place, which the view
/// keeps up to date from [`on_change`](Split::on_change). One without a state has the size it is
/// [reset to](Pane::reset_to), or else 1.
///
/// The split takes the room it is given, so in a row or column it wants to
/// [`grow`](ElementExt::grow).
pub fn split(
    direction: Direction,
    states: impl Into<Vec<PaneState>>,
    panes: impl IntoIterator<Item = Pane>,
) -> Rc<Split> {
    Rc::new(Split {
        common: Common::default(),
        look: Look::default(),
        interaction: Interaction::default(),
        direction,
        states: states.into(),
        panes: panes.into_iter().collect(),
        line: None,
        on_change: None,
    })
}

impl Split {
    /// Lets the user move the lines, and runs with the states of all panes when that or a double
    /// click changes any. A pane at its least size pushes the one behind it.
    pub fn on_change(
        mut self: Rc<Self>,
        handler: impl Fn(&[PaneState], &mut EventCx) + 'static,
    ) -> Rc<Self> {
        Rc::make_mut(&mut self).on_change = Some(Rc::new(handler));
        self
    }

    /// Shows `element` between panes, `width` points thick. It can
    /// [`inherit`](InteractExt::inherit_state) `HOVERED` and `PRESSED` from what takes hold of
    /// the line, which is wider.
    pub fn line(mut self: Rc<Self>, width: f32, element: impl IntoElement) -> Rc<Self> {
        Rc::make_mut(&mut self).line = Some((width.max(0.0), element.into_element()));
        self
    }
}

impl Paint for Split {
    fn look_mut(&mut self) -> &mut Look {
        &mut self.look
    }
}

impl Interact for Split {
    fn interaction_mut(&mut self) -> &mut Interaction {
        &mut self.interaction
    }
}

impl Widget for Split {
    fn common(&self) -> &Common {
        &self.common
    }

    fn common_mut(&mut self) -> &mut Common {
        &mut self.common
    }

    fn build(&self, _: &mut ViewCx) -> Built {
        component(View(self.clone())).into()
    }
}

struct View(Split);

struct ViewState {
    kept: Rc<RefCell<Kept>>,
    /// While a line is dragged, what stands for closed panes is there to be measured.
    dragging: State<bool>,
}

/// What outlives a run of the view.
#[derive(Default)]
struct Kept {
    placed: Placed,
    held: Option<Held>,
}

/// What the last layout came to.
#[derive(Debug, Clone, Default)]
struct Placed {
    sizes: Vec<f32>,
    /// How large each pane is while it is closed, where that is known.
    closed_sizes: Vec<Option<f32>>,
    /// Where each handle starts.
    handles: Vec<f32>,
    /// The panes on both sides of each handle that shows.
    beside: Vec<Option<(usize, usize)>>,
}

/// A line that is dragged.
struct Held {
    handle: usize,
    /// Where the pointer took hold of it.
    from: f32,
    beside: (usize, usize),
    sizes: Vec<f32>,
    states: Vec<PaneState>,
    /// The states last told.
    last: Vec<PaneState>,
}

impl Component for View {
    type State = ViewState;

    fn init(&self, _: &mut InitCx) -> ViewState {
        ViewState {
            kept: Rc::default(),
            dragging: state(false),
        }
    }

    fn view(&self, own: &ViewState, cx: &mut ViewCx) -> Element {
        let split = &self.0;
        let limits: Rc<[Limits]> = split.panes.iter().map(|pane| pane.limits).collect();
        let states = states_of(&limits, &split.states);
        let dragging = cx.read(&own.dragging);

        let mut children: Vec<Element> = Vec::new();
        let mut slots = Vec::new();
        for (at, pane) in split.panes.iter().enumerate() {
            let key = pane.content.common().key.unwrap_or_else(|| hash_of(at));
            let content = children.len();
            children.push(region(&pane.content, ("content", key)));
            let shows = states[at].closed || dragging;
            let collapsed = pane.collapsed.as_ref().filter(|_| shows);
            children.extend(collapsed.map(|element| region(element, ("collapsed", key))));
            slots.push(Slot {
                content,
                collapsed: collapsed.map(|_| content + 1),
            });
        }
        let handles = (1..split.panes.len()).map(|at| {
            let mover = split.on_change.as_ref().map(|on_change| Mover {
                handle: at - 1,
                direction: split.direction,
                limits: Rc::clone(&limits),
                states: states.clone(),
                kept: Rc::clone(&own.kept),
                dragging: own.dragging.clone(),
                on_change: Rc::clone(on_change),
            });
            split.handle(at, mover)
        });
        children.extend(handles);
        let regions = Regions {
            direction: split.direction,
            line: split.line.as_ref().map_or(0.0, |(width, _)| *width),
            limits,
            states,
            slots,
            kept: Rc::clone(&own.kept),
        };
        let mut whole = arranged(regions, [])
            .children(children)
            .look(split.look.clone());
        *Rc::make_mut(&mut whole).interaction_mut() = split.interaction.clone();
        whole
    }
}

impl Split {
    fn handle(&self, at: usize, mover: Option<Mover>) -> Element {
        let (width, line) = match &self.line {
            Some((width, line)) => (*width, Some(Rc::clone(line))),
            None => (0.0, None),
        };
        let direction = self.direction;
        let handle = arranged(Middle { direction, width }, [])
            .children(line)
            .key(("handle", at));
        let Some(mover) = mover else {
            return handle;
        };
        let clicked = mover.clone();
        handle
            .role("splitter")
            .label(&at.to_string())
            .state_source()
            .cursor(match direction {
                Direction::Row => Cursor::ResizeColumn,
                Direction::Column => Cursor::ResizeRow,
            })
            .drag_along(direction)
            .on_drag(move |drag, cx| mover.follow(drag, cx))
            .on_click(move |click, cx| {
                if click.button == Button::Primary && click.count == 2 {
                    clicked.reset(cx);
                }
            })
    }
}

fn region(element: &Element, key: (&str, u64)) -> Element {
    arranged(Fill, [Rc::clone(element)]).clip().key(key)
}

/// The states of all panes, from those that `given` has.
fn states_of(limits: &[Limits], given: &[PaneState]) -> Vec<PaneState> {
    let state_of = |(at, limits): (usize, &Limits)| {
        let state = given.get(at).copied();
        let state = state.unwrap_or_else(|| PaneState::new(limits.reset.unwrap_or(1.0)));
        PaneState {
            size: state.size.max(0.0),
            closed: state.closed && limits.collapses,
        }
    };
    limits.iter().enumerate().map(state_of).collect()
}

/// Moves a line as the user asks.
#[derive(Clone)]
struct Mover {
    handle: usize,
    direction: Direction,
    limits: Rc<[Limits]>,
    states: Vec<PaneState>,
    kept: Rc<RefCell<Kept>>,
    dragging: State<bool>,
    on_change: ChangeHandler,
}

impl Mover {
    fn follow(&self, drag: &Drag, cx: &mut EventCx) {
        if let Some(states) = self.dragged(drag) {
            (self.on_change)(&states, cx);
        }
        match drag.phase {
            DragPhase::Start => self.dragging.set(true),
            DragPhase::Move => {}
            DragPhase::End | DragPhase::Cancel => {
                self.kept.borrow_mut().held = None;
                self.dragging.set(false);
            }
        }
    }

    /// What `drag` changes the states to, if they are new.
    fn dragged(&self, drag: &Drag) -> Option<Vec<PaneState>> {
        let mut kept = self.kept.borrow_mut();
        let Kept { placed, held } = &mut *kept;
        let at = placed.handles.get(self.handle)? + main_of(self.direction, drag.position);
        if drag.phase == DragPhase::Start {
            *held = Some(Held {
                handle: self.handle,
                from: at,
                beside: placed.beside[self.handle]?,
                sizes: placed.sizes.clone(),
                states: self.states.clone(),
                last: self.states.clone(),
            });
            return None;
        }
        let held = held.as_mut()?;
        // A view may have placed others since.
        if held.states.len() != self.limits.len() || placed.sizes.len() != self.limits.len() {
            return None;
        }
        let states = match drag.phase {
            DragPhase::Cancel => held.states.clone(),
            DragPhase::End => return None,
            _ => {
                let line = Line {
                    limits: &self.limits,
                    closed_sizes: &placed.closed_sizes,
                    beside: held.beside,
                    sizes: &held.sizes,
                    states: &held.states,
                };
                line.moved(at - held.from, true)
            }
        };
        (std::mem::replace(&mut held.last, states.clone()) != states).then_some(states)
    }

    fn reset(&self, cx: &mut EventCx) {
        let states = {
            let kept = self.kept.borrow();
            let placed = &kept.placed;
            let beside = placed.beside.get(self.handle).copied().flatten();
            let Some(beside) = beside.filter(|_| placed.sizes.len() == self.limits.len()) else {
                return;
            };
            let line = Line {
                limits: &self.limits,
                closed_sizes: &placed.closed_sizes,
                beside,
                sizes: &placed.sizes,
                states: &self.states,
            };
            line.reset()
        };
        if states != self.states {
            (self.on_change)(&states, cx);
        }
    }
}

/// A line to move, with the panes as they are before that.
struct Line<'a> {
    limits: &'a [Limits],
    closed_sizes: &'a [Option<f32>],
    beside: (usize, usize),
    /// As they are laid out.
    sizes: &'a [f32],
    states: &'a [PaneState],
}

impl Line<'_> {
    /// How large pane `at` is at least while it is open.
    fn least(&self, at: usize) -> f32 {
        let closed = self.closed_sizes[at].unwrap_or(0.0);
        self.limits[at].min.unwrap_or(closed).max(closed)
    }

    fn largest(&self, at: usize) -> f32 {
        let max = self.limits[at].max.unwrap_or(f32::INFINITY);
        max.max(self.least(at))
    }

    /// The states once the line moved `by` points, as far as it can. With `closes`, panes that
    /// are pushed on at their least size close.
    fn moved(&self, by: f32, closes: bool) -> Vec<PaneState> {
        let (before, after) = self.beside;
        let (grower, givers): (usize, Vec<usize>) = if by > 0.0 {
            (before, (after..self.sizes.len()).collect())
        } else {
            (after, (0..=before).rev().collect())
        };
        let mut sizes = self.sizes.to_vec();
        let mut closed: Vec<bool> = self.states.iter().map(|state| state.closed).collect();
        let can_give = |at: usize| (self.sizes[at] - self.least(at)).max(0.0);
        let open: Vec<usize> = givers.into_iter().filter(|&at| !closed[at]).collect();
        let mut room: f32 = open.iter().map(|&at| can_give(at)).sum();

        let largest = self.largest(grower) - sizes[grower];
        let mut wanted = by.abs().min(largest.max(0.0));
        if closed[grower] {
            let opens = self.least(grower) - sizes[grower];
            if by == 0.0 || wanted < opens / 2.0 || opens > room {
                return self.states.to_vec();
            }
            wanted = wanted.max(opens);
            closed[grower] = false;
        }
        let mut closing = Vec::new();
        if closes && by != 0.0 {
            for &at in &open {
                let Some(size) = self.closed_sizes[at].filter(|_| self.limits[at].collapses) else {
                    continue;
                };
                let gives = self.sizes[at] - can_give(at) - size;
                if wanted < room + gives / 2.0 || room + gives > largest {
                    break;
                }
                room += gives;
                closing.push((at, size));
            }
        }
        let moved = if closing.is_empty() {
            wanted.min(room)
        } else {
            room
        };
        let mut left = moved;
        for &at in &open {
            let given = match closing.iter().find(|(closing, _)| *closing == at) {
                Some((_, size)) => {
                    closed[at] = true;
                    sizes[at] - size
                }
                None => can_give(at).min(left),
            };
            sizes[at] -= given;
            left -= given;
        }
        sizes[grower] += moved;
        self.states_with(&sizes, &closed)
    }

    /// The states once the panes beside the line that have a size to go back to have it.
    fn reset(&self) -> Vec<PaneState> {
        let (before, after) = self.beside;
        let (first, second) = (&self.limits[before], &self.limits[after]);
        let by = match (first.reset, second.reset) {
            (None, None) => return self.states.to_vec(),
            (Some(first), None) => self.toward(before, first),
            (None, Some(second)) => -self.toward(after, second),
            (Some(a), Some(b)) if first.grow > 0.0 && second.grow > 0.0 && a + b > 0.0 => {
                let both = self.sizes[before] + self.sizes[after];
                let by = self.toward(before, both * a / (a + b));
                if self.states[after].closed {
                    by.min(self.sizes[after] - self.least(after))
                } else {
                    by
                }
            }
            (Some(a), Some(b)) => {
                let mut states = self.states.to_vec();
                states[before] = PaneState::new(a);
                states[after] = PaneState::new(b);
                return states;
            }
        };
        self.moved(by, false)
    }

    /// How much pane `at` has to grow to be as large as `size`, or as near as it can be, and open.
    fn toward(&self, at: usize, size: f32) -> f32 {
        size.clamp(self.least(at), self.largest(at)) - self.sizes[at]
    }

    fn states_with(&self, sizes: &[f32], closed: &[bool]) -> Vec<PaneState> {
        let same = |(at, state): (usize, &PaneState)| {
            sizes[at] == self.sizes[at] && closed[at] == state.closed
        };
        if self.states.iter().enumerate().all(same) {
            return self.states.to_vec();
        }
        // Sizes that were only ratios are in points from now on, also those of closed panes.
        let growing = |of: &dyn Fn(usize) -> f32| -> f32 {
            let open = (0..sizes.len()).filter(|&at| !self.states[at].closed);
            open.filter(|&at| self.limits[at].grow > 0.0).map(of).sum()
        };
        let before = growing(&|at| self.states[at].size);
        let scale = if before > 0.0 {
            growing(&|at| self.sizes[at]) / before
        } else {
            1.0
        };
        let state_of = |(at, state): (usize, &PaneState)| PaneState {
            size: match (closed[at], state.closed) {
                (false, _) => sizes[at],
                (true, false) => self.sizes[at],
                (true, true) if self.limits[at].grow > 0.0 => state.size * scale,
                (true, true) => state.size,
            },
            closed: closed[at],
        };
        self.states.iter().enumerate().map(state_of).collect()
    }
}

/// The children for a pane.
struct Slot {
    content: usize,
    /// What shows while the pane is closed, where it is there.
    collapsed: Option<usize>,
}

/// Lays out the panes, and over them the handles, which are the last children.
struct Regions {
    direction: Direction,
    line: f32,
    limits: Rc<[Limits]>,
    states: Vec<PaneState>,
    slots: Vec<Slot>,
    kept: Rc<RefCell<Kept>>,
}

impl Arrange for Regions {
    fn measure(&self, width: Option<f32>, height: Option<f32>, _: &mut Children) -> Size {
        Size {
            width: width.unwrap_or(0.0),
            height: height.unwrap_or(0.0),
        }
    }

    fn place(&self, size: Size, children: &mut Children) {
        let count = self.states.len();
        let ends = self.ends(size, children);
        let measured = (0..count).map(|at| self.closed_size(at, ends, size, children));
        let closed_sizes: Vec<Option<f32>> = measured.collect();
        let closed_size = |at: usize| closed_sizes[at].unwrap_or(0.0);
        let shows = |&at: &usize| !self.states[at].closed || closed_size(at) > 0.0;
        let shown: Vec<usize> = (0..count).filter(shows).collect();

        let (length, _) = axes(self.direction, size);
        let lines = self.line * shown.len().saturating_sub(1) as f32;
        let (closed, open): (Vec<_>, Vec<_>) = (0..count).partition(|&at| self.states[at].closed);
        let taken = lines + closed.iter().map(|&at| closed_size(at)).sum::<f32>();
        let fits: Vec<Fit> = open.iter().map(|&at| self.fit_of(at)).collect();
        let mut sizes: Vec<f32> = (0..count).map(closed_size).collect();
        for (&at, size) in open.iter().zip(fit((length - taken).max(0.0), &fits)) {
            sizes[at] = size;
        }

        let mut kept = self.kept.borrow_mut();
        let dragged = kept.held.as_ref().map(|held| held.handle);
        let mut beside = vec![None; count.saturating_sub(1)];
        let mut handles = std::mem::take(&mut kept.placed.handles);
        handles.resize(beside.len(), 0.0);
        let grab = GRAB.max(self.line);
        let mut start = 0.0;
        let mut before = None;
        for (at, &length) in sizes.iter().enumerate() {
            let slot = &self.slots[at];
            let child = if self.states[at].closed {
                slot.collapsed.filter(|_| shows(&at))
            } else {
                Some(slot.content)
            };
            for other in [Some(slot.content), slot.collapsed].into_iter().flatten() {
                if child != Some(other) {
                    children.leave_out(other);
                }
            }
            let Some(child) = child else {
                continue;
            };
            if let Some(before) = before.replace(at) {
                let between = before..at;
                let handle = dragged.filter(|handle| between.contains(handle));
                let handle = handle.unwrap_or(before);
                beside[handle] = Some((before, at));
                handles[handle] = start + (self.line - grab) / 2.0;
                start += self.line;
            }
            children.set_reach(child, self.sides(at, ends));
            children.place(child, along(self.direction, start, length, size));
            start += length;
        }
        let first_handle = children.len() - beside.len();
        for (at, shown) in beside.iter().enumerate() {
            let child = first_handle + at;
            if shown.is_some() {
                children.place(child, along(self.direction, handles[at], grab, size));
            } else {
                children.leave_out(child);
            }
        }
        kept.placed = Placed {
            sizes,
            closed_sizes,
            handles,
            beside,
        };
    }
}

impl Regions {
    /// The first and the last pane that show.
    fn ends(&self, size: Size, children: &mut Children) -> (usize, usize) {
        let count = self.states.len();
        let mut shows = |at: usize, ends| {
            !self.states[at].closed
                || self
                    .closed_size(at, ends, size, children)
                    .is_some_and(|size| size > 0.0)
        };
        let first = (0..count).find(|&at| shows(at, (at, count)));
        let last = (0..count).rfind(|&at| shows(at, (count, at)));
        (first.unwrap_or(count), last.unwrap_or(count))
    }

    fn closed_size(
        &self,
        at: usize,
        ends: (usize, usize),
        size: Size,
        children: &mut Children,
    ) -> Option<f32> {
        let child = self.slots[at].collapsed?;
        children.set_reach(child, self.sides(at, ends));
        let (_, across) = axes(self.direction, size);
        let wanted = match self.direction {
            Direction::Row => children.measure(child, None, Some(across)),
            Direction::Column => children.measure_filling(child, Some(across), None),
        };
        let (wanted, _) = axes(self.direction, wanted);
        Some(wanted.min(self.limits[at].min.unwrap_or(f32::INFINITY)))
    }

    /// The edges of the split that pane `at` reaches.
    fn sides(&self, at: usize, (first, last): (usize, usize)) -> Sides {
        let (start, end, across) = match self.direction {
            Direction::Row => (Sides::LEFT, Sides::RIGHT, Sides::VERTICAL),
            Direction::Column => (Sides::TOP, Sides::BOTTOM, Sides::HORIZONTAL),
        };
        let start = if at == first { start } else { Sides::NONE };
        let end = if at == last { end } else { Sides::NONE };
        across | start | end
    }

    fn fit_of(&self, at: usize) -> Fit {
        let limits = &self.limits[at];
        let min = limits.min.unwrap_or(0.0);
        Fit {
            size: self.states[at].size,
            min,
            max: limits.max.unwrap_or(f32::INFINITY).max(min),
            grow: limits.grow,
            shrink: limits.shrink,
        }
    }
}

/// A size that is to be made to fit together with others.
#[derive(Debug, Clone, Copy)]
struct Fit {
    size: f32,
    min: f32,
    max: f32,
    grow: f32,
    shrink: f32,
}

impl Fit {
    fn within(&self, size: f32) -> f32 {
        size.clamp(self.min, self.max)
    }
}

/// The sizes that fill `room` together.
fn fit(room: f32, all: &[Fit]) -> Vec<f32> {
    let over = |sizes: &[f32]| sizes.iter().sum::<f32>() - room;
    let given: Vec<f32> = all.iter().map(|one| one.within(one.size)).collect();
    if over(&given) <= 0.0 {
        let mut sizes = share(room, all, |one| one.grow * one.size);
        let left = -over(&sizes);
        if let Some(last) = sizes.last_mut() {
            *last += left.max(0.0);
        }
        return sizes;
    }
    // The first by which they fit, but for what rounding leaves.
    let fits = |sizes: &Vec<f32>| over(sizes) < 0.01;
    let shrunk = share(room, all, |one| one.shrink * one.size);
    if fits(&shrunk) {
        return shrunk;
    }
    let shrunk = share(room, all, |one| one.size);
    if fits(&shrunk) {
        return shrunk;
    }
    let least: f32 = all.iter().map(|one| one.min).sum();
    all.iter().map(|one| one.min * room / least).collect()
}

/// The sizes with the room left or missing shared by `weight`, as CSS flexbox does: what one
/// cannot take or give for its limits, the others do.
fn share(room: f32, all: &[Fit], weight: impl Fn(&Fit) -> f32) -> Vec<f32> {
    let mut sizes: Vec<f32> = all.iter().map(|one| one.within(one.size)).collect();
    let grows = sizes.iter().sum::<f32>() < room;
    let settled = |(one, &size): (&Fit, &f32)| {
        let beyond = if grows {
            one.size > size
        } else {
            one.size < size
        };
        beyond || weight(one) <= 0.0
    };
    let mut settled: Vec<bool> = all.iter().zip(&sizes).map(settled).collect();
    loop {
        let (mut used, mut weights) = (0.0, 0.0);
        for (at, one) in all.iter().enumerate() {
            if settled[at] {
                used += sizes[at];
            } else {
                used += one.size;
                weights += weight(one);
            }
        }
        if weights <= 0.0 {
            return sizes;
        }
        let mut wanted = sizes.clone();
        for (at, one) in all.iter().enumerate().filter(|(at, _)| !settled[*at]) {
            wanted[at] = one.size + (room - used) * weight(one) / weights;
            sizes[at] = one.within(wanted[at]);
        }
        let off: f32 = sizes.iter().zip(&wanted).map(|(a, b)| a - b).sum();
        if off == 0.0 {
            return sizes;
        }
        for (at, settled) in settled.iter_mut().enumerate() {
            *settled |= if off > 0.0 {
                sizes[at] > wanted[at]
            } else {
                sizes[at] < wanted[at]
            };
        }
    }
}

/// Has its child fill it.
struct Fill;

impl Arrange for Fill {
    fn measure(&self, width: Option<f32>, height: Option<f32>, children: &mut Children) -> Size {
        if children.is_empty() {
            return Size::default();
        }
        children.measure_filling(0, width, height)
    }

    fn place(&self, size: Size, children: &mut Children) {
        if !children.is_empty() {
            children.place(0, Rect::new(0.0, 0.0, size.width, size.height));
        }
    }

    fn reaches(&self, _: usize, _: usize) -> Sides {
        Sides::ALL
    }
}

/// Has its child go across it in the middle.
struct Middle {
    direction: Direction,
    width: f32,
}

impl Arrange for Middle {
    fn measure(&self, _: Option<f32>, _: Option<f32>, _: &mut Children) -> Size {
        Size::default()
    }

    fn place(&self, size: Size, children: &mut Children) {
        let (length, _) = axes(self.direction, size);
        let start = (length - self.width) / 2.0;
        if !children.is_empty() {
            children.place(0, along(self.direction, start, self.width, size));
        }
    }
}

fn main_of(direction: Direction, point: Point) -> f32 {
    match direction {
        Direction::Row => point.x,
        Direction::Column => point.y,
    }
}

fn axes(direction: Direction, size: Size) -> (f32, f32) {
    match direction {
        Direction::Row => (size.width, size.height),
        Direction::Column => (size.height, size.width),
    }
}

/// The part of `size` from `start` on that is `length` long, all across.
fn along(direction: Direction, start: f32, length: f32, size: Size) -> Rect {
    match direction {
        Direction::Row => Rect::new(start, 0.0, length, size.height),
        Direction::Column => Rect::new(0.0, start, size.width, length),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn one(size: f32, min: f32, max: f32, grow: f32, shrink: f32) -> Fit {
        Fit {
            size,
            min,
            max,
            grow,
            shrink,
        }
    }

    #[test]
    fn those_that_grow_keep_their_ratio() {
        let free = |size| one(size, 0.0, f32::INFINITY, 1.0, 1.0);
        assert_eq!(fit(2000.0, &[free(300.0), free(700.0)]), [600.0, 1400.0]);
        assert_eq!(fit(500.0, &[free(300.0), free(700.0)]), [150.0, 350.0]);
        assert_eq!(fit(900.0, &[free(1.0), free(2.0)]), [300.0, 600.0]);
        // A ratio stays one however large the least sizes are.
        let limited = [
            one(1.0, 160.0, f32::INFINITY, 1.0, 1.0),
            one(1.0, 320.0, f32::INFINITY, 1.0, 1.0),
        ];
        assert_eq!(fit(1000.0, &limited), [500.0, 500.0]);
        assert_eq!(fit(600.0, &limited), [280.0, 320.0]);
    }

    #[test]
    fn what_keeps_its_size_gives_last() {
        let side = one(240.0, 160.0, 400.0, 0.0, 0.0);
        let content = one(1.0, 320.0, f32::INFINITY, 1.0, 1.0);
        assert_eq!(fit(1000.0, &[side, content]), [240.0, 760.0]);
        assert_eq!(fit(560.0, &[side, content]), [240.0, 320.0]);
        assert_eq!(fit(500.0, &[side, content]), [180.0, 320.0]);
        // Then below the least sizes, in their ratio.
        assert_eq!(fit(240.0, &[side, content]), [80.0, 160.0]);
        assert_eq!(fit(0.0, &[side, content]), [0.0, 0.0]);
    }

    #[test]
    fn the_last_one_fills_what_none_takes() {
        let still = |size, max| one(size, 0.0, max, 0.0, 1.0);
        let all = [still(100.0, f32::INFINITY), still(100.0, 150.0)];
        assert_eq!(fit(500.0, &all), [100.0, 400.0]);
        let full = [
            one(100.0, 0.0, 200.0, 1.0, 1.0),
            one(100.0, 0.0, 150.0, 1.0, 1.0),
        ];
        assert_eq!(fit(500.0, &full), [200.0, 300.0]);
        assert_eq!(fit(500.0, &[]), [0.0; 0]);
    }

    const FREE: Limits = Limits {
        min: Some(100.0),
        max: None,
        grow: 1.0,
        shrink: 1.0,
        reset: None,
        collapses: false,
    };

    const SIDE: Limits = Limits {
        grow: 0.0,
        shrink: 0.0,
        reset: Some(200.0),
        collapses: true,
        ..FREE
    };

    /// The sizes once the line after the first pane was moved, negative ones closed.
    fn moved(limits: &[Limits], closed: f32, sizes: &[f32], by: f32) -> Vec<f32> {
        let states: Vec<_> = sizes.iter().map(|&size| PaneState::new(size)).collect();
        let line = Line {
            limits,
            closed_sizes: &vec![Some(closed); limits.len()],
            beside: (0, 1),
            sizes,
            states: &states,
        };
        signed(&line.moved(by, true))
    }

    fn signed(states: &[PaneState]) -> Vec<f32> {
        let sign = |state: &PaneState| if state.closed { -1.0 } else { 1.0 };
        states
            .iter()
            .map(|state| state.size * sign(state))
            .collect()
    }

    #[test]
    fn a_line_pushes_the_panes_behind_the_next() {
        let sizes = [200.0, 150.0, 300.0];
        let by = |by| moved(&[FREE; 3], 0.0, &sizes, by);
        assert_eq!(by(30.0), [230.0, 120.0, 300.0]);
        assert_eq!(by(80.0), [280.0, 100.0, 270.0]);
        assert_eq!(by(900.0), [450.0, 100.0, 100.0]);
        assert_eq!(by(-900.0), [100.0, 250.0, 300.0]);
        assert_eq!(by(0.0), sizes);
        let mut limits = [FREE; 3];
        limits[0].max = Some(220.0);
        assert_eq!(moved(&limits, 0.0, &sizes, 80.0), [220.0, 130.0, 300.0]);
    }

    #[test]
    fn a_pane_closes_half_way_once_no_other_gives() {
        let sizes = [200.0, 300.0];
        let by = |by| moved(&[SIDE, FREE], 40.0, &sizes, by);
        assert_eq!(by(-100.0), [100.0, 400.0]);
        assert_eq!(by(-129.0), [100.0, 400.0]);
        assert_eq!(by(-130.0), [-200.0, 460.0]);
        // The one behind gives first.
        let three = [150.0, 200.0, 300.0];
        let by = |by| moved(&[FREE, SIDE, FREE], 0.0, &three, by);
        assert_eq!(by(300.0), [450.0, 100.0, 100.0]);
        assert_eq!(by(349.0), [450.0, 100.0, 100.0]);
        assert_eq!(by(350.0), [550.0, -200.0, 100.0]);
    }

    fn line<'a>(
        limits: &'a [Limits],
        closed_sizes: &'a [Option<f32>],
        sizes: &'a [f32],
        states: &'a [PaneState],
    ) -> Line<'a> {
        Line {
            limits,
            closed_sizes,
            beside: (0, 1),
            sizes,
            states,
        }
    }

    #[test]
    fn a_closed_pane_opens_half_way_and_by_a_reset() {
        let states = [
            PaneState {
                size: 250.0,
                closed: true,
            },
            PaneState::new(1.0),
        ];
        let limits = [SIDE, FREE];
        let line = line(&limits, &[Some(40.0), None], &[40.0, 460.0], &states);
        assert_eq!(signed(&line.moved(29.0, true)), [-250.0, 1.0]);
        assert_eq!(signed(&line.moved(30.0, true)), [100.0, 400.0]);
        assert_eq!(signed(&line.moved(90.0, true)), [130.0, 370.0]);
        assert_eq!(signed(&line.moved(-50.0, true)), [-250.0, 1.0]);
        assert_eq!(signed(&line.reset()), [200.0, 300.0]);
    }

    #[test]
    fn a_reset_shares_among_those_that_grow() {
        let even = Limits {
            reset: Some(1.0),
            ..FREE
        };
        let states = [150.0, 450.0].map(PaneState::new);
        let limits = [even, even];
        let sizes = [150.0, 450.0];
        let reset = line(&limits, &[None, None], &sizes, &states).reset();
        assert_eq!(signed(&reset), [300.0, 300.0]);
        let limits = [FREE, SIDE];
        let reset = line(&limits, &[None, None], &sizes, &states).reset();
        assert_eq!(signed(&reset), [400.0, 200.0]);
        let limits = [FREE, FREE];
        let reset = line(&limits, &[None, None], &sizes, &states).reset();
        assert_eq!(signed(&reset), sizes);
    }
}
