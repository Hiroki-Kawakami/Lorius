/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

//! What a finger does besides pressing: it scrolls, which goes on for a while as it lifts, it is
//! held for the secondary click, and it moves the ends of selected text.

use std::time::Duration;

use lorius_gfx::Point;

use crate::core::flyout::How;
use crate::core::gesture::Recognizer;
use crate::core::style::{Condition, Direction};
use crate::core::window::Window;
use crate::platform::{Button, Gesture, Hold, Platform, Pointer, PointerButton, WindowId};

/// How long it takes, in seconds, for scrolling to slow down to 1/e of its speed.
const GLIDE_TIME: f32 = 0.5;
/// In points per second: from which speed scrolling goes on, where it ends, and the most.
const GLIDE_FROM: f32 = 50.0;
const GLIDE_TO: f32 = 10.0;
const GLIDE_MOST: f32 = 8000.0;

#[derive(Clone, Copy, PartialEq)]
enum Doing {
    /// It may still become a tap, a drag, scrolling or a long press.
    Undecided,
    /// It was held where something takes the secondary click, which may still come.
    Held,
    Scrolling {
        scroller: usize,
    },
    /// Moves an end of the text selected in field or text `node`, which is `by` from the finger.
    Selecting {
        node: usize,
        by: Point,
    },
    /// Only what it pressed follows it.
    Pressing,
    /// It was held on what it carries since then.
    Carrying,
    /// It did what it was for, and nothing more happens until it lifts.
    Done,
}

/// The finger that is down.
pub(super) struct Finger {
    /// As it went down.
    down: PointerButton,
    surface: WindowId,
    at: Point,
    doing: Doing,
    /// `None` where the platform sends the gestures, or while nothing depends on them.
    recognizer: Option<Recognizer>,
}

/// Scrolling that goes on without a finger.
pub(super) struct Glide {
    scroller: usize,
    /// Where it left the scroller, to notice when something else moves that.
    offset: Point,
    /// `None` while the platform tells of each move.
    own: Option<Slowing>,
}

struct Slowing {
    speed: Point,
    at: Duration,
}

impl Window {
    /// Takes a finger that goes down. Returns whether it does not press anything.
    pub(super) fn finger_down(
        &mut self,
        surface: WindowId,
        down: PointerButton,
        platform: &dyn Platform,
    ) -> bool {
        let at = down.pointer.position;
        let caught = self.glide.take().map(|glide| glide.scroller);
        let caught = caught.filter(|&s| self.tree.is_live(s) && self.tree.path_at(at).contains(&s));
        let doing = if let Some(scroller) = caught {
            Doing::Scrolling { scroller }
        } else if let Some((node, by)) = self.tree.grab_handle(at) {
            Doing::Selecting { node, by }
        } else {
            Doing::Undecided
        };
        self.finger = Some(Finger {
            down,
            surface,
            at,
            doing,
            recognizer: None,
        });
        if let Doing::Scrolling { .. } = doing {
            self.follow_finger(platform);
        }
        doing != Doing::Undecided
    }

    /// Has gestures come from the finger that just went down and pressed what it is to press.
    pub(super) fn follow_finger(&mut self, platform: &dyn Platform) {
        let hold = self.hold_means();
        let Some(finger) = &mut self.finger else {
            return;
        };
        let sliding = matches!(finger.doing, Doing::Scrolling { .. });
        let hold = if sliding { Hold::Nothing } else { hold };
        if platform.follow_finger(finger.surface, hold) {
            return;
        }
        let (at, now) = (finger.at, self.tree.now);
        finger.recognizer = Some(if sliding {
            Recognizer::sliding(at, now)
        } else {
            Recognizer::new(at, now, hold != Hold::Nothing)
        });
    }

    /// What a long press would do where the finger went down.
    fn hold_means(&self) -> Hold {
        let Some(finger) = &self.finger else {
            return Hold::Nothing;
        };
        let at = finger.down.pointer.position;
        if self.gesture_waits() {
            Hold::Nothing
        } else if self.pressed_field().is_some() || self.tree.selects_at(at) {
            Hold::AtOnce
        } else if self.tree.secondary_at(at).is_some() {
            Hold::SecondaryTap
        } else if self.pressed_giver().is_some() {
            Hold::AtOnce
        } else {
            Hold::Nothing
        }
    }

    /// The node around what is pressed that gives something to carry. A finger reaches what is
    /// small in it from so far that it hardly can press beside that.
    fn pressed_giver(&self) -> Option<usize> {
        let pressed = self.pressed.as_ref().map(|press| press.node);
        let pressed = pressed.filter(|&node| self.tree.is_live(node));
        pressed.and_then(|node| self.tree.giver(node))
    }

