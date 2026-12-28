/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

//! Text fields of many lines, and text selected outside of fields.

use std::rc::Rc;

use lorius_ui::action::{Confirm, Copy, NewLine, NextTab, SelectAll};
use lorius_ui::automation::{TestApp, open};
use lorius_ui::*;

const LINE: f32 = 18.0;

type View = dyn Fn(&State<String>, &mut ViewCx) -> Element;

/// Shows what `view` returns, with a text of its own.
struct Shown(String, Rc<View>);

impl Component for Shown {
    type State = State<String>;

    fn init(&self, _: &mut InitCx) -> State<String> {
        state(self.0.clone())
    }

    fn view(&self, text: &State<String>, cx: &mut ViewCx) -> Element {
        (self.1)(text, cx)
    }
}

fn show(text: &str, view: impl Fn(&State<String>, &mut ViewCx) -> Element + 'static) -> TestApp {
    open(Shown(text.into(), Rc::new(view)), 300.0, 200.0)
}

/// A field as wide as the window, over a text that says when it was submitted.
fn area(
    text: &str,
    dress: impl Fn(Rc<TextArea>, &State<String>) -> Rc<TextArea> + 'static,
) -> TestApp {
    show(text, move |value, cx| {
        let typed = value.clone();
        let field = text_area(cx.read(value)).on_change(move |text, _| typed.set(text.into()));
        column([dress(field, value)])
    })
}

fn value(app: &mut TestApp) -> String {
    app.find("text-area").value().unwrap()
}

/// Moves as `keys` say, then types a mark where the caret is, and takes it back.
fn caret_after(app: &mut TestApp, keys: &[&str]) -> String {
    for key in keys {
        app.key(key);
    }
    app.type_text("|");
    let marked = value(app);
    app.key("backspace");
    marked
}

#[test]
fn an_area_grows_with_its_lines_up_to_the_most() {
    let mut app = area("", |field, _| {
        field.placeholder("Notes").min_lines(2).max_lines(4)
    });
    let height = |app: &mut TestApp| app.find("text-area 'Notes'").frame().height;
    app.find("text-area").click();
    assert_eq!(height(&mut app), 2.0 * LINE);
    app.type_text("a");
    for (text, lines) in [("b", 2.0), ("c", 3.0), ("d", 4.0), ("e", 4.0)] {
        app.key("enter");
        app.type_text(text);
        assert_eq!(height(&mut app), lines * LINE);
    }
    assert_eq!(value(&mut app), "a\nb\nc\nd\ne");
}

#[test]
fn what_is_typed_stays_in_an_area_that_was_given_another_text() {
    let mut app = area("", |field, value| {
        let sent = value.clone();
        field.on_submit(move |_| sent.set(String::new()))
    });
    app.find("text-area").click();
    app.type_text("one");
    app.key("shift-enter");
    app.type_text("two");
    assert_eq!(value(&mut app), "one\ntwo");
    app.key("mod-enter");
    assert_eq!(value(&mut app), "");
    app.type_text("three");
    assert_eq!(value(&mut app), "three");
}

#[test]
fn keys_decide_what_enter_does() {
    let mut app = TestApp::start(|app| {
        app.set_keymap(keymap().bind("enter", Confirm, "TextArea").bind(
            "shift-enter",
            NewLine,
            "TextArea",
        ));
        let view: Rc<View> = Rc::new(|value, cx| {
            let (typed, sent) = (value.clone(), value.clone());
            text_area(cx.read(value))
                .on_change(move |text, _| typed.set(text.into()))
                .on_submit(move |_| sent.update(|text| text.push('!')))
                .into_element()
        });
        app.open(window("Test", Shown(String::new(), view)));
    });
    app.find("text-area").click();
    app.type_text("a");
    app.key("shift-enter");
    app.type_text("b");
    app.key("enter");
    assert_eq!(value(&mut app), "a\nb!");
}

#[test]
fn enter_while_composing_only_settles() {
    let mut app = area("", |field, _| field);
    app.find("text-area").click();
    app.compose("にほん");
    assert_eq!(value(&mut app), "にほん");
    app.type_text("日本");
    app.key("enter");
    app.compose("ご");
    app.find("text-area").click();
    assert!(value(&mut app).contains('ご'));
}

#[test]
fn line_breaks_become_those_of_the_field() {
    let mut app = area("", |field, _| field);
    app.find("text-area").click();
    app.set_clipboard("one\r\ntwo\rthree\n");
    app.key("mod-v");
    assert_eq!(value(&mut app), "one\ntwo\nthree\n");
}

