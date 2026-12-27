/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

//! What elements do when used: presses, keys, the focus, text fields and time.

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use lorius_ui::automation::{TestApp, open, open_window};
use lorius_ui::*;

struct Counter {
    step: i32,
}

impl Component for Counter {
    type State = State<i32>;

    fn init(&self, _: &mut InitCx) -> State<i32> {
        state(0)
    }

    fn view(&self, count: &State<i32>, cx: &mut ViewCx) -> Element {
        let (value, count, step) = (cx.read(count), count.clone(), self.step);
        row([
            text(value.to_string()).grow(1.0),
            button("Add", move |_| count.update(|n| *n += step)),
        ])
        .gap(8.0)
        .padding(16.0)
        .safe_area()
    }
}

fn button(name: &str, press: impl Fn(&mut EventCx) + 'static) -> Element {
    row([text(name)]).padding(4.0).on_press(press)
}

/// Shows what `view` returns, with a state of its own.
struct Shown<T, F> {
    initial: T,
    view: F,
}

impl<T, F> Component for Shown<T, F>
where
    T: Clone + PartialEq + 'static,
    F: Fn(&State<T>, &[NodeHandle; 2], &mut ViewCx) -> Element + 'static,
{
    type State = (State<T>, [NodeHandle; 2]);

    fn init(&self, cx: &mut InitCx) -> Self::State {
        let handles = [cx.node_handle(), cx.node_handle()];
        (state(self.initial.clone()), handles)
    }

    fn view(&self, (state, handles): &Self::State, cx: &mut ViewCx) -> Element {
        (self.view)(state, handles, cx)
    }
}

fn show<T: Clone + PartialEq + 'static>(
    initial: T,
    view: impl Fn(&State<T>, &[NodeHandle; 2], &mut ViewCx) -> Element + 'static,
) -> TestApp {
    open(Shown { initial, view }, 300.0, 200.0)
}

#[test]
fn pressing_changes_what_shows() {
    let mut app = open(Counter { step: 2 }, 480.0, 320.0);
    assert_eq!(
        app.outline(),
        "window \"Test\" 480x320\n  text \"0\"\n  button \"Add\" focusable\n"
    );
    app.find("button 'Add'").click();
    assert_eq!(app.find("text").name(), "2");
    app.key("tab");
    assert!(app.find("button").is("focused"));
    app.key("space");
    app.key("enter");
    assert_eq!(app.find("text").name(), "6");
}

/// Leaves its content out at every third press of its button.
struct Panel {
    content: Element,
}

impl Component for Panel {
    type State = State<i32>;

    fn init(&self, _: &mut InitCx) -> State<i32> {
        state(0)
    }

    fn view(&self, presses: &State<i32>, cx: &mut ViewCx) -> Element {
        let (count, presses) = (cx.read(presses), presses.clone());
        let mut all = column([button("Panel", move |_| presses.update(|n| *n += 1))]);
        if count % 3 != 2 {
            all = all.children([self.content.clone()]);
        }
        all
    }
}

#[test]
fn a_component_places_what_it_holds_again() {
    let mut app = show((), |_, _, _| {
        component(Panel {
            content: component(Counter { step: 1 }),
        })
    });
    app.find("button 'Add'").click();
    app.find("button 'Panel'").click();
    assert_eq!(app.count("text '1'"), 1, "it keeps its state");
    app.find("button 'Add'").click();
    assert_eq!(app.count("text '2'"), 1);
    app.find("button 'Panel'").click();
    assert_eq!(app.count("button 'Add'"), 0);
    app.find("button 'Panel'").click();
    assert_eq!(app.count("text '0'"), 1, "it is made anew");
    app.find("button 'Add'").click();
    assert_eq!(app.count("text '1'"), 1);
}

