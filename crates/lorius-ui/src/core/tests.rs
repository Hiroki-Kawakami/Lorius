/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

//! Layout, state and the safe area, with text of a fixed width.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;

use lorius_gfx::{Color, Point, Rect, Size};

use crate::core::tree::Tree;
use crate::text::FixedShaper;
use crate::*;

/// Shows what `view` returns, reading `state`.
struct Shown<F> {
    state: State<i32>,
    view: F,
}

impl<F: Fn(i32, &mut ViewCx) -> Element + 'static> Component for Shown<F> {
    type State = ();

    fn init(&self, _: &mut InitCx) {}

    fn view(&self, _: &(), cx: &mut ViewCx) -> Element {
        let value = cx.read(&self.state);
        (self.view)(value, cx)
    }
}

struct Test {
    tree: Tree,
    state: State<i32>,
}

impl Test {
    fn new(width: f32, height: f32, view: impl Fn(i32, &mut ViewCx) -> Element + 'static) -> Self {
        let state = state(0);
        let mut tree = Tree::new();
        tree.metrics.size = Size { width, height };
        let shown = Shown {
            state: state.clone(),
            view,
        };
        tree.show(Rc::new(shown), None);
        let mut test = Self { tree, state };
        test.settle();
        test
    }

    fn settle(&mut self) {
        self.tree.rebuild_dirty();
        self.tree.lay_out(&mut FixedShaper);
    }

    fn set(&mut self, value: i32) {
        self.state.set(value);
        self.settle();
    }

    fn cover(&mut self, area: SafeArea) {
        self.tree.metrics.safe_area = area;
        self.settle();
    }

    /// Of the element labeled `label`.
    fn frame(&self, label: &str) -> Rect {
        self.node(label).frame
    }

    fn node(&self, label: &str) -> &crate::core::tree::Node {
        let mut nodes = self.tree.nodes.iter().flatten();
        let found = nodes.find(|node| node.label.as_deref() == Some(label));
        found.unwrap_or_else(|| panic!("no {label}"))
    }
}

/// Text 5 points a character wide and 12 high.
fn words(text: &str) -> Rc<Text> {
    crate::text(text).label(text).text_style(TextStyle {
        size: 10.0,
        line_height: 12.0,
        ..TextStyle::default()
    })
}

fn boxed(label: &str, width: f32, height: f32) -> Rc<Flex> {
    row([]).label(label).size(width, height)
}

#[test]
fn room_left_goes_to_those_that_grow() {
    let test = Test::new(100.0, 20.0, |_, _| {
        row([
            boxed("a", 10.0, 10.0),
            row([]).label("b").grow(1.0),
            row([]).label("c").grow(3.0),
        ])
        .gap(5.0)
        .padding(5.0)
    });
    assert_eq!(test.frame("a"), Rect::new(5.0, 5.0, 10.0, 10.0));
    assert_eq!(test.frame("b"), Rect::new(20.0, 5.0, 17.5, 10.0));
    assert_eq!(test.frame("c"), Rect::new(42.5, 5.0, 52.5, 10.0));
}

#[test]
fn what_grows_stays_within_its_limits() {
    let test = Test::new(200.0, 20.0, |_, _| {
        row([
            row([]).label("a").grow(1.0).max_width(30.0),
            row([]).label("b").grow(1.0),
            row([]).label("c").basis(0.0).grow(1.0).min_width(100.0),
        ])
    });
    let across = |label: &str| (test.frame(label).x, test.frame(label).width);
    assert_eq!(across("a"), (0.0, 30.0));
    assert_eq!(across("b"), (30.0, 70.0));
    assert_eq!(across("c"), (100.0, 100.0));

    let test = Test::new(20.0, 100.0, |_, _| {
        let limited = row([]).label("limited").grow(1.0).max_height(30.0);
        column([limited]).justify(Justify::End)
    });
    assert_eq!(test.frame("limited"), Rect::new(0.0, 70.0, 20.0, 30.0));
}

/// Text beside a box 20 wide, with the room that is left.
fn beside_a_box() -> Rc<Flex> {
    let text = words("one two three").basis(0.0).grow(1.0);
    row([boxed("box", 20.0, 5.0), text]).label("line")
}

#[test]
fn a_row_is_as_high_as_what_grew_in_it() {
    let heights = |make: fn() -> Element| {
        [100.0, 65.0].map(|width| {
            let test = Test::new(width, 100.0, move |_, _| make());
            assert_eq!(test.frame("after").y, test.frame("line").height);
            test.frame("line").height
        })
    };
    let direct = || column([beside_a_box(), words("after")]).into_element();
    assert_eq!(heights(direct), [12.0, 24.0]);
    let nested = || {
        let inside = column([row([column([beside_a_box()]).grow(1.0)])]);
        column([inside, words("after")]).into_element()
    };
    assert_eq!(heights(nested), [12.0, 24.0]);
    let scrolled = || {
        let content = column([beside_a_box(), words("after")]);
        scroll(Direction::Column, content).into_element()
    };
    assert_eq!(heights(scrolled), [12.0, 24.0]);
}

#[test]
fn a_row_in_what_is_as_wide_as_it_wants_is_measured_at_that_width() {
    let sized = |width: f32| {
        let wide = boxed("wide", width, 5.0);
        column([wide.into_element(), beside_a_box().into_element()]).label("whole")
    };
    for (width, height) in [(90.0, 12.0), (65.0, 24.0)] {
        let test = Test::new(300.0, 100.0, move |_, _| {
            column([sized(width), column([]).label("after")]).align(Align::Start)
        });
        assert_eq!(test.frame("line").width, width);
        assert_eq!(test.frame("line").height, height);
        assert_eq!(test.frame("after").y, 5.0 + height);

        let test = Test::new(300.0, 100.0, move |_, _| {
            row([sized(width).absolute(Edges {
                left: Some(0.0),
                top: Some(0.0),
                ..Edges::default()
            })])
        });
        assert_eq!(test.frame("whole").height, 5.0 + height);

        let test = Test::new(300.0, 100.0, move |_, _| {
            row([popover_at(Default::default(), sized(width))])
        });
        assert_eq!(test.frame("whole").height, 5.0 + height);
    }
}

#[test]
fn children_align_and_justify() {
    let test = Test::new(100.0, 40.0, |_, _| {
        row([
            boxed("a", 10.0, 10.0),
            boxed("b", 10.0, 20.0).align_self(Align::End),
        ])
        .align(Align::Center)
        .justify(Justify::SpaceBetween)
    });
    assert_eq!(test.frame("a"), Rect::new(0.0, 15.0, 10.0, 10.0));
    assert_eq!(test.frame("b"), Rect::new(90.0, 20.0, 10.0, 20.0));
}

#[test]
fn text_wraps_where_it_lacks_room_and_pushes_what_follows() {
    let test = Test::new(45.0, 100.0, |_, _| {
        column([words("one two three"), words("four")])
    });
    assert_eq!(test.frame("one two three").height, 24.0);
    assert_eq!(test.frame("four").y, 24.0);
    let test = Test::new(60.0, 100.0, |_, _| {
        row([words("one two three"), boxed("end", 20.0, 10.0)]).align(Align::Start)
    });
    assert_eq!(test.frame("one two three"), Rect::new(0.0, 0.0, 40.0, 24.0));
    assert_eq!(test.frame("end").x, 40.0);
}

