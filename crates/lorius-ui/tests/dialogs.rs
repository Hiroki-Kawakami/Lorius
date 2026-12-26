/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

//! Dialogs and alerts: how they open and close, and what keys do in them.

use std::cell::RefCell;
use std::rc::Rc;

use lorius_ui::automation::{Operation, TestApp, open};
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
        cx.close();
    })
}

fn closing(name: &str) -> Box<Flex> {
    button(name, |cx| cx.close())
}

fn is_covered(app: &mut TestApp, target: &str) -> bool {
    let click = Operation::Click {
        target: target.into(),
        secondary: false,
        count: 1,
        held: String::new(),
    };
    app.try_run(&click)
        .is_err_and(|why| why.contains("covered"))
}

#[test]
fn a_handler_opens_a_dialog_until_it_closes() {
    let (mut app, log) = show(|log, _| {
        let log = log.clone();
        button("Ask", move |cx| {
            let log = log.clone();
            cx.open(dialog("Ask", move |cx| {
                let shown = cx.read(&log);
                let typing = log.clone();
                column([
                    text(format!("so far {shown}")),
                    text_input(shown).on_change(move |text, _| typing.set(text.into())),
                    telling("OK", &log),
                ])
            }));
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
            cx.open(alert(move |_| {
                let list = collection(keyed(vec![1, 2], |n| *n), ListLayout::rows(20.0), |n, _| {
                    text(n.to_string())
                });
                column([
                    row([text("Drop")]).drop_down(|_| closing("Inside")),
                    list.on_open(|_, _| panic!("opened")).height(40.0),
                    telling("Cancel", &log),
                    telling("Off", &log).confirms().disabled(true),
                    telling("Save", &log).confirms(),
                ])
            }));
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
        assert_eq!(app.count("alert"), 0);
    }
    app.find("button 'Ask'").click();
    app.key("tab");
    app.key("space");
    assert_eq!(app.count("popover"), 1);
    app.key("down");
    app.key("enter");
    assert_eq!(app.count("popover"), 0, "Enter is the menu's there");
    assert_eq!(app.count("alert"), 1, "only the menu closes");
}

#[test]
fn without_what_confirms_enter_presses_nothing() {
    let (mut app, log) = show(|log, _| {
        let log = log.clone();
        button("Ask", move |cx| {
            let log = log.clone();
            cx.open(alert(move |_| telling("Delete", &log)));
        })
    });
    app.find("button 'Ask'").click();
    app.key("tab");
    app.key("enter");
    assert_eq!(log.get(), "");
    assert_eq!(app.count("alert"), 1);
}

#[test]
fn a_dialog_leaves_the_window_to_the_user() {
    let (mut app, log) = show(|log, cx| {
        let (typed, pressed) = (log.clone(), log.clone());
        column([
            button("Find", |cx| {
                cx.open(dialog("Find", |_| {
                    column([text_input("").into_element(), closing("Done")])
                }));
            }),
            button("Behind", move |_| pressed.set("pressed".into())),
            text_input(cx.read(log))
                .label("page")
                .on_change(move |text, _| typed.set(text.into())),
        ])
    });
    app.find("button 'Find'").click();
    let dialog = "dialog 'Find' > text-input";
    assert!(app.find(dialog).is("focused"));
    app.find("'page'").click();
    app.type_text("x");
    assert_eq!(log.get(), "x");
    app.key("tab");
    assert!(app.find("button 'Find'").is("focused"), "Tab stays outside");
    app.key("escape");
    assert_eq!(app.count("dialog"), 1, "Escape is for the window");
    app.key("tab");
    app.find(dialog).click();
    app.key("tab");
    assert!(app.find("button 'Done'").is("focused"));
    app.key("escape");
    assert_eq!(app.count("dialog"), 0);
    assert!(app.find("button 'Find'").is("focused"));
}

#[test]
fn alerts_and_modal_dialogs_keep_the_window_from_the_user() {
    let (mut app, _) = show(|_, _| {
        column([
            button("Alert", |cx| {
                cx.open(alert(|_| closing("OK")));
            }),
            button("Modal", |cx| {
                cx.open(dialog("Modal", |_| closing("OK").safe_area()).modal());
            }),
            row([]).label("behind").height(10.0).on_press(|_| {}),
        ])
    });
    for opener in ["button 'Alert'", "button 'Modal'"] {
        app.find(opener).click();
        assert!(is_covered(&mut app, "'behind'"), "{opener}");
        app.find("button 'OK'").click();
        assert!(!is_covered(&mut app, "'behind'"), "{opener}");
    }
}

#[test]
fn a_modal_dialog_covers_the_dialogs_there_are() {
    let (mut app, _) = show(|_, _| {
        button("Find", |cx| {
            cx.open(dialog("Find", |_| {
                button("Ask", |cx| {
                    cx.open(alert(|_| closing("OK")));
                })
                .safe_area()
            }));
        })
    });
    app.find("button 'Find'").click();
    app.key("tab");
    app.key("space");
    assert!(is_covered(&mut app, "button 'Ask'"));
    app.key("escape");
    assert_eq!((app.count("alert"), app.count("dialog")), (0, 1));
    assert!(app.find("button 'Ask'").is("focused"));
}

#[test]
fn close_is_for_the_innermost_thing_around_the_handler() {
    let (mut app, _) = show(|_, _| {
        column([
            button("Open", |cx| {
                cx.open(dialog("Tools", |_| {
                    column([
                        row([text("Menu")]).drop_down(|_| closing("Item")),
                        closing("Done"),
                    ])
                    .safe_area()
                }));
            }),
            closing("Leave"),
        ])
    });
    app.find("button 'Open'").click();
    app.find("button 'Menu'").click();
    app.find("button 'Item'").click();
    assert_eq!((app.count("popover"), app.count("dialog")), (0, 1));
    app.find("button 'Done'").click();
    assert_eq!((app.count("dialog"), app.windows()), (0, 1));
    app.find("button 'Open'").click();
    app.find("button 'Leave'").click();
    assert_eq!(app.windows(), 0, "a dialog goes with its window");
}

#[test]
fn handles_close_what_they_name() {
    let opened: Rc<RefCell<Vec<WindowHandle>>> = Rc::default();
    let handles = opened.clone();
    let (mut app, _) = show(move |_, _| {
        let (keeping, handles) = (handles.clone(), handles.clone());
        column([
            button("Open", move |cx| {
                let number = keeping.borrow().len();
                let title = format!("Number {number}");
                let handle = cx.open(dialog(title, |_| text("inside")));
                keeping.borrow_mut().push(handle);
            }),
            button("Close first", move |_| handles.borrow()[0].close()),
            row([text("Menu")]).drop_down(|_| {
                button("Close window", |cx| {
                    let window = cx.window_handle();
                    window.close();
                })
            }),
        ])
    });
    app.find("button 'Open'").click();
    app.find("button 'Open'").click();
    app.find("button 'Close first'").click();
    assert_eq!(app.count("dialog"), 1);
    assert_eq!(app.count("dialog 'Number 1'"), 1);
    app.find("button 'Close first'").click();
    assert_eq!(app.count("dialog"), 1, "it is closed already");
    app.find("button 'Menu'").click();
    app.find("button 'Close window'").click();
    assert_eq!(app.windows(), 0);
    opened.borrow()[1].close();
}

#[test]
fn a_handle_closes_a_dialog_before_it_shows() {
    let (mut app, _) = show(|_, _| {
        button("Open", |cx| {
            cx.open(dialog("Brief", |_| text("inside"))).close();
        })
    });
    app.find("button 'Open'").click();
    assert_eq!(app.count("dialog"), 0);
}

#[test]
fn a_dialog_may_refuse_to_close() {
    let (mut app, log) = show(|log, _| {
        let log = log.clone();
        button("Edit", move |cx| {
            let log = log.clone();
            let changes =
                dialog("Changes", |_| closing("Close")).on_close_request(move |request, cx| {
                    log.set(format!("{request:?}"));
                    cx.open(alert(|_| closing("Stay")));
                    false
                });
            cx.open(changes);
        })
    });
    app.find("button 'Edit'").click();
    app.key("escape");
    assert_eq!(log.get(), "Dialog");
    assert_eq!((app.count("alert"), app.count("dialog")), (1, 1));
    app.find("button 'Stay'").click();
    assert_eq!((app.count("alert"), app.count("dialog")), (0, 1));
    app.find("button 'Close'").click();
    assert_eq!(app.count("dialog"), 0, "a handler is not asked");
}

#[test]
fn one_dialog_gives_way_to_the_next() {
    let (mut app, _) = show(|_, _| {
        button("Ask", |cx| {
            cx.open(dialog("One", |_| {
                button("Next", |cx| {
                    cx.close();
                    cx.open(dialog("Two", |_| closing("Done").safe_area()));
                })
                .safe_area()
            }));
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
fn a_menu_opens_a_dialog_over_what_it_was_opened_on() {
    let (mut app, _) = show(|_, _| {
        row([]).label("ground").context_menu(|_| {
            button("Rename", |cx| {
                cx.close();
                cx.open(dialog("Rename", |_| text_input("")));
            })
        })
    });
    app.find("'ground'").secondary_click();
    app.find("button 'Rename'").click();
    assert_eq!(app.count("popover"), 0);
    assert_eq!(app.count("dialog 'Rename' > text-input focused"), 1);
}

#[test]
fn a_dialog_goes_with_what_opened_it() {
    struct Part(State<String>);
    impl Component for Part {
        type State = ();

        fn init(&self, _: &mut InitCx) {}

        fn view(&self, _: &(), _: &mut ViewCx) -> Element {
            let log = self.0.clone();
            button("Ask", move |cx| {
                let log = log.clone();
                cx.open(alert(move |_| {
                    let log = log.clone();
                    button("Remove", move |_| log.set("gone".into()))
                }));
            })
        }
    }
    let (mut app, _) = show(|log, cx| match cx.read(log).as_str() {
        "gone" => text("nothing"),
        _ => component(Part(log.clone())),
    });
    app.find("button 'Ask'").click();
    app.find("button 'Remove'").click();
    assert_eq!(app.count("alert"), 0);
    assert_eq!(app.count("text 'nothing'"), 1);
}

#[test]
fn a_dialog_is_as_wide_as_it_is_told() {
    let (mut app, _) = show(|_, _| {
        column([
            button("Set", |cx| {
                cx.open(dialog("Set", |_| text("a")).width(200.0));
            }),
            button("Most", |cx| {
                cx.open(alert(|_| text("word ".repeat(40))).max_width(150.0));
            }),
        ])
    });
    app.find("button 'Set'").click();
    assert_eq!(app.find("dialog").frame().width, 200.0);
    app.key("escape");
    app.find("button 'Most'").click();
    let frame = app.find("alert").frame();
    assert!(frame.width <= 150.0 && frame.height > 40.0, "{frame:?}");
}

/// An element with a dialog for as long as `asking` is true, unless `gone`.
#[derive(Clone)]
struct Bound {
    asking: State<bool>,
    editing: State<bool>,
    name: State<String>,
    gone: State<bool>,
    editor: WindowHandle,
}

impl Component for Bound {
    type State = ();

    fn init(&self, _: &mut InitCx) {}

    fn view(&self, _: &(), cx: &mut ViewCx) -> Element {
        if cx.read(&self.gone) {
            return text("nothing");
        }
        let asking = self.asking.clone();
        let name = self.name.clone();
        let edit = dialog(format!("Edit {}", cx.read(&name)), move |_| {
            let name = name.clone();
            column([
                closing("Done"),
                button("Next", move |_| name.set("B".into())),
                component(Counter),
            ])
            .safe_area()
        });
        button("Ask", move |_| asking.set(true))
            .opens(&self.asking, alert(|_| closing("OK")))
            .opens(&self.editing, edit.track(&self.editor))
    }
}

fn bound() -> (TestApp, Bound) {
    let of = Bound {
        asking: state(false),
        editing: state(false),
        name: state("A".into()),
        gone: state(false),
        editor: WindowHandle::new(),
    };
    (open(of.clone(), 300.0, 200.0), of)
}

fn settle(app: &mut TestApp) {
    app.advance(std::time::Duration::ZERO);
}

#[test]
fn a_state_opens_and_closes_a_dialog() {
    let (mut app, Bound { asking, .. }) = bound();
    assert_eq!(app.count("alert"), 0);
    app.find("button 'Ask'").click();
    assert_eq!(app.count("alert"), 1);
    app.find("button 'OK'").click();
    assert_eq!((app.count("alert"), asking.get()), (0, false));
    app.key("tab");
    app.key("space");
    app.key("escape");
    assert_eq!((app.count("alert"), asking.get()), (0, false));
    assert!(app.find("button 'Ask'").is("focused"));
    asking.set(true);
    settle(&mut app);
    assert_eq!(app.count("alert"), 1);
    asking.set(false);
    settle(&mut app);
    assert_eq!(app.count("alert"), 0);
    assert!(app.find("button 'Ask'").is("focused"));
}

#[test]
fn a_title_changes_in_place() {
    let (mut app, of) = bound();
    of.editing.set(true);
    settle(&mut app);
    assert_eq!(app.count("dialog 'Edit A'"), 1);
    app.find("button 'Count 0'").click();
    app.find("button 'Next'").click();
    assert_eq!(app.count("dialog"), 1);
    assert_eq!(app.count("dialog 'Edit B'"), 1);
    assert_eq!(app.count("button 'Count 1'"), 1, "it is the same dialog");
    app.find("button 'Done'").click();
    assert_eq!((app.count("dialog"), of.editing.get()), (0, false));
}

#[test]
fn a_handle_names_the_dialog_of_a_state() {
    let (mut app, of) = bound();
    for _ in 0..2 {
        of.editor.activate();
        of.editor.close();
        settle(&mut app);
        of.editing.set(true);
        settle(&mut app);
        assert_eq!(app.count("dialog"), 1);
        of.editor.close();
        settle(&mut app);
        assert_eq!((app.count("dialog"), of.editing.get()), (0, false));
    }
}

/// Counts how often it was pressed.
struct Counter;

impl Component for Counter {
    type State = State<i32>;

    fn init(&self, _: &mut InitCx) -> State<i32> {
        state(0)
    }

    fn view(&self, count: &State<i32>, cx: &mut ViewCx) -> Element {
        let (shown, count) = (cx.read(count), count.clone());
        button(&format!("Count {shown}"), move |_| {
            count.update(|count| *count += 1)
        })
        .into_element()
    }
}

/// Buttons that open what `handle` names, each as another thing.
fn tracked(handle: &WindowHandle) -> (TestApp, State<String>) {
    let handle = handle.clone();
    show(move |log, _| {
        let of = |name: &'static str, open: fn(&WindowHandle, &State<String>, &mut EventCx)| {
            let (handle, log) = (handle.clone(), log.clone());
            button(name, move |cx| open(&handle, &log, cx))
        };
        let dialogs = row([
            of("First", |handle, log, cx| {
                let log = log.clone();
                cx.open(counting("One").track(handle).on_close_request(move |_, _| {
                    log.set("asked".into());
                    false
                }));
            }),
            of("Second", |handle, _, cx| {
                cx.open(counting("Two").track(handle));
            }),
            of("Anew", |handle, _, cx| {
                cx.open(counting("Three").track(handle).key("anew"));
            }),
        ]);
        let others = row([
            of("Alert", |handle, _, cx| {
                cx.open(alert(|_| closing("OK")).track(handle));
            }),
            of("Window", |handle, _, cx| {
                cx.open(window("Apart", Counter).track(handle));
            }),
            of("Window anew", |handle, _, cx| {
                cx.open(window("Apart", Counter).track(handle).key("anew"));
            }),
        ]);
        column([dialogs, others])
    })
}

fn counting(title: &'static str) -> Dialog {
    dialog(title, move |_| {
        let counter = component(Counter).into_element();
        column([text(title).into_element(), counter]).safe_area()
    })
}

#[test]
fn a_handle_that_is_open_takes_what_is_opened_with_it() {
    let (mut app, log) = tracked(&WindowHandle::new());
    app.find("button 'First'").click();
    let bar = app.find("dialog").frame();
    app.find("button 'Count 0'").click();
    app.find("button 'First'").click();
    assert_eq!(app.count("dialog"), 1);
    app.find("button 'Second'").click();
    assert_eq!((app.count("dialog"), app.count("dialog 'Two'")), (1, 1));
    assert_eq!(app.count("button 'Count 1'"), 1, "the state is kept");
    assert_eq!(app.find("dialog").frame().y, bar.y);
    assert_eq!(log.get(), "", "it was not asked");
    app.find("button 'Anew'").click();
    assert_eq!(app.count("dialog 'Three'"), 1);
    assert_eq!(app.count("button 'Count 0'"), 1, "it starts anew");
    app.find("button 'Count 0'").click();
    app.key("escape");
    assert_eq!(app.count("dialog"), 0, "what asked before is gone");
    app.find("button 'Second'").click();
    assert_eq!(app.count("dialog 'Two'"), 1, "it opens again");
    assert_eq!(app.count("button 'Count 0'"), 1);
}

#[test]
fn a_handle_closes_what_is_of_another_kind() {
    let handle = WindowHandle::new();
    let (mut app, log) = tracked(&handle);
    app.find("button 'First'").click();
    app.find("button 'Alert'").click();
    assert_eq!((app.count("dialog"), app.count("alert")), (0, 1));
    app.find("button 'OK'").click();
    app.find("button 'First'").click();
    app.find("button 'Window'").click();
    assert_eq!((app.count("dialog"), app.windows()), (0, 2));
    app.find("button 'Second'").click();
    assert_eq!((app.count("dialog"), app.windows()), (1, 1));
    assert_eq!(log.get(), "");
    handle.close();
    settle(&mut app);
    assert_eq!((app.count("dialog"), app.windows()), (0, 1));
}

#[test]
fn a_handle_that_names_a_window_shows_in_it() {
    let (mut app, _) = tracked(&WindowHandle::new());
    app.find("button 'Window'").click();
    app.find("button 'Count 0'").click();
    app.find("button 'Window'").click();
    assert_eq!((app.windows(), app.count("button 'Count 1'")), (2, 1));
    app.find("button 'Window anew'").click();
    assert_eq!((app.windows(), app.count("button 'Count 0'")), (2, 1));
}

#[test]
fn dialogs_leave_the_title_bars_of_others_in_sight() {
    let (mut app, _) = show(|_, _| {
        let open = |name: &'static str, height: f32| {
            button(name, move |cx| {
                cx.open(dialog(name, move |_| text(name).size(80.0, height)));
            })
        };
        column([open("One", 60.0), open("Two", 60.0), open("Tall", 9000.0)])
    });
    app.find("button 'One'").click();
    let one = app.find("dialog 'One'").frame();
    app.find("button 'Two'").click();
    let two = app.find("dialog 'Two'").frame();
    let by = (two.x - one.x, two.y - one.y);
    assert!(by.0 > 0.0 && by.0 == by.1, "{by:?}");
    assert_eq!(app.find("dialog 'One'").frame(), one);
    app.find("button 'Tall'").click();
    let tall = app.find("dialog 'Tall'").frame();
    assert_eq!(tall.x, one.x, "there is no room to step aside");
}

#[test]
fn a_dialog_goes_with_the_element_it_is_bound_to() {
    let (mut app, of) = bound();
    of.editing.set(true);
    of.asking.set(true);
    settle(&mut app);
    assert_eq!((app.count("alert"), app.count("dialog")), (1, 1));
    of.gone.set(true);
    settle(&mut app);
    assert_eq!((app.count("alert"), app.count("dialog")), (0, 0));
    assert!(of.asking.get(), "nothing closed it");
}
