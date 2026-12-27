/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use super::*;
use crate::automation::{TestApp, open};
use crate::platform::{Pointer, PointerButton, WindowEvent};
use crate::*;

/// What happened, in words.
#[derive(Clone, Default)]
struct Log(Rc<RefCell<Vec<String>>>);

impl Log {
    fn add(&self, line: impl Into<String>) {
        self.0.borrow_mut().push(line.into());
    }

    fn take(&self) -> String {
        self.0.take().join(", ")
    }
}

/// Tells of all it gets, and answers what `answer` says.
struct Raw<F> {
    name: &'static str,
    wants: Wants,
    log: Log,
    answer: F,
}

fn held(modifiers: Modifiers) -> &'static str {
    if modifiers.shift { "+shift" } else { "" }
}

impl<F: Fn(&Input) -> Response + 'static> GestureRecognizer for Raw<F> {
    /// How many inputs there were, to see that it stays with the element.
    type State = u32;

    fn wants(&self) -> Wants {
        self.wants
    }

    fn input(&self, count: &mut u32, input: &Input, _: &mut GestureCx) -> Response {
        *count += 1;
        let what = match input {
            Input::Pointer(p) => {
                let at = p.position;
                format!("{:?} {} {}{}", p.phase, at.x, at.y, held(p.modifiers))
            }
            Input::Wheel(wheel) => format!("Wheel {}{}", wheel.delta.y, held(wheel.modifiers)),
            Input::Pinch(pinch) => format!("Pinch {:?} {}", pinch.phase, pinch.scale),
            Input::Key(key) => format!("{:?} {:?}", key.phase, key.place.clone().unwrap()),
            Input::Modifiers(state) => format!("Modifiers{}", held(state.modifiers)),
            Input::Time(_) => "Time".into(),
            Input::Cancel => "Cancel".into(),
        };
        self.log.add(format!("{}{what}", self.name));
        (self.answer)(input)
    }
}

fn raw<F: Fn(&Input) -> Response + 'static>(
    name: &'static str,
    wants: Wants,
    log: &Log,
    answer: F,
) -> Raw<F> {
    let log = log.clone();
    Raw {
        name,
        wants,
        log,
        answer,
    }
}

struct Page<F>(F);

impl<F: Fn() -> Element + 'static> Component for Page<F> {
    type State = ();

    fn init(&self, _: &mut InitCx) {}

    fn view(&self, _: &(), _: &mut ViewCx) -> Element {
        column([(self.0)()])
    }
}

/// In a window of 200 by 200.
fn show(view: impl Fn() -> Element + 'static) -> TestApp {
    open(Page(view), 200.0, 200.0)
}

/// At the top left of the window.
fn field() -> Rc<Flex> {
    row([]).size(100.0, 100.0).label("field")
}

fn mouse(x: f32, y: f32) -> Pointer {
    Pointer::mouse(Point { x, y })
}

fn finger(id: u64, x: f32, y: f32) -> Pointer {
    Pointer {
        kind: PointerKind::Touch,
        id,
        position: Point { x, y },
    }
}

fn press(pointer: Pointer, button: Button) -> PointerButton {
    PointerButton {
        pointer,
        button,
        modifiers: Modifiers::default(),
        count: 1,
    }
}

fn down(pointer: Pointer) -> WindowEvent {
    WindowEvent::PointerDown(press(pointer, Button::Primary))
}

fn up(pointer: Pointer) -> WindowEvent {
    WindowEvent::PointerUp(press(pointer, Button::Primary))
}

#[test]
fn a_press_is_followed_outside_until_all_buttons_are_up() {
    let log = Log::default();
    let mut app = show({
        let log = log.clone();
        move || {
            let wants = Wants::none()
                .hover()
                .button(Button::Primary)
                .button(Button::Middle);
            let raw = raw("", wants, &log, |_| Response::Claim);
            field().gestures(raw).into_element()
        }
    });
    app.send(WindowEvent::PointerMoved(mouse(10.0, 10.0)));
    app.send(WindowEvent::PointerMoved(mouse(20.0, 10.0)));
    assert_eq!(log.take(), "Enter 10 10, Move 20 10");
    app.send(down(mouse(20.0, 10.0)));
    app.send(WindowEvent::PointerMoved(mouse(150.0, 10.0)));
    let middle = press(mouse(150.0, 10.0), Button::Middle);
    app.send(WindowEvent::PointerDown(middle));
    app.send(up(mouse(150.0, 10.0)));
    assert_eq!(
        log.take(),
        "Down 20 10, Move 150 10, Down 150 10, Up 150 10"
    );
    app.send(WindowEvent::PointerUp(middle));
    assert_eq!(log.take(), "Up 150 10, Leave 150 10");
    app.send(WindowEvent::PointerMoved(mouse(160.0, 10.0)));
    assert_eq!(log.take(), "");
}

