/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

//! Selecting items of a collection, and opening them.

use std::rc::Rc;

use lorius_ui::automation::{TestApp, open};
use lorius_ui::*;

#[derive(Clone, PartialEq)]
struct File {
    name: Rc<str>,
}

impl Keyed for File {
    type Key = Rc<str>;

    fn key(&self) -> Rc<str> {
        Rc::clone(&self.name)
    }
}

fn files(names: &str) -> Rc<[File]> {
    let file = |name: &str| File { name: name.into() };
    names.split(' ').map(file).collect()
}

#[derive(Clone)]
struct Files {
    shown: State<Rc<[File]>>,
    chosen: State<Selection<Rc<str>>>,
    log: State<String>,
}

struct List(Files);

impl Component for List {
    type State = NodeHandle;

    fn init(&self, cx: &mut InitCx) -> NodeHandle {
        cx.node_handle()
    }

    fn view(&self, handle: &NodeHandle, cx: &mut ViewCx) -> Element {
        let Files { shown, chosen, log } = self.0.clone();
        let (telling, opened, menu, pressed) = (log.clone(), log.clone(), log.clone(), log);
        let (setting, scrolling) = (chosen.clone(), handle.clone());
        column([
            row([text("To f")])
                .on_press(move |_| scrolling.scroll_to(ScrollTarget::key("f")))
                .height(20.0),
            collection(cx.read(&shown), ListLayout::rows(20.0), move |file, _| {
                let (menu, pressed) = (menu.clone(), pressed.clone());
                row([
                    text(file.name.to_string()).grow(1.0),
                    row([text("x")]).on_press(move |_| pressed.set("pressed".into())),
                ])
                .label(&file.name)
                .role("file")
                .context_menu(move |_| {
                    menu.set("menu".into());
                    row([text("Delete")])
                        .on_press(|cx| cx.close_popover())
                        .focusable(Focusable::TabAndHover)
                })
            })
            .on_select(&cx.read(&chosen), move |next, _| {
                telling.update(|log| log.push('.'));
                setting.set(next);
            })
            .on_open(move |name, _| opened.set(format!("opened {name}")))
            .track(handle)
            .grow(1.0),
        ])
    }
}

fn show(selection: Selection<Rc<str>>) -> (TestApp, Files) {
    let files = Files {
        shown: state(files("a b c d e f")),
        chosen: state(selection),
        log: state(String::new()),
    };
    (open(List(files.clone()), 200.0, 100.0), files)
}

impl Files {
    fn chosen(&self) -> String {
        let mut names: Vec<String> = self.chosen.get().iter().map(|k| k.to_string()).collect();
        names.sort();
        names.join(" ")
    }
}

#[test]
fn clicks_select_as_the_keys_held_say() {
    let (mut app, files) = show(Selection::multiple());
    app.find("file 'b'").click();
    assert_eq!(files.chosen(), "b");
    assert!(app.find("file 'b'").is("selected"));
    assert!(app.find("file 'b'").is("focused"));
    app.find("file 'd'").click_holding("shift");
    assert_eq!(files.chosen(), "b c d");
    app.find("file 'c'").click_holding("mod");
    assert_eq!(files.chosen(), "b d");
    app.find("file 'a'").click_holding("mod");
    assert_eq!(files.chosen(), "a b d");
    app.find("file 'c'").click();
    assert_eq!(files.chosen(), "c");
    app.find("file 'c'").click();
    assert_eq!(files.log.get(), ".....", "told only of changes");
}

#[test]
fn of_one_at_most_keys_held_change_nothing() {
    let (mut app, files) = show(Selection::single());
    app.find("file 'b'").click();
    app.find("file 'd'").click_holding("shift");
    assert_eq!(files.chosen(), "d");
    app.key("shift-up");
    assert_eq!(files.chosen(), "c");
    app.key("mod-a");
    assert_eq!(files.chosen(), "c");
}

#[test]
fn keys_select_what_they_come_to() {
    let (mut app, files) = show(Selection::multiple());
    app.key("tab");
    app.key("tab");
    assert_eq!(app.find("focused").name(), "a");
    assert_eq!(files.chosen(), "");
    app.key("down");
    assert_eq!(files.chosen(), "b");
    app.key("shift-down");
    app.key("shift-down");
    assert_eq!(files.chosen(), "b c d");
    app.key("shift-up");
    assert_eq!(files.chosen(), "b c");
    app.key("end");
    assert_eq!(files.chosen(), "f");
    app.key("pageup");
    assert_eq!(files.chosen(), "c", "four rows show at once");
    app.key("home");
    assert_eq!(files.chosen(), "a");
    app.key("pagedown");
    assert_eq!(files.chosen(), "d");
    app.key("mod-a");
    assert_eq!(files.chosen(), "a b c d e f");
    app.key("enter");
    assert_eq!(files.log.get(), "opened d");
}

