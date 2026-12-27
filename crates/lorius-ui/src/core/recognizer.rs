/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

//! What finds out what the user means by input on an element, as the element is given it.

use std::any::Any;
use std::ops::{Deref, DerefMut, RangeInclusive};
use std::time::Duration;

use lorius_gfx::{Point, Size};

use crate::core::component::EventCx;
use crate::core::events::DragPhase;
use crate::platform::{Button, Key, Modifiers, PointerKind};

/// Finds gestures in the input on an element, and tells of them in its own way. An element takes
/// one with [`gestures`](crate::InteractExt::gestures), or a tuple of several, and may get a new
/// one with each view.
///
/// In a tuple, input goes from the first to the last. What one of them [claims](Response::Claim)
/// is no longer for the others.
pub trait GestureRecognizer: 'static {
    /// Kept for each element from one view to the next.
    type State: Default + 'static;

    /// The kinds of input it gets. A gesture that has begun goes on with those it began with.
    fn wants(&self) -> Wants;

    fn input(&self, state: &mut Self::State, input: &Input, cx: &mut GestureCx) -> Response;
}

/// What a recognizer has to do with the input it got. It matters for all that is pressed until
/// it is let go, for wheels, pinches and keys, and for [`Input::Time`] meanwhile.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Response {
    /// Nothing. A press that everyone ignores as it begins goes to clicks and what else is
    /// there, a wheel scrolls and a key does what it is bound to.
    Ignore,
    /// It cannot tell yet. Of what is pressed it hears on, up to [`Input::Cancel`] when someone
    /// else takes it. For wheels, pinches and keys this is as [`Ignore`](Self::Ignore).
    Watch,
    /// It is for this one alone, what is pressed until all of it is let go.
    Claim,
}

/// Buttons of a mouse or a pen.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Buttons(u32);

impl Buttons {
    pub const NONE: Self = Self(0);

    fn bit(button: Button) -> u32 {
        match button {
            Button::Primary => 1,
            Button::Secondary => 1 << 1,
            Button::Middle => 1 << 2,
            Button::Other(number) => 1 << (3 + number.min(28)),
        }
    }

    pub fn contains(self, button: Button) -> bool {
        self.0 & Self::bit(button) != 0
    }

    pub fn is_empty(self) -> bool {
        self == Self::NONE
    }

    #[must_use]
    pub fn with(self, button: Button) -> Self {
        Self(self.0 | Self::bit(button))
    }

    #[must_use]
    pub fn without(self, button: Button) -> Self {
        Self(self.0 & !Self::bit(button))
    }
}

/// The kinds of input a [`GestureRecognizer`] gets.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
#[must_use]
pub struct Wants {
    pub(crate) hover: bool,
    pub(crate) buttons: Buttons,
    /// The least and the most.
    fingers: Option<(usize, usize)>,
    pub(crate) wheel: bool,
    pub(crate) pinch: bool,
    keys_before: bool,
    keys_after: bool,
    pub(crate) modifiers: bool,
}

impl Wants {
    pub fn none() -> Self {
        Self::default()
    }

    /// The mouse or a pen coming, moving and leaving while nothing is pressed.
    pub fn hover(mut self) -> Self {
        self.hover = true;
        self
    }

    /// `button` going down, what the pointer does until all buttons are up, and that. Call it
    /// for each button.
    pub fn button(mut self, button: Button) -> Self {
        self.buttons = self.buttons.with(button);
        self
    }

    /// Fingers while so many are down. It hears of the first ones once there are enough, and no
    /// more once there are too many, unless it claimed them.
    pub fn fingers(mut self, count: RangeInclusive<usize>) -> Self {
        let (least, most) = (*count.start().max(&1), *count.end());
        self.fingers = (least <= most).then_some((least, most));
        self
    }

    /// A wheel, or what a touchpad scrolls by.
    pub fn wheel(mut self) -> Self {
        self.wheel = true;
        self
    }