#[test]
fn only_what_is_wanted_comes() {
    let log = Log::default();
    let clicks = Log::default();
    let mut app = show({
        let (log, clicks) = (log.clone(), clicks.clone());
        move || {
            let wants = Wants::none().button(Button::Middle);
            let clicks = clicks.clone();
            field()
                .gestures(raw("", wants, &log, |_| Response::Claim))
                .on_click(move |click, _| clicks.add(format!("{:?}", click.button)))
                .into_element()
        }
    });
    app.find("'field'").click();
    app.find("'field'").hover();
    app.find("'field'").scroll(0.0, 10.0);
    app.key("a");
    assert_eq!((&*log.take(), &*clicks.take()), ("", "Primary"));
    app.find("'field'").drag_with(Button::Middle, "", 0.0, 0.0);
    assert_eq!(log.take(), "Down 50 50, Up 50 50");
    assert_eq!(clicks.take(), "");
}

#[test]
fn what_is_ignored_goes_to_clicks_and_scrolling() {
    let log = Log::default();
    let mut app = show({
        let log = log.clone();
        move || {
            let wants = Wants::none().button(Button::Primary).wheel();
            let clicks = log.clone();
            let inner = field()
                .gestures(raw("", wants, &log, |_| Response::Ignore))
                .on_click(move |_, _| clicks.add("click"));
            let content = column([inner.into_element(), row([]).height(500.0).into_element()]);
            scroll(Direction::Column, content)
                .height(200.0)
                .into_element()
        }
    });
    app.find("'field'").click();
    assert_eq!(log.take(), "Down 50 50, click");
    app.find("'field'").scroll(0.0, 20.0);
    assert_eq!(log.take(), "Wheel -20");
    assert_eq!(app.find("'field'").frame().y, -20.0);
}

#[test]
fn a_claimed_wheel_does_not_scroll() {
    let log = Log::default();
    let mut app = show({
        let log = log.clone();
        move || {
            let inner = field().gestures(raw("", Wants::none().wheel(), &log, |_| Response::Claim));
            let content = column([inner.into_element(), row([]).height(500.0).into_element()]);
            scroll(Direction::Column, content)
                .height(200.0)
                .into_element()
        }
    });
    app.find("'field'").scroll_holding("shift", 0.0, 20.0);
    assert_eq!(log.take(), "Wheel -20+shift");
    assert_eq!(app.find("'field'").frame().y, 0.0);
}

#[test]
fn a_claim_cancels_the_others_of_a_tuple_and_around_it() {
    let log = Log::default();
    let mut app = show({
        let log = log.clone();
        move || {
            let wants = Wants::none().button(Button::Primary);
            let watch = |_: &Input| Response::Watch;
            let claims = |input: &Input| match input {
                Input::Pointer(p) if p.phase == PointerPhase::Move => Response::Claim,
                _ => Response::Watch,
            };
            let pair = (
                raw("a ", wants, &log, watch),
                raw("b ", wants, &log, claims),
                raw("c ", wants, &log, watch),
            );
            row([field().gestures(pair)])
                .gestures(raw("outer ", wants, &log, watch))
                .into_element()
        }
    });
    app.send(down(mouse(5.0, 5.0)));
    assert_eq!(
        log.take(),
        "a Down 5 5, b Down 5 5, c Down 5 5, outer Down 5 5"
    );
    app.send(WindowEvent::PointerMoved(mouse(6.0, 5.0)));
    assert_eq!(
        log.take(),
        "a Move 6 5, b Move 6 5, c Cancel, a Cancel, outer Cancel"
    );
    app.send(WindowEvent::PointerMoved(mouse(7.0, 5.0)));
    app.send(up(mouse(7.0, 5.0)));
    assert_eq!(log.take(), "b Move 7 5, b Up 7 5");
    app.send(down(mouse(5.0, 5.0)));
    assert_eq!(
        log.take(),
        "a Down 5 5, b Down 5 5, c Down 5 5, outer Down 5 5"
    );
}

