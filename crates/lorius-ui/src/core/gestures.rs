/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

//! Hands input to the recognizers of elements, and settles who gets what is pressed: one of
//! them, or what scrolls or opens a menu around it.

use std::time::Duration;

use lorius_gfx::{Point, Size};

use crate::core::events::DragPhase;
use crate::core::recognizer::{
    Buttons, GestureCx, Input, InputState, KeyInput, KeyPhase, KeyPriority, PinchInput,
    PointerInput, PointerPhase, Response, Wants, WheelInput,
};
use crate::core::style::Condition;
use crate::core::tree::{Node, Place, Tree};
use crate::core::window::Window;
use crate::platform::{Button, KeyEvent, Modifiers, Platform, Pointer, PointerButton};

#[derive(Default)]
pub(super) struct Gestures {
    session: Option<Session>,
    /// What the pointer is on that wants to know.
    over: Option<Place>,
    last: Point,
    pub(super) modifiers: Modifiers,
    keys: Vec<HeldKey>,
    /// A key that was offered already, and comes again as nothing took it.
    offered: Option<KeyEvent>,
    pinched: Option<Place>,
    /// Who asked to be told once a time has come.
    waiting: Vec<(Place, Duration)>,
    /// Where someone asked for a click of the secondary button.
    secondary: Option<(Place, Point)>,
    closes: bool,
}

/// A key that is down.
struct HeldKey {
    /// Who heard of it.
    by: Place,
    key: KeyEvent,
    /// As it was last told.
    priority: KeyPriority,
}

/// What is pressed, from the first button or finger down to the last one up.
struct Session {
    touch: bool,
    /// The mouse or the pen, or all fingers, where each is.
    pointers: Vec<Pointer>,
    buttons: Buttons,
    /// Who may still claim it, the innermost first, or only who did.
    members: Vec<Place>,
    claimed: bool,
    /// What shows as pressed.
    pressed: Place,
}

#[derive(Clone, Copy)]
enum Pressing {
    Button(Button),
    /// So many fingers are down with it.
    Fingers(usize),
}

impl Pressing {
    fn is_wanted(self, wants: &Wants) -> bool {
        match self {
            Self::Button(button) => wants.buttons.contains(button),
            Self::Fingers(count) => wants.takes_fingers(count),
        }
    }
}

/// Something about a pointer, in the window.
#[derive(Clone, Copy)]
struct Happening {
    phase: PointerPhase,
    pointer: Pointer,
    delta: Point,
    button: Option<Button>,
    count: u32,
}

impl Happening {
    fn new(phase: PointerPhase, pointer: Pointer, delta: Point) -> Self {
        Self {
            phase,
            pointer,
            delta,
            button: None,
            count: 0,
        }
    }

    fn of(phase: PointerPhase, by: &PointerButton, delta: Point) -> Self {
        Self {
            button: Some(by.button),
            count: by.count,
            ..Self::new(phase, by.pointer, delta)
        }
    }
}

/// A place on an element.
struct Spot {
    position: Point,
    size: Size,
    picture: Option<Point>,
}

fn between(from: Point, to: Point) -> Point {
    Point {
        x: to.x - from.x,
        y: to.y - from.y,
    }
}

impl Node {
    fn wants(&self) -> Option<Wants> {
        let recognizer = self.on.gestures.as_ref()?;
        (!self.is_disabled()).then(|| recognizer.wants())
    }

    /// Whether what goes down on it is not for recognizers around it.
    fn keeps(&self, pressing: Pressing) -> bool {
        match pressing {
            Pressing::Button(Button::Primary) => self.takes_other_presses() || self.on.window_drag,
            Pressing::Button(Button::Secondary) => self.on.takes_secondary() && !self.is_disabled(),
            // Clicks take these too, but what goes by them moves a view that things lie on.
            Pressing::Button(_) => false,
            Pressing::Fingers(1) => {
                self.takes_other_presses() || self.on.window_drag || self.scrolls()
            }
            Pressing::Fingers(_) => false,
        }
    }
}