    fn pressed_field(&self) -> Option<usize> {
        let pressed = self.pressed.as_ref().map(|press| press.node);
        pressed.filter(|&node| self.tree.is_live(node) && self.tree.is_field(node))
    }

    /// Leaves the finger to what it pressed.
    pub(super) fn finger_presses(&mut self) {
        if let Some(finger) = &mut self.finger {
            finger.doing = Doing::Pressing;
        }
    }

    /// The finger that is down where it is now, unless it does something that more fingers would
    /// disturb.
    pub(super) fn free_finger(&self) -> Option<Pointer> {
        let finger = self.finger.as_ref()?;
        let free = match finger.doing {
            Doing::Undecided => true,
            Doing::Pressing => self.pressed.is_none(),
            _ => false,
        };
        free.then_some(Pointer {
            position: finger.at,
            ..finger.down.pointer
        })
    }

    /// Returns whether the movement is not for what the finger pressed.
    pub(super) fn finger_moved(&mut self, pointer: Pointer, platform: &dyn Platform) -> bool {
        let now = self.tree.now;
        let Some(finger) = self.finger.as_mut().filter(|f| f.down.pointer.is(&pointer)) else {
            return false;
        };
        let at = pointer.position;
        finger.at = at;
        match finger.doing {
            Doing::Pressing => return false,
            Doing::Carrying => return self.carry(pointer),
            Doing::Selecting { node, by } => {
                if self.tree.holds_text(node) {
                    let to = Point {
                        x: at.x + by.x,
                        y: at.y + by.y,
                    };
                    self.tree.select_to(node, to);
                }
                return true;
            }
            _ => {}
        }
        let gesture = finger.recognizer.as_mut().and_then(|r| r.moved(at, now));
        if let Some(gesture) = gesture {
            self.gesture(gesture, platform);
        }
        !self.finger_is_pressing()
    }

    /// The field or text an end of whose selection the finger moves.
    pub(super) fn finger_selects(&self) -> Option<usize> {
        match self.finger.as_ref()?.doing {
            Doing::Selecting { node, .. } => Some(node),
            _ => None,
        }
    }

    /// Whether the finger would have tapped if it lifted now.
    pub(super) fn finger_taps(&self) -> bool {
        let finger = self.finger.as_ref();
        finger.is_some_and(|finger| finger.doing == Doing::Undecided)
    }

    fn finger_is_pressing(&self) -> bool {
        let finger = self.finger.as_ref();
        finger.is_some_and(|finger| finger.doing == Doing::Pressing)
    }

    /// Does what a gesture that the platform tells of is for. Returns false when a handler
    /// asked to close the window.
    pub(super) fn platform_gesture(&mut self, gesture: Gesture, platform: &dyn Platform) -> bool {
        let pressed = self.finger_is_pressing();
        if !self.gesture(gesture, platform) {
            return false;
        }
        if pressed || !self.finger_is_pressing() {
            return true;
        }
        // The move that made it a press was withheld from what is pressed, but for recognizers.
        let Some(finger) = self.finger.as_ref().filter(|_| !self.in_gesture()) else {
            return true;
        };
        let pointer = Pointer {
            position: finger.at,
            ..finger.down.pointer
        };
        self.pointer_moved(pointer, platform)
    }

    /// Returns false when a handler asked to close the window.
    fn gesture(&mut self, gesture: Gesture, platform: &dyn Platform) -> bool {
        let doing = self.finger.as_ref().map(|finger| finger.doing);
        match (gesture, doing) {
            (Gesture::SlideStart, Some(Doing::Undecided | Doing::Held)) => self.decide(),
            (Gesture::Slide(by), Some(Doing::Scrolling { scroller })) => {
                if self.tree.is_live(scroller) {
                    self.tree.scroll_node(scroller, by);
                }
            }
            (Gesture::SlideEnd(speed), Some(Doing::Scrolling { scroller })) => {
                self.start_gliding(scroller, speed);
            }
            (Gesture::Glide(by), _) => {
                let moved = self.glide.as_mut().is_some_and(|glide| {
                    self.tree.is_live(glide.scroller)
                        && self.tree.node(glide.scroller).scroll.offset == glide.offset
                        && self.tree.scroll_node(glide.scroller, by)
                });
                if moved && let Some(glide) = &mut self.glide {
                    glide.offset = self.tree.node(glide.scroller).scroll.offset;
                } else {
                    self.glide = None;
                    platform.stop_gliding();
                }
            }
            (Gesture::GlideEnd, _) => self.glide = None,
            (Gesture::Hold, Some(Doing::Undecided)) => return self.held(platform),
            (Gesture::SecondaryTap, Some(Doing::Undecided | Doing::Held)) => {
                return self.secondary_tap(platform);
            }
            (Gesture::SecondaryTap, Some(Doing::Carrying)) if self.only_holds() => {
                self.tree.drop_nowhere();
                return self.secondary_tap(platform);
            }
            _ => {}
        }
        true
    }