#[test]
fn a_double_click_opens() {
    let (mut app, files) = show(Selection::single());
    app.find("file 'b'").double_click();
    assert_eq!(files.log.get(), "opened b");
}

#[test]
fn what_is_in_an_item_is_reached_from_it() {
    let (mut app, files) = show(Selection::single());
    app.find("file 'b'").click();
    app.key("tab");
    app.key("space");
    assert_eq!(files.log.get(), "pressed");
    assert_eq!(files.chosen(), "b");
    app.key("shift-tab");
    assert_eq!(app.find("focused").name(), "b");
    app.key("tab");
    app.key("tab");
    assert_eq!(app.find("focused").name(), "To f");
    app.find("file 'c' > button").click();
    assert_eq!(files.chosen(), "b", "the press is for the button");
}

#[test]
fn the_secondary_button_selects_what_is_not() {
    let (mut app, files) = show(Selection::multiple());
    app.find("file 'a'").click();
    app.find("file 'b'").click_holding("mod");
    app.find("file 'b'").secondary_click();
    assert_eq!(files.chosen(), "a b");
    assert_eq!(files.log.get(), "menu");
    app.key("escape");
    assert_eq!(app.find("focused").name(), "b");
    app.find("file 'c'").secondary_click();
    assert_eq!(files.chosen(), "c");
}

#[test]
fn a_press_beside_the_items_selects_nothing() {
    let (mut app, files) = show(Selection::multiple());
    files.shown.set(self::files("a b"));
    app.find("file 'a'").click();
    app.find("list").click();
    assert_eq!(files.chosen(), "a", "right at the edge of an item");
    files.shown.set(self::files("a"));
    app.find("list").click();
    assert_eq!(files.chosen(), "");
    files.shown.set(self::files("a b"));
    app.key("down");
    assert_eq!(files.chosen(), "b", "the keys go on from there");
}

#[test]
fn fingers_select_as_they_lift() {
    let (mut app, files) = show(Selection::multiple());
    app.find("file 'b'").tap();
    assert_eq!(files.chosen(), "b");
    app.find("file 'c'").swipe(0.0, -30.0);
    assert_eq!(files.chosen(), "b");
    app.find("file 'd'").long_press();
    assert_eq!(files.chosen(), "d");
    app.key("escape");
    files.shown.set(self::files("a b"));
    app.find("list").tap_off(0.0, 30.0);
    assert_eq!(files.chosen(), "");
}

#[test]
fn code_selects_without_moving_anything() {
    let (mut app, files) = show(Selection::multiple());
    files
        .chosen
        .update(|chosen| chosen.set(["b".into(), "e".into()]));
    assert!(app.find("file 'b'").is("selected"));
    assert_eq!(app.count("focused"), 0);
    assert_eq!(files.log.get(), "", "it is told only of what the user does");
    assert_eq!(app.find("file 'a'").frame().y, 20.0);
    app.key("tab");
    app.key("tab");
    assert_eq!(app.find("focused").name(), "e");
    app.key("shift-down");
    assert_eq!(files.chosen(), "e f");
}

#[test]
fn what_is_selected_stays_so_as_items_go_and_move() {
    let (mut app, files) = show(Selection::multiple());
    app.find("file 'b'").click();
    app.find("file 'd'").click_holding("mod");
    files.shown.set(self::files("d c a"));
    assert!(app.find("file 'd'").is("selected"));
    assert_eq!(files.chosen(), "b d");
    app.find("file 'a'").click_holding("mod");
    assert_eq!(files.chosen(), "a b d", "what does not show stays");
    app.find("file 'a'").click();
    assert_eq!(files.chosen(), "a");
}

#[test]
fn a_handle_scrolls_to_a_key() {
    let (mut app, _) = show(Selection::single());
    app.find("button 'To f'").click();
    assert_eq!(app.find("file 'f'").frame().y, 80.0);
}

#[test]
fn items_that_share_a_key_all_show() {
    let (mut app, files) = show(Selection::single());
    files.shown.set(self::files("a a b"));
    assert_eq!(app.count("file 'a'"), 2);
    assert_eq!(app.count("file"), 3);
}
