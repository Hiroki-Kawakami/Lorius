/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

//! Panes with lines between them, in a window.

use lorius_gfx::{Color, Rect};
use lorius_ui::automation::{TestApp, open};
use lorius_ui::*;

type Panes = fn(&Sides, &mut ViewCx) -> Vec<Pane>;

#[derive(Clone)]
struct Sides {
    direction: Direction,
    states: State<Vec<PaneState>>,
    panes: Panes,
    typed: State<String>,
    field: State<Option<NodeHandle>>,
}

impl Component for Sides {
    type State = ();

    fn init(&self, cx: &mut InitCx) {
        self.field.set(Some(cx.node_handle()));
    }

    fn view(&self, _: &(), cx: &mut ViewCx) -> Element {
        let states = self.states.clone();
        let line = row([]).label("line").background(Color::rgb(0));
        let panes = (self.panes)(self, cx);
        split(self.direction, cx.read(&self.states), panes)
            .line(1.0, line)
            .on_change(move |to, _| states.set(to.to_vec()))
    }
}

fn boxed(label: &str) -> Element {
    row([]).label(label)
}

/// A side with a field, which closes to a strip.
fn side(sides: &Sides, cx: &mut ViewCx) -> Pane {
    let typed = sides.typed.clone();
    let field = text_input(cx.read(&sides.typed))
        .placeholder("Name")
        .on_change(move |text, _| typed.set(text.into()))
        .track(&cx.read(&sides.field).unwrap());
    let strip = row([]).label("strip").width(30.0);
    pane(column([field.into_element(), component(Counter).into_element()]).label("side"))
        .min(100.0)
        .max(300.0)
        .grow(0.0)
        .shrink(0.0)
        .reset_to(200.0)
        .when_collapsed(strip)
}

struct Counter;

impl Component for Counter {
    type State = State<u32>;

    fn init(&self, _: &mut InitCx) -> State<u32> {
        state(0)
    }

    fn view(&self, count: &State<u32>, cx: &mut ViewCx) -> Element {
        let (value, count) = (cx.read(count), count.clone());
        row([text(value.to_string())])
            .label(&format!("counted {value}"))
            .height(20.0)
            .on_click(move |_, _| count.update(|n| *n += 1))
    }
}

fn show(states: &[f32], panes: Panes) -> (TestApp, Sides) {
    let sides = Sides {
        direction: Direction::Row,
        states: state(states.iter().map(|&size| PaneState::new(size)).collect()),
        panes,
        typed: state(String::new()),
        field: state(None),
    };
    (open(sides.clone(), 601.0, 200.0), sides)
}

fn sizes(sides: &Sides) -> Vec<f32> {
    sides.states.get().iter().map(|state| state.size).collect()
}

fn closed(sides: &Sides) -> Vec<bool> {
    let states = sides.states.get();
    states.iter().map(|state| state.closed).collect()
}

fn close(sides: &Sides, at: usize, closed: bool) {
    sides.states.update(|states| states[at].closed = closed);
}

fn width(app: &mut TestApp, name: &str) -> f32 {
    app.find(&format!("'{name}'")).frame().width
}

fn two(sides: &Sides, cx: &mut ViewCx) -> Vec<Pane> {
    vec![side(sides, cx), pane(boxed("page")).min(150.0)]
}

#[test]
fn a_line_between_panes_is_dragged() {
    let (mut app, sides) = show(&[200.0, 1.0], two);
    assert_eq!(
        app.find("'page'").frame(),
        Rect::new(201.0, 0.0, 400.0, 200.0)
    );
    assert_eq!(
        app.find("'line'").frame(),
        Rect::new(200.0, 0.0, 1.0, 200.0)
    );
    app.find("splitter").hover();
    assert_eq!(app.cursor(), Cursor::ResizeColumn);
    app.find("splitter").drag(50.0, 0.0);
    assert_eq!(sizes(&sides), [250.0, 350.0]);
    assert_eq!(width(&mut app, "side"), 250.0);
    app.find("splitter").drag(90.0, 0.0);
    assert_eq!(sizes(&sides), [300.0, 300.0]);
    app.find("splitter").swipe(-80.0, 0.0);
    assert_eq!(sizes(&sides), [220.0, 380.0]);
    app.find("splitter").double_click();
    assert_eq!(sizes(&sides), [200.0, 400.0]);
}

#[test]
fn a_cancelled_drag_puts_the_panes_back() {
    let (mut app, sides) = show(&[200.0, 1.0], two);
    app.find("splitter").cancelled_swipe(-190.0, 0.0);
    assert_eq!(sizes(&sides), [200.0, 1.0]);
    assert_eq!(closed(&sides), [false, false]);
}

#[test]
fn the_window_changes_what_grows_and_not_the_states() {
    let (mut app, sides) = show(&[200.0, 1.0], two);
    app.resize(301.0, 200.0);
    assert_eq!(width(&mut app, "side"), 150.0);
    assert_eq!(width(&mut app, "page"), 150.0);
    app.resize(801.0, 200.0);
    assert_eq!(width(&mut app, "side"), 200.0);
    assert_eq!(sizes(&sides), [200.0, 1.0]);
}