#[test]
fn an_element_in_two_places_has_a_state_in_each() {
    let mut app = show((), |_, _, _| {
        let counter = component(Counter { step: 1 });
        column([
            row([counter.clone()]).role("group").label("A"),
            row([counter]).role("group").label("B"),
        ])
    });
    app.find("group 'A' > button").click();
    assert_eq!(app.count("group 'A' > text '1'"), 1);
    assert_eq!(app.count("group 'B' > text '0'"), 1);

    let mut app = show((), |_, _, _| {
        let cells = collection(0..4, GridLayout::cells(50.0, |_| 10.0), |i, _| {
            row([]).role("cell").label(&i.to_string())
        });
        let placed = |name: &str, width: f32| -> Element {
            let cells = cells.clone().grow(1.0);
            row([cells]).role("group").label(name).size(width, 50.0)
        };
        column([placed("A", 100.0), placed("B", 200.0)]).align(Align::Start)
    });
    let last = |app: &mut TestApp, group: &str| {
        let group_y = app.find(&format!("group '{group}'")).frame().y;
        let cell = app.find(&format!("group '{group}' > cell '3'")).frame();
        (cell.x, cell.y - group_y)
    };
    assert_eq!(last(&mut app, "A"), (50.0, 10.0));
    assert_eq!(last(&mut app, "B"), (150.0, 0.0));
}

#[test]
fn setting_something_on_a_clone_leaves_the_others() {
    let mut app = show((), |_, _, _| {
        let typed = row([]).role("box").size(20.0, 10.0);
        let any: Element = typed.clone();
        row([
            typed.clone().label("typed wide").width(50.0),
            any.clone().label("any wide").width(50.0),
            typed.clone().label("pressed").on_press(|_| {}),
            typed.label("typed"),
            any.label("any"),
        ])
    });
    for (name, width) in [
        ("typed wide", 50.0),
        ("any wide", 50.0),
        ("typed", 20.0),
        ("any", 20.0),
    ] {
        assert_eq!(app.find(&format!("box '{name}'")).frame().width, width);
    }
    assert!(app.find("box 'pressed'").is("focusable"));
    assert!(!app.find("box 'typed'").is("focusable"));
}

#[test]
fn targets_must_mean_one_that_can_be_pressed() {
    let mut app = show((), |_, _, _| {
        column([
            button("A", |_| {}),
            button("B", |_| {}),
            row([text("Off")]).on_press(|_| {}).disabled(true),
            row([])
                .label("cover")
                .background(gray())
                .absolute(Edges {
                    left: Some(0.0),
                    top: Some(0.0),
                    right: Some(0.0),
                    ..Edges::default()
                })
                .height(20.0)
                .on_click(|_, _| {}),
        ])
    });
    let mut why = |target: &str| {
        let click = automation::Operation::Click {
            target: target.into(),
            secondary: false,
            count: 1,
            held: String::new(),
        };
        app.try_run(&click).unwrap_err()
    };
    assert!(why("button").starts_with("3 elements are button"));
    assert!(why("slider").starts_with("nothing is slider\nwindow \"Test\""));
    assert!(why("button 'Off'").ends_with("is disabled"));
    assert!(why("button 'A'").ends_with("is covered by cover"));
}

fn gray() -> lorius_gfx::Color {
    lorius_gfx::Color::rgb(0x808080)
}

#[test]
fn tab_goes_around_and_skips_what_is_disabled() {
    let mut app = show((), |_, _, _| {
        column([
            button("A", |_| {}),
            row([text("Off")]).on_press(|_| {}).disabled(true),
            button("B", |_| {}),
        ])
    });
    for name in ["A", "B", "A"] {
        app.key("tab");
        assert_eq!(app.find("focused").name(), name);
    }
    app.key("shift-tab");
    assert_eq!(app.find("focused").name(), "B");
    app.key("escape");
    assert_eq!(app.count("focused"), 0);
}

actions![Save];

#[test]
fn actions_go_to_the_innermost_that_handles_them() {
    let log = Rc::new(RefCell::new(Vec::new()));
    let given = Rc::clone(&log);
    let component = Shown {
        initial: (),
        view: move |_: &State<()>, _: &[NodeHandle; 2], _: &mut ViewCx| {
            let (outer, inner) = (Rc::clone(&given), Rc::clone(&given));
            let inside: Element = row([text("In")])
                .on_press(|_| {})
                .on_action(move |_: &Save, _| inner.borrow_mut().push("inner"));
            let element: Element =
                column([inside]).on_action(move |_: &Save, _| outer.borrow_mut().push("outer"));
            element
        },
    };
    let mut app = TestApp::start(move |app| {
        app.set_keymap(keymap().bind("mod-s", Save, ""));
        app.open(window("Test", component));
    });
    app.key("mod-s");
    app.key("tab");
    app.key("mod-s");
    assert_eq!(*log.borrow(), ["outer", "inner"]);
}