impl Tree {
    fn spot(&self, index: usize, at: Point) -> Spot {
        let frame = self.node(index).frame;
        let at = self.point_at(index, at);
        Spot {
            position: Point {
                x: at.x - frame.x,
                y: at.y - frame.y,
            },
            size: frame.size(),
            picture: self.picture_point(index, at),
        }
    }

    /// Whose recognizers may get what goes down on `path`, the innermost first.
    fn recognizers(&self, path: &[usize], pressing: Pressing) -> Vec<usize> {
        let mut found = Vec::new();
        for &index in path.iter().rev() {
            let node = self.node(index);
            if node.wants().is_some_and(|wants| pressing.is_wanted(&wants)) {
                found.push(index);
            }
            if node.keeps(pressing) {
                break;
            }
        }
        found
    }

    /// The innermost node of `path` with a recognizer that `wants`, unless something in it takes
    /// the pointer.
    fn pointed(&self, path: &[usize], wants: impl Fn(&Wants) -> bool) -> Option<Place> {
        for &index in path.iter().rev() {
            let node = self.node(index);
            if node.wants().is_some_and(|of| wants(&of)) {
                return Some(self.place(index));
            }
            if node.takes_presses() {
                return None;
            }
        }
        None
    }

    /// The nodes that keys go to while the focus is where it is.
    fn focused_path(&self) -> Vec<usize> {
        let focus = self.focus.filter(|&focus| self.is_live(focus));
        focus.map_or(Vec::new(), |focus| self.key_path(Some(focus)))
    }

    /// The nodes that keys of `priority` go to now.
    fn path_for(&self, priority: KeyPriority) -> Vec<usize> {
        let path = self.focused_path();
        if path.is_empty() && priority == KeyPriority::AfterShortcuts {
            return self.key_path(self.key_dialog());
        }
        path
    }
}

impl Window {
    fn input_state(&self) -> InputState {
        let session = self.gestures.session.as_ref();
        InputState {
            buttons: session.map_or(Buttons::NONE, |session| session.buttons),
            modifiers: self.gestures.modifiers,
        }
    }

    /// Hands the recognizer at `place` what `input` makes for the node there.
    fn give(&mut self, place: Place, input: impl FnOnce(&Tree, usize) -> Input) -> Response {
        self.give_at(place, self.tree.now, input)
    }

    fn give_at(
        &mut self,
        place: Place,
        now: Duration,
        input: impl FnOnce(&Tree, usize) -> Input,
    ) -> Response {
        self.gestures.waiting.retain(|(other, _)| *other != place);
        let Some(index) = self.tree.at(place) else {
            return Response::Ignore;
        };
        let node = self.tree.node_mut(index);
        let Some(recognizer) = node.on.gestures.clone() else {
            return Response::Ignore;
        };
        let disabled = node.is_disabled();
        let seat = node.seat.take().filter(|seat| recognizer.fits(&**seat));
        let mut seat = seat.unwrap_or_else(|| recognizer.seat());
        let input = if disabled {
            Input::Cancel
        } else {
            input(&self.tree, index)
        };
        let mut event = self.tree.event_cx(Some(index));
        let mut cx = GestureCx::new(&mut event, now);
        let response = recognizer.give(&mut *seat, &input, &mut cx);
        if let Some(at) = cx.secondary() {
            let frame = self.tree.node(index).frame;
            let at = Point {
                x: frame.x + at.x,
                y: frame.y + at.y,
            };
            let at = self.tree.mapping_of(index).point(at);
            self.gestures.secondary = Some((place, at));
        }
        if let Some(due) = recognizer.due(&*seat) {
            self.gestures.waiting.push((place, due));
        }
        self.tree.node_mut(index).seat = Some(seat);
        self.tree.follow(&mut event);
        self.tree.apply_focus_request(true);
        self.gestures.closes |= event.close_window;
        response
    }

