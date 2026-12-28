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