fn field_app() -> TestApp {
    show(String::new(), |value, _, cx| {
        let (typed, submitted) = (value.clone(), value.clone());
        column([
            text_input(cx.read(value))
                .placeholder("Name")
                .on_change(move |text, _| typed.set(text.into()))
                .on_submit(move |_| submitted.set("sent".into())),
            text("").label("told").value(&cx.read(value)),
        ])
    })
}

#[test]
fn fields_take_typing_and_editing_keys() {
    let mut app = field_app();
    app.find("text-input 'Name'").click();
    app.type_text("Hello 日本");
    assert_eq!(app.find("text-input").value().unwrap(), "Hello 日本");
    app.key("backspace");
    app.key("alt-left");
    app.key("alt-backspace");
    assert_eq!(app.find("text-input").value().unwrap(), "日");
    app.key("mod-z");
    assert_eq!(app.find("text-input").value().unwrap(), "Hello 日");
    app.key("mod-a");
    app.key("mod-x");
    assert_eq!(app.clipboard().unwrap(), "Hello 日");
    assert_eq!(app.find("text-input").value().unwrap(), "");
    app.set_clipboard("two\nlines");
    app.key("mod-v");
    assert_eq!(app.find("text-input").value().unwrap(), "two lines");
    app.key("enter");
    assert_eq!(app.find("text-input").value().unwrap(), "sent");
}

#[test]
fn composing_is_not_told_until_it_ends() {
    let mut app = field_app();
    app.find("text-input").click();
    app.compose("にほん");
    assert_eq!(app.find("text-input").value().unwrap(), "にほん");
    assert_eq!(app.find("'told'").value().unwrap(), "");
    app.type_text("日本");
    assert_eq!(app.find("text-input").value().unwrap(), "日本");
    assert_eq!(app.find("'told'").value().unwrap(), "日本");
    app.compose("ご");
    app.key("tab");
    assert_eq!(app.find("text-input").value().unwrap(), "日本ご");
}

#[test]
fn drags_follow_the_pointer() {
    let mut app = show(0.0f32, |value, _, cx| {
        let slid = value.clone();
        column([row([])
            .role("slider")
            .value(&format!("{:.2}", cx.read(value)))
            .size(200.0, 20.0)
            .on_drag(move |drag, _| slid.set(drag.position.x / drag.size.width))])
    });
    app.find("slider").drag(50.0, 0.0);
    assert_eq!(app.find("slider").value().unwrap(), "0.75");
}

/// Buttons that count into the state, and a slider, in what scrolls downward.
fn touch_app(slid: State<f32>) -> TestApp {
    show(0, move |presses, _, cx| {
        let pressed = presses.clone();
        let sliding = slid.clone();
        let slide = Slide {
            value: cx.read(&slid),
            min: 0.0,
            max: 10.0,
            step: 1.0,
            thumb: 10.0,
        };
        let content = column([
            button("Add", move |_| pressed.update(|n| *n += 1)).size(60.0, 20.0),
            text("").label("count").value(&cx.read(presses).to_string()),
            row([])
                .on_slide(slide, move |value, _| sliding.set(value))
                .size(210.0, 20.0),
            row([]).height(400.0),
        ])
        .gap(30.0)
        .align(Align::Start)
        .padding(20.0);
        scroll(Direction::Column, content)
    })
}

#[test]
fn fingers_tap_and_reach_a_little_outside() {
    let mut app = touch_app(state(5.0));
    app.find("button").tap();
    app.find("button").tap_off(0.0, 18.0);
    assert_eq!(app.find("'count'").value().unwrap(), "2");
    app.find("button").tap_off(0.0, 25.0);
    app.find("button").swipe(0.0, -30.0);
    app.find("button").cancelled_swipe(2.0, 0.0);
    assert_eq!(app.find("'count'").value().unwrap(), "2");
}