#[test]
fn absolute_children_and_ratios() {
    let test = Test::new(100.0, 60.0, |_, _| {
        column([
            row([]).label("wide").aspect_ratio(2.0),
            boxed("corner", 10.0, 10.0).absolute(Edges {
                right: Some(2.0),
                bottom: Some(3.0),
                ..Edges::default()
            }),
        ])
        .align(Align::Center)
    });
    assert_eq!(test.frame("corner"), Rect::new(88.0, 47.0, 10.0, 10.0));
    let wide = test.frame("wide");
    assert_eq!(wide.width, wide.height * 2.0);
}

#[test]
fn empty_and_popovers_take_no_gap() {
    let test = Test::new(100.0, 20.0, |_, _| {
        row([
            boxed("a", 10.0, 10.0),
            empty(),
            popover_at(Default::default(), boxed("over", 5.0, 5.0)),
            boxed("b", 10.0, 10.0),
        ])
        .gap(4.0)
    });
    assert_eq!(test.frame("b").x, 14.0);
}

/// Text 10 points a character wide and 24 high.
fn large(text: &str) -> Rc<Text> {
    crate::text(text).label(text).text_style(TextStyle {
        size: 20.0,
        line_height: 24.0,
        ..TextStyle::default()
    })
}

#[test]
fn a_stack_is_as_large_as_the_largest_in_it() {
    let test = Test::new(200.0, 100.0, |_, _| {
        let layers = stack([
            boxed("wide", 80.0, 10.0),
            row([]).label("whole"),
            boxed("corner", 10.0, 30.0).align_self_xy(Align::End, Align::Start),
            words("ab").align_self(Align::Center),
            boxed("over", 90.0, 90.0).absolute(Edges::default()),
        ]);
        column([layers.label("stack").padding(5.0)]).align(Align::Start)
    });
    assert_eq!(test.frame("stack"), Rect::new(0.0, 0.0, 90.0, 40.0));
    assert_eq!(test.frame("wide"), Rect::new(5.0, 5.0, 80.0, 10.0));
    assert_eq!(test.frame("whole"), Rect::new(5.0, 5.0, 80.0, 30.0));
    assert_eq!(test.frame("corner"), Rect::new(75.0, 5.0, 10.0, 30.0));
    assert_eq!(test.frame("ab"), Rect::new(40.0, 14.0, 10.0, 12.0));
    assert_eq!(test.frame("over").width, 90.0);
}

#[test]
fn a_stack_is_measured_at_the_width_it_gets() {
    for (width, height) in [(100.0, 12.0), (65.0, 24.0)] {
        let test = Test::new(width, 100.0, |_, _| {
            column([stack([beside_a_box()]).label("stack"), words("after")])
        });
        assert_eq!(test.frame("stack").height, height);
        assert_eq!(test.frame("line").height, height);
        assert_eq!(test.frame("after").y, height);
    }
}

#[test]
fn a_stack_hands_its_edges_to_those_that_fill_it() {
    let mut test = Test::new(100.0, 100.0, |_, _| {
        stack([
            row([]).label("whole").safe_area(),
            boxed("middle", 10.0, 10.0)
                .align_self(Align::Center)
                .safe_area(),
        ])
    });
    test.cover(SafeArea {
        hidden: Insets::all(3.0),
        margin: Insets::ZERO,
    });
    assert_eq!(test.node("whole").padding, Insets::all(3.0));
    assert_eq!(test.node("middle").padding, Insets::ZERO);
}

#[test]
fn what_wraps_goes_on_in_another_line() {
    let test = Test::new(100.0, 100.0, |_, _| {
        let tags = row([
            boxed("a", 40.0, 10.0),
            boxed("b", 40.0, 20.0),
            boxed("c", 30.0, 10.0),
            row([]).label("d").grow(1.0),
        ]);
        column([
            tags.wrap().gap_xy(5.0, 3.0).align(Align::End).label("tags"),
            row([]).label("after"),
        ])
    });
    assert_eq!(test.frame("tags").height, 33.0);
    assert_eq!(test.frame("a"), Rect::new(0.0, 10.0, 40.0, 10.0));
    assert_eq!(test.frame("b"), Rect::new(45.0, 0.0, 40.0, 20.0));
    assert_eq!(test.frame("c"), Rect::new(0.0, 23.0, 30.0, 10.0));
    assert_eq!(test.frame("d"), Rect::new(35.0, 33.0, 65.0, 0.0));
    assert_eq!(test.frame("after").y, 33.0);
}

#[test]
fn what_wraps_shrinks_in_a_row_and_fits_what_it_was_measured_at() {
    let tags = || {
        let tags = (0..4).map(|i| boxed(&format!("tag {i}"), 20.1, 10.0));
        row([]).children(tags).wrap().gap(0.7).label("tags")
    };
    let test = Test::new(100.0, 100.0, move |_, _| {
        row([tags(), boxed("end", 50.0, 10.0)]).align(Align::Start)
    });
    assert_eq!(test.frame("tags").height, 20.7);
    assert_eq!(test.frame("tag 2").x, 0.0);
    assert_eq!(test.frame("end").x, 50.0);
    let test = Test::new(200.0, 100.0, move |_, _| {
        column([tags()]).padding(0.3).align(Align::Center)
    });
    assert_eq!(test.frame("tags").height, 10.0);
    assert_eq!(test.frame("tag 3").y, test.frame("tag 0").y);
}

#[test]
fn a_child_longer_than_the_line_has_one_of_its_own() {
    let test = Test::new(45.0, 100.0, |_, _| {
        row([
            boxed("a", 10.0, 10.0),
            words("one two three"),
            boxed("b", 10.0, 10.0),
        ])
        .wrap()
    });
    assert_eq!(
        test.frame("one two three"),
        Rect::new(0.0, 10.0, 45.0, 24.0)
    );
    assert_eq!(test.frame("b"), Rect::new(0.0, 34.0, 10.0, 10.0));
}

#[test]
fn a_column_wraps_into_others_beside_it() {
    let test = Test::new(100.0, 25.0, |_, _| {
        column([
            boxed("a", 20.0, 10.0),
            row([]).label("b").height(10.0),
            boxed("c", 30.0, 10.0),
        ])
        .wrap()
        .gap_xy(4.0, 2.0)
    });
    assert_eq!(test.frame("b"), Rect::new(0.0, 12.0, 20.0, 10.0));
    assert_eq!(test.frame("c"), Rect::new(24.0, 0.0, 30.0, 10.0));
}

#[test]
fn text_shares_a_baseline() {
    let test = Test::new(200.0, 100.0, |_, _| {
        let button = row([boxed("icon", 5.0, 5.0), words("ok")])
            .label("button")
            .align(Align::Center)
            .height(30.0);
        let line = row([
            large("12"),
            words("ms"),
            button,
            words("cap").trim(),
            boxed("box", 5.0, 5.0),
            boxed("top", 5.0, 5.0).align_self(Align::Start),
        ]);
        column([
            line.align(Align::Baseline).label("line"),
            row([]).label("after"),
        ])
    });
    // The text in the button is from 9 to 21, so that its baseline is at 17.5.
    assert_eq!(test.frame("12").y, 0.5);
    assert_eq!(test.frame("ms").y, 9.0);
    assert_eq!(test.frame("button").y, 0.0);
    assert_eq!(test.frame("cap").y, 10.5);
    assert_eq!(test.frame("cap").height, 7.0);
    assert_eq!(test.frame("box").y, 12.5);
    assert_eq!(test.frame("top").y, 0.0);
    assert_eq!(test.frame("line").height, 30.0);
}

#[test]
fn a_line_has_room_above_and_below_its_baseline() {
    let test = Test::new(200.0, 100.0, |_, _| {
        let low = row([large("a")]).align(Align::End).height(40.0);
        let high = row([words("b")]).align(Align::Start).height(40.0);
        let line = row([low, high.label("high")]).align(Align::Baseline);
        column([line.label("line")])
    });
    // At 33 of 40 in one, and at 8.5 of 40 in the other.
    assert_eq!(test.frame("line").height, 33.0 + 31.5);
    assert_eq!(test.frame("high").y, 24.5);
}

