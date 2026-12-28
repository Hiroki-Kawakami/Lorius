/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

//! What elements open by themselves: menus, submenus, drop-downs and hints.

use std::rc::Rc;
use std::time::Duration;

use lorius_ui::action::{Copy, Paste, SelectAll};
use lorius_ui::automation::{TestApp, open};
use lorius_ui::*;

const REST: Duration = Duration::from_millis(250);

#[derive(Clone)]
struct Values {
    chosen: State<String>,
    pinned: State<bool>,
    field: State<String>,
}

struct Page(Values);

impl Component for Page {
    type State = ();

    fn init(&self, _: &mut InitCx) {}

    fn view(&self, _: &(), cx: &mut ViewCx) -> Element {
        let (menus, drops) = (self.0.clone(), self.0.clone());
        let (typed, outside) = (self.0.field.clone(), self.0.chosen.clone());
        column([
            row([text("Row")])
                .label("ground")
                .size(200.0, 40.0)
                .context_menu(move |cx| lines(&menus, cx)),
            row([text("Options")])
                .size(180.0, 20.0)
                .drop_down(move |cx| lines(&drops, cx))
                .hint(|_| text("What there is").role("tooltip")),
            text_input(cx.read(&self.0.field))
                .on_change(move |text, _| typed.set(text.into()))
                .height(20.0)
                .context_menu(|cx| {
                    let copy = item("Copy").disabled(!cx.can(Copy)).sends(Copy);
                    let all = item("Select All").disabled(!cx.can(SelectAll));
                    column([]).children(
                        [copy, all.sends(SelectAll), item("Paste").sends(Paste)].map(line),
                    )
                }),
            row([text("System")])
                .label("system")
                .size(100.0, 20.0)
                .context_menu(move |_| {
                    let outside = outside.clone();
                    Flyout::outside(move |at, cx| {
                        let chosen = item("One").on_choose(move |_| {
                            outside.set(format!("outside {}", at.width));
                        });
                        chosen.choose(cx);
                    })
                }),
        ])
        .align(Align::Start)
        .gap(10.0)
    }
}

fn line(item: MenuItem) -> Element {
    let shown = row([text(&item.text)])
        .role("menu-item")
        .label(item.text.as_str())
        .disabled(item.disabled)
        .size(100.0, 20.0);
    if item.submenu.is_empty() {
        return shown
            .on_press(move |cx| item.choose(cx))
            .focusable(Focusable::TabAndHover);
    }
    let items = item.submenu;
    shown.submenu(move |_| column([]).children(items.iter().cloned().map(line)))
}

fn lines(values: &Values, cx: &mut ViewCx) -> Rc<Flex> {
    let choose = |name: &'static str| {
        let chosen = values.chosen.clone();
        item(name).on_choose(move |_| chosen.set(name.into()))
    };
    let pin = if cx.read(&values.pinned) {
        "Unpin"
    } else {
        "Pin"
    };
    let items = [
        choose("Export"),
        choose("Edit"),
        choose("Off").disabled(true),
        item("Sort").submenu([choose("Name"), choose("Date")]),
        item(pin),
    ];
    column([]).children(items.map(line))
}

fn show() -> (TestApp, Values) {
    let values = Values {
        chosen: state(String::new()),
        pinned: state(false),
        field: state("some words".into()),
    };
    (open(Page(values.clone()), 400.0, 300.0), values)
}

#[test]
fn a_context_menu_opens_until_something_is_chosen_or_pressed() {
    let (mut app, values) = show();
    app.find("'ground'").secondary_click();
    assert!(app.find("'ground'").is("open"));
    assert_eq!(app.find("popover").frame().x, 100.0);
    app.find("menu-item 'Edit'").click();
    assert_eq!(values.chosen.get(), "Edit");
    assert_eq!(app.count("popover"), 0);
    assert!(!app.find("'ground'").is("open"));

    app.find("'ground'").long_press();
    assert_eq!(app.count("popover"), 1);
    // The first press only takes the menu away.
    app.find("button 'Options'").click();
    assert_eq!(app.count("popover"), 0);

    app.find("'ground'").secondary_click();
    app.key("escape");
    assert_eq!(app.count("popover"), 0);
}