    fn tell_pointer(&mut self, place: Place, what: Happening) -> Response {
        let InputState { buttons, modifiers } = self.input_state();
        self.give(place, |tree, index| {
            let Spot {
                position,
                size,
                picture,
            } = tree.spot(index, what.pointer.position);
            Input::Pointer(PointerInput {
                phase: what.phase,
                pointer: what.pointer.kind,
                id: what.pointer.id,
                position,
                size,
                picture,
                delta: tree.way_at(index, what.delta),
                button: what.button,
                count: what.count,
                buttons,
                modifiers,
            })
        })
    }

    /// Does what handlers of recognizers asked for beyond the tree. Returns false when one asked
    /// to close the window.
    pub(super) fn follow_gestures(&mut self, platform: &dyn Platform) -> bool {
        self.settle_keys(platform);
        let mut open = true;
        if let Some((place, at)) = self.gestures.secondary.take()
            && let Some(index) = self.tree.at(place)
        {
            let path = self.tree.path_to(index);
            let taker = path.into_iter().rfind(|&index| {
                let node = self.tree.node(index);
                node.on.takes_secondary() && !node.is_disabled()
            });
            let by = PointerButton {
                pointer: Pointer::mouse(at),
                button: Button::Secondary,
                modifiers: self.gestures.modifiers,
                count: 1,
            };
            open = taker.is_none_or(|taker| self.secondary(taker, &by, platform));
        }
        open && !std::mem::take(&mut self.gestures.closes)
    }

    /// The node that shows as pressed by the mouse for a gesture.
    pub(super) fn gesture_pressed(&self) -> Option<usize> {
        let session = self.gestures.session.as_ref();
        let session = session.filter(|session| !session.touch)?;
        self.tree.at(session.pressed)
    }

    pub(super) fn in_gesture(&self) -> bool {
        self.gestures.session.is_some()
    }

    pub(super) fn gesture_has(&self, pointer: &Pointer) -> bool {
        let session = self.gestures.session.as_ref();
        session.is_some_and(|session| session.pointers.iter().any(|p| p.is(pointer)))
    }

    /// Whether a recognizer waits to see whether what is pressed is held.
    pub(super) fn gesture_waits(&self) -> bool {
        let session = self.gestures.session.as_ref();
        session.is_some_and(|session| {
            let mut waiting = self.gestures.waiting.iter();
            waiting.any(|(place, _)| session.members.contains(place))
        })
    }

    /// Takes a button or a finger that goes down after others of a gesture, or a second finger
    /// that makes one. Returns whether it is not for anything else.
    pub(super) fn gesture_joined(&mut self, down: &PointerButton) -> bool {
        let touch = down.pointer.is_touch();
        let Some(session) = &mut self.gestures.session else {
            return touch && self.second_finger(down);
        };
        if session.touch != touch || !touch && !session.pointers[0].is(&down.pointer) {
            return true;
        }
        if touch {
            session.pointers.push(down.pointer);
            let count = session.pointers.len();
            if !session.claimed {
                self.widen(count);
            }
            self.finger_presses();
        } else if session.buttons.contains(down.button) {
            // It went up where that was not told, such as in a loop of the system's own.
            self.cancel_gesture();
            return false;
        } else {
            session.buttons = session.buttons.with(down.button);
            session.pointers[0] = down.pointer;
        }
        self.tell_session(Happening::of(PointerPhase::Down, down, Point::default()));
        true
    }

    /// The recognizers for `count` fingers where all of those down are.
    fn under_fingers(&self, fingers: &[Pointer], count: usize) -> Vec<Place> {
        let mut paths = fingers.iter().map(|f| self.tree.path_at(f.position));
        let mut common = paths.next().unwrap_or_default();
        for path in paths {
            let same = common.iter().zip(&path).take_while(|(a, b)| a == b);
            let same = same.count();
            common.truncate(same);
        }
        let found = self.tree.recognizers(&common, Pressing::Fingers(count));
        found.into_iter().map(|i| self.tree.place(i)).collect()
    }