#[test]
fn baselines_are_found_through_components_fields_and_boxes_of_many_kinds() {
    let test = Test::new(400.0, 100.0, |_, _| {
        let style = TextStyle {
            size: 10.0,
            line_height: 12.0,
            ..TextStyle::default()
        };
        let field = text_input("").text_style(style).height(20.0).label("field");
        let area = text_area("").text_style(style).padding(4.0).label("area");
        let stacked = stack([boxed("box", 5.0, 40.0), words("s").align(Align::End)]);
        let gridded = grid([grid_row([boxed("cell", 5.0, 5.0), words("g")])]);
        row([
            large("12"),
            field.width(30.0),
            area.width(30.0),
            stacked.label("stacked"),
            gridded.label("gridded"),
            words("a b").width(15.0),
        ])
        .align(Align::Baseline)
    });
    assert_eq!(test.frame("12").y, 0.0);
    assert_eq!(test.frame("field").y, 4.5);
    assert_eq!(test.frame("area").y, 4.5);
    assert_eq!(test.frame("stacked").y, 8.5);
    assert_eq!(test.frame("gridded").y, 8.5);
    assert_eq!(test.frame("a b").y, 8.5);
}

#[test]
fn columns_of_a_grid_are_as_wide_in_all_rows() {
    let test = Test::new(200.0, 100.0, |_, _| {
        let form = grid([
            grid_row([words("ab"), row([]).label("first").height(20.0)]),
            grid_row([words("abcd"), boxed("second", 30.0, 10.0)]),
            grid_row([words("note").column_span(2)]),
        ]);
        column([form
            .columns([GridTrack::fitted().align(Align::End), GridTrack::share(1.0)])
            .gap_xy(10.0, 5.0)
            .label("form")])
    });
    assert_eq!(test.frame("ab"), Rect::new(10.0, 0.0, 10.0, 20.0));
    assert_eq!(test.frame("first"), Rect::new(30.0, 0.0, 170.0, 20.0));
    assert_eq!(test.frame("abcd"), Rect::new(0.0, 25.0, 20.0, 12.0));
    assert_eq!(test.frame("second"), Rect::new(30.0, 25.0, 30.0, 10.0));
    assert_eq!(test.frame("note"), Rect::new(0.0, 42.0, 200.0, 12.0));
    assert_eq!(test.frame("form").height, 54.0);
}

#[test]
fn a_grid_is_as_large_as_it_wants_where_it_can() {
    let test = Test::new(200.0, 100.0, |_, _| {
        let cells = grid([
            grid_row([boxed("a", 10.0, 10.0), boxed("b", 30.0, 10.0)]),
            grid_row([boxed("c", 25.0, 10.0).column_span(2), words("d")]),
        ]);
        let shares = [GridTrack::share(1.0), GridTrack::share(2.0)];
        column([
            cells.clone().label("fitted"),
            cells.columns(shares).label("shared"),
        ])
        .align(Align::Start)
    });
    assert_eq!(test.frame("fitted"), Rect::new(0.0, 0.0, 45.0, 22.0));
    assert_eq!(test.frame("shared").width, 50.0);
}

#[test]
fn a_grid_without_room_narrows_columns_of_text() {
    let test = Test::new(70.0, 100.0, |_, _| {
        let cells = grid([grid_row([
            boxed("fixed", 20.0, 10.0),
            words("one two three"),
            row([]).label("rest"),
        ])]);
        let columns = [
            GridTrack::fitted(),
            GridTrack::fitted(),
            GridTrack::share(1.0).min(10.0),
        ];
        column([cells.columns(columns), words("after")])
    });
    assert_eq!(test.frame("fixed").width, 20.0);
    assert_eq!(
        test.frame("one two three"),
        Rect::new(20.0, 0.0, 40.0, 24.0)
    );
    assert_eq!(test.frame("rest"), Rect::new(60.0, 0.0, 10.0, 24.0));
    assert_eq!(test.frame("after").y, 24.0);
}

#[test]
fn cells_reach_across_rows() {
    let test = Test::new(100.0, 100.0, |_, _| {
        let cells = grid([
            grid_row([boxed("tall", 20.0, 44.0).row_span(2), words("a")]),
            grid_row([words("b"), words("c")]),
            grid_row([empty(), words("d")]),
            grid_row([words("last").row_span(9)]),
        ]);
        column([cells.gap(4.0).label("grid")]).align(Align::Start)
    });
    // It lacks 16 in two rows of 12 with a gap of 4.
    assert_eq!(test.frame("a"), Rect::new(24.0, 0.0, 5.0, 20.0));
    assert_eq!(test.frame("b").y, 24.0);
    assert_eq!(test.frame("b").x, 24.0);
    assert_eq!(test.frame("c").x, 33.0);
    assert_eq!(test.frame("d").x, 24.0);
    assert_eq!(test.frame("last").y, 64.0);
    assert_eq!(test.frame("grid").height, 76.0);
}

#[test]
fn rows_of_a_grid_share_the_height() {
    let test = Test::new(100.0, 100.0, |_, _| {
        grid([
            grid_row([words("head")]),
            grid_row([row([]).label("one")]).track(GridTrack::share(1.0)),
            grid_row([row([]).label("three")]).track(GridTrack::share(3.0)),
            grid_row([row([]).label("foot")]).track(GridTrack::fixed(8.0)),
        ])
    });
    assert_eq!(test.frame("head").height, 12.0);
    assert_eq!(test.frame("one"), Rect::new(0.0, 12.0, 4.0 * 5.0, 20.0));
    assert_eq!(test.frame("three").height, 60.0);
    assert_eq!(test.frame("foot").y, 92.0);
}

#[test]
fn cells_of_a_row_share_a_baseline() {
    let test = Test::new(100.0, 100.0, |_, _| {
        grid([
            grid_row([words("name"), large("A")]).track(GridTrack::fitted().align(Align::Baseline)),
            grid_row([words("other"), large("B")]),
        ])
    });
    assert_eq!(test.frame("name").y, 8.5);
    assert_eq!(test.frame("A").y, 0.0);
    assert_eq!(test.frame("other").y, 24.0);
}

#[test]
fn a_grid_hands_its_edges_to_cells_at_them() {
    let mut test = Test::new(100.0, 100.0, |_, _| {
        let cell = |label: &str| row([]).label(label).safe_area();
        grid([
            grid_row([cell("a"), cell("b")]),
            grid_row([cell("c"), cell("d")]).track(GridTrack::share(1.0)),
        ])
        .columns([GridTrack::fixed(50.0), GridTrack::share(1.0)])
    });
    test.cover(SafeArea {
        hidden: Insets::all(3.0),
        margin: Insets::ZERO,
    });
    let padding = |left, top, right, bottom| Insets {
        left,
        top,
        right,
        bottom,
    };
    assert_eq!(test.node("a").padding, padding(3.0, 3.0, 0.0, 0.0));
    assert_eq!(test.node("d").padding, padding(0.0, 0.0, 3.0, 3.0));
}

#[test]
fn only_other_tracks_lay_a_grid_out_again() {
    let mut test = Test::new(100.0, 100.0, |value, _| {
        let width = if value == 2 { 20.0 } else { 10.0 };
        let cell = row([]).background(Color::rgb(value as u32));
        grid([grid_row([stack([cell])])]).columns([GridTrack::fixed(width)])
    });
    for (value, lays_out) in [(1, false), (2, true)] {
        test.state.set(value);
        test.tree.rebuild_dirty();
        assert_eq!(test.tree.layout_dirty, lays_out, "{value}");
        test.settle();
    }
}