#[test]
fn the_secondary_button_goes_from_one_menu_to_the_next() {
    let (mut app, values) = show();
    app.find("'ground'").secondary_click();
    app.find("'system'").secondary_click();
    assert_eq!(app.count("popover"), 0);
    assert_eq!(values.chosen.get(), "outside 0");
}

#[test]
fn what_is_open_follows_the_state_it_read() {
    let (mut app, values) = show();
    app.find("'ground'").secondary_click();
    assert_eq!(app.count("menu-item 'Pin'"), 1);
    values.pinned.set(true);
    app.advance(Duration::ZERO);
    assert_eq!(app.count("menu-item 'Unpin'"), 1);
    assert_eq!(app.count("menu-item 'Pin'"), 0);
}

/// Places `content` again each time `turn` changes.
struct Turning {
    turn: State<i32>,
    content: Element,
}

impl Component for Turning {
    type State = ();

    fn init(&self, _: &mut InitCx) {}

    fn view(&self, _: &(), cx: &mut ViewCx) -> Element {
        let turn = cx.read(&self.turn);
        column([text(format!("turn {turn}")), self.content.clone()])
    }
}

#[test]
fn what_a_kept_element_opened_follows_the_state_it_read() {
    let (turn, pinned) = (state(0), state(false));
    let reading = pinned.clone();
    let content: Element = row([text("Options")]).drop_down(move |cx| {
        let pinned = cx.read(&reading);
        text(if pinned { "Unpin" } else { "Pin" })
    });
    let turning = Turning {
        turn: turn.clone(),
        content,
    };
    let mut app = open(turning, 400.0, 300.0);
    app.find("button 'Options'").click();
    for now in 1..3 {
        turn.set(now);
        app.advance(Duration::ZERO);
        assert_eq!(app.count(&format!("text 'turn {now}'")), 1);
        assert_eq!(app.count("text 'Pin'"), 1);
    }
    pinned.set(true);
    app.advance(Duration::ZERO);
    assert_eq!(app.count("text 'Unpin'"), 1);
    assert_eq!(app.count("text 'Pin'"), 0);
}

#[test]
fn keys_and_letters_move_in_a_menu() {
    let (mut app, values) = show();
    app.key("tab");
    app.key("down");
    assert!(app.find("button 'Options'").is("open"));
    let focused = |app: &mut TestApp| app.find("menu-item focused").name();
    assert_eq!(focused(&mut app), "Export");
    app.key("down");
    app.key("down");
    assert_eq!(focused(&mut app), "Sort");
    app.key("e");
    assert_eq!(focused(&mut app), "Export");
    app.key("d");
    assert_eq!(focused(&mut app), "Edit");
    app.advance(Duration::from_secs(2));
    app.key("e");
    assert_eq!(focused(&mut app), "Export");
    app.key("up");
    app.key("up");
    app.key("right");
    assert_eq!(focused(&mut app), "Name");
    app.key("left");
    assert_eq!(app.count("popover"), 1);
    assert_eq!(focused(&mut app), "Sort");
    app.key("enter");
    app.key("down");
    app.key("enter");
    assert_eq!(values.chosen.get(), "Date");
    assert_eq!(app.count("popover"), 0);
    assert!(app.find("button 'Options'").is("focused"));
}