#[test]
fn the_caret_moves_by_lines_and_goes_back_across() {
    let mut app = area("first line\nab\nthird line", |field, _| field);
    app.find("text-area").click();
    let after = |app: &mut TestApp, keys: &[&str]| {
        app.key("mod-a");
        app.key("left");
        for _ in 0..7 {
            app.key("right");
        }
        caret_after(app, keys)
    };
    assert_eq!(after(&mut app, &["down"]), "first line\nab|\nthird line");
    // The mark that was typed has the caret start anew.
    app.key("mod-a");
    app.key("left");
    for _ in 0..7 {
        app.key("right");
    }
    app.key("down");
    app.key("down");
    let through = caret_after(&mut app, &[]);
    let at = through.find('|').unwrap() - "first line\nab\n".len();
    assert!((5..=9).contains(&at), "{through}");
    assert_eq!(after(&mut app, &["home"]), "|first line\nab\nthird line");
    assert_eq!(
        after(&mut app, &["down", "down", "end"]),
        "first line\nab\nthird line|"
    );
    assert_eq!(after(&mut app, &["up"]), "|first line\nab\nthird line");
}

#[test]
fn the_ends_of_a_broken_line_are_its_own() {
    let text = "word ".repeat(30);
    let mut app = area(&text, |field, _| field);
    app.find("text-area").click();
    app.key("mod-a");
    app.key("left");
    app.key("end");
    app.key("shift-home");
    let line = app.selected_text();
    assert!(line.len() > 20 && line.len() < 100, "{line:?}");
    // Up from the second line is in the first, not at its start.
    app.key("end");
    app.key("down");
    app.key("end");
    app.key("up");
    app.key("shift-home");
    // The space the line breaks at may lack room.
    assert_eq!(app.selected_text().trim_end(), line.trim_end());
}

#[test]
fn presses_select_words_and_paragraphs_and_drags_go_over_lines() {
    let mut app = area("one two\nthree four", |field, _| field.height(100.0));
    let from = |row: f32| (-150.0, -50.0 + LINE * (row + 0.5));
    app.find("text-area").drag_off(from(1.0), (0.0, 0.0));
    app.key("shift-end");
    assert_eq!(app.selected_text(), "three four");
    app.find("text-area").drag_off(from(0.0), (10.0, LINE));
    assert!(app.selected_text().starts_with("one two\nt"));
    app.find("text-area").double_click();
    assert_eq!(app.selected_text(), "four");
}

#[test]
fn the_wheel_and_the_caret_scroll_an_area() {
    let lines: Vec<String> = (0..30).map(|n| format!("line {n}")).collect();
    let mut app = area(&lines.join("\n"), |field, _| field.max_lines(5));
    let first_shown = |app: &mut TestApp| {
        app.find("text-area")
            .drag_off((-150.0, -2.0 * LINE), (0.0, 0.0));
        app.key("shift-end");
        app.selected_text()
    };
    assert_eq!(first_shown(&mut app), "line 0");
    app.find("text-area").scroll(0.0, 10.0 * LINE);
    assert_eq!(first_shown(&mut app), "line 10");
    app.find("text-area").swipe(0.0, -3.5 * LINE);
    let slid = first_shown(&mut app);
    assert!(["line 12", "line 13"].contains(&slid.as_str()), "{slid}");
    app.key("mod-a");
    app.key("right");
    app.type_text("!");
    assert_eq!(first_shown(&mut app), "line 25");
}

#[test]
fn what_is_around_an_area_shows_the_line_of_its_caret() {
    let lines: Vec<String> = (0..40).map(|n| format!("line {n}")).collect();
    let mut app = show(&lines.join("\n"), |value, cx| {
        let typed = value.clone();
        scroll(
            Direction::Column,
            column([text_area(cx.read(value)).on_change(move |text, _| typed.set(text.into()))]),
        )
    });
    let top = |app: &mut TestApp| app.find("text-area").frame().y;
    app.find("text-area").drag_off((-150.0, -90.0), (0.0, 0.0));
    app.key("mod-a");
    app.key("right");
    assert_eq!(top(&mut app), 200.0 - 40.0 * LINE);
    app.key("mod-a");
    app.key("left");
    assert_eq!(top(&mut app), 0.0);
}