#[test]
fn rows_of_a_grid_keep_their_state_by_key() {
    let mut test = Test::new(100.0, 100.0, |value, _| {
        let names: &[&'static str] = if value == 0 { &["b"] } else { &["a", "b"] };
        let rows = names.iter().map(|&name| {
            let counted = |name| {
                component(Counted {
                    name,
                    value,
                    log: Rc::default(),
                })
            };
            grid_row([counted(name), counted("cell").key("cell")]).key(name)
        });
        grid([]).rows(rows)
    });
    test.set(1);
    assert_eq!(test.frame("a 1").y, 0.0);
    assert_eq!(test.frame("b 0").y, 12.0, "b was made with 0");
    assert_eq!(test.frame("cell 0").y, 12.0);
}

struct Halves;

impl Arrange for Halves {
    fn measure(&self, width: Option<f32>, height: Option<f32>, _: &mut Children) -> Size {
        Size {
            width: width.unwrap_or(0.0),
            height: height.unwrap_or(0.0),
        }
    }

    fn place(&self, size: Size, children: &mut Children) {
        let half = size.width / 2.0;
        for i in 0..children.len() {
            children.place(i, Rect::new(i as f32 * half, 0.0, half, size.height));
        }
    }

    fn reaches(&self, index: usize, _: usize) -> Sides {
        Sides::VERTICAL | [Sides::LEFT, Sides::RIGHT][index]
    }
}

#[test]
fn layouts_of_ones_own_place_children_and_reach_edges() {
    let mut test = Test::new(100.0, 20.0, |_, _| {
        arranged(
            Halves,
            [boxed("a", 1.0, 1.0), row([]).label("b").safe_area()],
        )
    });
    assert_eq!(test.frame("b"), Rect::new(50.0, 0.0, 50.0, 20.0));
    test.cover(SafeArea {
        hidden: Insets::all(3.0),
        margin: Insets::ZERO,
    });
    assert_eq!(
        test.node("b").padding,
        Insets {
            left: 0.0,
            ..Insets::all(3.0)
        }
    );
}

#[test]
fn the_safe_area_pads_only_where_it_is_reached() {
    let views = Rc::new(Cell::new(0));
    let count = Rc::clone(&views);
    let mut test = Test::new(100.0, 100.0, move |_, _| {
        count.set(count.get() + 1);
        column([
            row([]).label("top").height(20.0).padding(4.0).safe_area(),
            row([
                row([]).label("side").width(30.0).safe_area(),
                row([]).label("main").grow(1.0).padding(4.0).safe_area(),
            ])
            .grow(1.0),
        ])
    });
    test.cover(SafeArea {
        hidden: Insets {
            top: 10.0,
            left: 7.0,
            ..Insets::ZERO
        },
        margin: Insets::all(6.0),
    });
    let padding = |top, right, bottom, left| Insets {
        top,
        right,
        bottom,
        left,
    };
    assert_eq!(test.node("top").padding, padding(16.0, 6.0, 4.0, 13.0));
    assert_eq!(test.node("side").padding, padding(0.0, 0.0, 6.0, 13.0));
    assert_eq!(test.node("main").padding, padding(4.0, 6.0, 6.0, 4.0));
    assert_eq!(views.get(), 1, "layout alone follows the safe area");
}

#[test]
fn padding_keeps_the_safe_area_from_those_inside() {
    let mut test = Test::new(100.0, 100.0, |_, _| {
        column([row([]).label("in").grow(1.0).safe_area()]).padding_xy(5.0, 0.0)
    });
    test.cover(SafeArea {
        hidden: Insets::all(8.0),
        margin: Insets::ZERO,
    });
    assert_eq!(test.node("in").padding, Insets::xy(0.0, 8.0));
}

#[test]
fn what_is_turned_takes_the_room_it_shows_in() {
    let test = Test::new(200.0, 100.0, |_, _| {
        let turned = |label: &str, degrees| {
            transformed(boxed("in", 30.0, 10.0))
                .rotate(degrees)
                .label(label)
        };
        row([
            turned("quarter", 90.0),
            turned("half", -180.0),
            turned("eighth", 45.0),
            transformed(boxed("in", 30.0, 10.0))
                .scale_xy(-2.0, 0.5)
                .padding(3.0)
                .label("scaled"),
        ])
        .align(Align::Start)
    });
    let size = |label: &str| test.frame(label).size();
    let of = |width, height| Size { width, height };
    assert_eq!(size("quarter"), of(10.0, 30.0));
    assert_eq!(size("half"), of(30.0, 10.0));
    let Size { width, height } = size("eighth");
    assert!((width - 28.284).abs() < 0.01 && (height - 28.284).abs() < 0.01);
    assert_eq!(size("scaled"), of(66.0, 11.0));
}

#[test]
fn what_is_turned_by_quarters_has_the_room_as_seen_from_inside() {
    let mut test = Test::new(100.0, 40.0, |value, _| {
        row([
            transformed(words("one two three"))
                .rotate(90.0)
                .label("text"),
            transformed(row([]).label("wide"))
                .rotate(90.0 * value as f32)
                .scale(0.5)
                .grow(1.0),
        ])
    });
    assert_eq!(
        test.frame("text").width,
        24.0,
        "two lines beside each other"
    );
    assert_eq!(test.frame("one two three").width, 40.0);
    let size = |test: &Test| test.frame("wide").size();
    let (width, height) = (152.0, 80.0);
    assert_eq!(size(&test), Size { width, height });
    test.set(1);
    let turned = Size {
        width: height,
        height: width,
    };
    assert_eq!(size(&test), turned);
}

/// Where what is labeled `label` shows in the window.
fn shown(test: &Test, label: &str) -> Rect {
    let mut nodes = test.tree.nodes.iter();
    let of = |node: &Option<crate::core::tree::Node>| {
        let node = node.as_ref();
        node.is_some_and(|node| node.label.as_deref() == Some(label))
    };
    let index = nodes.position(of);
    test.tree.frame_in_window(index.expect("a node"))
}

#[test]
fn what_fits_a_box_is_scaled_to_it() {
    let into = |make: fn(Rc<Transformed>) -> Rc<Transformed>| {
        let test = Test::new(200.0, 200.0, move |_, _| {
            let fitted = make(transformed(boxed("in", 40.0, 20.0)));
            column([fitted.size(110.0, 110.0).padding(5.0)]).align(Align::Start)
        });
        assert_eq!(test.frame("in").size(), boxed_size(40.0, 20.0));
        shown(&test, "in")
    };
    let contained = Rect::new(5.0, 30.0, 100.0, 50.0);
    assert_eq!(into(|t| t.fit(Fit::Contain)), contained);
    assert_eq!(into(|t| t.scale(7.0).fit(Fit::Contain)), contained);
    assert_eq!(into(|t| t.scale_xy(-1.0, 1.0).fit(Fit::Contain)), contained);
    assert_eq!(
        into(|t| t.fit(Fit::Contain).anchor(0.0, 1.0)),
        Rect::new(5.0, 55.0, 100.0, 50.0)
    );
    assert_eq!(
        into(|t| t.rotate(90.0).fit(Fit::Contain).anchor(0.0, 0.0)),
        Rect::new(5.0, 5.0, 50.0, 100.0)
    );
    assert_eq!(
        into(|t| t.fit(Fit::Cover)),
        Rect::new(-45.0, 5.0, 200.0, 100.0)
    );
    let whole = Rect::new(5.0, 5.0, 100.0, 100.0);
    assert_eq!(into(|t| t.fit(Fit::Stretch)), whole);
    assert_eq!(into(|t| t.rotate(270.0).fit(Fit::Stretch)), whole);
    let own = Rect::new(5.0, 45.0, 40.0, 20.0);
    assert_eq!(into(|t| t.fit(Fit::ScaleDown).anchor(0.0, 0.5)), own);
    assert_eq!(into(|t| t.fit(Fit::Natural).anchor(0.0, 0.5)), own);
    let turned = into(|t| t.rotate(45.0).fit(Fit::Stretch));
    let off = [
        turned.x - 5.0,
        turned.y - 5.0,
        turned.width - 100.0,
        turned.height - 100.0,
    ];
    assert!(off.iter().all(|off| off.abs() < 0.01), "{turned:?}");
}

fn boxed_size(width: f32, height: f32) -> Size {
    Size { width, height }
}

#[test]
fn the_box_of_what_fits_keeps_its_shape() {
    let fitted = |label: &str| {
        transformed(boxed("in", 100.0, 50.0))
            .fit(Fit::Contain)
            .label(label)
    };
    let test = Test::new(300.0, 300.0, move |_, _| {
        column([
            fitted("own"),
            fitted("wide").width(200.0),
            fitted("least").max_height(25.0),
            row([boxed("beside", 260.0, 5.0), fitted("shrunk")]).align(Align::Start),
            fitted("stretched").align_self(Align::Stretch),
        ])
        .align(Align::Start)
    });
    assert_eq!(test.frame("own").size(), boxed_size(100.0, 50.0));
    assert_eq!(test.frame("wide").size(), boxed_size(200.0, 100.0));
    assert_eq!(test.frame("least").size(), boxed_size(50.0, 25.0));
    assert_eq!(test.frame("shrunk").size(), boxed_size(40.0, 20.0));
    assert_eq!(test.frame("stretched").size(), boxed_size(300.0, 50.0));
    let test = Test::new(25.0, 300.0, move |_, _| {
        column([fitted("narrow"), fitted("turned").rotate(90.0)])
    });
    assert_eq!(test.frame("narrow").size(), boxed_size(25.0, 12.5));
    assert_eq!(test.frame("turned").size(), boxed_size(25.0, 50.0));
}

#[test]
fn text_that_fits_does_not_wrap_and_nothing_fits_too() {
    let test = Test::new(32.5, 100.0, |_, _| {
        column([
            transformed(words("one two three"))
                .fit(Fit::Contain)
                .label("text"),
            transformed(row([])).fit(Fit::Cover).label("nothing"),
            transformed(words("four")).fit(Fit::Contain).size(0.0, 0.0),
        ])
    });
    assert_eq!(test.frame("one two three").width, 65.0);
    assert_eq!(test.frame("text").height, 6.0);
    assert_eq!(test.frame("nothing").height, 0.0);
    assert_eq!(shown(&test, "four").width, 0.0);
}

#[test]
fn the_safe_area_turns_with_what_reaches_it() {
    let mut test = Test::new(100.0, 100.0, |value, _| {
        transformed(row([]).label("in").safe_area())
            .rotate(45.0 * value as f32)
            .scale(2.0)
    });
    test.cover(SafeArea {
        hidden: Insets {
            top: 10.0,
            left: 6.0,
            ..Insets::ZERO
        },
        margin: Insets::ZERO,
    });
    let padding = |top, right, bottom, left| Insets {
        top,
        right,
        bottom,
        left,
    };
    assert_eq!(test.node("in").padding, padding(5.0, 0.0, 0.0, 3.0));
    test.set(2);
    assert_eq!(test.node("in").padding, padding(0.0, 0.0, 3.0, 5.0));
    test.set(1);
    assert_eq!(test.node("in").padding, Insets::ZERO);
}

#[test]
fn the_safe_area_does_not_reach_into_what_fits_a_box() {
    let mut test = Test::new(100.0, 100.0, |_, _| {
        let content = row([]).size(10.0, 10.0).label("in").safe_area();
        transformed(content).fit(Fit::Contain)
    });
    test.cover(SafeArea {
        hidden: Insets::all(10.0),
        margin: Insets::ZERO,
    });
    assert_eq!(test.node("in").padding, Insets::ZERO);
}

#[test]
fn the_caret_is_told_where_it_shows() {
    let mut test = Test::new(100.0, 100.0, |_, _| {
        row([transformed(text_input("").label("field").size(60.0, 20.0)).rotate(90.0)])
            .align(Align::Start)
    });
    let mut nodes = test.tree.nodes.iter();
    let is_field = |node: &crate::core::tree::Node| node.label.as_deref() == Some("field");
    let field = nodes.position(|node| node.as_ref().is_some_and(is_field));
    test.tree.set_focus(field, true);
    test.settle();
    let state = test.tree.text_state().unwrap();
    assert!(state.caret.width > state.caret.height, "{:?}", state.caret);
    assert!(state.caret.y < 10.0, "{:?}", state.caret);
    let (boxes, _) = state.boxes(&(0..0))[0];
    assert!(boxes.width > boxes.height, "{boxes:?}");
}

/// Counts how often each is made and viewed.
struct Counted {
    name: &'static str,
    value: i32,
    log: Rc<RefCell<Vec<String>>>,
}

impl Component for Counted {
    type State = State<i32>;

    fn init(&self, _: &mut InitCx) -> State<i32> {
        self.log.borrow_mut().push(format!("init {}", self.name));
        state(self.value)
    }

    fn view(&self, made_with: &State<i32>, cx: &mut ViewCx) -> Element {
        self.log.borrow_mut().push(format!("view {}", self.name));
        words(&format!("{} {}", self.name, cx.read(made_with)))
    }

    fn same(&self, before: &Self) -> bool {
        self.value == before.value
    }
}

#[test]
fn components_keep_their_state_by_key() {
    let log = Rc::new(RefCell::new(Vec::new()));
    let given = Rc::clone(&log);
    let mut test = Test::new(100.0, 100.0, move |value, _| {
        let counted = |name| {
            component(Counted {
                name,
                value,
                log: Rc::clone(&given),
            })
            .key(name)
        };
        if value == 0 {
            column([counted("a"), counted("b")])
        } else {
            column([counted("b"), counted("c")])
        }
    });
    log.borrow_mut().clear();
    test.set(1);
    assert_eq!(*log.borrow(), ["view b", "init c", "view c"]);
    assert_eq!(test.frame("b 0").y, 0.0, "b was made with 0");
    assert_eq!(test.frame("c 1").y, 12.0);
}

#[test]
fn components_given_the_same_do_not_run_again() {
    let log = Rc::new(RefCell::new(Vec::new()));
    let given = Rc::clone(&log);
    let mut test = Test::new(100.0, 100.0, move |value, _| {
        let counted = component(Counted {
            name: "a",
            value: 0,
            log: Rc::clone(&given),
        });
        column([counted]).padding(value as f32)
    });
    log.borrow_mut().clear();
    test.set(5);
    assert!(log.borrow().is_empty());
    assert_eq!(test.frame("a 0").y, 5.0);
}

#[test]
fn what_is_set_on_a_component_goes_to_what_it_shows() {
    let log = Rc::default();
    let test = Test::new(100.0, 100.0, move |_, _| {
        let counted = Counted {
            name: "a",
            value: 0,
            log: Rc::clone(&log),
        };
        column([component(counted)
            .label("outer")
            .height(40.0)
            .min_width(70.0)])
        .align(Align::Start)
    });
    assert_eq!(test.frame("outer"), Rect::new(0.0, 0.0, 70.0, 40.0));
}

#[test]
fn what_is_around_the_focus_knows_of_it() {
    let mut test = Test::new(100.0, 100.0, |value, _| {
        column([
            row([]).key("a").label("a").focusable(Focusable::Tab),
            match value {
                0 => row([row([]).label("b").focusable(Focusable::Tab)]).label("around"),
                _ => row([]).label("around"),
            },
        ])
        .label("all")
    });
    let within = |test: &Test, label| {
        let condition = test.node(label).condition;
        condition.contains(Condition::FOCUS_WITHIN)
    };
    test.tree.step_focus(false);
    assert_eq!(
        ["all", "around", "b", "a"].map(|l| within(&test, l)),
        [true, true, true, false]
    );
    test.tree.step_focus(false);
    assert_eq!(
        ["all", "around", "b", "a"].map(|l| within(&test, l)),
        [true, false, false, true]
    );
    test.tree.step_focus(true);
    test.set(1);
    assert_eq!(["all", "around", "a"].map(|l| within(&test, l)), [false; 3]);
}

#[test]
fn icons_are_square_and_follow_the_text() {
    const SHOWN: Icon = Icon::new("Icons", 'a');
    let test = Test::new(200.0, 200.0, |_, _| {
        let large = TextStyle {
            size: 24.0,
            ..TextStyle::default()
        };
        row([
            icon(SHOWN).label("text"),
            icon(SHOWN).text_style(large).label("large"),
            icon(SHOWN).width(20.0).label("wide"),
            icon(SHOWN).height(22.0).padding(3.0).label("high"),
        ])
        .align(Align::Start)
    });
    let sizes = ["text", "large", "wide", "high"].map(|label| {
        let frame = test.frame(label);
        (frame.width, frame.height)
    });
    assert_eq!(
        sizes,
        [(15.0, 15.0), (28.0, 28.0), (20.0, 20.0), (22.0, 22.0)]
    );
}

#[test]
fn what_is_selected_scrolls_while_the_pointer_is_past_its_end() {
    let long = |n: i32| (0..n).map(|i| format!("{i}\n")).collect::<String>();
    let style = TextStyle {
        size: 10.0,
        line_height: 12.0,
        ..TextStyle::default()
    };
    let area = Test::new(100.0, 60.0, move |_, _| {
        text_area(long(40)).label("it").text_style(style)
    });
    let texts = Test::new(100.0, 60.0, |_, _| {
        let lines: Vec<_> = (0..40).map(|_| words("line")).collect();
        let first = words("first").label("it").selectable();
        let lines = column([]).children(lines).selectable();
        scroll(
            Direction::Column,
            column([first.into_element(), lines.into_element()]),
        )
    });
    for mut test in [area, texts] {
        let mut nodes = test.tree.nodes.iter();
        let index = nodes
            .position(|node| {
                node.as_ref()
                    .is_some_and(|n| n.label.as_deref() == Some("it"))
            })
            .unwrap();
        let at = |x: f32, y: f32| Point { x, y };
        if test.tree.is_field(index) {
            test.tree.set_focus(Some(index), false);
            test.tree.field_press(index, at(0.0, 6.0), 1, false);
        } else {
            test.tree.text_press(at(0.0, 6.0), 1, false);
        }
        test.tree.drag_selection(index, at(0.0, 70.0));
        let mut selected = Vec::new();
        for _ in 0..3 {
            test.settle();
            selected.push(test.tree.selected_text().len());
            test.tree.now += Duration::from_millis(100);
            let (index, point) = test.tree.scroll_selecting().unwrap();
            test.settle();
            test.tree.drag_selection(index, point);
        }
        assert!(selected[0] < selected[1] && selected[1] < selected[2]);
        // Not while the pointer is over it.
        test.tree.drag_selection(index, at(0.0, 30.0));
        test.tree.now += Duration::from_millis(100);
        assert!(test.tree.scroll_selecting().is_none());
    }
}

#[derive(PartialEq)]
struct Given(String);

struct Reader;

impl Component for Reader {
    type State = ();

    fn init(&self, _: &mut InitCx) {}

    fn view(&self, _: &(), cx: &mut ViewCx) -> Element {
        let given = cx.find::<Given>();
        words(given.as_ref().map_or("none", |given| &given.0))
    }
}

#[test]
fn provided_values_reach_those_below() {
    let mut test = Test::new(100.0, 100.0, |value, cx| {
        if value < 2 {
            cx.provide(Given(format!("given {value}")));
        }
        column([component(Reader)])
    });
    test.frame("given 0");
    test.set(1);
    test.frame("given 1");
    test.set(2);
    test.frame("none");
}

#[test]
fn an_equal_value_provided_again_is_the_same_one() {
    let found = Rc::new(RefCell::new(Vec::new()));
    let finds = Rc::clone(&found);
    let mut test = Test::new(100.0, 100.0, move |value, cx| {
        cx.provide(Given(format!("given {}", value / 2)));
        finds.borrow_mut().extend(cx.find::<Given>());
        row([])
    });
    test.set(1);
    test.set(2);
    let found = found.borrow();
    assert!(Rc::ptr_eq(&found[0], &found[1]));
    assert!(!Rc::ptr_eq(&found[1], &found[2]));
}

/// Shows what it finds and reads, and counts how often it is built.
#[derive(Clone)]
struct Part {
    common: Common,
    read: State<i32>,
    built: Rc<Cell<u32>>,
}

impl Part {
    fn new() -> Self {
        Self {
            common: Common::default(),
            read: state(0),
            built: Rc::default(),
        }
    }

    fn element(&self) -> Element {
        Rc::new(self.clone())
    }

    /// Since this was last asked.
    fn built(&self) -> u32 {
        self.built.take()
    }
}

impl Widget for Part {
    fn common(&self) -> &Common {
        &self.common
    }

    fn common_mut(&mut self) -> &mut Common {
        &mut self.common
    }

    fn build(&self, cx: &mut ViewCx) -> Built {
        self.built.set(self.built.get() + 1);
        let given = cx.find::<Given>();
        let given = given.as_ref().map_or("none", |given| &given.0);
        words(&format!("{given} {}", cx.read(&self.read))).into()
    }
}

/// Provides `given` to what it holds.
struct Provider {
    given: State<Option<&'static str>>,
    content: Element,
}

impl Component for Provider {
    type State = ();

    fn init(&self, _: &mut InitCx) {}

    fn view(&self, _: &(), cx: &mut ViewCx) -> Element {
        if let Some(given) = cx.read(&self.given) {
            cx.provide(Given(given.into()));
        }
        self.content.clone()
    }
}

/// Shows `content` and does not run again for its parent.
struct Still {
    content: Element,
}

impl Component for Still {
    type State = ();

    fn init(&self, _: &mut InitCx) {}

    fn view(&self, _: &(), _: &mut ViewCx) -> Element {
        self.content.clone()
    }

    fn same(&self, _: &Self) -> bool {
        true
    }
}

#[test]
fn an_element_placed_again_is_not_made_again() {
    let (kept, log) = (Part::new(), Rc::new(RefCell::new(Vec::new())));
    let inside = component(Counted {
        name: "a",
        value: 0,
        log: Rc::clone(&log),
    });
    let content: Element = column([kept.element(), inside]);
    let fresh = Part::new();
    let placed = fresh.clone();
    let mut test = Test::new(100.0, 100.0, move |value, _| {
        column([
            row([]).height(value as f32),
            content.clone(),
            placed.element(),
        ])
    });
    assert_eq!((kept.built(), fresh.built()), (1, 1));
    log.borrow_mut().clear();
    test.set(5);
    assert_eq!((kept.built(), fresh.built()), (0, 1));
    assert!(log.borrow().is_empty());
    assert_eq!(test.frame("a 0").y, 5.0 + 12.0);
}

#[test]
fn what_a_kept_element_read_makes_it_again() {
    let (first, second) = (Part::new(), Part::new());
    let content: Element = column([row([first.element()]), row([second.element()])]);
    let mut test = Test::new(100.0, 100.0, move |value, _| {
        column([row([]).height(value as f32), content.clone()])
    });
    test.set(1);
    test.set(2);
    assert_eq!((first.built(), second.built()), (1, 1));
    second.read.set(7);
    test.settle();
    test.frame("none 7");
    assert_eq!((first.built(), second.built()), (0, 1));
    second.read.set(8);
    test.settle();
    test.frame("none 8");
}

#[test]
fn items_of_a_kept_collection_follow_what_they_read() {
    let read = state(0);
    let reading = read.clone();
    let content: Element = collection(0..2, ListLayout::rows(10.0), move |i, cx| {
        words(&format!("{i} {}", cx.read(&reading)))
    })
    .size(50.0, 50.0);
    let mut test = Test::new(100.0, 100.0, move |value, _| {
        column([row([]).height(value as f32), content.clone()])
    });
    test.set(1);
    test.set(2);
    read.set(3);
    test.settle();
    test.frame("1 3");
}

#[test]
fn a_kept_element_shows_the_dialog_its_state_opens() {
    let shown = state(false);
    let content: Element = row([]).opens(&shown, dialog("Asked", |_| words("inside")));
    let mut test = Test::new(100.0, 100.0, move |value, _| {
        column([row([]).height(value as f32), content.clone()])
    });
    test.set(1);
    test.set(2);
    shown.set(true);
    test.settle();
    test.frame("inside");
}

#[test]
fn what_is_provided_anew_reaches_what_is_kept() {
    let (part, given) = (Part::new(), state(Some("first")));
    let mut test = {
        let (part, given) = (part.clone(), given.clone());
        // Neither the one that holds the part nor the one that found the value is run by those
        // around it.
        let content = component(Still {
            content: column([part.element(), component(Reader)]),
        });
        Test::new(100.0, 100.0, move |value, _| {
            let provider = component(Provider {
                given: given.clone(),
                content: content.clone(),
            });
            column([row([]).height(value as f32), provider])
        })
    };
    test.frame("first 0");
    test.frame("first");
    test.set(1);
    assert_eq!(part.built(), 1, "the same is provided");
    given.set(Some("second"));
    test.settle();
    test.frame("second 0");
    test.frame("second");
    given.set(None);
    test.settle();
    test.frame("none 0");
    test.frame("none");
    given.set(Some("third"));
    test.settle();
    test.frame("third 0");
    test.frame("third");
    assert_eq!(part.built(), 3);
}

#[test]
fn what_finds_something_nearer_is_not_made_again() {
    let (part, outer) = (Part::new(), state(Some("outer")));
    let content: Element = component(Provider {
        given: state(Some("inner")),
        content: part.element(),
    });
    let given = outer.clone();
    let mut test = Test::new(100.0, 100.0, move |_, _| {
        component(Provider {
            given: given.clone(),
            content: content.clone(),
        })
    });
    test.frame("inner 0");
    outer.set(Some("other"));
    test.settle();
    test.frame("inner 0");
    assert_eq!(part.built(), 1);
}

#[test]
fn a_kept_element_moves_by_its_key() {
    let parts = [Part::new(), Part::new()];
    parts[1].read.set(1);
    let [a, b] = [("a", &parts[0]), ("b", &parts[1])]
        .map(|(key, part)| -> Element { part.element().key(key) });
    let mut test = Test::new(100.0, 100.0, move |value, _| {
        let (a, b) = (a.clone(), b.clone());
        column(if value == 0 { [a, b] } else { [b, a] })
    });
    test.set(1);
    assert_eq!(test.frame("none 1").y, 0.0);
    assert_eq!(test.frame("none 0").y, 12.0);
    assert_eq!(parts.map(|part| part.built()), [1, 1]);
}

#[test]
fn parts_of_a_text_wrap_as_one() {
    let test = Test::new(60.0, 100.0, |_, _| {
        let parts = [span("ab"), span("cd ef").weight(700), span("gh")];
        let style = TextStyle {
            size: 10.0,
            line_height: 12.0,
            ..TextStyle::default()
        };
        column([text(rich_text(parts)).text_style(style).label("text")]).align(Align::Start)
    });
    // "abcd " is 40 points wide, and "efgh" 30.
    let frame = test.frame("text");
    assert_eq!((frame.width, frame.height), (30.0, 24.0));
}

#[test]
fn only_other_fonts_lay_a_text_out_again() {
    let mut test = Test::new(100.0, 100.0, |value, _| {
        let part = span("cd");
        let part = match value {
            0 => part,
            1 => part.foreground(Color::rgb(0xff0000)),
            2 => part.background(Color::rgb(0xff0000)),
            3 => part.underline(),
            4 => part.strikethrough(),
            _ => part.weight(700),
        };
        text(rich_text([span("ab"), part]))
    });
    for value in 1..=5 {
        test.tree.paint_dirty = false;
        test.state.set(value);
        test.tree.rebuild_dirty();
        let dirty = (test.tree.layout_dirty, test.tree.paint_dirty);
        assert_eq!(dirty, (value == 5, true), "{value}");
        test.settle();
    }
}

#[test]
fn colors_of_a_placeholder_do_not_lay_its_field_out_again() {
    let mut test = Test::new(100.0, 100.0, |value, _| {
        let part = span("cd").foreground(Color::rgb(value as u32));
        text_input("").placeholder(rich_text([span("ab"), part]))
    });
    test.tree.paint_dirty = false;
    test.state.set(1);
    test.tree.rebuild_dirty();
    assert!(!test.tree.layout_dirty && test.tree.paint_dirty);
}

impl Test {
    fn resize(&mut self, width: f32, height: f32) {
        self.tree.metrics.size = Size { width, height };
        self.settle();
    }
}

type Runs<T> = Rc<RefCell<Vec<T>>>;

/// What `runs` has since this was last asked.
fn taken<T>(runs: &Runs<T>) -> Vec<T> {
    std::mem::take(&mut *runs.borrow_mut())
}

#[test]
fn content_is_made_for_the_room_of_its_box() {
    let runs = Runs::default();
    let given = Rc::clone(&runs);
    let mut test = Test::new(100.0, 50.0, move |value, _| {
        let runs = Rc::clone(&given);
        let content = move |size: Size, _: &mut ViewCx| -> Element {
            runs.borrow_mut().push((size.width, size.height));
            let label = if size.width < 80.0 { "narrow" } else { "wide" };
            row([]).label(label)
        };
        let gap = boxed("gap", 10.0, 10.0 + value as f32);
        column([gap, sized(SizedBy::SIZE, content).padding(5.0).grow(1.0)])
    });
    assert_eq!(taken(&runs), [(90.0, 30.0)]);
    assert_eq!(test.frame("wide"), Rect::new(5.0, 15.0, 90.0, 30.0));
    test.settle();
    assert_eq!(taken(&runs), []);
    test.resize(60.0, 50.0);
    assert_eq!(taken(&runs), [(50.0, 30.0)]);
    assert_eq!(test.frame("narrow").width, 50.0);
    test.set(5);
    assert_eq!(taken(&runs), [(50.0, 25.0)]);
    test.resize(10.0, 50.0);
    assert_eq!(taken(&runs), [], "there is no room for any");
    assert!(test.node("narrow").left_out);
    test.resize(60.0, 50.0);
    assert_eq!(taken(&runs), [], "it is as it was");
    assert!(!test.node("narrow").left_out);
}

/// As many squares of 20 beside each other as fit, and those left below them.
fn squares(width: f32, _: &mut ViewCx) -> Element {
    let columns = (width / 20.0).floor().max(1.0) as usize;
    let lines = (0..6usize).step_by(columns).map(|start| {
        let line = (start..(start + columns).min(6)).map(|_| row([]).size(20.0, 20.0));
        row([]).children(line)
    });
    column([]).children(lines).label("squares")
}

#[test]
fn a_box_is_as_high_as_what_its_width_makes() {
    let mut test = Test::new(60.0, 30.0, |_, _| {
        let content = column([
            sized(SizedBy::WIDTH, squares).padding(1.0).label("sized"),
            boxed("below", 10.0, 10.0),
        ]);
        scroll(Direction::Column, content)
    });
    assert_eq!(test.frame("sized"), Rect::new(0.0, 0.0, 60.0, 62.0));
    assert_eq!(test.frame("below").y, 62.0);
    test.resize(62.0, 30.0);
    assert_eq!(test.frame("sized").height, 42.0);
    test.resize(130.0, 30.0);
    assert_eq!(test.frame("sized").height, 22.0);
}

#[test]
fn a_width_that_others_leave_makes_the_height_of_a_row() {
    let test = Test::new(100.0, 200.0, |_, _| {
        let line = |content: Rc<SizedElement>| {
            row([boxed("beside", 40.0, 10.0), content]).align(Align::Start)
        };
        column([
            line(sized(SizedBy::WIDTH, squares).grow(1.0)).label("grown"),
            line(sized(SizedBy::WIDTH, squares).width(20.0)).label("set"),
            line(sized(SizedBy::WIDTH, squares)).label("none"),
            stack([sized(SizedBy::WIDTH, squares)]).label("stack"),
            grid([grid_row([
                boxed("cell", 30.0, 10.0),
                sized(SizedBy::WIDTH, squares),
            ])])
            .columns([GridTrack::fitted(), GridTrack::share(1.0)])
            .label("grid"),
        ])
    });
    let height = |label: &str| test.frame(label).height;
    assert_eq!(height("grown"), 40.0);
    assert_eq!(height("set"), 120.0);
    assert_eq!(height("none"), 10.0);
    assert_eq!(height("stack"), 40.0);
    assert_eq!(height("grid"), 40.0);
}

#[test]
fn a_box_is_as_wide_as_what_its_height_makes() {
    let made = |label: &'static str| {
        sized(SizedBy::HEIGHT, |height: f32, _: &mut ViewCx| {
            row([]).width(height * 2.0)
        })
        .label(label)
    };
    let mut test = Test::new(100.0, 40.0, move |_, _| {
        let content = row([
            made("filled"),
            made("set").height(10.0),
            stack([made("inside")]),
            row([made("beside"), boxed("next", 5.0, 30.0)])
                .align_self(Align::Start)
                .label("as high as the next"),
        ]);
        scroll(Direction::Row, content)
    });
    let width = |test: &Test, label: &str| test.frame(label).width;
    assert_eq!(width(&test, "filled"), 80.0);
    assert_eq!(test.frame("set"), Rect::new(80.0, 0.0, 20.0, 10.0));
    assert_eq!(width(&test, "inside"), 80.0);
    assert_eq!(width(&test, "beside"), 60.0);
    assert_eq!(width(&test, "as high as the next"), 5.0, "too late");
    test.resize(100.0, 20.0);
    assert_eq!(width(&test, "filled"), 40.0);
}