#[test]
fn a_tuple_starts_anew_after_all_ignored() {
    let log = Log::default();
    let mut app = show({
        let log = log.clone();
        move || {
            let wants = Wants::none().button(Button::Primary);
            let one = raw("a ", wants, &log, |_| Response::Ignore);
            let other = raw("b ", wants, &log, |_| Response::Ignore);
            field().gestures((one, other)).into_element()
        }
    });
    for _ in 0..2 {
        app.send(down(mouse(5.0, 5.0)));
        app.send(up(mouse(5.0, 5.0)));
        assert_eq!(log.take(), "a Down 5 5, b Down 5 5");
    }
}

#[test]
fn a_member_ends_with_its_own_buttons() {
    let log = Log::default();
    let mut app = show({
        let log = log.clone();
        move || {
            let middle = Wants::none().button(Button::Middle);
            let pair = (
                raw("a ", middle, &log, |_| Response::Watch),
                raw("b ", middle, &log, |_| Response::Watch),
            );
            let secondary = Wants::none().button(Button::Secondary);
            row([field().gestures(pair)])
                .gestures(raw("outer ", secondary, &log, |_| Response::Watch))
                .into_element()
        }
    });
    let at = mouse(5.0, 5.0);
    let (middle, secondary) = (press(at, Button::Middle), press(at, Button::Secondary));
    for _ in 0..2 {
        app.send(WindowEvent::PointerDown(middle));
        app.send(WindowEvent::PointerDown(secondary));
        app.send(WindowEvent::PointerUp(middle));
        app.send(WindowEvent::PointerUp(secondary));
        assert_eq!(log.take(), "a Down 5 5, b Down 5 5, a Up 5 5, b Up 5 5");
    }
}

#[test]
fn keys_come_before_shortcuts_and_go_up_with_the_focus() {
    let log = Log::default();
    let mut app = show({
        let log = log.clone();
        move || {
            let keys = Wants::none().keys(KeyPriority::BeforeShortcuts);
            let raw = raw("", keys, &log, |input| match input {
                Input::Key(key) if key.key == Key::Tab => Response::Ignore,
                _ => Response::Claim,
            });
            let one = field().gestures(raw).focusable(Focusable::Tab);
            row([
                one.into_element(),
                text_input("").label("text").width(50.0).into_element(),
            ])
            .into_element()
        }
    });
    app.key("w");
    assert_eq!(log.take(), "", "it has no focus");
    app.key("tab");
    log.take();
    app.key("w");
    let w = "Down Character(\"w\"), Up Character(\"w\")";
    assert_eq!(log.take(), w);
    app.hold_key("w");
    app.key("tab");
    assert_eq!(app.find("focused").name(), "text");
    assert_eq!(
        log.take(),
        "Down Character(\"w\"), Down Tab, Up Character(\"w\"), Up Tab"
    );
    app.release_key("w");
    assert_eq!(log.take(), "");
}

#[test]
fn text_fields_keep_their_keys() {
    let log = Log::default();
    let mut app = show({
        let log = log.clone();
        move || {
            let input = text_input("").label("text").width(50.0);
            let keys = Wants::none()
                .keys(KeyPriority::BeforeShortcuts)
                .keys(KeyPriority::AfterShortcuts);
            row([input])
                .gestures(raw("", keys, &log, |_| Response::Claim))
                .into_element()
        }
    });
    app.key("tab");
    log.take();
    app.key("a");
    app.key("left");
    assert_eq!(log.take(), "");
}

#[test]
fn a_key_that_was_offered_comes_once() {
    let log = Log::default();
    let mut app = show({
        let log = log.clone();
        move || {
            let before = Wants::none().keys(KeyPriority::BeforeShortcuts);
            let after = Wants::none().keys(KeyPriority::AfterShortcuts);
            let pair = (
                raw("before ", before, &log, |_| Response::Ignore),
                raw("after ", after, &log, |_| Response::Ignore),
            );
            field()
                .gestures(pair)
                .focusable(Focusable::Tab)
                .into_element()
        }
    });
    app.key("tab");
    log.take();
    let key = crate::platform::KeyEvent::new(Key::F(5), Modifiers::default());
    for _ in 0..2 {
        let taken = Rc::default();
        app.send(WindowEvent::KeyOffered(key.clone(), Rc::clone(&taken)));
        assert!(!taken.get());
        assert_eq!(log.take(), "before Down F(5)");
        app.send(WindowEvent::KeyDown(key.clone()));
        assert_eq!(log.take(), "after Down F(5)");
        app.send(WindowEvent::KeyUp(key.clone()));
        assert_eq!(log.take(), "before Up F(5), after Up F(5)");
    }
}