#[test]
fn a_finger_presses_what_is_nearest() {
    let mut app = show(String::new(), |pressed, _, cx| {
        let press = |name: &'static str| {
            let pressed = pressed.clone();
            button(name, move |_| pressed.set(name.into())).size(20.0, 20.0)
        };
        column([
            row([press("A"), press("B")]).gap(10.0).padding(20.0),
            text("").label("pressed").value(&cx.read(pressed)),
        ])
    });
    app.find("button 'A'").tap_off(13.0, 0.0);
    assert_eq!(app.find("'pressed'").value().unwrap(), "A");
    app.find("button 'A'").tap_off(17.0, 0.0);
    assert_eq!(app.find("'pressed'").value().unwrap(), "B");
    app.find("button 'A'").tap_off(25.0, 0.0);
    assert_eq!(app.find("'pressed'").value().unwrap(), "B");
}

#[test]
fn drags_tell_what_points_and_are_cancelled() {
    let phases = Rc::new(RefCell::new(Vec::new()));
    let told = Rc::clone(&phases);
    let component = Shown {
        initial: (),
        view: move |_: &State<()>, _: &[NodeHandle; 2], _: &mut ViewCx| {
            let told = Rc::clone(&told);
            let element: Element = row([])
                .label("sheet")
                .on_drag(move |drag, _| told.borrow_mut().push((drag.phase, drag.pointer)));
            element
        },
    };
    let mut app = open(component, 200.0, 100.0);
    app.find("'sheet'").cancelled_swipe(0.0, 40.0);
    let phases = phases.borrow();
    assert_eq!(phases[0], (DragPhase::Start, PointerKind::Touch));
    assert_eq!(phases.last().unwrap().0, DragPhase::Cancel);
    assert!(phases.iter().all(|(phase, _)| *phase != DragPhase::End));
}

#[test]
fn what_is_dragged_is_clicked_where_the_pointer_hardly_moved() {
    let told = state(String::new());
    let (dragging, clicking) = (told.clone(), told.clone());
    let component = Shown {
        initial: (),
        view: move |_: &State<()>, _: &[NodeHandle; 2], _: &mut ViewCx| {
            let (dragging, clicking) = (dragging.clone(), clicking.clone());
            let element: Element = row([])
                .label("sheet")
                .on_drag(move |drag, _| {
                    if drag.phase == DragPhase::End {
                        dragging.update(|told| told.push_str("end "));
                    }
                })
                .on_click(move |click, _| {
                    clicking.update(|told| told.push_str(&format!("click{} ", click.count)));
                });
            element
        },
    };
    let mut app = open(component, 200.0, 100.0);
    let mut after = |act: &dyn Fn(&mut TestApp)| {
        told.set(String::new());
        act(&mut app);
        told.get()
    };
    assert_eq!(after(&|app| app.find("'sheet'").click()), "end click1 ");
    let twice = after(&|app| app.find("'sheet'").double_click());
    assert_eq!(twice, "end click1 end click2 ");
    let short = after(&|app| app.find("'sheet'").drag(2.0, 0.0));
    assert_eq!(short, "end click1 ");
    assert_eq!(after(&|app| app.find("'sheet'").drag(20.0, 0.0)), "end ");
    assert_eq!(after(&|app| app.find("'sheet'").tap()), "end click1 ");
    assert_eq!(after(&|app| app.find("'sheet'").swipe(30.0, 0.0)), "end ");
}

#[test]
fn sliders_slide_by_thumb_track_and_keys() {
    let value = state(5.0);
    let mut app = touch_app(value.clone());
    app.find("slider").drag(43.0, 0.0);
    assert_eq!(value.get(), 7.0);
    assert_eq!(app.find("slider").value().unwrap(), "7");
    app.find("slider").click();
    assert_eq!(value.get(), 5.0);
    app.key("tab");
    app.key("tab");
    assert!(app.find("slider").is("focused"));
    app.key("right");
    app.key("up");
    app.key("left");
    assert_eq!(value.get(), 6.0);
    app.key("end");
    app.key("right");
    assert_eq!(value.get(), 10.0);
    app.key("home");
    assert_eq!(value.get(), 0.0);
}

#[test]
fn a_finger_slides_along_and_scrolls_across() {
    let value = state(5.0);
    let mut app = touch_app(value.clone());
    app.find("slider").swipe(40.0, 5.0);
    assert_eq!(value.get(), 7.0);
    app.find("slider").swipe(5.0, 40.0);
    assert_eq!(value.get(), 7.0);
    app.find("slider").cancelled_swipe(-60.0, 0.0);
    assert_eq!(value.get(), 7.0);
}