#[test]
fn what_is_made_for_a_size_keeps_its_state_and_reads() {
    let log = Rc::new(RefCell::new(Vec::new()));
    let given = Rc::clone(&log);
    let read = state(1);
    let shown = read.clone();
    let mut test = Test::new(100.0, 50.0, move |_, _| {
        let (log, shown) = (Rc::clone(&given), shown.clone());
        sized(SizedBy::WIDTH, move |width: f32, cx: &mut ViewCx| {
            let counted = component(Counted {
                name: "a",
                value: cx.read(&shown),
                log: Rc::clone(&log),
            });
            let content: Element = if width < 50.0 {
                row([counted])
            } else {
                column([counted])
            };
            content
        })
    });
    assert_eq!(taken(&log), ["init a", "view a"]);
    test.resize(80.0, 50.0);
    assert!(taken(&log).is_empty());
    read.set(2);
    test.settle();
    assert_eq!(taken(&log), ["view a"]);
    test.resize(40.0, 50.0);
    test.resize(80.0, 50.0);
    let made = taken(&log);
    assert!(made.iter().all(|did| did == "view a"), "{made:?}");
}

#[test]
fn a_box_in_what_is_made_for_a_size_is_made_for_its_own() {
    let mut test = Test::new(100.0, 200.0, |_, _| {
        sized(SizedBy::WIDTH, |width: f32, _: &mut ViewCx| {
            let part = || sized(SizedBy::WIDTH, squares);
            if width < 80.0 {
                column([part().label("first"), part()])
            } else {
                row([part().label("first").grow(1.0), part().grow(1.0)])
            }
        })
    });
    assert_eq!(test.frame("first"), Rect::new(0.0, 0.0, 50.0, 200.0));
    assert_eq!(test.frame("squares").width, 50.0);
    test.resize(60.0, 200.0);
    assert_eq!(test.frame("first"), Rect::new(0.0, 0.0, 60.0, 40.0));
}