#[test]
fn a_submenu_opens_where_the_pointer_rests() {
    let (mut app, values) = show();
    app.find("button 'Options'").click();
    app.find("menu-item 'Sort'").hover();
    assert!(app.find("menu-item 'Sort'").is("focused"));
    assert_eq!(app.count("popover"), 1);
    app.advance(REST);
    assert_eq!(app.count("popover"), 2);
    let (item, sub) = (
        app.find("menu-item 'Sort'").frame(),
        app.find("menu-item 'Name'").frame(),
    );
    assert!(sub.x >= item.x + item.width);

    // Crossing another item on the way does not close it.
    app.find("menu-item 'Edit'").hover();
    app.advance(Duration::from_millis(100));
    app.find("menu-item 'Date'").hover();
    app.advance(REST);
    assert_eq!(app.count("popover"), 2);
    app.find("menu-item 'Edit'").hover();
    app.advance(REST);
    assert_eq!(app.count("popover"), 1);

    app.find("menu-item 'Sort'").hover();
    app.advance(REST);
    app.find("menu-item 'Sort'").click();
    assert_eq!(app.count("popover"), 2);
    app.find("menu-item 'Date'").click();
    assert_eq!(values.chosen.get(), "Date");
    assert_eq!(app.count("popover"), 0);

    app.find("button 'Options'").click();
    app.find("menu-item 'Sort'").click();
    assert_eq!(app.count("popover"), 2);
    app.find("'ground'").click();
    assert_eq!(app.count("popover"), 0);
}

#[test]
fn a_drop_down_is_as_wide_and_goes_with_another_press() {
    let (mut app, _) = show();
    app.find("button 'Options'").click();
    let (button, menu) = (
        app.find("button 'Options'").frame(),
        app.find("popover").frame(),
    );
    assert_eq!((menu.x, menu.width), (button.x, button.width));
    app.find("button 'Options'").click();
    assert_eq!(app.count("popover"), 0);
    app.find("button 'Options'").tap();
    assert_eq!(app.count("popover"), 1);
}

/// Drop-downs near the end of a window, whose lists do not fit in it, in a page that scrolls.
struct Tall {
    at_end: State<bool>,
}

impl Component for Tall {
    type State = NodeHandle;

    fn init(&self, cx: &mut InitCx) -> NodeHandle {
        cx.node_handle()
    }

    fn view(&self, scroller: &NodeHandle, cx: &mut ViewCx) -> Element {
        if cx.read(&self.at_end) {
            scroller.scroll_to(ScrollTarget::end());
        }
        let list = |_: &mut ViewCx| {
            let lines = (0..30).map(|n| line(item(format!("Line {n}"))));
            scroll(Direction::Column, column([]).children(lines)).max_height(100.0)
        };
        let page = column([
            row([]).label("top").height(130.0),
            row([text("Low")]).size(120.0, 20.0).drop_down(list),
            row([]).height(300.0),
            row([]).label("end").height(50.0).context_menu(|_| {
                let ask = |cx: &mut EventCx| {
                    cx.open(dialog("Sure?", |_| text("Sure?")));
                };
                line(item("Ask").on_choose(ask))
            }),
        ]);
        scroll(Direction::Column, page).track(scroller)
    }
}

fn tall() -> (TestApp, State<bool>) {
    let at_end = state(false);
    let page = Tall {
        at_end: at_end.clone(),
    };
    (open(page, 200.0, 200.0), at_end)
}

fn below(app: &mut TestApp) -> f32 {
    let button = app.find("button 'Low'").frame();
    app.find("popover").frame().y - button.y - button.height
}

#[test]
fn what_opens_past_the_end_of_the_window_scrolls_nothing() {
    let (mut app, _) = tall();
    app.find("button 'Low'").click();
    assert_eq!(app.find("button 'Low'").frame().y, 130.0);
    assert_eq!(below(&mut app), 4.0);
}

#[test]
fn only_a_menu_scrolls_while_it_is_open() {
    let (mut app, _) = tall();
    app.find("button 'Low'").click();
    app.find("'top'").scroll(0.0, 50.0);
    assert_eq!(app.find("'top'").frame().y, 0.0);
    let first = app.find("menu-item 'Line 0'").frame().y;
    app.find("menu-item 'Line 1'").scroll(0.0, 30.0);
    assert_eq!(app.find("menu-item 'Line 0'").frame().y, first - 30.0);
    app.find("menu-item 'Line 3'").scroll(0.0, 5000.0);
    app.find("menu-item 'Line 28'").scroll(0.0, 50.0);
    assert_eq!(app.find("'top'").frame().y, 0.0);
    app.key("escape");
    app.find("'top'").scroll(0.0, 50.0);
    assert_eq!(app.find("'top'").frame().y, -50.0);
}

