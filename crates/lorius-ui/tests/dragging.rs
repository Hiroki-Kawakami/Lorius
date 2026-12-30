/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

//! Data that is dragged and pasted, in a window.

use std::path::Path;
use std::rc::Rc;

use lorius_gfx::{Color, Point};
use lorius_ui::automation::{TestApp, open};
use lorius_ui::*;

type View = dyn Fn(&Logs, &mut ViewCx) -> Element;

#[derive(Clone)]
struct Logs {
    log: State<String>,
    gap: State<Option<usize>>,
}

impl Logs {
    fn add(&self, what: impl Into<String>) {
        let what = what.into();
        self.log.update(|log| {
            log.push_str(&what);
            log.push(' ');
        });
    }

    fn take(&self) -> String {
        let log = self.log.get();
        self.log.set(String::new());
        log.trim_end().into()
    }
}

struct Page {
    logs: Logs,
    view: Rc<View>,
}

impl Component for Page {
    type State = ();

    fn init(&self, _: &mut InitCx) {}

    fn view(&self, _: &(), cx: &mut ViewCx) -> Element {
        (self.view)(&self.logs, cx)
    }
}

fn show(view: impl Fn(&Logs, &mut ViewCx) -> Element + 'static) -> (TestApp, Logs) {
    let logs = Logs {
        log: state(String::new()),
        gap: state(None),
    };
    let page = Page {
        logs: logs.clone(),
        view: Rc::new(view),
    };
    (open(page, 300.0, 300.0), logs)
}

fn boxed(label: &str) -> Rc<Flex> {
    row([])
        .label(label)
        .size(100.0, 40.0)
        .background(Color::rgb(0x808080))
}

/// Logs what is dropped, as a number or as text.
fn takes(logs: &Logs) -> impl Fn(&DataReceived, &DropAt, &mut EventCx) + 'static {
    let logs = logs.clone();
    move |data, at, _| {
        let what = match data.value::<i32>() {
            Some(value) => value.to_string(),
            None => data.text().unwrap_or_default(),
        };
        logs.add(format!("{what}:{:?}", at.effect));
    }
}

#[test]
fn a_value_is_moved_and_its_source_hears_of_it_last() {
    let (mut app, logs) = show(|logs, _| {
        let (made, taken) = (logs.clone(), logs.clone());
        let source = boxed("source")
            .draggable(move |_| {
                made.add("made");
                DataOffer::new().value(7)
            })
            .on_taken(move |_| taken.add("taken"));
        column([source, boxed("target").on_drop(takes(logs))])
    });
    app.find("'source'").drag(0.0, 40.0);
    assert_eq!(logs.take(), "made 7:Move taken");
    app.find("'source'").drag(0.0, 150.0);
    assert_eq!(logs.take(), "made");
    app.find("'source'").click();
    assert_eq!(logs.take(), "");
}

#[test]
fn only_what_is_copyable_is_copied_with_the_key() {
    let (mut app, logs) = show(|logs, _| {
        let source = |name, value| {
            let logs = logs.clone();
            boxed(name)
                .draggable(move |_| DataOffer::new().value(value))
                .on_taken(move |_| logs.add("taken"))
        };
        let target = boxed("target").on_drop(takes(logs));
        column([source("fixed", 1), target, source("copied", 2).copyable()])
    });
    let key = if cfg!(target_os = "macos") {
        "alt"
    } else {
        "ctrl"
    };
    app.find("'fixed'")
        .drag_with(Button::Primary, key, 0.0, 40.0);
    assert_eq!(logs.take(), "1:Move taken");
    app.find("'copied'")
        .drag_with(Button::Primary, key, 0.0, -40.0);
    assert_eq!(logs.take(), "2:Copy");
    app.find("'copied'").drag(0.0, -40.0);
    assert_eq!(logs.take(), "2:Move taken");
}

#[test]
fn what_refuses_leaves_it_to_what_is_around() {
    let (mut app, logs) = show(|logs, _| {
        let picky = boxed("picky")
            .drop_effect(|data, _| {
                if data.has(Format::value::<i32>()) {
                    DropEffect::Refuse
                } else {
                    DropEffect::Link
                }
            })
            .on_drop(takes(logs));
        let outer = logs.clone();
        let around = column([picky])
            .label("around")
            .on_drop(move |_, _, _| outer.add("around"));
        let number = boxed("number").draggable(|_| DataOffer::new().value(1));
        let text = boxed("text").draggable(|_| "words".into());
        column([around, number, text])
    });
    app.find("'number'").drag(0.0, -40.0);
    assert_eq!(logs.take(), "around");
    app.find("'text'").drag(0.0, -80.0);
    assert_eq!(logs.take(), "words:Link");
}