#[test]
fn a_scrollbar_does_not_have_content_made_again_each_time() {
    let widths = Runs::default();
    let given = Rc::clone(&widths);
    let mut test = Test::new(100.0, 50.0, move |value, _| {
        let widths = Rc::clone(&given);
        let content = sized(SizedBy::WIDTH, move |width: f32, _: &mut ViewCx| {
            widths.borrow_mut().push(width);
            row([]).height(80.0 - value as f32)
        });
        scroll(Direction::Column, content).scrollbars(Scrollbars::Always)
    });
    let made = taken(&widths);
    assert_eq!(made.len(), 2, "{made:?}");
    let beside = made[1];
    assert!(beside < 100.0);
    test.resize(110.0, 50.0);
    assert_eq!(taken(&widths), [beside + 10.0]);
    test.set(1);
    assert_eq!(taken(&widths), [beside + 10.0]);
    test.set(60);
    assert_eq!(taken(&widths), [beside + 10.0, 110.0]);
    test.resize(100.0, 50.0);
    assert_eq!(taken(&widths), [100.0]);
}

#[test]
fn text_made_for_a_width_has_a_baseline() {
    let test = Test::new(200.0, 50.0, |_, _| {
        let content = |_: f32, _: &mut ViewCx| words("made");
        row([
            words("beside").padding(8.0),
            sized(SizedBy::WIDTH, content).width(60.0).label("sized"),
        ])
        .align(Align::Baseline)
    });
    assert_eq!(test.frame("sized").y, 8.0);
}

#[test]
fn what_is_around_a_kept_element_makes_it_again() {
    let part = Part::new();
    let content = part.element();
    let mut test = Test::new(100.0, 100.0, move |value, _| {
        let style = TextStyle {
            size: 10.0 + value as f32,
            ..TextStyle::default()
        };
        row([content.clone()]).text_style(style)
    });
    test.set(1);
    assert_eq!(part.built(), 2);
    test.tree.translate();
    test.settle();
    assert_eq!(part.built(), 1, "it may say something else");
}