    /// Lets those take part that want as many fingers as there are now.
    fn widen(&mut self, count: usize) {
        let Some(session) = &self.gestures.session else {
            return;
        };
        let pointers = session.pointers.clone();
        let mut found = self.under_fingers(&pointers, count);
        found.retain(|place| !session.members.contains(place));
        for place in found {
            for &finger in &pointers[..count - 1] {
                self.tell_pointer(place, first_down(finger));
            }
            if let Some(session) = &mut self.gestures.session {
                session.members.push(place);
            }
        }
    }

    /// Makes a gesture of the finger that is down already and `down`, if one is wanted and the
    /// first has not become anything else.
    fn second_finger(&mut self, down: &PointerButton) -> bool {
        let Some(first) = self.free_finger() else {
            return false;
        };
        let pointers = vec![first, down.pointer];
        let members = self.under_fingers(&pointers, 2);
        let Some(&pressed) = members.first() else {
            return false;
        };
        self.gestures.session = Some(Session {
            touch: true,
            pointers,
            buttons: Buttons::NONE,
            members,
            claimed: false,
            pressed,
        });
        let began = self.tell_session(first_down(first));
        let what = Happening::of(PointerPhase::Down, down, Point::default());
        if !self.tell_session(what) && !began {
            self.cancel_gesture();
            return false;
        }
        self.release_press();
        self.finger_presses();
        self.show_pressed(true);
        true
    }

    /// Lets recognizers have what goes down. Returns whether any took it.
    pub(super) fn gesture_begins(&mut self, down: &PointerButton) -> bool {
        let at = down.pointer.position;
        let touch = down.pointer.is_touch();
        let mut path = self.tree.path_at(at);
        let pressing = if touch {
            // A finger reaches small things from beside them.
            if let Some(hit) = self.tree.touch_hit(at).filter(|hit| !path.contains(hit)) {
                path = self.tree.path_to(hit);
            }
            Pressing::Fingers(1)
        } else {
            Pressing::Button(down.button)
        };
        let found = self.tree.recognizers(&path, pressing);
        let Some(&innermost) = found.first() else {
            return false;
        };
        let primary = !touch && down.button == Button::Primary;
        if primary {
            self.tree.focus_at(at);
        }
        self.gestures.session = Some(Session {
            touch,
            pointers: vec![down.pointer],
            buttons: if touch {
                Buttons::NONE
            } else {
                Buttons::NONE.with(down.button)
            },
            members: found.iter().map(|&i| self.tree.place(i)).collect(),
            claimed: false,
            pressed: self.tree.place(innermost),
        });
        if !self.tell_session(Happening::of(PointerPhase::Down, down, Point::default())) {
            self.cancel_gesture();
            return false;
        }
        self.show_pressed(true);
        if primary {
            self.gestures.closes |= !self.select(&path, down, false);
            self.tree.text_leave(at);
        } else if !touch {
            self.tree.focus_at(at);
        }
        true
    }

    /// Tells those that take part. Returns whether what is pressed is for any of them.
    fn tell_session(&mut self, what: Happening) -> bool {
        let Some(session) = &self.gestures.session else {
            return false;
        };
        let mut taken = false;
        for place in session.members.clone() {
            match self.tell_pointer(place, what) {
                Response::Claim => {
                    self.claim(place);
                    return true;
                }
                Response::Watch => taken = true,
                Response::Ignore => {}
            }
        }
        taken
    }

    /// Leaves what is pressed to `place` alone.
    fn claim(&mut self, place: Place) {
        let Some(session) = &mut self.gestures.session else {
            return;
        };
        if std::mem::replace(&mut session.claimed, true) {
            return;
        }
        let touch = session.touch;
        let others = std::mem::replace(&mut session.members, vec![place]);
        for other in others.into_iter().filter(|other| *other != place) {
            self.give(other, |_, _| Input::Cancel);
        }
        if touch {
            self.finger_presses();
            if let Some(index) = self.tree.at(place) {
                self.tree.focus_pressed(index);
            }
        }
    }

