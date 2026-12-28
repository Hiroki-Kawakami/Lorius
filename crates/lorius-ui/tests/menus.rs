/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

//! Menu bars, in the window and outside of it.

use std::rc::Rc;
use std::time::Duration;

use lorius_ui::action::{Find, New, Print, Save};
use lorius_ui::automation::{Operation, TestApp, open};
use lorius_ui::*;

#[derive(Clone)]
struct Values {
    done: State<String>,
    field: State<String>,
}

struct Page(Values);

impl Component for Page {
    type State = ();

    fn init(&self, _: &mut InitCx) {}

    fn view(&self, _: &(), cx: &mut ViewCx) -> Element {
        let values = self.0.clone();
        let outside = cx.window().has_system_menu_bar;
        let bar: Element = if cx.read(&outside) {
            system_menu_bar(menus(&values))
        } else {
            window_menu_bar(menus(&values), title, |items| {
                column([]).children(items.into_iter().map(line))
            })
        };
        let (typed, saved, found) = (
            values.field.clone(),
            values.done.clone(),
            values.done.clone(),
        );
        column([
            bar,
            text_input(cx.read(&values.field))
                .label("name")
                .on_change(move |text, _| typed.set(text.into()))
                .on_action(move |_: &Find, _| found.set("find".into()))
                .size(200.0, 20.0),
            row([text("Go")])
                .label("go")
                .size(60.0, 20.0)
                .on_press(|cx| {
                    cx.open(alert(|_| column([text_input("")])));
                }),
        ])
        .align(Align::Start)
        .on_action(move |_: &Save, _| saved.set("save".into()))
    }
}

fn menus(values: &Values) -> StandardMenus {
    let (paired, scanned) = (values.done.clone(), values.done.clone());
    standard_menus().with(Save).with(Find).with(Print).menu(
        item("Device").access_key('d').submenu([
            item("Pair")
                .access_key('p')
                .on_choose(move |_| paired.set("pair".into())),
            item("More").submenu([item("Scan").on_choose(move |_| scanned.set("scan".into()))]),
        ]),
    )
}

fn title(item: &MenuItem) -> Rc<Flex> {
    row([text(&item.text).access_key(item.access_key)]).size(60.0, 20.0)
}

fn line(item: MenuItem) -> Element {
    if item.separator {
        return row([]).height(4.0);
    }
    let shown = row([text(&item.text).access_key(item.access_key)])
        .role("menu-item")
        .label(item.text.as_str())
        .access_key(item.access_key)
        .disabled(item.disabled)
        .size(140.0, 20.0);
    if item.submenu.is_empty() {
        return shown
            .on_press(move |cx| item.choose(cx))
            .focusable(Focusable::TabAndHover);
    }
    let items = item.submenu;
    shown.submenu(move |_| column([]).children(items.iter().cloned().map(line)))
}

fn show(outside: bool) -> (TestApp, Values) {
    let values = Values {
        done: state(String::new()),
        field: state("some words".into()),
    };
    let mut app = open(Page(values.clone()), 500.0, 400.0);
    app.set_has_system_menu_bar(outside);
    (app, values)
}

fn is_open(app: &mut TestApp, title: &str) -> bool {
    app.find(&format!("menu-item '{title}'")).is("open")
}

#[test]
fn a_press_opens_a_menu_and_the_pointer_goes_on_to_the_next() {
    let (mut app, _) = show(false);
    app.find("menu-item 'File'").click();
    assert!(is_open(&mut app, "File"));
    app.find("menu-item 'Edit'").hover();
    assert!(!is_open(&mut app, "File"));
    assert!(is_open(&mut app, "Edit"));
    assert_eq!(app.count("popover"), 1);
    app.find("menu-item 'Edit'").click();
    assert_eq!(app.count("popover"), 0);
    app.find("menu-item 'File'").hover();
    assert_eq!(app.count("popover"), 0);
}

#[test]
fn items_send_to_what_had_the_focus() {
    let (mut app, values) = show(false);
    app.find("'name'").click();
    app.key("mod-a");
    app.find("menu-item 'Edit'").click();
    app.find("menu-item 'Cut'").click();
    assert_eq!(values.field.get(), "");
    assert_eq!(app.clipboard().as_deref(), Some("some words"));
    assert!(app.find("'name'").is("focused"));

    app.find("menu-item 'Edit'").click();
    app.find("menu-item 'Find…'").click();
    assert_eq!(values.done.get(), "find");

    app.key("shift-tab");
    app.find("menu-item 'Edit'").click();
    assert!(app.find("menu-item 'Find…'").is("disabled"));
}

#[test]
fn what_nothing_handles_is_disabled() {
    let (mut app, values) = show(false);
    app.find("menu-item 'File'").click();
    assert!(app.find("menu-item 'Print…'").is("disabled"));
    app.find("menu-item 'Save'").click();
    assert_eq!(values.done.get(), "save");
    assert_eq!(app.count("popover"), 0);
}