/// Tells of the priority with each key, and claims keys that come with `claims`.
fn priorities(wants: Wants, log: &Log, claims: Option<KeyPriority>) -> impl GestureRecognizer {
    let told = log.clone();
    raw("", wants, log, move |input| {
        let Input::Key(key) = input else {
            return Response::Ignore;
        };
        told.add(format!("{:?}", key.priority));
        if Some(key.priority) == claims {
            Response::Claim
        } else {
            Response::Ignore
        }
    })
}

#[test]
fn keys_come_after_shortcuts_that_have_no_use_for_them() {
    let log = Log::default();
    let mut app = show({
        let log = log.clone();
        move || {
            let after = Wants::none().keys(KeyPriority::AfterShortcuts);
            row([field().focusable(Focusable::Tab)])
                .gestures(priorities(after, &log, None))
                .into_element()
        }
    });
    let w = "Down Character(\"w\"), AfterShortcuts, Up Character(\"w\"), AfterShortcuts";
    app.key("w");
    assert_eq!(log.take(), "", "it is not the outermost");
    app.key("tab");
    assert_eq!(app.find("focused").name(), "field");
    assert_eq!(log.take(), "", "the key moved the focus");
    app.key("w");
    assert_eq!(log.take(), w);
}

/// Takes keys at the outermost elements of the window and of a dialog.
struct Outermost(Log);

impl Component for Outermost {
    type State = ();

    fn init(&self, _: &mut InitCx) {}

    fn view(&self, _: &(), _: &mut ViewCx) -> Element {
        let after = Wants::none().keys(KeyPriority::AfterShortcuts);
        let log = self.0.clone();
        let opener = row([])
            .size(50.0, 50.0)
            .label("opener")
            .on_press(move |cx| {
                let log = log.clone();
                let content = move |_: &mut ViewCx| {
                    let keys = raw("dialog ", after, &log, |_| Response::Ignore);
                    row([]).size(20.0, 20.0).gestures(keys)
                };
                cx.open(dialog("Modal", content).modal());
            });
        let other = field().focusable(Focusable::Tab);
        column([opener.into_element(), other.into_element()])
            .gestures(raw("window ", after, &self.0, |_| Response::Ignore))
            .into_element()
    }
}

#[test]
fn the_outermost_element_gets_keys_while_nothing_has_the_focus() {
    let log = Log::default();
    let mut app = open(Outermost(log.clone()), 200.0, 200.0);
    app.hold_key("w");
    assert_eq!(log.take(), "window Down Character(\"w\")");
    app.key("tab");
    assert_eq!(log.take(), "", "it stays down as the focus comes");
    app.release_key("w");
    assert_eq!(log.take(), "window Up Character(\"w\")");
    app.find("'opener'").click();
    app.key("w");
    assert_eq!(
        log.take(),
        "dialog Down Character(\"w\"), dialog Up Character(\"w\")"
    );
}

#[test]
fn both_priorities_come_in_turn_and_go_up_once() {
    for claims in [None, Some(KeyPriority::BeforeShortcuts)] {
        let log = Log::default();
        let mut app = show({
            let log = log.clone();
            move || {
                let both = Wants::none()
                    .keys(KeyPriority::BeforeShortcuts)
                    .keys(KeyPriority::AfterShortcuts);
                field()
                    .gestures(priorities(both, &log, claims))
                    .focusable(Focusable::Tab)
                    .into_element()
            }
        });
        app.key("tab");
        log.take();
        app.key("w");
        let (down, up) = ("Down Character(\"w\")", "Up Character(\"w\")");
        let expected = match claims {
            None => {
                format!("{down}, BeforeShortcuts, {down}, AfterShortcuts, {up}, AfterShortcuts")
            }
            Some(_) => format!("{down}, BeforeShortcuts, {up}, BeforeShortcuts"),
        };
        assert_eq!(log.take(), expected);
    }
}