/// Something to turn on or off, 40 points wide, in what scrolls downward.
fn toggle_app(on: State<bool>, thumb: f32) -> TestApp {
    show(0, move |confirmed, _, cx| {
        let (turned, confirmed) = (on.clone(), confirmed.clone());
        let toggle = Toggle {
            on: cx.read(&on),
            thumb,
        };
        let content = column([
            row([])
                .on_toggle(toggle, move |on, _| turned.set(on))
                .size(40.0, 20.0),
            text("")
                .label("confirmed")
                .value(&cx.read(&confirmed).to_string()),
            row([]).height(400.0),
        ])
        .align(Align::Start)
        .padding(20.0)
        .key_context("Popover")
        .on_action(move |_: &action::Confirm, _| confirmed.update(|n| *n += 1));
        scroll(Direction::Column, content)
    })
}

#[test]
fn toggles_turn_by_clicks_taps_and_space() {
    for thumb in [0.0, 20.0] {
        let on = state(false);
        let mut app = toggle_app(on.clone(), thumb);
        app.find("checkbox").click();
        assert!(on.get() && app.find("checkbox").is("selected"));
        app.find("checkbox").tap();
        assert!(!on.get() && !app.find("checkbox").is("selected"));
        app.find("checkbox").tap_off(0.0, 18.0);
        assert!(on.get());
        app.key("tab");
        app.key("space");
        assert!(!on.get());
        // Enter is for what is around.
        app.key("enter");
        assert!(!on.get());
        assert_eq!(app.find("'confirmed'").value().unwrap(), "1");
    }
}

#[test]
fn a_thumb_slides_to_the_side_it_is_let_go_on() {
    let on = state(false);
    let mut app = toggle_app(on.clone(), 20.0);
    app.find("checkbox").drag(8.0, 0.0);
    assert!(!on.get());
    app.find("checkbox").drag(12.0, 0.0);
    assert!(on.get());
    app.find("checkbox").drag(30.0, 0.0);
    assert!(on.get());
    app.find("checkbox").swipe(-30.0, 0.0);
    assert!(!on.get());
    app.find("checkbox").cancelled_swipe(30.0, 0.0);
    assert!(!on.get());
    app.find("checkbox").swipe(0.0, -30.0);
    assert!(!on.get());
}

#[test]
fn keys_choose_among_what_can_be_chosen() {
    let chosen = state(None);
    let shown = chosen.clone();
    let mut app = show((), move |_, _, cx| {
        let choose = Choose {
            chosen: cx.read(&shown),
            enabled: vec![false, true, false, true, true],
        };
        let taken = shown.clone();
        row([row([]).on_choose(choose, move |at, _| taken.set(Some(at)))])
    });
    app.key("tab");
    assert!(app.find("radio-group").is("focused"));
    let mut after = |key: &str| {
        app.key(key);
        chosen.get()
    };
    assert_eq!(after("left"), None);
    assert_eq!(after("space"), Some(1));
    assert_eq!(after("right"), Some(3));
    assert_eq!(after("down"), Some(4));
    assert_eq!(after("right"), Some(4));
    assert_eq!(after("up"), Some(3));
    assert_eq!(after("home"), Some(1));
    assert_eq!(after("left"), Some(1));
    assert_eq!(after("end"), Some(4));
}

/// A field and what takes the secondary click, above more than the window has room for.
fn tall_app(clicks: State<String>) -> TestApp {
    show(String::from("lower third"), move |value, _, cx| {
        let (typed, pressed, held) = (value.clone(), clicks.clone(), clicks.clone());
        let content = column([
            text_input(cx.read(value))
                .on_change(move |text, _| typed.set(text.into()))
                .height(20.0),
            row([])
                .label("ground")
                .height(60.0)
                .on_press(move |_| pressed.update(|c| c.push_str("press ")))
                .on_secondary_click(move |click, _| {
                    held.update(|c| c.push_str(&format!("{:?} {:?} ", click.pointer, click.button)))
                }),
            row([]).height(3000.0),
        ]);
        scroll(Direction::Column, content)
    })
}