#[test]
fn the_keyboard_goes_through_the_bar_and_back() {
    for key in ["f10", "alt"] {
        let (mut app, values) = show(false);
        app.find("'name'").click();
        app.key(key);
        assert!(app.find("menu-item 'File'").is("focused"));
        assert_eq!(app.count("popover"), 0);
        app.key("right");
        assert!(app.find("menu-item 'Edit'").is("focused"));
        app.key("left");
        app.key("left");
        assert!(app.find("menu-item 'Help'").is("focused"));
        app.key("left");
        app.key("down");
        assert!(is_open(&mut app, "Device"));
        app.key("right");
        assert!(is_open(&mut app, "Help"));
        app.key("left");
        assert!(app.find("menu-item 'Pair'").is("focused"));
        app.key("down");
        app.key("right");
        assert!(app.find("menu-item 'Scan'").is("focused"));
        app.key("left");
        assert_eq!(app.count("popover"), 1);
        app.key("escape");
        assert!(app.find("menu-item 'Device'").is("focused"));
        app.key("escape");
        assert!(app.find("'name'").is("focused"));

        app.key(key);
        app.key("enter");
        assert!(is_open(&mut app, "File"));
        app.key(key);
        assert_eq!(app.count("popover"), 0);
        assert!(app.find("'name'").is("focused"));

        app.key(key);
        app.key(key);
        assert!(app.find("'name'").is("focused"));
        assert_eq!(values.done.get(), "");
    }
}

#[test]
fn access_keys_open_menus_and_choose() {
    let (mut app, values) = show(false);
    app.find("'name'").click();
    app.key("alt-d");
    assert!(is_open(&mut app, "Device"));
    app.key("p");
    assert_eq!(values.done.get(), "pair");
    assert_eq!(app.count("popover"), 0);
    assert!(app.find("'name'").is("focused"));
    app.key("alt-f");
    app.key("alt-s");
    assert_eq!(values.done.get(), "save");
}

#[test]
fn a_bound_key_wins_over_an_access_key() {
    struct Bound(State<bool>);

    impl Component for Bound {
        type State = ();

        fn init(&self, _: &mut InitCx) {}

        fn view(&self, _: &(), _: &mut ViewCx) -> Element {
            let done = self.0.clone();
            let device = item("Device").access_key('d').submenu([item("Pair")]);
            let bar = window_menu_bar([device], title, |items| {
                column([]).children(items.into_iter().map(line))
            });
            column([bar]).on_action(move |_: &New, _| done.set(true))
        }
    }

    let done = state(false);
    let shown = done.clone();
    let mut app = TestApp::start(move |app| {
        app.set_keymap(keymap().bind("alt-d", New, ""));
        app.open(window("Test", Bound(shown)).size(300.0, 200.0));
    });
    app.set_has_system_menu_bar(false);
    app.key("alt-d");
    assert!(done.get());
    assert_eq!(app.count("popover"), 0);
}

#[test]
fn a_dialog_keeps_the_bar_from_the_user() {
    let (mut app, _) = show(false);
    app.find("'go'").click();
    app.key("alt-d");
    app.key("f10");
    assert_eq!(app.count("popover"), 0);
    assert_eq!(app.find("focused").get().role, "text-input");

    let (mut app, _) = show(true);
    app.find("'go'").click();
    assert!(app.find("menu-item 'Save'").is("disabled"));
    assert!(app.find("menu-item 'Pair'").is("disabled"));
}

#[test]
fn items_of_closed_menus_can_be_found_and_chosen() {
    for outside in [true, false] {
        let (mut app, values) = show(outside);
        app.find("'name'").click();
        app.key("mod-a");
        app.find("menu-item 'Copy'").click();
        assert_eq!(app.clipboard().as_deref(), Some("some words"));
        app.find("menu-item 'Scan'").click();
        assert_eq!(values.done.get(), "scan");
        assert_eq!(app.count("popover"), 0);
        let print = Operation::Click {
            target: "menu-item 'Print…'".into(),
            count: 1,
            secondary: false,
            held: String::new(),
        };
        assert!(app.try_run(&print).unwrap_err().contains("disabled"));
    }
}

struct Folded(Values);

impl Component for Folded {
    type State = NodeHandle;

    fn init(&self, cx: &mut InitCx) -> NodeHandle {
        cx.node_handle()
    }

    fn view(&self, search: &NodeHandle, cx: &mut ViewCx) -> Element {
        let (typed, asked) = (self.0.field.clone(), search.clone());
        let button = row([]).label("menu").size(20.0, 20.0);
        let rest = text_input(cx.read(&self.0.field))
            .label("search")
            .track(search)
            .on_change(move |text, _| typed.set(text.into()))
            .size(100.0, 20.0);
        let bar = window_menu_bar(menus(&self.0), title, |items| {
            column([]).children(items.into_iter().map(line))
        });
        column([
            bar.folded(button, rest),
            row([]).label("page").height(100.0),
            row([text("Find")])
                .label("find")
                .size(60.0, 20.0)
                .on_press(|_| {}),
        ])
        .on_action(move |_: &New, _| asked.focus())
    }
}