#[test]
fn mod_enter_in_a_dialog_presses_what_confirms() {
    let mut app = show("", |value, cx| {
        let saved = value.clone();
        let edit = row([text("Edit")]).role("button").on_press(move |cx| {
            let saved = saved.clone();
            cx.open(dialog("Notes", move |_| {
                let saved = saved.clone();
                let save = row([text("Save")]).role("button").on_press(move |cx| {
                    saved.set("saved".into());
                    cx.close();
                });
                column([text_area("").into_element(), save.confirms().into_element()])
            }));
        });
        column([text(cx.read(value)).into_element(), edit.into_element()])
    });
    app.find("button 'Edit'").click();
    app.find("text-area").click();
    app.key("enter");
    assert_eq!(app.count("dialog"), 1);
    app.key("mod-enter");
    assert_eq!(app.count("dialog"), 0);
    assert_eq!(app.count("text 'saved'"), 1);
}

/// Texts to select around some that are not.
fn texts() -> TestApp {
    show("field", |value, cx| {
        let typed = value.clone();
        column([
            text("Title").selectable().into_element(),
            text("aside").into_element(),
            row([text("Name").width(100.0), text("Sensor").width(100.0)])
                .selectable()
                .into_element(),
            row([text("Press")])
                .selectable()
                .role("button")
                .on_press(|_| {})
                .into_element(),
            text("one two three four five")
                .max_lines(1)
                .width(60.0)
                .selectable()
                .align_self(Align::Start)
                .into_element(),
            text_input(cx.read(value))
                .on_change(move |text, _| typed.set(text.into()))
                .into_element(),
        ])
    })
}

const ALL: &str = "Title\nName\tSensor\none two three four five";

#[test]
fn all_that_can_be_selected_is_copied_as_it_is_laid_out() {
    let mut app = texts();
    app.key("mod-a");
    assert_eq!(app.selected_text(), ALL);
    app.key("mod-c");
    assert_eq!(app.clipboard().unwrap(), ALL);
    app.find("button 'Press'").click();
    assert_eq!(app.selected_text(), "");
}

/// A text of the app's own, of which the first word is bold.
struct Titled(String);

impl TextContent for Titled {
    fn as_str(&self) -> &str {
        &self.0
    }

    fn spans(&self) -> &[TextSpan] {
        const BOLD: &[TextSpan] = &[TextSpan {
            range: 0..5,
            style: SpanStyle {
                foreground: None,
                background: None,
                weight: Some(700),
                family: None,
                underline: false,
                strikethrough: false,
            },
        }];
        BOLD
    }
}

#[test]
fn a_text_of_many_parts_is_one() {
    let mut app = show("", |_, _| {
        let parts = [span("Delete ma"), span("in").weight(600), span(".rs?")];
        column([
            text(rich_text(parts)).selectable(),
            text(Titled("Title of it".into())).selectable(),
        ])
        .align(Align::Start)
    });
    assert_eq!(app.count("text 'Delete main.rs?'"), 1);
    app.key("mod-a");
    app.key("mod-c");
    assert_eq!(app.clipboard().unwrap(), "Delete main.rs?\nTitle of it");
    app.find("text 'Delete main.rs?'").double_click();
    assert_eq!(app.selected_text(), "main");
}

#[test]
fn a_field_takes_the_keys_first_and_the_selection_away() {
    let mut app = texts();
    app.key("mod-a");
    app.find("text-input").click();
    assert_eq!(app.selected_text(), "");
    app.key("mod-a");
    assert_eq!(app.selected_text(), "field");
    app.find("text 'Title'").double_click();
    assert!(!app.find("text-input").is("focused"));
    assert_eq!(app.selected_text(), "Title");
}

#[test]
fn drags_go_from_one_text_to_another() {
    let mut app = texts();
    app.find("text 'Title'")
        .drag_off((-150.0, 0.0), (120.0, 2.0 * LINE));
    assert!(app.selected_text().starts_with("Title\nName\tS"));
    app.find("text 'aside'").drag(0.0, 2.0 * LINE);
    assert_eq!(app.selected_text(), "");
    // A press alone selects nothing, but has the next one go on from it.
    app.find("text 'Name'").drag_off((-50.0, 0.0), (0.0, 0.0));
    assert_eq!(app.selected_text(), "");
    app.find("text 'Sensor'").click_holding("shift");
    assert_eq!(app.selected_text(), "Name\tSensor");
}