#[test]
fn modifiers_are_told_under_the_pointer_and_while_pressed() {
    let log = Log::default();
    let mut app = show({
        let log = log.clone();
        move || {
            let wants = Wants::none().modifiers().button(Button::Primary);
            field()
                .gestures(raw("", wants, &log, |_| Response::Claim))
                .into_element()
        }
    });
    app.hold_key("shift");
    app.release_key("shift");
    assert_eq!(log.take(), "");
    app.find("'field'").hover();
    app.hold_key("shift");
    app.release_key("shift");
    assert_eq!(log.take(), "Modifiers+shift, Modifiers");
    app.send(down(mouse(5.0, 5.0)));
    app.send(WindowEvent::PointerMoved(mouse(150.0, 5.0)));
    log.take();
    app.hold_key("shift");
    app.send(WindowEvent::PointerMoved(mouse(151.0, 5.0)));
    app.send(up(mouse(151.0, 5.0)));
    app.release_key("shift");
    assert_eq!(
        log.take(),
        "Modifiers+shift, Move 151 5+shift, Up 151 5+shift"
    );
}

#[test]
fn disabling_cancels() {
    let log = Log::default();
    let off = state(false);
    struct Switch(State<bool>, Log);
    impl Component for Switch {
        type State = ();
        fn init(&self, _: &mut InitCx) {}
        fn view(&self, _: &(), cx: &mut ViewCx) -> Element {
            let off = cx.read(&self.0);
            let wants = Wants::none().button(Button::Primary);
            let raw = raw("", wants, &self.1, |_| Response::Claim);
            column([field().gestures(raw).disabled(off)])
        }
    }
    let mut app = open(Switch(off.clone(), log.clone()), 200.0, 200.0);
    app.send(down(mouse(5.0, 5.0)));
    off.set(true);
    app.advance(Duration::ZERO);
    app.send(WindowEvent::PointerMoved(mouse(6.0, 5.0)));
    app.send(up(mouse(6.0, 5.0)));
    assert_eq!(log.take(), "Down 5 5, Cancel");
}

fn tapped(log: &Log, name: &'static str) -> impl Fn(&Tap, &mut EventCx) + 'static {
    let log = log.clone();
    move |tap, _| log.add(format!("{name} {} {}", tap.position.x, tap.count))
}

#[test]
fn taps_and_double_taps() {
    let log = Log::default();
    let mut app = show({
        let log = log.clone();
        move || {
            let double = tap().count(2).on_tap(tapped(&log, "double"));
            field()
                .gestures((double, tap().on_tap(tapped(&log, "tap"))))
                .into_element()
        }
    });
    app.find("'field'").click();
    assert_eq!(log.take(), "tap 50 1");
    app.find("'field'").double_click();
    assert_eq!(log.take(), "tap 50 1, double 50 2");
    app.find("'field'").tap();
    assert_eq!(log.take(), "tap 50 1");
    app.find("'field'").drag(100.0, 0.0);
    app.find("'field'").swipe(20.0, 0.0);
    assert_eq!(log.take(), "");
}

fn dragged(log: &Log) -> impl Fn(&DragMove, &mut EventCx) + 'static {
    let log = log.clone();
    move |drag, _| {
        let at = drag.position.x;
        log.add(format!("{:?} {at}{}", drag.phase, held(drag.modifiers)));
    }
}

#[test]
fn a_drag_goes_with_a_tap_and_a_long_press() {
    let log = Log::default();
    let mut app = show({
        let log = log.clone();
        move || {
            let held = log.clone();
            let hold = long_press().on_long_press(move |press, _| {
                held.add(format!("held {}", press.position.x));
            });
            let drag = drag().threshold(4.0).on_drag(dragged(&log));
            let tap = tap().on_tap(tapped(&log, "tap"));
            field().gestures((tap, hold, drag)).into_element()
        }
    });
    app.find("'field'").click();
    assert_eq!(log.take(), "tap 50 1");
    app.find("'field'").drag(8.0, 0.0);
    let drag = "Start 50, Move 54, Move 55, Move 56, Move 57, Move 58, End 58";
    assert_eq!(log.take(), drag);
    app.send(down(mouse(20.0, 20.0)));
    app.advance(Duration::from_millis(600));
    app.send(WindowEvent::PointerMoved(mouse(60.0, 20.0)));
    app.send(up(mouse(60.0, 20.0)));
    assert_eq!(log.take(), "held 20");
    app.find("'field'").long_press();
    assert_eq!(log.take(), "held 50");
}