    fn show_pressed(&mut self, on: bool) {
        let session = self.gestures.session.as_ref();
        if let Some(index) = session.and_then(|session| self.tree.at(session.pressed)) {
            self.tree.set_condition(index, Condition::PRESSED, on);
        }
    }

    pub(super) fn gesture_moved(&mut self, pointer: Pointer) {
        let Some(session) = &mut self.gestures.session else {
            return;
        };
        let Some(known) = session.pointers.iter_mut().find(|p| p.is(&pointer)) else {
            return;
        };
        let from = std::mem::replace(known, pointer).position;
        let delta = between(from, pointer.position);
        if delta != Point::default() {
            self.tell_session(Happening::new(PointerPhase::Move, pointer, delta));
        }
    }

    /// Tells that something of what is pressed went up, and ends the gesture with the last.
    pub(super) fn gesture_lifted(&mut self, up: &PointerButton) {
        let Some(session) = &mut self.gestures.session else {
            return;
        };
        let Some(at) = session.pointers.iter().position(|p| p.is(&up.pointer)) else {
            return;
        };
        let delta = between(session.pointers[at].position, up.pointer.position);
        let mut up = *up;
        let over = if session.touch {
            session.pointers.remove(at);
            session.pointers.is_empty()
        } else {
            // Where a modifier makes the primary button the secondary one, it may have gone up
            // first.
            if !session.buttons.contains(up.button) {
                up.button = match up.button {
                    Button::Primary => Button::Secondary,
                    Button::Secondary => Button::Primary,
                    other => other,
                };
            }
            session.buttons = session.buttons.without(up.button);
            session.pointers[at] = up.pointer;
            session.buttons.is_empty()
        };
        let taps = over && self.finger_taps();
        self.tell_session(Happening::of(PointerPhase::Up, &up, delta));
        if !over {
            return;
        }
        self.show_pressed(false);
        let Some(session) = self.gestures.session.take() else {
            return;
        };
        if !session.touch {
            self.gestures.last = up.pointer.position;
            self.hover();
        } else if taps
            && !session.claimed
            && let Some(index) = self.tree.at(session.pressed)
        {
            self.tree.focus_pressed(index);
        }
    }

    /// Ends what is pressed as if it had not been.
    pub(super) fn cancel_gesture(&mut self) {
        self.show_pressed(false);
        if let Some(session) = self.gestures.session.take() {
            for place in session.members {
                self.give(place, |_, _| Input::Cancel);
            }
        }
    }

    /// Tells what the pointer came on or left, being on `path` now.
    pub(super) fn hover_gestures(&mut self, path: &[usize]) {
        if self.gestures.session.as_ref().is_some_and(|s| !s.touch)
            || self.pressed.is_some()
            || self.tree.carried.is_some()
        {
            return;
        }
        let over = self.tree.pointed(path, |wants| wants.hover);
        if over == self.gestures.over {
            return;
        }
        let at = self.pointer.unwrap_or(self.gestures.last);
        let what = |phase| Happening::new(phase, Pointer::mouse(at), Point::default());
        if let Some(old) = std::mem::replace(&mut self.gestures.over, over) {
            self.tell_pointer(old, what(PointerPhase::Leave));
        }
        if let Some(new) = over {
            self.tell_pointer(new, what(PointerPhase::Enter));
        }
        self.gestures.last = at;
    }

    /// Tells of a move with nothing pressed.
    pub(super) fn gesture_hovered(&mut self, pointer: Pointer) {
        let from = std::mem::replace(&mut self.gestures.last, pointer.position);
        let delta = between(from, pointer.position);
        if self.pressed.is_none()
            && self.tree.carried.is_none()
            && delta != Point::default()
            && let Some(over) = self.gestures.over
        {
            self.tell_pointer(over, Happening::new(PointerPhase::Move, pointer, delta));
        }
    }

