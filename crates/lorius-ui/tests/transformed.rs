/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

//! Input to what is scaled and turned, in a window.

use std::rc::Rc;

use lorius_gfx::{Color, Point, Rect};
use lorius_ui::automation::{TestApp, open};
use lorius_ui::*;

type View = dyn Fn(&State<String>, &NodeHandle, &mut ViewCx) -> Element;

struct Page {
    log: State<String>,
    view: Rc<View>,
}

impl Component for Page {
    type State = NodeHandle;

    fn init(&self, cx: &mut InitCx) -> NodeHandle {
        cx.node_handle()
    }

    fn view(&self, handle: &NodeHandle, cx: &mut ViewCx) -> Element {
        (self.view)(&self.log, handle, cx)
    }
}

/// Shows `view` at the top left of a window of 300 by 300.
fn show(
    view: impl Fn(&State<String>, &NodeHandle, &mut ViewCx) -> Rc<Transformed> + 'static,
) -> (TestApp, State<String>) {
    let log = state(String::new());
    let view = move |log: &State<String>, handle: &NodeHandle, cx: &mut ViewCx| -> Element {
        let shown = view(log, handle, cx).label("transformed");
        column([row([shown]).align(Align::Start)]).align(Align::Start)
    };
    let page = Page {
        log: log.clone(),
        view: Rc::new(view),
    };
    (open(page, 300.0, 300.0), log)
}

fn boxed(label: &str, width: f32, height: f32) -> Rc<Flex> {
    row([])
        .label(label)
        .size(width, height)
        .background(Color::rgb(0x808080))
}