    /// Finds what a finger that starts to slide is to do.
    fn decide(&mut self) {
        let Some(finger) = &self.finger else {
            return;
        };
        let (from, at) = (finger.down.pointer.position, finger.at);
        let (x, y) = (at.x - from.x, at.y - from.y);
        let toward = if x.abs() >= y.abs() {
            Direction::Row
        } else {
            Direction::Column
        };
        let pressed = self.pressed.as_ref().map(|press| press.node);
        let pressed = pressed.filter(|&node| self.tree.is_live(node));
        let drags = pressed.is_some_and(|node| {
            let on = &self.tree.node(node).on;
            on.on_drag.is_some() && on.drag_along == Some(toward)
        });
        let start = pressed.or_else(|| self.tree.path_at(from).last().copied());
        let scroller = start
            .filter(|_| !drags)
            .and_then(|start| self.tree.scroller_along(start, toward, Point { x, y }));
        let doing = match scroller {
            Some(scroller) => Doing::Scrolling { scroller },
            None => Doing::Pressing,
        };
        if let Some(finger) = &mut self.finger {
            finger.doing = doing;
        }
        if scroller.is_some() {
            self.unpress();
        }
    }

    /// Has what is pressed be as if it had not been.
    fn unpress(&mut self) {
        self.release_press();
        self.cancel_gesture();
    }

    pub(super) fn release_press(&mut self) {
        if let Some(press) = self.pressed.take() {
            self.tree
                .set_condition(press.node, Condition::PRESSED, false);
        }
    }

    /// Returns whether the finger did not press anything as it lifts.
    pub(super) fn finger_up(&mut self, pointer: Pointer, platform: &dyn Platform) -> bool {
        let now = self.tree.now;
        let Some(finger) = self.finger.as_ref().filter(|f| f.down.pointer.is(&pointer)) else {
            return false;
        };
        let gesture = finger.recognizer.as_ref().and_then(|r| r.lifted(now));
        let presses = matches!(finger.doing, Doing::Undecided | Doing::Pressing);
        if let Some(gesture) = gesture {
            self.gesture(gesture, platform);
        }
        self.finger = None;
        !presses
    }

    /// Does what time brings about. Returns false when a handler asked to close the window.
    pub(super) fn finger_time(&mut self, platform: &dyn Platform) -> bool {
        // The panel it was on may be gone, and then nothing tells that it lifted.
        self.finger.take_if(|f| {
            f.surface != self.id && !self.overlays.values().any(|o| o.id == f.surface)
        });
        self.go_on_gliding();
        let now = self.tree.now;
        let recognizer = self.finger.as_mut().and_then(|f| f.recognizer.as_mut());
        if !recognizer.is_some_and(|r| r.is_held(now)) {
            return true;
        }
        if !self.gesture(Gesture::Hold, platform) {
            return false;
        }
        // What it holds may be carried instead, which shows only later.
        self.only_holds() || self.gesture(Gesture::SecondaryTap, platform)
    }

    /// Ends what the finger carries as it lifts: held without moving, it is a secondary tap.
    /// Returns false when a handler asked to close the window.
    pub(super) fn finger_lets_go(&mut self, platform: &dyn Platform) -> bool {
        let open = if self.only_holds() {
            self.tree.drop_nowhere();
            self.secondary_tap(platform)
        } else {
            self.let_go()
        };
        self.finger = None;
        open
    }

