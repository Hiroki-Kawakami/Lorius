/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

//! What scrolls, and what lies over the window.

use std::cell::Cell;
use std::rc::Rc;

use lorius_ui::automation::{TestApp, open};
use lorius_ui::*;

fn button(name: &str, press: impl Fn(&mut EventCx) + 'static) -> Element {
    row([text(name)]).padding(4.0).on_press(press)
}

type View = dyn Fn(&State<i32>, &NodeHandle, &mut ViewCx) -> Element;

/// Shows what `view` returns, with a state and a handle of its own.
struct Shown(Box<View>);

impl Component for Shown {
    type State = (State<i32>, NodeHandle);

    fn init(&self, cx: &mut InitCx) -> Self::State {
        (state(0), cx.node_handle())
    }

    fn view(&self, (state, handle): &Self::State, cx: &mut ViewCx) -> Element {
        (self.0)(state, handle, cx)
    }
}

fn show(view: impl Fn(&State<i32>, &NodeHandle, &mut ViewCx) -> Element + 'static) -> TestApp {
    open(Shown(Box::new(view)), 200.0, 100.0)
}

#[test]
fn scrolling_stays_within_the_content() {
    let mut app = show(|_, _, _| {
        let boxes = (0..10).map(|i| row([]).label(&format!("box {i}")).height(30.0));
        scroll(Direction::Column, column([]).children(boxes))
            .label("scroller")
            .padding(10.0)
    });
    assert_eq!(app.find("'box 0'").frame().y, 10.0);
    app.find("'scroller'").scroll(0.0, 50.0);
    assert_eq!(app.find("'box 0'").frame().y, -40.0);
    app.find("'scroller'").scroll(0.0, 5000.0);
    assert_eq!(app.find("'box 9'").frame().y, 60.0, "the padding below it");
    app.find("'scroller'").scroll(0.0, -5000.0);
    assert_eq!(app.find("'box 0'").frame().y, 10.0);
}

#[test]
fn scrollers_keep_clear_of_the_safe_area() {
    let mut app = show(|_, _, _| {
        let boxes = (0..10).map(|i| row([]).label(&format!("box {i}")).height(30.0));
        scroll(Direction::Column, column([]).children(boxes)).label("scroller")
    });
    app.set_safe_area(SafeArea {
        hidden: Insets {
            top: 25.0,
            ..Insets::ZERO
        },
        margin: Insets::ZERO,
    });
    assert_eq!(app.find("'scroller'").frame().y, 0.0);
    assert_eq!(app.find("'box 0'").frame().y, 25.0);
}

#[test]
fn the_focus_scrolls_into_view() {
    let mut app = show(|_, _, _| {
        let buttons = (0..10).map(|i| button(&i.to_string(), |_| {}).height(30.0));
        scroll(Direction::Column, column([]).children(buttons))
    });
    app.key("shift-tab");
    assert_eq!(app.find("focused").frame().y, 70.0);
    app.key("tab");
    assert_eq!(app.find("focused").frame().y, 0.0);
}

#[test]
fn collections_build_only_what_is_near() {
    let built = Rc::new(Cell::new(0));
    let count = Rc::clone(&built);
    let mut app = show(move |_, _, _| {
        let count = Rc::clone(&count);
        collection(100_000, ListLayout::rows(20.0), move |i, _| {
            count.set(count.get() + 1);
            row([text(format!("Row {i}"))])
                .role("row")
                .focusable(Focusable::TabAndClick)
        })
    });
    assert!(built.get() < 20, "{}", built.get());
    app.find("list").scroll(0.0, 20.0 * 50_000.0);
    assert_eq!(app.find("row 'Row 50000'").frame().y, 0.0);
    assert!(app.count("row") < 20);
    app.find("row 'Row 50001'").click();
    app.key("down");
    assert_eq!(app.find("focused").name(), "Row 50002");
    for _ in 0..5 {
        app.key("down");
    }
    let focused = app.find("focused").get();
    assert_eq!(focused.name, "Row 50007");
    assert_eq!(focused.frame[1], 80.0, "scrolled to the end of the view");
}

#[test]
fn items_keep_their_focus_as_others_come() {
    let mut app = show(|added, _, cx| {
        let first = -cx.read(added);
        let added = added.clone();
        let items = collection(
            (3 - first) as usize,
            GridLayout::cells(60.0, |_| 20.0).gap(5.0, 5.0),
            move |i, _| {
                let added = added.clone();
                button(&format!("{}", i as i32 + first), move |_| {
                    added.update(|n| *n += 1);
                })
            },
        );
        items.key_of(move |i| i as i32 + first)
    });
    app.find("button '1'").click();
    app.key("tab");
    assert_eq!(app.find("focused").name(), "-1");
    app.key("right");
    app.key("space");
    assert_eq!(app.find("focused").name(), "0");
    assert_eq!(app.count("button"), 5);
}