#[test]
fn a_finger_scrolls_and_what_it_flicks_goes_on() {
    let mut app = tall_app(state(String::new()));
    let top = |app: &mut TestApp| app.find("'ground'").frame().y;
    let start = top(&mut app);
    app.find("'ground'").swipe(0.0, -40.0);
    let moved = start - top(&mut app);
    assert!((25.0..=40.0).contains(&moved), "{moved}");
    app.advance(Duration::from_secs(1));
    assert_eq!(start - top(&mut app), moved);
    app.find("'ground'").swipe(0.0, 300.0);
    assert_eq!(top(&mut app), start);

    app.find("'ground'").flick(0.0, -40.0);
    let lifted = top(&mut app);
    app.advance(Duration::from_millis(200));
    let later = top(&mut app);
    assert!(later < lifted - 30.0, "{lifted} {later}");
    app.advance(Duration::from_secs(5));
    let ended = top(&mut app);
    // 400 points per second, slowing down over half a second.
    assert!((lifted - ended - 195.0).abs() < 5.0, "{lifted} {ended}");
    app.advance(Duration::from_secs(1));
    assert_eq!(top(&mut app), ended);
}

#[test]
fn a_finger_stops_what_glides_without_pressing() {
    let clicks = state(String::new());
    let mut app = tall_app(clicks.clone());
    app.find("'ground'").flick(0.0, -10.0);
    app.advance(Duration::from_millis(20));
    app.find("'ground'").tap();
    let stopped = app.find("'ground'").frame().y;
    app.advance(Duration::from_secs(1));
    assert_eq!(app.find("'ground'").frame().y, stopped);
    assert_eq!(clicks.get(), "");
    app.find("'ground'").tap();
    assert_eq!(clicks.get(), "press ");
}

#[test]
fn a_long_press_is_the_secondary_click_alone() {
    let clicks = state(String::new());
    let mut app = tall_app(clicks.clone());
    app.find("'ground'").long_press();
    assert_eq!(clicks.get(), "Touch Secondary ");
    app.find("'ground'").tap();
    assert_eq!(clicks.get(), "Touch Secondary press ");
}

#[test]
fn a_long_press_selects_a_word_and_handles_change_that() {
    let mut app = tall_app(state(String::new()));
    let field = app.find("text-input").frame();
    app.find("text-input")
        .tap_off(20.0 - field.width / 2.0, 0.0);
    app.key("home");
    let copied = |app: &mut TestApp| {
        app.key("mod-c");
        app.clipboard().unwrap()
    };
    app.find("text-input").long_press();
    // The middle of the field is past the text.
    assert_eq!(copied(&mut app), "third");
    app.find("text-input").long_press();
    // The end of the text is far left of the middle, and the handle below it.
    let from = (-field.width / 2.0 + 65.0, 18.0);
    app.find("text-input").swipe_off(from, (-30.0, 0.0));
    let shorter = copied(&mut app);
    assert!("third".starts_with(&shorter) || "lower ".ends_with(&shorter));
    assert_ne!(shorter, "third");
    assert!(!shorter.is_empty());
}

#[test]
fn a_field_comes_out_from_under_what_hides_it() {
    let mut app = show((), |_, _, _| {
        scroll(
            Direction::Column,
            column([
                row([]).height(170.0),
                text_input("").height(20.0).into_element(),
                row([]).height(100.0),
            ]),
        )
    });
    app.find("text-input").tap();
    let mut area = SafeArea::default();
    area.hidden.bottom = 120.0;
    app.set_safe_area(area);
    let field = app.find("text-input").frame();
    assert!(field.y + field.height <= 80.0, "{field:?}");
}

#[test]
fn what_is_beside_the_text_of_a_field_belongs_to_it() {
    let mut app = show(String::new(), |value, _, cx| {
        let (typed, cleared) = (value.clone(), value.clone());
        column([text_input(cx.read(value))
            .placeholder("Delay")
            .leading(text("in").label("lead"))
            .trailing(row([
                text("ms").label("unit"),
                button("Clear", move |_| cleared.set(String::new())),
            ]))
            .gap(6.0)
            .padding(4.0)
            .on_change(move |text, _| typed.set(text.into()))])
    });
    app.find("'lead'").click();
    assert!(app.find("text-input 'Delay'").is("focused"));
    app.type_text("12");
    assert_eq!(app.find("text-input").value().unwrap(), "12");
    let field = app.find("text-input").frame();
    let unit = app.find("button 'Clear'").frame();
    assert_eq!(app.find("'lead'").frame().x, field.x + 4.0);
    assert_eq!(unit.x + unit.width, field.x + field.width - 4.0);
    app.find("button 'Clear'").click();
    assert_eq!(app.find("text-input").value().unwrap(), "");
    app.find("'unit'").tap();
    assert!(app.find("text-input").is("focused"));
}