fn logs(log: &State<String>, what: &'static str) -> impl Fn(&Click, &mut EventCx) + 'static {
    let log = log.clone();
    move |_, _| log.update(|log| log.push_str(what))
}

#[test]
fn clicks_reach_what_shows_there() {
    let (mut app, log) = show(|log, _, _| {
        transformed(row([
            boxed("a", 40.0, 20.0).on_click(logs(log, "a")),
            boxed("b", 40.0, 20.0).on_click(logs(log, "b")),
        ]))
        .rotate(90.0)
    });
    let frame = |app: &mut TestApp, label: &str| app.find(&format!("'{label}'")).frame();
    assert_eq!(
        frame(&mut app, "transformed"),
        Rect::new(0.0, 0.0, 20.0, 80.0)
    );
    assert_eq!(frame(&mut app, "a"), Rect::new(0.0, 0.0, 20.0, 40.0));
    assert_eq!(frame(&mut app, "b"), Rect::new(0.0, 40.0, 20.0, 40.0));
    app.find("'b'").click();
    app.find("'a'").tap();
    assert_eq!(log.get(), "ba");
}

#[test]
fn what_is_mirrored_is_the_other_way_around() {
    let (mut app, log) = show(|log, _, _| {
        transformed(row([
            boxed("a", 40.0, 20.0).on_click(logs(log, "a")),
            boxed("b", 40.0, 20.0).on_click(logs(log, "b")),
        ]))
        .scale_xy(-1.0, 2.0)
    });
    assert_eq!(app.find("'a'").frame(), Rect::new(40.0, 0.0, 40.0, 40.0));
    app.find("'a'").click();
    app.find("'b'").click();
    assert_eq!(log.get(), "ab");
}

#[test]
fn the_corners_around_what_is_turned_are_not_of_it() {
    let (mut app, log) = show(|log, _, _| {
        transformed(boxed("box", 100.0, 100.0).on_click(logs(log, "x"))).rotate(45.0)
    });
    let around = app.find("'transformed'").frame();
    assert!((around.width - 141.42).abs() < 0.01, "{around:?}");
    app.find("'box'").tap_off(-60.0, -60.0);
    assert_eq!(log.get(), "");
    app.find("'box'").tap_off(60.0, 0.0);
    assert_eq!(log.get(), "x");
}

#[test]
fn nothing_is_left_of_what_is_scaled_to_nothing() {
    let (mut app, log) = show(|log, _, _| {
        transformed(boxed("box", 100.0, 100.0).on_click(logs(log, "x")))
            .scale(0.0)
            .size(50.0, 50.0)
    });
    app.find("'transformed'").tap();
    assert_eq!(log.get(), "");
}

#[test]
fn clicks_reach_what_fits_a_box_where_it_shows() {
    let (mut app, log) = show(|log, _, _| {
        let sides = row([
            boxed("left", 20.0, 20.0).on_click(logs(log, "l")),
            boxed("right", 20.0, 20.0).on_click(logs(log, "r")),
        ]);
        transformed(sides)
            .fit(Fit::Contain)
            .anchor(0.0, 1.0)
            .size(100.0, 100.0)
    });
    assert_eq!(
        app.find("'right'").frame(),
        Rect::new(50.0, 50.0, 50.0, 50.0)
    );
    app.find("'left'").tap();
    app.find("'right'").tap_off(20.0, -20.0);
    app.find("'transformed'").tap_off(0.0, -30.0);
    assert_eq!(log.get(), "lr");
}

#[test]
fn what_goes_beyond_its_box_is_not_there_to_click() {
    for fit in [Fit::Cover, Fit::Natural] {
        let (mut app, log) = show(move |log, _, _| {
            transformed(boxed("box", 160.0, 80.0).on_click(logs(log, "x")))
                .fit(fit)
                .anchor(0.0, 0.0)
                .size(80.0, 80.0)
        });
        app.find("'transformed'").tap_off(30.0, 0.0);
        assert_eq!(log.get(), "x");
        app.find("'transformed'").tap_off(50.0, 0.0);
        assert_eq!(log.get(), "x", "{fit:?}");
    }
}

#[test]
fn drags_are_told_as_seen_from_inside() {
    let (mut app, log) = show(|log, _, _| {
        let log = log.clone();
        let tell = move |drag: &Drag, _: &mut EventCx| {
            let Point { x, y } = drag.position;
            log.set(format!("{:.1} {:.1}", x, y));
        };
        transformed(boxed("box", 40.0, 20.0).on_drag(tell))
            .scale(2.0)
            .rotate(90.0)
    });
    app.find("'box'").drag(-10.0, 20.0);
    assert_eq!(log.get(), "30.0 15.0");
}

#[test]
fn what_scrolls_follows_the_wheel_and_the_finger() {
    let (mut app, _) = show(|_, _, _| {
        let content = boxed("content", 100.0, 400.0);
        transformed(
            scroll(Direction::Column, content)
                .label("list")
                .size(100.0, 60.0),
        )
        .rotate(90.0)
    });
    let left = |app: &mut TestApp| app.find("'content'").frame().x;
    assert_eq!(app.find("'list'").frame(), Rect::new(0.0, 0.0, 60.0, 100.0));
    assert_eq!(left(&mut app), -340.0);
    app.find("'list'").swipe(50.0, 0.0);
    let swiped = left(&mut app);
    assert!(swiped > -340.0 && swiped <= -290.0, "{swiped}");
    app.find("'list'").swipe(0.0, 50.0);
    assert_eq!(left(&mut app), swiped, "it does not scroll that way");
    app.find("'list'").scroll(-30.0, 0.0);
    let turned = left(&mut app);
    assert!((turned - swiped).abs() == 30.0, "{turned}");
}

#[test]
fn text_is_selected_along_its_lines() {
    let (mut app, _) = show(|_, _, _| {
        transformed(text("one two three").selectable())
            .scale(1.5)
            .rotate(90.0)
    });
    let height = app.find("'transformed'").frame().height;
    let half = height / 2.0;
    app.find("'transformed'")
        .drag_off((0.0, 1.0 - half), (0.0, height - 2.0));
    assert_eq!(app.selected_text(), "one two three");
    app.find("'transformed'").double_click();
    assert_eq!(app.selected_text(), "two");
}

#[test]
fn popovers_are_beside_where_their_anchor_shows() {
    let (mut app, _) = show(|_, handle, _| {
        let menu = popover(handle, Placement::Below, boxed("menu", 50.0, 30.0));
        let anchor = boxed("anchor", 80.0, 20.0).track(handle).attach(menu);
        transformed(anchor).rotate(90.0)
    });
    assert_eq!(
        app.find("'anchor'").frame(),
        Rect::new(0.0, 0.0, 20.0, 80.0)
    );
    let menu = app.find("popover").frame();
    assert_eq!((menu.y, menu.width, menu.height), (84.0, 50.0, 30.0));
}

#[test]
fn what_is_carried_lands_where_the_pointer_is() {
    let (mut app, log) = show(|log, _, _| {
        let tabs =
            ['a', 'b', 'c'].map(|name| strip_tab(name, boxed(&name.to_string(), 50.0, 20.0)));
        let log = log.clone();
        let strip = tab_strip('a', tabs)
            .on_reorder(move |name, before, _| log.set(format!("{name}:{before:?}")))
            .size(150.0, 20.0);
        transformed(strip).rotate(90.0)
    });
    assert_eq!(app.find("'b'").frame(), Rect::new(0.0, 50.0, 20.0, 50.0));
    app.find("'a'").drag(0.0, 60.0);
    assert_eq!(log.get(), "a:Some('c')");
}

#[test]
fn what_gets_the_focus_is_scrolled_to_from_around_it() {
    let log = state(String::new());
    let view = |_: &State<String>, _: &NodeHandle, _: &mut ViewCx| -> Element {
        let far = boxed("far", 20.0, 20.0).on_press(|_| {});
        let line = row([boxed("room", 400.0, 20.0), far]);
        scroll(Direction::Column, transformed(line).rotate(90.0))
    };
    let page = Page {
        log,
        view: Rc::new(view),
    };
    let mut app = open(page, 100.0, 100.0);
    app.key("tab");
    let far = app.find("'far'").frame();
    assert!(far.y >= 0.0 && far.y + far.height <= 100.0, "{far:?}");
}