    /// Returns false when a handler asked to close the window.
    fn held(&mut self, platform: &dyn Platform) -> bool {
        let Some((down, at)) = self.finger.as_ref().map(|f| (f.down, f.at)) else {
            return true;
        };
        let from = down.pointer.position;
        let field = self.pressed_field();
        let text = field.is_none() && self.tree.selects_at(from);
        let giver = self.pressed_giver().filter(|_| field.is_none() && !text);
        let doing = if field.is_some() || text {
            Doing::Done
        } else if giver.is_some() {
            Doing::Carrying
        } else if self.tree.secondary_at(from).is_some() {
            Doing::Held
        } else {
            return true;
        };
        self.unpress();
        if let Some(finger) = &mut self.finger {
            finger.doing = doing;
        }
        if let Some(giver) = giver {
            let pointer = Pointer {
                position: at,
                ..down.pointer
            };
            self.pick_up(giver, from, pointer);
            return self.went_down(giver, &down, platform);
        }
        if text {
            self.tree.focus_at(from);
            self.tree.text_press(from, 2, false);
            let menu = self.tree.secondary_at(from);
            let menu = menu.filter(|&node| self.tree.node(node).on.context_menu.is_some());
            return menu.is_none_or(|node| self.show_flyout(node, How::Menu(from), true, platform));
        }
        if let Some(field) = field {
            self.tree.focus_pressed(field);
            self.tree.field_press(field, from, 2, false);
            self.sync_text(platform);
            platform.show_keyboard(self.key_surface());
            if self.tree.node(field).on.context_menu.is_some() {
                self.show_flyout(field, How::Menu(from), true, platform);
            }
        }
        true
    }

    fn secondary_tap(&mut self, platform: &dyn Platform) -> bool {
        let Some(finger) = &mut self.finger else {
            return true;
        };
        let by = PointerButton {
            button: Button::Secondary,
            count: 1,
            ..finger.down
        };
        let Some(node) = self.tree.secondary_at(by.pointer.position) else {
            return true;
        };
        finger.doing = Doing::Done;
        self.unpress();
        self.secondary(node, &by, platform)
    }

    /// `speed` is `None` where the platform tells of each move.
    fn start_gliding(&mut self, scroller: usize, speed: Option<Point>) {
        if !self.tree.is_live(scroller) {
            return;
        }
        let total = speed.map(|speed| speed.x.hypot(speed.y));
        if total.is_some_and(|total| total < GLIDE_FROM) {
            return;
        }
        let slower = total.map_or(1.0, |total| (GLIDE_MOST / total).min(1.0));
        self.glide = Some(Glide {
            scroller,
            offset: self.tree.node(scroller).scroll.offset,
            own: speed.map(|speed| Slowing {
                speed: Point {
                    x: speed.x * slower,
                    y: speed.y * slower,
                },
                at: self.tree.now,
            }),
        });
    }

    fn go_on_gliding(&mut self) {
        let now = self.tree.now;
        self.glide.take_if(|glide| {
            let scroller = glide.scroller;
            if !self.tree.is_live(scroller)
                || self.tree.node(scroller).scroll.offset != glide.offset
            {
                return true;
            }
            let Some(Slowing { speed, at }) = &mut glide.own else {
                return false;
            };
            let time = now.saturating_sub(*at).as_secs_f32();
            if time <= 0.0 {
                return false;
            }
            let left = (-time / GLIDE_TIME).exp();
            let far = GLIDE_TIME * (1.0 - left);
            let by = Point {
                x: speed.x * far,
                y: speed.y * far,
            };
            speed.x *= left;
            speed.y *= left;
            *at = now;
            let moved = self.tree.scroll_node(scroller, by);
            glide.offset = self.tree.node(scroller).scroll.offset;
            !moved || speed.x.hypot(speed.y) < GLIDE_TO
        });
    }

    /// Has the finger that is down have been held as long as a long press takes.
    #[cfg(feature = "automation")]
    pub(crate) fn hold_finger(&mut self) {
        let now = self.tree.now;
        if let Some(recognizer) = self.finger.as_mut().and_then(|f| f.recognizer.as_mut()) {
            recognizer.hold(now);
        }
        self.hold_gesture();
    }

    /// Has the finger that is down move at `speed`, in points per second.
    #[cfg(feature = "automation")]
    pub(crate) fn set_finger_speed(&mut self, speed: Point) {
        let now = self.tree.now;
        if let Some(recognizer) = self.finger.as_mut().and_then(|f| f.recognizer.as_mut()) {
            recognizer.set_speed(now, speed);
        }
    }
}