#[test]
fn slots_tell_the_place_and_shown_state_goes_away() {
    let (mut app, logs) = show(|logs, cx| {
        let gap = logs.gap.clone();
        let shown = cx.read(&gap);
        let dropped = logs.clone();
        let items =
            ["a", "b", "c"].map(|name| -> Element { boxed(name).draggable(move |_| name.into()) });
        let list = column(items)
            .drop_slots(Direction::Column)
            .drop_effect(move |_, at| {
                at.show(&gap, at.index);
                at.effect
            })
            .on_drop(move |_, at, _| dropped.add(format!("{:?}>{:?}", at.from, at.index)));
        let outside = boxed("outside").draggable(|_| "new".into());
        column([list, outside, text(format!("gap {shown:?}"))])
    });
    app.find("'a'").drag(0.0, 70.0);
    assert_eq!(logs.take(), "Some(0)>Some(2)");
    app.find("'outside'").drag(0.0, -130.0);
    assert_eq!(logs.take(), "None>Some(0)");
    assert_eq!(logs.gap.get(), None);
    assert_eq!(app.count("'gap None'"), 1);
}

#[test]
fn a_collection_tells_the_place_among_its_items() {
    let (mut app, logs) = show(|logs, _| {
        let logs = logs.clone();
        let list = collection(0..100, ListLayout::rows(20.0), |i: &usize, _| {
            let i = *i;
            row([text(format!("row {i}"))]).draggable(move |_| DataOffer::new().value(i))
        });
        list.on_drop(move |data, at, _| {
            let value = data.value::<usize>().unwrap();
            logs.add(format!("{value}:{:?}>{:?}", at.from, at.index));
        })
        .size(200.0, 200.0)
    });
    app.find("'row 1'").drag(0.0, 63.0);
    assert_eq!(logs.take(), "1:Some(1)>Some(5)");
}

#[test]
fn text_is_dropped_into_a_field() {
    let (mut app, logs) = show(|logs, cx| {
        let value = cx.read(&logs.log);
        let log = logs.log.clone();
        let field = text_input(&value).on_change(move |text, _| log.set(text.into()));
        let tab = boxed("tab").draggable(|_| DataOffer::new().value(3).text("tab three"));
        let number = boxed("number").draggable(|_| DataOffer::new().value(3));
        column([tab, field.label("field").size(200.0, 40.0), number])
    });
    app.find("'tab'").drag(0.0, 40.0);
    assert_eq!(logs.log.get(), "tab three");
    app.find("'number'").drag(0.0, -40.0);
    assert_eq!(logs.log.get(), "tab three");
}

#[test]
fn other_apps_drop_in_the_formats_they_have() {
    let (mut app, logs) = show(|logs, _| {
        let logs = logs.clone();
        let target = boxed("target")
            .drop_effect(|data, at| match data.files() {
                Some(_) => at.effect,
                None => DropEffect::Refuse,
            })
            .on_drop(move |data, at, _| {
                let files = data.files().unwrap();
                let value = data.value::<i32>();
                logs.add(format!("{} {:?} {value:?}", files[0].name(), at.effect));
            });
        column([target])
    });
    let offer = DataOffer::new().value(1).text("words");
    let with_file = offer.clone().files([Path::new("/some/a.txt").into()]);
    assert_eq!(
        app.find("'target'").drop_from_outside(offer),
        DropEffect::Refuse
    );
    assert_eq!(logs.take(), "");
    assert_eq!(
        app.find("'target'").drop_from_outside(with_file),
        DropEffect::Copy
    );
    assert_eq!(logs.take(), "a.txt Copy None");
}

#[test]
fn only_what_others_can_take_is_dragged_out() {
    let (mut app, logs) = show(|logs, _| {
        let source = |name, offer: DataOffer| {
            let logs = logs.clone();
            boxed(name)
                .draggable(move |_| offer.clone())
                .on_taken(move |_| logs.add("taken"))
        };
        let both = DataOffer::new().value(1).text("one");
        column([
            source("value", DataOffer::new().value(1)),
            source("both", both.clone()),
            source("moves", both).moves_out(),
            boxed("target").on_drop(takes(logs)),
        ])
    });
    app.find("'value'").drag(400.0, 0.0);
    assert!(app.take_dragged(DropEffect::Move).is_none());
    assert_eq!(logs.take(), "");
    let private = DataOffer::new().value(1);
    let effect = app.find("'target'").drop_from_outside(private);
    assert_eq!((effect, &*logs.take()), (DropEffect::Refuse, ""));

    app.find("'both'").drag(400.0, 0.0);
    let data = app.take_dragged(DropEffect::Move).unwrap();
    assert_eq!(data.text().as_deref(), Some("one"));
    assert!(data.value::<i32>().is_none());
    assert_eq!(logs.take(), "");

    app.find("'moves'").drag(400.0, 0.0);
    app.take_dragged(DropEffect::Move).unwrap();
    assert_eq!(logs.take(), "taken");

    app.find("'both'").drag(400.0, 0.0);
    assert_eq!(app.find("'target'").drop_dragged(), DropEffect::Move);
    assert_eq!(logs.take(), "1:Move taken");
}