    /// Pinches on a touchpad.
    pub fn pinch(mut self) -> Self {
        self.pinch = true;
        self
    }

    /// Keys while the focus is on the element or in it, as `priority` says. While it is in a
    /// text field, they are for that alone. Call it for each priority; a key that is not taken
    /// then comes once for each.
    pub fn keys(mut self, priority: KeyPriority) -> Self {
        match priority {
            KeyPriority::BeforeShortcuts => self.keys_before = true,
            KeyPriority::AfterShortcuts => self.keys_after = true,
        }
        self
    }

    /// Changes of the modifiers that are held, while the pointer is on the element, something is
    /// pressed there or the focus is on it or in it. All input tells which are held anyway.
    pub fn modifiers(mut self) -> Self {
        self.modifiers = true;
        self
    }

    /// What either wants.
    pub fn and(self, other: Self) -> Self {
        let fingers = match (self.fingers, other.fingers) {
            (Some(a), Some(b)) => Some((a.0.min(b.0), a.1.max(b.1))),
            (a, b) => a.or(b),
        };
        Self {
            hover: self.hover | other.hover,
            buttons: Buttons(self.buttons.0 | other.buttons.0),
            fingers,
            wheel: self.wheel | other.wheel,
            pinch: self.pinch | other.pinch,
            keys_before: self.keys_before | other.keys_before,
            keys_after: self.keys_after | other.keys_after,
            modifiers: self.modifiers | other.modifiers,
        }
    }

    pub(crate) fn takes_fingers(&self, count: usize) -> bool {
        self.fingers
            .is_some_and(|(least, most)| (least..=most).contains(&count))
    }

    pub(crate) fn takes_keys(&self, priority: KeyPriority) -> bool {
        match priority {
            KeyPriority::BeforeShortcuts => self.keys_before,
            KeyPriority::AfterShortcuts => self.keys_after,
        }
    }

    /// Whether the element is there to be pressed.
    pub(crate) fn takes_presses(&self) -> bool {
        self.buttons.contains(Button::Primary) || self.takes_fingers(1)
    }
}