fn show_folded() -> (TestApp, Values) {
    let values = Values {
        done: state(String::new()),
        field: state("some words".into()),
    };
    let mut app = open(Folded(values.clone()), 500.0, 400.0);
    app.set_has_system_menu_bar(false);
    (app, values)
}

#[test]
fn a_folded_bar_shows_its_titles_while_it_is_used() {
    let (mut app, _) = show_folded();
    app.find("'menu'").click();
    assert!(is_open(&mut app, "File"));
    assert_eq!(app.find("menu-item 'File'").frame().x, 0.0);
    assert_eq!(app.count("'menu'") + app.count("'search'"), 0);
    app.find("menu-item 'Edit'").hover();
    assert!(is_open(&mut app, "Edit"));
    app.key("escape");
    app.key("escape");
    assert_eq!(app.count("popover"), 0);
    assert_eq!(app.count("'menu'") + app.count("'search'"), 2);

    app.find("'menu'").click();
    app.find("'page'").click();
    assert_eq!(app.count("popover"), 0);
    assert_eq!(app.count("'menu'"), 1);

    app.key("f10");
    assert_eq!(app.count("popover") + app.count("'menu'"), 0);
    app.find("'page'").click();
    assert_eq!(app.count("'menu'"), 1);

    app.key("alt-d");
    assert!(is_open(&mut app, "Device"));
    app.key("p");
    assert_eq!(app.count("'menu'"), 1);
}

#[test]
fn what_a_folded_bar_stands_in_for_keeps_the_focus() {
    let (mut app, values) = show_folded();
    app.find("'search'").click();
    app.key("mod-a");
    app.key("f10");
    app.key("right");
    app.key("enter");
    app.find("menu-item 'Cut'").click();
    assert_eq!(values.field.get(), "");
    assert_eq!(app.clipboard().as_deref(), Some("some words"));
    assert!(app.find("'search'").is("focused"));

    app.type_text("ab");
    app.key("left");
    app.type_text("c");
    assert_eq!(values.field.get(), "acb");

    app.key("f10");
    app.key("mod-n");
    assert!(app.find("'search'").is("focused"));

    app.key("shift-tab");
    assert!(app.find("'menu'").is("focused"));
    app.key("enter");
    assert!(is_open(&mut app, "File"));
    app.key("escape");
    app.key("escape");
    assert!(app.find("'menu'").is("focused"));
}

#[test]
fn items_of_a_folded_bar_can_be_found_and_chosen() {
    let (mut app, values) = show_folded();
    app.find("menu-item 'Scan'").click();
    assert_eq!(values.done.get(), "scan");
    let file = Operation::Click {
        target: "menu-item 'File'".into(),
        count: 1,
        secondary: false,
        held: String::new(),
    };
    assert!(app.try_run(&file).unwrap_err().contains("while"));
}

struct OneButton(Values);

impl Component for OneButton {
    type State = ();

    fn init(&self, _: &mut InitCx) {}

    fn view(&self, _: &(), cx: &mut ViewCx) -> Element {
        let typed = self.0.field.clone();
        let bar = window_menu_bar(menus(&self.0), title, |items| {
            column([]).children(items.into_iter().map(line))
        });
        column([
            bar.as_button(row([]).size(20.0, 20.0)),
            text_input(cx.read(&self.0.field))
                .label("name")
                .on_change(move |text, _| typed.set(text.into()))
                .size(200.0, 20.0),
        ])
        .align(Align::Start)
    }
}

#[test]
fn a_bar_as_a_button_has_its_menus_in_one() {
    let values = Values {
        done: state(String::new()),
        field: state("some words".into()),
    };
    let mut app = open(OneButton(values.clone()), 500.0, 400.0);
    app.set_has_system_menu_bar(false);
    app.find("menu-item 'Scan'").click();
    assert_eq!(values.done.get(), "scan");
    assert_eq!(app.count("popover"), 0);

    app.find("'name'").click();
    app.key("mod-a");
    app.find("menu-item 'Menu'").click();
    assert!(is_open(&mut app, "Menu"));
    app.find("popover > menu-item 'Edit'").hover();
    app.advance(Duration::from_secs(1));
    app.find("popover > menu-item 'Cut'").click();
    assert_eq!(values.field.get(), "");
    assert_eq!(app.count("popover"), 0);
    assert!(app.find("'name'").is("focused"));

    app.key("f10");
    assert!(app.find("menu-item 'Menu'").is("focused"));
    app.key("enter");
    app.key("right");
    assert_eq!(app.count("popover"), 2);
    app.key("left");
    assert_eq!(app.count("popover"), 1);
    app.key("d");
    app.key("p");
    assert_eq!(values.done.get(), "pair");
    assert_eq!(app.count("popover"), 0);
}

#[test]
fn outside_the_window_it_takes_no_room() {
    let (mut app, _) = show(true);
    assert_eq!(app.find("'name'").frame().y, 0.0);
    app.key("f10");
    app.key("alt-d");
    assert_eq!(app.count("popover"), 0);
    app.set_has_system_menu_bar(false);
    assert_eq!(app.find("'name'").frame().y, 20.0);
}