#[test]
fn a_drag_tells_of_modifiers_and_its_cancel() {
    let log = Log::default();
    let mut app = show({
        let log = log.clone();
        move || {
            field()
                .gestures(drag().on_drag(dragged(&log)))
                .into_element()
        }
    });
    app.send(down(mouse(5.0, 5.0)));
    app.hold_key("shift");
    app.release_key("shift");
    app.send(WindowEvent::PointerCancelled(mouse(5.0, 5.0)));
    app.send(WindowEvent::PointerMoved(mouse(9.0, 5.0)));
    assert_eq!(log.take(), "Start 5, Move 5+shift, Move 5, Cancel 5");
}

#[test]
fn a_finger_scrolls_across_a_drag_and_drags_along_it() {
    let log = Log::default();
    let mut app = show({
        let log = log.clone();
        move || {
            let drag = drag().along(Direction::Row).on_drag(dragged(&log));
            let content = column([
                field().gestures(drag).into_element(),
                row([]).height(500.0).into_element(),
            ]);
            scroll(Direction::Column, content)
                .height(200.0)
                .into_element()
        }
    });
    app.find("'field'").swipe(8.0, 0.0);
    assert_eq!(
        log.take(),
        "Start 50, Move 54, Move 55, Move 56, Move 57, Move 58, End 58"
    );
    app.find("'field'").swipe(0.0, -40.0);
    assert_eq!(log.take(), "");
    assert!(app.find("'field'").frame().y < 0.0);
}

#[test]
fn scrolling_cancels_what_only_watches() {
    let log = Log::default();
    let mut app = show({
        let log = log.clone();
        move || {
            let wants = Wants::none().fingers(1..=1);
            let content = column([
                field()
                    .gestures(raw("", wants, &log, |_| Response::Watch))
                    .into_element(),
                row([]).height(500.0).into_element(),
            ]);
            scroll(Direction::Column, content)
                .height(200.0)
                .into_element()
        }
    });
    app.send(down(finger(1, 50.0, 50.0)));
    app.send(WindowEvent::PointerMoved(finger(1, 50.0, 30.0)));
    app.send(WindowEvent::PointerMoved(finger(1, 50.0, 20.0)));
    app.send(up(finger(1, 50.0, 20.0)));
    assert_eq!(log.take(), "Down 50 50, Move 50 30, Cancel");
}

#[test]
fn hover_moves_and_leaves() {
    let log = Log::default();
    let mut app = show({
        let log = log.clone();
        move || {
            let (moved, left) = (log.clone(), log.clone());
            let hover = hover()
                .on_move(move |at, _| moved.add(at.position.x.to_string()))
                .on_leave(move |_| left.add("left"));
            field().gestures(hover).into_element()
        }
    });
    for x in [5.0, 6.0, 150.0] {
        app.send(WindowEvent::PointerMoved(mouse(x, 5.0)));
    }
    app.send(WindowEvent::PointerMoved(mouse(5.0, 5.0)));
    app.send(WindowEvent::PointerLeft);
    assert_eq!(log.take(), "5, 6, left, 5, left");
}

fn view_of(log: &Log, configure: impl Fn(PanZoomGesture) -> PanZoomGesture) -> PanZoomGesture {
    let (pans, zooms) = (log.clone(), log.clone());
    configure(pan_zoom())
        .on_pan(move |pan, _| pans.add(format!("pan {} {}", pan.delta.x, pan.delta.y)))
        .on_zoom(move |zoom, _| {
            let at = zoom.position;
            zooms.add(format!("zoom {:.2} at {} {}", zoom.scale, at.x, at.y));
        })
}

#[test]
fn wheels_and_pinches_pan_and_zoom() {
    let log = Log::default();
    let mut app = show({
        let log = log.clone();
        move || field().gestures(view_of(&log, |view| view)).into_element()
    });
    app.find("'field'").scroll(5.0, 10.0);
    app.find("'field'").scroll_holding("ctrl", 0.0, -100.0);
    app.find("'field'").pinch(2.0);
    assert_eq!(
        log.take(),
        "pan -5 -10, zoom 1.28 at 50 50, zoom 2.00 at 50 50"
    );
    app.find("'field'").drag_with(Button::Middle, "", 16.0, 0.0);
    assert_eq!(log.take(), ["pan 2 0"; 7].join(", ").replacen("2", "4", 1));
    app.find("'field'").drag(16.0, 0.0);
    app.find("'field'").swipe(16.0, 0.0);
    assert_eq!(log.take(), "");
}