#[test]
fn a_value_goes_to_another_window_and_back_to_its_own() {
    let view = |logs: &Logs, _: &mut ViewCx| -> Element {
        let (dropped, taken) = (logs.clone(), logs.clone());
        let items = [1, 2].map(|value| -> Element {
            let taken = taken.clone();
            boxed(&format!("{value}"))
                .draggable(move |_| DataOffer::new().value(value))
                .on_taken(move |_| taken.add("taken"))
        });
        column(items)
            .label("list")
            .drop_slots(Direction::Column)
            .on_drop(move |data, at, _| {
                let value = data.value::<i32>().unwrap();
                dropped.add(format!("{value}:{:?}>{:?}", at.from, at.index));
            })
    };
    let logs = Logs {
        log: state(String::new()),
        gap: state(None),
    };
    let pages = ["Here", "There"].map(|title| {
        let page = Page {
            logs: logs.clone(),
            view: Rc::new(view),
        };
        window(title, page).size(300.0, 300.0)
    });
    let mut app = TestApp::start(|app| {
        for page in pages {
            app.open(page);
        }
    });
    for (to, said) in [
        ("window 'Here' > '2'", "1:Some(0)>Some(2)"),
        ("window 'There' > '2'", "1:None>Some(2) taken"),
    ] {
        app.find("window 'Here' > '1'").drag(400.0, 0.0);
        assert_eq!(logs.take(), "");
        assert_eq!(app.find(to).drop_dragged(), DropEffect::Move);
        assert_eq!(logs.take(), said);
    }
}

#[test]
fn what_is_pasted_goes_to_the_nearest_that_takes_it() {
    let (mut app, logs) = show(|logs, _| {
        let (inner, outer) = (logs.clone(), logs.clone());
        let numbers = boxed("numbers")
            .focusable(Focusable::Tab)
            .on_action(|_: &action::Copy, cx| cx.copy(DataOffer::new().value(5).text("five")))
            .on_paste([Format::value::<i32>()], move |data, _| {
                inner.add(format!("number {:?}", data.value::<i32>()));
            });
        column([numbers]).on_paste([Format::Text, Format::Html], move |data, cx| {
            let outer = outer.clone();
            outer.add(format!("text {:?}", data.text()));
            data.html(cx, move |html, _| {
                outer.add(format!("html {:?}", html.ok()))
            });
        })
    });
    app.find("'numbers'").click();
    app.key("tab");
    app.key("mod-c");
    assert_eq!(app.clipboard().as_deref(), Some("five"));
    app.key("mod-v");
    assert_eq!(logs.take(), "number Some(5)");
    app.set_clipboard(DataOffer::new().value(5).text("words").html("<b>words</b>"));
    app.key("mod-v");
    assert_eq!(
        logs.take(),
        "text Some(\"words\") html Some(\"<b>words</b>\")"
    );
}

#[test]
fn paste_is_offered_only_for_what_is_taken() {
    let (mut app, _) = show(|logs, _| {
        let logs = logs.clone();
        let target = boxed("target")
            .on_paste([Format::Url], move |data, _| logs.add(data.url().unwrap()))
            .context_menu(|cx| {
                text(if cx.can(action::Paste) {
                    "can"
                } else {
                    "cannot"
                })
            });
        column([target])
    });
    app.set_clipboard("words");
    app.find("'target'").secondary_click();
    assert_eq!(app.count("'cannot'"), 1);
    app.key("escape");
    app.set_clipboard(DataOffer::new().url("https://example.com"));
    app.find("'target'").secondary_click();
    assert_eq!(app.count("'can'"), 1);
}

#[test]
fn the_position_is_told_from_the_corner_of_the_element() {
    let (mut app, logs) = show(|logs, _| {
        let logs = logs.clone();
        let source = boxed("source").draggable(|_| "x".into());
        let target = boxed("target").on_drop(move |_, at, _| {
            let Point { x, y } = at.position;
            logs.add(format!("{x},{y} of {}x{}", at.size.width, at.size.height));
        });
        column([source, target])
    });
    app.find("'source'").drag(10.0, 45.0);
    assert_eq!(logs.take(), "60,25 of 100x40");
}
