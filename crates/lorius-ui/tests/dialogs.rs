/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

//! Dialogs that handlers show, and what keys do in them.

use lorius_ui::automation::{TestApp, open};
use lorius_ui::*;

fn button(name: &str, press: impl Fn(&mut EventCx) + 'static) -> Box<Flex> {
    row([text(name)]).padding(4.0).on_press(press)
}

type View = dyn Fn(&State<String>, &mut ViewCx) -> Element;

struct Shown {
    log: State<String>,
    view: Box<View>,
}

impl Component for Shown {
    type State = ();

    fn init(&self, _: &mut InitCx) {}

    fn view(&self, _: &(), cx: &mut ViewCx) -> Element {
        (self.view)(&self.log, cx)
    }
}

fn show(
    view: impl Fn(&State<String>, &mut ViewCx) -> Element + 'static,
) -> (TestApp, State<String>) {
    let log = state(String::new());
    let shown = Shown {
        log: log.clone(),
        view: Box::new(view),
    };
    (open(shown, 300.0, 200.0), log)
}

/// Tells `log` what was pressed and closes.
fn telling(name: &'static str, log: &State<String>) -> Box<Flex> {
    let log = log.clone();
    button(name, move |cx| {
        log.set(name.into());
        cx.close_popover();
    })
}

#[test]
fn a_handler_shows_a_dialog_until_it_closes() {
    let (mut app, log) = show(|log, _| {
        let log = log.clone();
        button("Ask", move |cx| {
            let log = log.clone();
            cx.show_dialog(move |cx| {
                let shown = cx.read(&log);
                let typing = log.clone();
                let content = column([
                    text(format!("so far {shown}")),
                    text_input(shown).on_change(move |text, _| typing.set(text.into())),
                    telling("OK", &log),
                ]);
                dialog("Ask", content)
            });
        })
    });
    app.key("tab");
    app.key("enter");
    assert_eq!(app.find("focused").get().role, "text-input");
    app.type_text("hi");
    assert_eq!(app.count("text 'so far hi'"), 1, "it follows what it reads");
    app.find("button 'OK'").click();
    assert_eq!(app.count("dialog"), 0);
    assert_eq!(log.get(), "OK");
    assert_eq!(app.find("focused").name(), "Ask");
    app.find("button 'Ask'").click();
    app.key("escape");
    assert_eq!(app.count("dialog"), 0);
    app.find("button 'Ask'").click();
    assert_eq!(app.count("dialog"), 1, "no press is lost");
}

#[test]
fn enter_presses_what_confirms_and_space_what_has_the_focus() {
    let (mut app, log) = show(|log, _| {
        let log = log.clone();
        button("Ask", move |cx| {
            let log = log.clone();
            cx.show_dialog(move |_| {
                let list = collection(keyed(vec![1, 2], |n| *n), ListLayout::rows(20.0), |n, _| {
                    text(n.to_string())
                });
                let content = column([
                    row([text("Drop")]).drop_down(|_| button("Inside", |cx| cx.close_popover())),
                    list.on_open(|_, _| panic!("opened")).height(40.0),
                    telling("Cancel", &log),
                    telling("Off", &log).confirms().disabled(true),
                    telling("Save", &log).confirms(),
                ]);
                dialog("Ask", content)
            });
        })
    });
    // How often Tab is pressed before the key.
    for (tabs, key, expected) in [
        (0, "enter", "Save"),
        (1, "enter", "Save"),
        (2, "enter", "Save"),
        (3, "enter", "Save"),
        (3, "space", "Cancel"),
        (4, "space", "Save"),
    ] {
        log.set(String::new());
        app.find("button 'Ask'").click();
        for _ in 0..tabs {
            app.key("tab");
        }
        app.key(key);
        assert_eq!(log.get(), expected, "{key} after {tabs}");
        assert_eq!(app.count("dialog"), 0);
    }
    app.find("button 'Ask'").click();
    app.key("tab");
    app.key("space");
    assert_eq!(app.count("popover"), 1);
    app.key("down");
    app.key("enter");
    assert_eq!(app.count("popover"), 0, "Enter is the menu's there");
    assert_eq!(app.count("dialog"), 1);
}