    pub(super) fn gesture_time(&mut self) {
        let now = self.tree.now;
        let due = self.gestures.waiting.iter().filter(|(_, due)| *due <= now);
        for (place, _) in due.copied().collect::<Vec<_>>() {
            self.wake(place, now);
        }
    }

    fn wake(&mut self, place: Place, now: Duration) {
        let state = self.input_state();
        let response = self.give_at(place, now, |_, _| Input::Time(state));
        let session = self.gestures.session.as_ref();
        if response == Response::Claim && session.is_some_and(|s| s.members.contains(&place)) {
            self.claim(place);
        }
    }

    /// Has the time come that recognizers of what is pressed wait for.
    #[cfg(feature = "automation")]
    pub(crate) fn hold_gesture(&mut self) {
        let session = self.gestures.session.as_ref();
        let members = session.map_or(Vec::new(), |session| session.members.clone());
        for (place, due) in self.gestures.waiting.clone() {
            if members.contains(&place) {
                self.wake(place, due);
            }
        }
    }

    /// Turns a wheel at `at` for the innermost that takes it: a recognizer, or what scrolls.
    pub(super) fn turn_wheel(&mut self, at: Point, delta: Point, precise: bool, momentum: bool) {
        let InputState { buttons, modifiers } = self.input_state();
        for index in self.tree.path_at(at).into_iter().rev() {
            if !self.tree.is_live(index) {
                continue;
            }
            if self.tree.node(index).wants().is_some_and(|w| w.wheel) {
                let place = self.tree.place(index);
                let response = self.give(place, |tree, index| {
                    let Spot {
                        position,
                        size,
                        picture,
                    } = tree.spot(index, at);
                    Input::Wheel(WheelInput {
                        position,
                        size,
                        picture,
                        delta: tree.way_at(index, delta),
                        precise,
                        momentum,
                        buttons,
                        modifiers,
                    })
                });
                if response == Response::Claim {
                    return;
                }
            }
            if self.tree.is_live(index) && self.tree.scroll_by_wheel(index, delta) {
                return;
            }
        }
    }

    pub(super) fn pinch(&mut self, at: Point, phase: DragPhase, scale: f32) {
        let InputState { buttons, modifiers } = self.input_state();
        let input = |tree: &Tree, index| {
            let Spot {
                position,
                size,
                picture,
            } = tree.spot(index, at);
            Input::Pinch(PinchInput {
                phase,
                position,
                size,
                picture,
                scale,
                buttons,
                modifiers,
            })
        };
        if phase != DragPhase::Start {
            if let Some(place) = self.gestures.pinched {
                self.give(place, input);
            }
            if phase != DragPhase::Move {
                self.gestures.pinched = None;
            }
            return;
        }
        self.gestures.pinched = None;
        for index in self.tree.path_at(at).into_iter().rev() {
            if !self.tree.is_live(index) || !self.tree.node(index).wants().is_some_and(|w| w.pinch)
            {
                continue;
            }
            let place = self.tree.place(index);
            if self.give(place, input) == Response::Claim {
                self.gestures.pinched = Some(place);
                return;
            }
        }
    }

    pub(super) fn modifiers_changed(&mut self, modifiers: Modifiers) {
        if std::mem::replace(&mut self.gestures.modifiers, modifiers) == modifiers {
            return;
        }
        self.carry_with(modifiers);
        let mut told = match (&self.gestures.session, self.pointer) {
            (Some(session), _) => session.members.clone(),
            (None, Some(at)) => {
                let path = self.tree.path_at(at);
                let pointed = self.tree.pointed(&path, |wants| wants.modifiers);
                pointed.into_iter().collect()
            }
            (None, None) => Vec::new(),
        };
        for index in self.tree.focused_path().into_iter().rev() {
            let place = self.tree.place(index);
            let wants = self.tree.node(index).wants();
            if wants.is_some_and(|wants| wants.modifiers) && !told.contains(&place) {
                told.push(place);
            }
        }
        let state = self.input_state();
        for place in told {
            self.give(place, |_, _| Input::Modifiers(state));
        }
    }