fn menu_app() -> TestApp {
    show(|open, anchor, cx| {
        let (opening, closing, choosing) = (open.clone(), open.clone(), open.clone());
        let menu: Element = if cx.read(open) == 1 {
            popover(
                anchor,
                Placement::Below,
                column([
                    button("Copy", move |_| choosing.set(2)),
                    button("Paste", |_| {}),
                ]),
            )
            .on_dismiss(move |_| closing.set(0))
        } else {
            empty()
        };
        column([
            button("Menu", move |_| opening.set(1))
                .track(anchor)
                .attach(menu),
            text(cx.read(open).to_string())
                .label("state")
                .value(&cx.read(open).to_string()),
        ])
        .align(Align::Start)
    })
}

#[test]
fn popovers_open_beside_their_anchor_and_take_the_keys() {
    let mut app = menu_app();
    app.find("button 'Menu'").click();
    let anchor = app.find("button 'Menu'").frame();
    let menu = app.find("popover").frame();
    assert_eq!((menu.x, menu.y), (anchor.x, anchor.y + anchor.height + 4.0));
    app.key("down");
    assert_eq!(app.find("focused").name(), "Copy");
    app.key("up");
    assert_eq!(app.find("focused").name(), "Paste");
    app.key("escape");
    assert_eq!(app.count("popover"), 0);
    app.key("tab");
    app.key("space");
    assert_eq!(app.find("focused").name(), "Copy", "opened by the keyboard");
    app.key("space");
    assert_eq!(app.find("'state'").value().unwrap(), "2");
    assert_eq!(app.find("focused").name(), "Menu", "back to the anchor");
}

#[test]
fn a_press_outside_only_closes_a_popover() {
    let mut app = menu_app();
    app.find("button 'Menu'").click();
    app.find("button 'Menu'").click();
    assert_eq!(app.count("popover"), 0);
    app.find("button 'Menu'").click();
    app.find("popover > button 'Copy'").click();
    assert_eq!(app.find("'state'").value().unwrap(), "2");
}

#[test]
fn dialogs_keep_input_from_what_is_under_them() {
    let mut app = show(|open, _, cx| {
        let (opening, closing, confirming) = (open.clone(), open.clone(), open.clone());
        let shown = cx.read(open) == 1;
        let dialog: Element = if shown {
            let inside: Element =
                column([text_input("").placeholder("Name"), button("OK", |_| {})])
                    .width(120.0)
                    .safe_area()
                    .on_action(move |_: &Confirm, _| confirming.set(7));
            dialog("Rename", inside)
                .closable()
                .on_dismiss(move |_| closing.set(0))
        } else {
            empty()
        };
        column([
            button("Rename", move |_| opening.set(1)),
            text("").label("state").value(&cx.read(open).to_string()),
            dialog,
        ])
    });
    app.find("button 'Rename'").click();
    assert_eq!(app.find("focused").get().role, "text-input");
    assert!(app.find("text-input").frame().y >= app.find("dialog 'Rename'").frame().y + 28.0);
    let click = automation::Operation::Click {
        target: "button 'Rename'".into(),
        secondary: false,
        count: 1,
    };
    assert!(app.try_run(&click).unwrap_err().contains("covered"));
    app.key("tab");
    app.key("tab");
    assert_eq!(
        app.find("focused").get().role,
        "text-input",
        "Tab stays in it"
    );
    app.key("escape");
    assert_eq!(app.count("dialog"), 0);
    app.find("button 'Rename'").click();
    app.key("enter");
    assert_eq!(app.find("'state'").value().unwrap(), "7");
}

#[test]
fn context_menus_open_where_clicked() {
    let mut app = show(|open, _, cx| {
        let opening = open.clone();
        let menu: Element = if cx.read(open) > 0 {
            popover_at(
                lorius_gfx::Point {
                    x: cx.read(open) as f32,
                    y: 10.0,
                },
                button("Delete", |_| {}),
            )
        } else {
            empty()
        };
        row([menu])
            .label("ground")
            .on_secondary_click(move |click, _| opening.set(click.position.x as i32))
    });
    app.find("'ground'").secondary_click();
    assert_eq!(app.find("popover").frame().x, 100.0);
}

#[test]
fn handles_scroll_and_focus_what_they_name() {
    let mut app = show(|count, handle, cx| {
        let (growing, scrolling, focusing) = (count.clone(), handle.clone(), handle.clone());
        column([
            button("End", move |_| {
                growing.set(50);
                scrolling.scroll_to(ScrollTarget::Index(49));
            }),
            button("Focus", move |_| focusing.focus()),
            collection(cx.read(count) as usize, ListLayout::rows(10.0), |i, _| {
                text(i.to_string())
            })
            .track(handle)
            .grow(1.0),
        ])
    });
    app.find("button 'End'").click();
    assert_eq!(app.find("text '49'").frame().y, 90.0);
    app.find("button 'Focus'").click();
    assert_eq!(app.find("focused").get().role, "list");
}