#[test]
fn two_fingers_pan_and_zoom_inside_what_scrolls() {
    let log = Log::default();
    let mut app = show({
        let log = log.clone();
        move || {
            let content = column([
                field()
                    .gestures(view_of(&log, |view| view))
                    .on_click(|_, _| panic!("clicked"))
                    .into_element(),
                row([]).height(500.0).into_element(),
            ]);
            scroll(Direction::Column, content)
                .height(200.0)
                .into_element()
        }
    });
    app.send(down(finger(1, 40.0, 50.0)));
    app.send(down(finger(2, 60.0, 50.0)));
    app.send(WindowEvent::PointerMoved(finger(2, 80.0, 50.0)));
    assert_eq!(log.take(), "pan 10 0, zoom 2.00 at 60 50");
    app.send(up(finger(1, 40.0, 50.0)));
    app.send(WindowEvent::PointerMoved(finger(2, 80.0, 40.0)));
    app.send(up(finger(2, 80.0, 40.0)));
    assert_eq!(log.take(), "pan 0 -10");
    assert_eq!(app.find("'field'").frame().y, 0.0);
    app.find("'field'").two_fingers(0.0, 20.0, 1.0);
    assert!(log.take().starts_with("pan "));
    app.find("'field'").swipe(0.0, -40.0);
    assert_eq!(log.take(), "");
    assert!(app.find("'field'").frame().y < 0.0);
}

#[test]
fn a_second_finger_ends_a_tap_for_a_pinch() {
    let log = Log::default();
    let mut app = show({
        let log = log.clone();
        move || {
            let tap = tap().on_tap(tapped(&log, "tap"));
            field()
                .gestures((tap, view_of(&log, |view| view)))
                .into_element()
        }
    });
    app.send(down(finger(1, 40.0, 50.0)));
    app.send(down(finger(2, 60.0, 50.0)));
    app.send(WindowEvent::PointerMoved(finger(1, 20.0, 50.0)));
    app.send(up(finger(1, 20.0, 50.0)));
    app.send(up(finger(2, 60.0, 50.0)));
    assert_eq!(log.take(), "pan -10 0, zoom 2.00 at 40 50");
    app.find("'field'").tap();
    assert_eq!(log.take(), "tap 50 1");
}

#[test]
fn a_still_secondary_press_opens_the_menu() {
    struct Orbit(Log);
    impl GestureRecognizer for Orbit {
        type State = bool;
        fn wants(&self) -> Wants {
            Wants::none().button(Button::Secondary)
        }
        fn input(&self, moved: &mut bool, input: &Input, cx: &mut GestureCx) -> Response {
            match input {
                Input::Pointer(p) if p.phase == PointerPhase::Move => {
                    *moved = true;
                    self.0.add("turn");
                }
                Input::Pointer(p) if p.phase == PointerPhase::Down => *moved = false,
                Input::Pointer(p) if p.phase == PointerPhase::Up && !*moved => {
                    cx.secondary_click(p.position);
                }
                _ => {}
            }
            Response::Claim
        }
    }
    let log = Log::default();
    let mut app = show({
        let log = log.clone();
        move || {
            let clicks = log.clone();
            field()
                .gestures(Orbit(log.clone()))
                .on_secondary_click(move |click, _| {
                    clicks.add(format!("menu {}", click.position.x));
                })
                .into_element()
        }
    });
    app.find("'field'").secondary_click();
    assert_eq!(log.take(), "menu 50");
    app.find("'field'")
        .drag_with(Button::Secondary, "", 8.0, 0.0);
    assert_eq!(log.take(), ["turn"; 8].join(", "));
}

#[test]
fn a_handler_can_close_the_window() {
    let mut app = show(|| {
        field()
            .gestures(tap().on_tap(|_, cx| cx.close()))
            .into_element()
    });
    app.find("'field'").click();
    assert_eq!(app.windows(), 0);
}