#[cfg(all(test, feature = "automation"))]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;

    use super::*;
    use crate::automation::{TestApp, open};
    use crate::platform::WindowEvent;
    use crate::*;

    struct Tall(Rc<RefCell<String>>);

    impl Component for Tall {
        type State = ();

        fn init(&self, _: &mut InitCx) {}

        fn view(&self, _: &(), _: &mut ViewCx) -> Element {
            let (pressed, held, dragged) = (self.0.clone(), self.0.clone(), self.0.clone());
            let content = column([
                row([])
                    .label("ground")
                    .height(100.0)
                    .on_press(move |_| pressed.borrow_mut().push_str("press "))
                    .on_secondary_click(move |_, _| held.borrow_mut().push_str("secondary ")),
                row([])
                    .label("drag")
                    .height(50.0)
                    .drag_along(Direction::Row)
                    .on_drag(move |drag, _| {
                        let told = format!("{:?} {} ", drag.phase, drag.position.x);
                        dragged.borrow_mut().push_str(&told);
                    }),
                row([]).height(1000.0),
            ]);
            scroll(Direction::Column, content)
        }
    }

    /// An app whose platform sends gestures.
    fn tall() -> (TestApp, Rc<RefCell<String>>) {
        let told = Rc::<RefCell<String>>::default();
        let app = open(Tall(told.clone()), 300.0, 200.0);
        app.platform().send_gestures();
        (app, told)
    }

    fn at(x: f32, y: f32) -> Pointer {
        Pointer {
            kind: PointerKind::Touch,
            id: 1,
            position: Point { x, y },
        }
    }

    fn button(pointer: Pointer) -> PointerButton {
        PointerButton {
            pointer,
            button: Button::Primary,
            modifiers: Modifiers::default(),
            count: 1,
        }
    }

    fn down(x: f32, y: f32) -> WindowEvent {
        WindowEvent::PointerDown(button(at(x, y)))
    }

    fn up(x: f32, y: f32) -> WindowEvent {
        WindowEvent::PointerUp(button(at(x, y)))
    }

    fn by(y: f32) -> Point {
        Point { x: 0.0, y }
    }

    #[test]
    fn gestures_of_the_platform_scroll_and_glide() {
        let (mut app, told) = tall();
        let top = |app: &mut TestApp| app.find("'ground'").frame().y;
        app.send(down(50.0, 50.0));
        // Far enough for a slide, had the platform not the say.
        app.send(WindowEvent::PointerMoved(at(50.0, 20.0)));
        assert_eq!(top(&mut app), 0.0);
        app.send(WindowEvent::Gesture(Gesture::SlideStart));
        app.send(WindowEvent::Gesture(Gesture::Slide(by(-20.0))));
        assert_eq!(top(&mut app), -20.0);
        app.send(WindowEvent::Gesture(Gesture::SlideEnd(None)));
        app.send(up(50.0, 20.0));
        app.advance(Duration::from_secs(1));
        assert_eq!(top(&mut app), -20.0);
        app.send(WindowEvent::Gesture(Gesture::Glide(by(-5.0))));
        assert_eq!(top(&mut app), -25.0);
        assert!(!app.platform().stopped_gliding());
        app.send(WindowEvent::Gesture(Gesture::Glide(by(100.0))));
        app.send(WindowEvent::Gesture(Gesture::Glide(by(5.0))));
        assert!(app.platform().stopped_gliding());
        assert_eq!((top(&mut app), &**told.borrow()), (0.0, ""));
    }

    #[test]
    fn the_platform_tells_when_the_secondary_tap_comes() {
        let (mut app, told) = tall();
        app.send(down(50.0, 50.0));
        assert_eq!(app.platform().followed(), Some(Hold::SecondaryTap));
        app.advance(Duration::from_secs(1));
        app.send(WindowEvent::Gesture(Gesture::Hold));
        assert_eq!(*told.borrow(), "");
        app.send(WindowEvent::Gesture(Gesture::SecondaryTap));
        app.send(up(50.0, 50.0));
        assert_eq!(*told.borrow(), "secondary ");
        // Held, but neither tapped nor moved in the end.
        app.send(down(50.0, 50.0));
        app.send(WindowEvent::Gesture(Gesture::Hold));
        app.send(up(50.0, 50.0));
        assert_eq!(*told.borrow(), "secondary ");
        app.send(down(50.0, 50.0));
        app.send(up(50.0, 50.0));
        assert_eq!(*told.borrow(), "secondary press ");
    }

    #[test]
    fn a_slide_along_what_drags_drags_it() {
        let (mut app, told) = tall();
        app.send(down(50.0, 120.0));
        assert_eq!(app.platform().followed(), Some(Hold::Nothing));
        app.send(WindowEvent::PointerMoved(at(56.0, 120.0)));
        app.send(WindowEvent::Gesture(Gesture::SlideStart));
        app.send(up(60.0, 120.0));
        assert_eq!(*told.borrow(), "Start 50 Move 56 End 60 ");
    }
}