/// Input on an element. Positions are in points from its top left. `picture` is the same place
/// on what a [`surface`](crate::surface()) shows, in pixels of that; there is none on other
/// elements and while nothing shows.
#[derive(Debug, Clone, PartialEq)]
pub enum Input {
    Pointer(PointerInput),
    Wheel(WheelInput),
    Pinch(PinchInput),
    Key(KeyInput),
    /// Others are held than before.
    Modifiers(InputState),
    /// The time asked for with [`GestureCx::wake_at`] has come.
    Time(InputState),
    /// Something else took what is pressed, or the system did. What the gesture did so far
    /// should be undone, and nothing more comes of it.
    Cancel,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PointerPhase {
    /// It came on the element, with nothing pressed.
    Enter,
    Move,
    Down,
    Up,
    /// It is no longer on the element, or on something in it that takes it.
    Leave,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PointerInput {
    pub phase: PointerPhase,
    pub pointer: PointerKind,
    /// Tells fingers apart for as long as each is down.
    pub id: u64,
    /// Outside the element when a pressed pointer left it.
    pub position: Point,
    /// The element's size.
    pub size: Size,
    pub picture: Option<Point>,
    /// How far it moved since it was last told of.
    pub delta: Point,
    /// What went down or up. For a finger that is the primary button.
    pub button: Option<Button>,
    /// 2 for the second press of a double click, and so on; 0 where nothing went down or up.
    pub count: u32,
    /// Those down now, of a mouse or a pen.
    pub buttons: Buttons,
    pub modifiers: Modifiers,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WheelInput {
    pub position: Point,
    pub size: Size,
    pub picture: Option<Point>,
    /// How far content should move, positive to the right and down.
    pub delta: Point,
    /// It comes in small steps, as from a touchpad.
    pub precise: bool,
    /// It goes on by itself after the fingers left the touchpad. Not every system tells.
    pub momentum: bool,
    pub buttons: Buttons,
    pub modifiers: Modifiers,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PinchInput {
    /// Only what claims the start hears of the rest.
    pub phase: DragPhase,
    pub position: Point,
    pub size: Size,
    pub picture: Option<Point>,
    /// How many times as large things should be as when it was last told of.
    pub scale: f32,
    pub buttons: Buttons,
    pub modifiers: Modifiers,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyPhase {
    Down,
    /// It is held.
    Repeat,
    /// It went up, or the keyboard went elsewhere.
    Up,
}

/// When a recognizer gets a key.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyPriority {
    /// Before it does what it is bound to.
    BeforeShortcuts,
    /// Once nothing else had a use for it, neither what it is bound to nor access keys, finding
    /// by typing or menus. Without a focus, it goes to the outermost element of the window or of
    /// the dialog that has the keyboard.
    AfterShortcuts,
}

/// A key other than modifiers. Dead keys are not told of.
#[derive(Debug, Clone, PartialEq)]
pub struct KeyInput {
    pub phase: KeyPhase,
    /// For a key going up, as it last came down.
    pub priority: KeyPriority,
    pub key: Key,
    /// What a keyboard for US English has in the same place, for keys that go by where they are,
    /// such as W, A, S and D. `None` where that is not known.
    pub place: Option<Key>,
    pub buttons: Buttons,
    pub modifiers: Modifiers,
}

/// What is held.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct InputState {
    pub buttons: Buttons,
    pub modifiers: Modifiers,
}

impl Input {
    /// Whether it stops at the first that claims it. The rest is for all that take part.
    fn is_for_one(&self) -> bool {
        match self {
            Self::Wheel(_) | Self::Pinch(_) => true,
            Self::Key(key) => key.phase != KeyPhase::Up,
            _ => false,
        }
    }
}

/// Given to [`GestureRecognizer::input`]. Handlers take it as an [`EventCx`].
pub struct GestureCx<'a> {
    event: &'a mut EventCx,
    now: Duration,
    /// Once it was asked for.
    wake: Option<Option<Duration>>,
    secondary: Option<Point>,
}

impl<'a> GestureCx<'a> {
    pub(crate) fn new(event: &'a mut EventCx, now: Duration) -> Self {
        Self {
            event,
            now,
            wake: None,
            secondary: None,
        }
    }

    /// Since some moment before the app started.
    pub fn now(&self) -> Duration {
        self.now
    }

    /// Has [`Input::Time`] come at `time`, or with `None` not come. This replaces what was asked
    /// for before, and a cancelled gesture asks for nothing any more.
    pub fn wake_at(&mut self, time: Option<Duration>) {
        self.wake = Some(time);
    }

    /// Does what a click of the secondary button would at `position` of the element: runs
    /// [`on_secondary_click`](crate::InteractExt::on_secondary_click) or opens the
    /// [`context_menu`](crate::OpenExt::context_menu) of the element or what is around it.
    pub fn secondary_click(&mut self, position: Point) {
        self.secondary = Some(position);
    }

    /// Whether a handler called [`EventCx::end_drag`] since this was last asked.
    pub fn take_end_drag(&mut self) -> bool {
        std::mem::take(&mut self.event.end_drag)
    }

    pub(crate) fn secondary(&self) -> Option<Point> {
        self.secondary
    }
}

impl Deref for GestureCx<'_> {
    type Target = EventCx;

    fn deref(&self) -> &EventCx {
        self.event
    }
}

impl DerefMut for GestureCx<'_> {
    fn deref_mut(&mut self) -> &mut EventCx {
        self.event
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
enum Standing {
    #[default]
    Idle,
    Watching,
    Claimed,
    /// It has no part in what is pressed any more.
    Out,
}

/// A recognizer's state, and what decides which input it gets.
pub struct Seat<S> {
    state: S,
    standing: Standing,
    /// Those that are down, whether or not the recognizer hears of them.
    held: Buttons,
    /// Those the gesture began with.
    wants: Option<Wants>,
    /// Those that are down, each with whether the recognizer heard of it.
    fingers: Vec<(PointerInput, bool)>,
    /// Those that are down and it heard of.
    keys: Vec<(Key, KeyPriority)>,
    pinching: bool,
    due: Option<Duration>,
}

impl<S: Default> Default for Seat<S> {
    fn default() -> Self {
        Self {
            state: S::default(),
            standing: Standing::Idle,
            held: Buttons::NONE,
            wants: None,
            fingers: Vec::new(),
            keys: Vec::new(),
            pinching: false,
            due: None,
        }
    }
}

impl<S> Seat<S> {
    fn takes_part(&self) -> bool {
        matches!(self.standing, Standing::Watching | Standing::Claimed)
    }

    fn answer(&self) -> Response {
        match self.standing {
            Standing::Claimed => Response::Claim,
            Standing::Watching => Response::Watch,
            Standing::Idle | Standing::Out => Response::Ignore,
        }
    }

    fn end(&mut self) {
        self.standing = Standing::Idle;
        self.held = Buttons::NONE;
        self.wants = None;
        self.fingers.clear();
    }

    /// Whether it would take part with more fingers than are down.
    fn waits<R: GestureRecognizer<State = S>>(&self, of: &R) -> bool {
        let count = self.fingers.len();
        let wants = GestureRecognizer::wants(of);
        self.standing == Standing::Idle
            && count > 0
            && wants.fingers.is_some_and(|(least, _)| count < least)
    }

    fn tell<R>(&mut self, to: &R, input: &Input, cx: &mut GestureCx) -> Response
    where
        R: GestureRecognizer<State = S>,
    {
        let mut inner = GestureCx::new(cx.event, cx.now);
        let response = to.input(&mut self.state, input, &mut inner);
        let (wake, secondary) = (inner.wake, inner.secondary);
        if let Some(due) = wake {
            self.due = due;
        }
        cx.secondary = secondary.or(cx.secondary);
        response
    }

    /// Tells of what is pressed.
    fn ask<R>(&mut self, of: &R, input: &Input, cx: &mut GestureCx) -> Response
    where
        R: GestureRecognizer<State = S>,
    {
        let response = self.tell(of, input, cx);
        if self.standing != Standing::Claimed {
            self.standing = match response {
                Response::Ignore => Standing::Out,
                Response::Watch => Standing::Watching,
                Response::Claim => Standing::Claimed,
            };
        }
        self.answer()
    }

    /// Leaves what is pressed to someone else.
    fn withdraw<R>(&mut self, from: &R, cx: &mut GestureCx)
    where
        R: GestureRecognizer<State = S>,
    {
        if self.held.is_empty() && self.fingers.is_empty() {
            return;
        }
        let took_part = self.takes_part();
        self.standing = Standing::Out;
        if took_part {
            self.due = None;
            self.tell(from, &Input::Cancel, cx);
        }
    }

    fn give<R>(&mut self, to: &R, input: &Input, cx: &mut GestureCx) -> Response
    where
        R: GestureRecognizer<State = S>,
    {
        let wants = self.wants.unwrap_or_else(|| GestureRecognizer::wants(to));
        match input {
            Input::Pointer(pointer) => return self.give_pointer(to, wants, pointer, cx),
            Input::Wheel(_) if wants.wheel => return self.tell(to, input, cx),
            Input::Pinch(pinch) => match pinch.phase {
                DragPhase::Start if wants.pinch => {
                    let response = self.tell(to, input, cx);
                    self.pinching = response == Response::Claim;
                    return response;
                }
                DragPhase::Start => {}
                phase if self.pinching => {
                    self.pinching = phase == DragPhase::Move;
                    self.tell(to, input, cx);
                    return Response::Claim;
                }
                _ => {}
            },
            Input::Key(key) if key.phase == KeyPhase::Up => {
                let place = key.place.as_ref().unwrap_or(&key.key);
                if let Some(at) = self.keys.iter().position(|(held, _)| held == place) {
                    let (_, priority) = self.keys.remove(at);
                    let key = key.clone();
                    self.tell(to, &Input::Key(KeyInput { priority, ..key }), cx);
                }
            }
            Input::Key(key) if wants.takes_keys(key.priority) => {
                let place = key.place.as_ref().unwrap_or(&key.key);
                match self.keys.iter_mut().find(|(held, _)| held == place) {
                    Some((_, priority)) => *priority = key.priority,
                    None => self.keys.push((place.clone(), key.priority)),
                }
                return self.tell(to, input, cx);
            }
            Input::Modifiers(_) if wants.modifiers => {
                self.tell(to, input, cx);
            }
            Input::Time(_) if self.due.is_some_and(|due| due <= cx.now) => {
                self.due = None;
                if self.takes_part() {
                    return self.ask(to, input, cx);
                }
                self.tell(to, input, cx);
            }
            Input::Time(_) => return self.answer(),
            Input::Cancel => {
                let took_part = self.takes_part() || self.pinching;
                self.end();
                self.pinching = false;
                if took_part {
                    self.due = None;
                    self.tell(to, input, cx);
                }
            }
            _ => {}
        }
        Response::Ignore
    }

    fn give_pointer<R>(
        &mut self,
        to: &R,
        wants: Wants,
        pointer: &PointerInput,
        cx: &mut GestureCx,
    ) -> Response
    where
        R: GestureRecognizer<State = S>,
    {
        let input = Input::Pointer(*pointer);
        let touch = pointer.pointer == PointerKind::Touch;
        let wanted = pointer.button.is_none_or(|b| wants.buttons.contains(b));
        match pointer.phase {
            PointerPhase::Down if touch => return self.give_finger(to, wants, pointer, cx),
            PointerPhase::Down => {
                self.held = pointer.button.map_or(self.held, |b| self.held.with(b));
                if wanted && self.standing != Standing::Out {
                    self.wants = Some(wants);
                    return self.ask(to, &input, cx);
                }
            }
            PointerPhase::Move | PointerPhase::Up if touch => {
                let at = self.fingers.iter().position(|(f, _)| f.id == pointer.id);
                let Some(at) = at else {
                    return self.answer();
                };
                let heard = self.fingers[at].1;
                self.fingers[at].0 = *pointer;
                if pointer.phase == PointerPhase::Up {
                    self.fingers.remove(at);
                }
                if heard && self.takes_part() {
                    self.ask(to, &input, cx);
                }
                let answer = self.answer();
                if self.fingers.is_empty() {
                    self.end();
                }
                return answer;
            }
            PointerPhase::Move | PointerPhase::Up if !self.held.is_empty() => {
                if wanted && self.takes_part() {
                    self.ask(to, &input, cx);
                }
                let answer = self.answer();
                // In a tuple, buttons that none of it wants may still be down.
                self.held = pointer
                    .button
                    .map_or(self.held, |button| self.held.without(button));
                if self.held.is_empty() {
                    self.end();
                }
                return answer;
            }
            _ => {
                if wants.hover && pointer.button.is_none() && pointer.buttons.is_empty() {
                    self.tell(to, &input, cx);
                }
                return Response::Ignore;
            }
        }
        self.answer()
    }

    fn give_finger<R>(
        &mut self,
        to: &R,
        wants: Wants,
        pointer: &PointerInput,
        cx: &mut GestureCx,
    ) -> Response
    where
        R: GestureRecognizer<State = S>,
    {
        self.fingers.push((*pointer, false));
        let count = self.fingers.len();
        let Some((least, most)) = wants.fingers else {
            return self.answer();
        };
        if self.standing == Standing::Out || count < least {
            return self.answer();
        }
        if count > most {
            if self.standing != Standing::Claimed {
                self.withdraw(to, cx);
            }
            return self.answer();
        }
        self.wants = Some(wants);
        for at in 0..count {
            let (finger, heard) = &mut self.fingers[at];
            if std::mem::replace(heard, true) {
                continue;
            }
            let down = PointerInput {
                phase: PointerPhase::Down,
                button: Some(Button::Primary),
                delta: Point::default(),
                count: finger.count.max(1),
                ..*finger
            };
            if self.ask(to, &Input::Pointer(down), cx) == Response::Ignore {
                break;
            }
        }
        self.answer()
    }
}

/// A [`GestureRecognizer`] of any type.
pub(crate) trait AnyRecognizer {
    fn wants(&self) -> Wants;
    fn seat(&self) -> Box<dyn Any>;
    /// Whether `seat` is one of this type.
    fn fits(&self, seat: &dyn Any) -> bool;
    fn give(&self, seat: &mut dyn Any, input: &Input, cx: &mut GestureCx) -> Response;
    fn due(&self, seat: &dyn Any) -> Option<Duration>;
}

/// Tells apart recognizers whose states are of one type.
struct SeatOf<R: GestureRecognizer>(Seat<R::State>);

impl<R: GestureRecognizer> AnyRecognizer for R {
    fn wants(&self) -> Wants {
        GestureRecognizer::wants(self)
    }

    fn seat(&self) -> Box<dyn Any> {
        Box::new(SeatOf::<R>(Seat::default()))
    }

    fn fits(&self, seat: &dyn Any) -> bool {
        seat.is::<SeatOf<R>>()
    }

    fn give(&self, seat: &mut dyn Any, input: &Input, cx: &mut GestureCx) -> Response {
        let seat = seat.downcast_mut::<SeatOf<R>>();
        seat.map_or(Response::Ignore, |seat| seat.0.give(self, input, cx))
    }

    fn due(&self, seat: &dyn Any) -> Option<Duration> {
        seat.downcast_ref::<SeatOf<R>>()?.0.due
    }
}

macro_rules! tuples {
    ($($($name:ident $at:tt)+;)+) => {$(
        impl<$($name: GestureRecognizer),+> GestureRecognizer for ($($name,)+) {
            type State = ($(Seat<$name::State>,)+);

            fn wants(&self) -> Wants {
                Wants::none()$(.and(GestureRecognizer::wants(&self.$at)))+
            }

            fn input(
                &self,
                state: &mut Self::State,
                input: &Input,
                cx: &mut GestureCx,
            ) -> Response {
                let for_one = input.is_for_one();
                let mut answer = Response::Ignore;
                let mut claimed = None;
                $(
                    if claimed.is_some() && !for_one {
                        state.$at.withdraw(&self.$at, cx);
                    }
                    if claimed.is_none() || !for_one {
                        match state.$at.give(&self.$at, input, cx) {
                            Response::Claim => claimed = claimed.or(Some($at)),
                            Response::Watch => answer = Response::Watch,
                            Response::Ignore if state.$at.waits(&self.$at) => {
                                answer = Response::Watch;
                            }
                            Response::Ignore => {}
                        }
                    }
                )+
                if matches!(input, Input::Pointer(_) | Input::Time(_))
                    && claimed.is_none()
                    && answer == Response::Ignore
                {
                    // Nothing tells of the rest of what is pressed now.
                    $(state.$at.end();)+
                }
                if claimed.is_some() && !for_one {
                    $(
                        if claimed != Some($at) {
                            state.$at.withdraw(&self.$at, cx);
                        }
                    )+
                }
                cx.wake_at([$(state.$at.due),+].into_iter().flatten().min());
                claimed.map_or(answer, |_| Response::Claim)
            }
        }
    )+};
}

tuples! {
    A 0;
    A 0 B 1;
    A 0 B 1 C 2;
    A 0 B 1 C 2 D 3;
    A 0 B 1 C 2 D 3 E 4;
    A 0 B 1 C 2 D 3 E 4 F 5;
}