struct Clock;

impl Component for Clock {
    type State = State<u32>;

    fn init(&self, cx: &mut InitCx) -> State<u32> {
        let ticks = state(0);
        let (ticking, received) = (ticks.clone(), ticks.clone());
        cx.interval(Duration::from_millis(100), move || {
            ticking.update(|n| *n += 1);
        });
        let sender = cx.inbox(move |n| received.set(n));
        std::thread::spawn(move || sender.send(100)).join().unwrap();
        ticks
    }

    fn view(&self, ticks: &State<u32>, cx: &mut ViewCx) -> Element {
        text(cx.read(ticks).to_string())
    }
}

#[test]
fn intervals_and_inboxes_run_before_frames() {
    let mut app = open(Clock, 100.0, 100.0);
    assert_eq!(app.find("text").name(), "100");
    app.advance(Duration::from_millis(550));
    assert_eq!(app.find("text").name(), "105");
}

#[test]
fn title_bars_keep_clear_of_the_systems_buttons() {
    struct Titled;
    impl Component for Titled {
        type State = ();
        fn init(&self, _: &mut InitCx) {}
        fn view(&self, _: &(), _: &mut ViewCx) -> Element {
            column([
                title_bar([text("Title")]).label("bar").padding_xy(8.0, 0.0),
                row([]).label("body").grow(1.0).safe_area(),
            ])
        }
    }
    let titled = window("Titled", Titled).size(300.0, 200.0);
    let mut app = open_window(titled.hidden_title_bar(40.0));
    assert_eq!(app.find("'body'").frame().y, 40.0);
    assert!(app.find("'Title'").frame().x > 60.0);
}

#[test]
fn windows_open_close_and_may_refuse() {
    let mut app = show(false, |unsaved, _, _| {
        let refusing = unsaved.clone();
        column([
            button("Open", |cx| {
                cx.open(window("Second", Counter { step: 1 }));
            }),
            button("Close", |cx| cx.close()),
        ])
        .on_close_request(move |_, _| !refusing.get())
    });
    app.find("button 'Open'").click();
    assert_eq!(app.windows(), 2);
    app.find("window 'Second' > button").click();
    assert_eq!(app.find("window 'Second' > text").name(), "1");
    app.find("button 'Close'").click();
    assert_eq!(app.windows(), 1);
}

#[test]
fn handlers_put_text_in_the_clipboard() {
    let mut app = show((), |_, _, _| {
        column([
            button("Copy", |cx| cx.copy("first")),
            row([])
                .label("ground")
                .size(50.0, 20.0)
                .on_drag(|drag, cx| cx.copy(format!("at {}", drag.position.x))),
        ])
    });
    app.find("button 'Copy'").click();
    assert_eq!(app.clipboard().as_deref(), Some("first"));
    app.find("'ground'").drag(10.0, 0.0);
    assert_eq!(app.clipboard().as_deref(), Some("at 35"));
}

#[test]
fn the_size_and_scale_of_the_window_reach_views() {
    let sizes = Rc::new(RefCell::new(Vec::new()));
    let seen = Rc::clone(&sizes);
    let mut app = show((), move |_, _, cx| {
        let window = cx.window();
        let (size, scale) = (cx.read(&window.size), cx.read(&window.scale));
        seen.borrow_mut().push(size.width);
        text(format!("{} by {} at {scale}", size.width, size.height))
    });
    assert_eq!(app.find("text").name(), "300 by 200 at 2");
    app.resize(400.0, 150.0);
    app.set_scale(1.5);
    assert_eq!(app.find("text").name(), "400 by 150 at 1.5");
    assert!(!sizes.borrow().contains(&0.0));
}

#[test]
fn the_appearance_reaches_views() {
    let mut app = show((), |_, _, cx| {
        let appearance = cx.window().appearance;
        text(format!("{:?}", cx.read(&appearance)))
    });
    assert_eq!(app.find("text").name(), "Light");
    app.set_appearance(Appearance::Dark);
    assert_eq!(app.find("text").name(), "Dark");
}