    fn tell_key(
        &mut self,
        place: Place,
        phase: KeyPhase,
        priority: KeyPriority,
        key: &KeyEvent,
    ) -> Response {
        let InputState { buttons, modifiers } = self.input_state();
        self.give(place, |_, _| {
            Input::Key(KeyInput {
                phase,
                priority,
                key: key.key.clone(),
                place: key.place.clone(),
                buttons,
                modifiers,
            })
        })
    }

    /// Remembers the key that recognizers had, which then comes again as nothing else took it.
    pub(super) fn key_was_offered(&mut self, key: Option<KeyEvent>) {
        self.gestures.offered = key;
    }

    pub(super) fn is_offered_again(&mut self, key: &KeyEvent) -> bool {
        self.gestures.offered.take().as_ref() == Some(key)
    }

    /// Lets the recognizers that want it with `priority` have a key that goes down. Returns
    /// whether one took it.
    pub(super) fn gesture_key(&mut self, key: &KeyEvent, priority: KeyPriority) -> bool {
        if self.tree.focused_field().is_some() {
            return false;
        }
        let phase = if key.repeat {
            KeyPhase::Repeat
        } else {
            KeyPhase::Down
        };
        for index in self.tree.path_for(priority).into_iter().rev() {
            if !self.tree.is_live(index) {
                continue;
            }
            let wants = self.tree.node(index).wants();
            if !wants.is_some_and(|wants| wants.takes_keys(priority)) {
                continue;
            }
            let by = self.tree.place(index);
            let mut keys = self.gestures.keys.iter_mut();
            match keys.find(|held| held.by == by && held.key.is_of(key)) {
                Some(held) => held.priority = priority,
                None => self.gestures.keys.push(HeldKey {
                    by,
                    key: key.clone(),
                    priority,
                }),
            }
            if self.tell_key(by, phase, priority, key) == Response::Claim {
                return true;
            }
        }
        false
    }

    pub(super) fn key_up(&mut self, key: &KeyEvent) {
        let keys = &mut self.gestures.keys;
        let up: Vec<_> = keys.extract_if(.., |held| held.key.is_of(key)).collect();
        for held in up {
            self.tell_key(held.by, KeyPhase::Up, held.priority, key);
        }
    }

    /// Has keys be up for those that the keyboard went away from.
    fn settle_keys(&mut self, platform: &dyn Platform) {
        if self.gestures.keys.is_empty() {
            return;
        }
        let hears = self.has_key(platform) && self.tree.focused_field().is_none();
        let places = |priority| -> Vec<Place> {
            let path = self.tree.path_for(priority).into_iter();
            path.map(|i| self.tree.place(i)).collect()
        };
        let before = places(KeyPriority::BeforeShortcuts);
        let after = places(KeyPriority::AfterShortcuts);
        let stays = |held: &HeldKey| {
            hears
                && match held.priority {
                    KeyPriority::BeforeShortcuts => before.contains(&held.by),
                    KeyPriority::AfterShortcuts => after.contains(&held.by),
                }
        };
        let keys = &mut self.gestures.keys;
        let gone: Vec<_> = keys.extract_if(.., |held| !stays(held)).collect();
        for held in gone {
            self.tell_key(held.by, KeyPhase::Up, held.priority, &held.key);
        }
    }
}

/// `finger` going down where it is now, for those that did not hear of it before.
fn first_down(finger: Pointer) -> Happening {
    Happening {
        button: Some(Button::Primary),
        count: 1,
        ..Happening::new(PointerPhase::Down, finger, Point::default())
    }
}