#[test]
fn a_long_press_selects_a_word_and_handles_go_to_other_texts() {
    let mut app = texts();
    let title = app.find("text 'Title'").frame();
    app.find("text 'Name'").long_press();
    assert_eq!(app.selected_text(), "Name");
    // The handle below the start of the word.
    app.find("text 'Name'")
        .swipe_off((-50.0, 14.0), (0.0, -2.0 * LINE - 2.0));
    assert_eq!(app.selected_text(), "Title\nName");
    assert_eq!(app.find("text 'Title'").frame(), title);
    app.find("text 'aside'").tap();
    assert_eq!(app.selected_text(), "");
}

#[test]
fn a_selection_goes_when_its_text_changes() {
    let mut app = show("before", |value, cx| {
        let changing = value.clone();
        column([
            text(cx.read(value)).selectable().into_element(),
            text("other").selectable().into_element(),
            row([])
                .label("change")
                .on_action(move |_: &NextTab, _| changing.set("after".into()))
                .focusable(Focusable::Tab)
                .into_element(),
        ])
    });
    app.key("tab");
    app.key("mod-a");
    assert_eq!(app.selected_text(), "before\nother");
    app.key("ctrl-tab");
    assert_eq!(app.count("text 'after'"), 1);
    assert_eq!(app.selected_text(), "");
}

#[test]
fn menus_copy_text_and_keep_it_selected() {
    let mut app = show("", |_, _| {
        let copied = column([text("one two")]).selectable().width(60.0);
        let shown = copied.align_self(Align::Start).context_menu(|cx| {
            let copy = item("Copy").disabled(!cx.can(Copy)).sends(Copy);
            let all = item("Select All").disabled(!cx.can(SelectAll));
            column([]).children([copy, all.sends(SelectAll)].map(|item| {
                row([text(&item.text)])
                    .role("menu-item")
                    .disabled(item.disabled)
                    .size(100.0, 20.0)
                    .on_press(move |cx| item.choose(cx))
            }))
        });
        column([shown])
    });
    app.find("'one two'").secondary_click();
    assert!(app.find("menu-item 'Copy'").is("disabled"));
    app.find("menu-item 'Select All'").click();
    assert_eq!(app.selected_text(), "one two");
    app.find("'one two'").secondary_click();
    app.find("menu-item 'Copy'").click();
    assert_eq!(app.clipboard().unwrap(), "one two");
    assert_eq!(app.selected_text(), "one two");
    // Away from what is selected.
    app.find("'one two'").drag_off((-30.0, 0.0), (8.0, 0.0));
    assert_eq!(app.selected_text(), "o");
    app.find("'one two'").secondary_click();
    assert_eq!(app.selected_text(), "");
}

#[test]
fn what_is_composed_is_kept_when_the_focus_goes() {
    let mut app = show("", |value, cx| {
        let typed = value.clone();
        column([
            text_area(cx.read(value))
                .on_change(move |text, _| typed.set(text.into()))
                .into_element(),
            text(format!("so far {}", cx.read(value))).into_element(),
        ])
    });
    app.find("text-area").click();
    app.compose("ab");
    app.key("tab");
    app.find("text").click();
    assert_eq!(app.count("text 'so far ab'"), 1);
}

#[test]
fn handles_go_over_the_lines_of_an_area() {
    let mut app = area("one\ntwo\nthree", |field, _| {
        field.width(40.0).align_self(Align::Start)
    });
    app.find("text-area").long_press();
    assert_eq!(app.selected_text(), "two");
    app.find("text-area").swipe_off((4.0, 14.0), (0.0, LINE));
    let selected = app.selected_text();
    assert!(selected.starts_with("two\nt"), "{selected:?}");
}

#[test]
fn what_is_selected_in_an_item_stays_in_it() {
    struct Line(u32);
    impl Keyed for Line {
        type Key = u32;
        fn key(&self) -> u32 {
            self.0
        }
    }
    let mut app = show("", |_, _| {
        let lines: Rc<[Line]> = (1..=3).map(Line).collect();
        column([
            text("above").selectable().into_element(),
            collection(lines, ListLayout::rows(20.0), |line, _| {
                row([text(format!("item {}", line.0)), text("more")])
                    .gap(10.0)
                    .selectable()
            })
            .height(100.0)
            .into_element(),
        ])
    });
    app.key("mod-a");
    assert_eq!(app.selected_text(), "above");
    app.find("text 'item 2'")
        .drag_off((-15.0, 0.0), (0.0, 60.0));
    assert!(app.selected_text().ends_with("m 2"));
    app.key("mod-a");
    assert_eq!(app.selected_text(), "item 2\tmore");
}