#[test]
fn a_drop_down_stays_with_what_a_handle_scrolls() {
    let (mut app, at_end) = tall();
    app.find("button 'Low'").click();
    at_end.set(true);
    app.advance(Duration::ZERO);
    assert!(app.find("button 'Low'").frame().y < 0.0);
    assert_eq!(below(&mut app), 4.0);
}

#[test]
fn a_drop_down_that_closes_scrolls_nothing() {
    let (mut app, _) = tall();
    app.key("tab");
    app.find("'top'").scroll(0.0, 140.0);
    assert_eq!(app.find("button 'Low'").frame().y, -10.0);
    app.key("space");
    assert_eq!(app.count("popover"), 1);
    app.key("escape");
    assert_eq!(app.count("popover"), 0);
    assert!(app.find("button 'Low'").is("focused"));
    assert_eq!(app.find("button 'Low'").frame().y, -10.0);
}

/// Opens something at the end of the page while the focus is far above, and closes it.
fn close_at_the_end(open: impl FnOnce(&mut TestApp), what: &str) {
    let (mut app, _) = tall();
    app.key("tab");
    app.find("'top'").scroll(0.0, 5000.0);
    open(&mut app);
    assert_eq!(app.count(what), 1);
    app.key("escape");
    assert_eq!(app.count(what), 0);
    assert!(app.find("button 'Low'").is("focused"));
    assert_eq!(app.find("'end'").frame().y, 150.0);
}

#[test]
fn a_context_menu_that_closes_scrolls_nothing() {
    close_at_the_end(|app| app.find("'end'").secondary_click(), "popover");
}

#[test]
fn a_dialog_that_closes_scrolls_nothing() {
    let ask = |app: &mut TestApp| {
        app.find("'end'").secondary_click();
        app.find("menu-item 'Ask'").click();
    };
    close_at_the_end(ask, "dialog");
}

#[test]
fn a_hint_shows_where_a_mouse_rests_and_takes_nothing() {
    let (mut app, _) = show();
    app.find("button 'Options'").hover();
    app.advance(Duration::from_millis(300));
    assert_eq!(app.count("tooltip"), 0);
    app.advance(Duration::from_millis(400));
    assert_eq!(app.count("tooltip 'What there is'"), 1);
    assert_eq!(app.count("focused"), 0);
    app.find("button 'Options'").click();
    assert_eq!(app.count("tooltip"), 0);
    assert!(app.find("button 'Options'").is("open"));
    app.key("escape");
    app.advance(Duration::from_secs(1));
    assert_eq!(app.count("tooltip"), 0);
    app.find("'ground'").hover();
    app.find("button 'Options'").hover();
    app.advance(Duration::from_secs(1));
    assert_eq!(app.count("tooltip"), 1);
    app.find("'ground'").hover();
    assert_eq!(app.count("tooltip"), 0);
}

#[test]
fn a_field_is_edited_from_its_menu() {
    let (mut app, values) = show();
    app.find("text-input").secondary_click();
    assert!(app.find("menu-item 'Copy'").is("disabled"));
    app.find("menu-item 'Select All'").click();
    assert!(app.find("text-input").is("focused"));
    app.find("text-input").secondary_click();
    app.find("menu-item 'Copy'").click();
    assert_eq!(app.clipboard().unwrap(), "some words");
    app.set_clipboard("other");
    app.find("text-input").secondary_click();
    app.find("menu-item 'Paste'").click();
    assert_eq!(values.field.get(), "other");

    app.key("home");
    app.key(if cfg!(target_os = "macos") {
        "ctrl-enter"
    } else {
        "menu"
    });
    app.find("menu-item 'Select All'").click();
    app.key("mod-x");
    assert_eq!(values.field.get(), "");
}

#[test]
fn a_long_press_on_a_field_selects_and_opens_its_menu() {
    let (mut app, _) = show();
    app.find("text-input").long_press();
    app.find("menu-item 'Copy'").tap();
    assert_eq!(app.clipboard().unwrap(), "words");
}