#[test]
fn a_pane_closes_to_what_stands_for_it_and_opens_again() {
    let (mut app, sides) = show(&[200.0, 1.0], two);
    app.find("'counted 0'").click();
    assert_eq!(app.count("'strip'"), 0);
    app.find("splitter").drag(-190.0, 0.0);
    assert_eq!(closed(&sides), [true, false]);
    assert_eq!(width(&mut app, "strip"), 30.0);
    assert_eq!(width(&mut app, "page"), 570.0);
    assert_eq!(app.count("'side'"), 0, "it does not show");
    let outline = app.outline();
    assert!(outline.find("strip") < outline.find("page"), "{outline}");
    app.find("splitter").drag(100.0, 0.0);
    assert_eq!(closed(&sides), [false, false]);
    assert_eq!(sizes(&sides), [130.0, 470.0]);
    assert_eq!(app.count("'counted 1'"), 1, "its state stayed");
    assert_eq!(app.count("'strip'"), 0);
}

#[test]
fn a_closed_pane_takes_no_input() {
    let (mut app, sides) = show(&[200.0, 1.0], two);
    app.find("text-input").click();
    app.type_text("a");
    assert_eq!(sides.typed.get(), "a");
    close(&sides, 0, true);
    app.key("b");
    app.key("tab");
    app.key("c");
    close(&sides, 0, false);
    app.key("d");
    assert_eq!(sides.typed.get(), "a");
    assert!(!app.find("text-input").is("focused"));
    // The focus can be asked for as it opens.
    close(&sides, 0, true);
    assert_eq!(app.count("text-input"), 0);
    close(&sides, 0, false);
    sides.field.get().unwrap().focus();
    assert!(app.find("text-input").is("focused"));
    assert_eq!(sizes(&sides), [200.0, 1.0]);
}

fn three(sides: &Sides, cx: &mut ViewCx) -> Vec<Pane> {
    let hidden = pane(boxed("info"))
        .min(100.0)
        .grow(0.0)
        .shrink(0.0)
        .when_collapsed(empty());
    vec![side(sides, cx), pane(boxed("page")).min(150.0), hidden]
}

#[test]
fn a_pane_closed_to_nothing_leaves_no_line() {
    let (mut app, sides) = show(&[200.0, 1.0, 120.0], three);
    assert_eq!(app.count("splitter"), 2);
    app.find("splitter '1'").drag(100.0, 0.0);
    assert_eq!(sizes(&sides), [300.0, 179.0, 120.0]);
    app.find("splitter '2'").drag(100.0, 0.0);
    assert_eq!(closed(&sides), [false, false, true]);
    assert_eq!(app.count("splitter"), 1);
    assert_eq!(width(&mut app, "page"), 300.0);
    close(&sides, 2, false);
    assert_eq!(app.count("splitter"), 2);
    assert_eq!(width(&mut app, "info"), 120.0);
}

#[test]
fn a_ratio_holds_among_panes_in_a_column() {
    let sides = Sides {
        direction: Direction::Column,
        states: state(vec![]),
        panes: |_, _| {
            vec![
                pane(boxed("above")).reset_to(1.0),
                pane(boxed("below")).reset_to(3.0),
            ]
        },
        typed: state(String::new()),
        field: state(None),
    };
    let mut app = open(sides.clone(), 100.0, 401.0);
    assert_eq!(app.find("'above'").frame().height, 100.0);
    app.find("splitter").hover();
    assert_eq!(app.cursor(), Cursor::ResizeRow);
    app.find("splitter").drag(0.0, 100.0);
    assert_eq!(sizes(&sides), [200.0, 200.0]);
    app.resize(100.0, 801.0);
    assert_eq!(app.find("'above'").frame().height, 400.0);
    app.find("splitter").double_click();
    assert_eq!(sizes(&sides), [200.0, 600.0]);
}

struct Bare(State<bool>);

impl Component for Bare {
    type State = ();

    fn init(&self, _: &mut InitCx) {}

    fn view(&self, _: &(), cx: &mut ViewCx) -> Element {
        let state = PaneState {
            size: 200.0,
            closed: cx.read(&self.0),
        };
        let page = column([row([]).label("page").grow(1.0)]).safe_area();
        split(
            Direction::Row,
            [state, PaneState::new(1.0)],
            [
                pane(row([]).label("side"))
                    .grow(0.0)
                    .when_collapsed(empty()),
                pane(page),
            ],
        )
    }
}

#[test]
fn the_first_pane_that_shows_reaches_the_edge() {
    let closed = state(false);
    let mut app = open(Bare(closed.clone()), 600.0, 200.0);
    app.set_safe_area(SafeArea {
        hidden: Insets {
            left: 40.0,
            ..Insets::ZERO
        },
        margin: Insets::ZERO,
    });
    assert_eq!(app.find("'page'").frame().x, 200.0);
    assert_eq!(app.count("splitter"), 0, "nothing hears of a change");
    closed.set(true);
    assert_eq!(app.find("'page'").frame().x, 40.0);
}