#[test]
fn without_what_confirms_enter_presses_nothing() {
    let (mut app, log) = show(|log, _| {
        let log = log.clone();
        button("Ask", move |cx| {
            let log = log.clone();
            cx.show_dialog(move |_| dialog("Ask", telling("Delete", &log)));
        })
    });
    app.find("button 'Ask'").click();
    app.key("tab");
    app.key("enter");
    assert_eq!(log.get(), "");
    assert_eq!(app.count("dialog"), 1);
}

#[test]
fn on_dismiss_keeps_a_dialog() {
    let (mut app, _) = show(|_, _| {
        button("Ask", |cx| {
            cx.show_dialog(|_| {
                let content = button("Close", |cx| cx.close_popover());
                dialog("Changes", content).on_dismiss(|cx| {
                    cx.show_dialog(|_| dialog("Sure?", button("Yes", |cx| cx.close_popover())));
                })
            });
        })
    });
    app.find("button 'Ask'").click();
    app.key("escape");
    assert_eq!(app.count("dialog"), 2);
    app.find("button 'Yes'").click();
    assert_eq!(app.count("dialog 'Changes'"), 1);
    assert_eq!(app.count("dialog"), 1);
    app.find("button 'Close'").click();
    assert_eq!(app.count("dialog"), 0);
}

#[test]
fn one_dialog_gives_way_to_the_next() {
    let (mut app, _) = show(|_, _| {
        button("Ask", |cx| {
            cx.show_dialog(|_| {
                let next = button("Next", |cx| {
                    cx.close_popover();
                    cx.show_dialog(|_| dialog("Two", button("Done", |cx| cx.close_popover())));
                });
                dialog("One", next)
            });
        })
    });
    app.key("tab");
    app.key("space");
    app.find("button 'Next'").click();
    assert_eq!(app.count("dialog 'One'"), 0);
    assert_eq!(app.count("dialog 'Two'"), 1);
    app.find("button 'Done'").click();
    assert_eq!(app.count("dialog"), 0);
    assert_eq!(app.find("focused").name(), "Ask");
}

#[test]
fn a_menu_shows_a_dialog_over_what_it_was_opened_on() {
    let (mut app, _) = show(|_, _| {
        row([]).label("ground").context_menu(|_| {
            button("Rename", |cx| {
                cx.close_popover();
                cx.show_dialog(|_| dialog("Rename", text_input("")));
            })
        })
    });
    app.find("'ground'").secondary_click();
    app.find("button 'Rename'").click();
    assert_eq!(app.count("popover"), 0);
    assert_eq!(app.count("dialog 'Rename' > text-input focused"), 1);
}

#[test]
fn a_dialog_goes_with_what_showed_it() {
    struct Part(State<String>);
    impl Component for Part {
        type State = ();

        fn init(&self, _: &mut InitCx) {}

        fn view(&self, _: &(), _: &mut ViewCx) -> Element {
            let log = self.0.clone();
            button("Ask", move |cx| {
                let log = log.clone();
                cx.show_dialog(move |_| {
                    let log = log.clone();
                    dialog("Ask", button("Remove", move |_| log.set("gone".into())))
                });
            })
        }
    }
    let (mut app, _) = show(|log, cx| match cx.read(log).as_str() {
        "gone" => text("nothing"),
        _ => component(Part(log.clone())),
    });
    app.find("button 'Ask'").click();
    app.find("button 'Remove'").click();
    assert_eq!(app.count("dialog"), 0);
    assert_eq!(app.count("text 'nothing'"), 1);
}

#[test]
fn a_dialog_is_as_wide_as_it_is_told() {
    let (mut app, _) = show(|_, _| {
        column([
            button("Set", |cx| {
                cx.show_dialog(|_| dialog("Set", text("a")).width(200.0));
            }),
            button("Most", |cx| {
                cx.show_dialog(|_| dialog("Most", text("word ".repeat(40))).max_width(150.0));
            }),
        ])
    });
    app.find("button 'Set'").click();
    assert_eq!(app.find("dialog").frame().width, 200.0);
    app.key("escape");
    app.find("button 'Most'").click();
    let frame = app.find("dialog").frame();
    assert!(frame.width <= 150.0 && frame.height > 40.0, "{frame:?}");
}
