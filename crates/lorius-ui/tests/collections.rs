/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

//! Items as large as what is in them, and what stays in view as items come and go.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;

use lorius_gfx::Rect;
use lorius_ui::automation::{TestApp, open};
use lorius_ui::*;

/// The key of an item and how long what is in it is.
type Item = (i32, f32);

type Make = dyn Fn(Vec<Item>) -> Rc<Collection<i32>>;

struct List {
    items: State<Vec<Item>>,
    handle: Rc<RefCell<Option<NodeHandle>>>,
    make: Box<Make>,
}

impl Component for List {
    type State = NodeHandle;

    fn init(&self, cx: &mut InitCx) -> NodeHandle {
        let handle = cx.node_handle();
        *self.handle.borrow_mut() = Some(handle.clone());
        handle
    }

    fn view(&self, handle: &NodeHandle, cx: &mut ViewCx) -> Element {
        (self.make)(cx.read(&self.items))
            .label("list")
            .track(handle)
    }
}

struct Test {
    app: TestApp,
    items: State<Vec<Item>>,
    handle: NodeHandle,
}

/// In a window of 200 by 100.
fn show(items: Vec<Item>, make: impl Fn(Vec<Item>) -> Rc<Collection<i32>> + 'static) -> Test {
    let items = state(items);
    let handle = Rc::new(RefCell::new(None));
    let list = List {
        items: items.clone(),
        handle: Rc::clone(&handle),
        make: Box::new(make),
    };
    let app = open(list, 200.0, 100.0);
    let handle = handle.take().unwrap();
    Test { app, items, handle }
}

fn boxed(&(key, height): &Item, _: &mut ViewCx) -> Element {
    column([row([]).height(height)]).label(&format!("{key}"))
}

fn fitted(items: Vec<Item>) -> Rc<Collection<i32>> {
    collection(keyed(items, |i| i.0), ListLayout::fitted_rows(), boxed)
}

fn fixed(items: Vec<Item>) -> Rc<Collection<i32>> {
    collection(keyed(items, |i| i.0), ListLayout::rows(20.0), boxed)
}

fn uneven(keys: impl IntoIterator<Item = i32>) -> Vec<Item> {
    let height = |key: i32| 10.0 + (key * 7919).rem_euclid(50) as f32;
    keys.into_iter().map(|key| (key, height(key))).collect()
}

impl Test {
    fn set(&mut self, items: Vec<Item>) {
        self.items.set(items);
        self.app.advance(Duration::ZERO);
    }

    fn scroll(&mut self, by: f32) {
        self.app.find("'list'").scroll(0.0, by);
    }

    fn scroll_to(&mut self, target: ScrollTarget) {
        self.handle.scroll_to(target);
        self.app.advance(Duration::ZERO);
    }

    /// Where item `key` starts and ends.
    #[track_caller]
    fn span(&mut self, key: i32) -> (f32, f32) {
        let frame = self.app.find(&format!("'{key}'")).frame();
        (frame.y, frame.y + frame.height)
    }

    /// Of `keys`, those built, with where each starts.
    fn built(&mut self, keys: impl IntoIterator<Item = i32>) -> Vec<(i32, f32)> {
        let keys: Vec<i32> = keys.into_iter().collect();
        let mut built = Vec::new();
        for key in keys {
            if self.app.count(&format!("'{key}'")) > 0 {
                built.push((key, self.span(key).0));
            }
        }
        built
    }
}

#[track_caller]
fn near(a: f32, b: f32) {
    assert!((a - b).abs() < 0.01, "{a} is not {b}");
}

#[test]
fn items_are_as_high_as_what_is_in_them() {
    let items = vec![(0, 10.0), (1, 30.0), (2, 25.0)];
    let mut test = show(items, |items| {
        let layout = ListLayout::fitted_rows().gap(5.0);
        collection(keyed(items, |i| i.0), layout, boxed).padding(4.0)
    });
    assert_eq!(test.span(0), (4.0, 14.0));
    assert_eq!(test.span(1), (19.0, 49.0));
    assert_eq!(test.span(2), (54.0, 79.0));
    assert_eq!(test.app.find("'1'").frame().width, 192.0);
}

#[test]
fn columns_are_as_wide_as_what_is_in_them() {
    let mut test = show(vec![(0, 10.0), (1, 30.0)], |items| {
        let wide = |&(key, width): &Item, _: &mut ViewCx| {
            row([row([]).width(width)]).label(&format!("{key}"))
        };
        collection(keyed(items, |i| i.0), ListLayout::fitted_columns(), wide)
    });
    let frame = test.app.find("'1'").frame();
    assert_eq!((frame.x, frame.width, frame.height), (10.0, 30.0, 100.0));
}

#[test]
fn wrapped_text_makes_its_item_higher() {
    let mut test = show(vec![(0, 0.0), (1, 0.0)], |items| {
        let words = |&(key, _): &Item, _: &mut ViewCx| {
            let words = "words ".repeat(if key == 0 { 30 } else { 1 });
            column([text(words)]).label(&format!("{key}"))
        };
        collection(keyed(items, |i| i.0), ListLayout::fitted_rows(), words)
    });
    let height = |(from, to): (f32, f32)| to - from;
    assert!(height(test.span(0)) > 3.0 * height(test.span(1)));
    let before = height(test.span(0));
    test.app.resize(400.0, 100.0);
    assert!(height(test.span(0)) < before);
    assert_eq!(test.span(1).0, test.span(0).1);
}

#[test]
fn a_row_of_cells_is_as_high_as_the_highest() {
    let items = vec![(0, 10.0), (1, 30.0), (2, 20.0), (3, 5.0), (4, 8.0)];
    let mut test = show(items, |items| {
        let layout = GridLayout::fitted_cells(60.0).gap(10.0, 2.0);
        collection(keyed(items, |i| i.0), layout, boxed)
    });
    for key in 0..3 {
        assert_eq!(test.span(key), (0.0, 30.0));
    }
    assert_eq!(test.span(3), (32.0, 40.0));
    test.app.resize(140.0, 100.0);
    assert_eq!(test.span(1), (0.0, 30.0));
    assert_eq!(test.span(2), (32.0, 52.0));
    assert_eq!(test.span(4), (54.0, 62.0));
}

#[test]
fn only_what_is_near_is_built() {
    let built = Rc::new(Cell::new(0));
    let count = Rc::clone(&built);
    let mut test = show(uneven(0..100_000), move |items| {
        let count = Rc::clone(&count);
        let layout = ListLayout::fitted_rows();
        collection(keyed(items, |i| i.0), layout, move |item, cx| {
            count.set(count.get() + 1);
            boxed(item, cx)
        })
    });
    assert!(built.get() < 20, "{}", built.get());
    for target in [ScrollTarget::index(50_000), ScrollTarget::end()] {
        built.set(0);
        test.scroll_to(target);
        assert!(built.get() < 30, "{}", built.get());
    }
}

#[test]
fn nothing_is_built_in_vain_where_items_are_empty() {
    let mut test = show((0..10_000).map(|i| (i, 0.0)).collect(), fitted);
    assert_eq!(test.app.count("'149'"), 1);
    assert_eq!(test.app.count("'151'"), 0);
}

#[test]
fn what_shows_moves_only_as_far_as_it_is_scrolled() {
    let mut test = show(uneven(0..2000), fitted);
    // So that all above is not measured.
    test.scroll_to(ScrollTarget::index(1000));
    let mut keys = 960..1040;
    for by in [-30.0, -45.0, -50.0, -48.0, -50.0, 20.0, -50.0, 50.0, -50.0] {
        let before = test.built(keys.clone());
        test.scroll(by);
        let after = test.built(keys.clone());
        let stayed = before
            .iter()
            .filter_map(|(key, at)| Some((at, after.iter().find(|(k, _)| k == key)?.1)));
        let stayed: Vec<_> = stayed.collect();
        assert!(!stayed.is_empty());
        for (before, after) in stayed {
            near(after, before - by);
        }
        // They follow each other without gaps.
        for pair in after.windows(2) {
            assert_eq!(pair[0].0 + 1, pair[1].0);
            near(test.span(pair[0].0).1, pair[1].1);
        }
        keys = after[0].0 - 40..after[0].0 + 60;
    }
}

#[test]
fn the_start_is_reached_exactly() {
    let mut test = show(uneven(0..300), fitted);
    test.scroll_to(ScrollTarget::index(200));
    for _ in 0..400 {
        test.scroll(-40.0);
    }
    assert_eq!(test.span(0).0, 0.0);
}

#[test]
fn an_item_far_away_is_shown_whole() {
    let mut test = show(uneven(0..2000), fitted);
    test.scroll_to(ScrollTarget::key(1500));
    near(test.span(1500).1, 100.0);
    test.scroll_to(ScrollTarget::index(300));
    near(test.span(300).0, 0.0);
    test.scroll_to(ScrollTarget::index(302));
    assert!(test.span(302).1 <= 100.01);
    test.scroll_to(ScrollTarget::end());
    near(test.span(1999).1, 100.0);
    test.scroll_to(ScrollTarget::start());
    assert_eq!(test.span(0).0, 0.0);
    test.scroll(1.0e9);
    near(test.span(1999).1, 100.0);
}

#[test]
fn what_shows_stays_as_items_come_and_go() {
    for make in [fitted, fixed] {
        let mut test = show(uneven(0..200), make);
        test.scroll(1000.0);
        let shown = test.built(0..200);
        let (key, at) = *shown.iter().find(|(_, at)| *at >= 0.0).unwrap();
        test.set(uneven(-30..200));
        near(test.span(key).0, at);
        test.set(uneven((-30..5).chain(12..260)));
        near(test.span(key).0, at);
        // The first in view goes too.
        let next = test.span(key + 1).0;
        test.set(uneven(key + 1..260));
        assert_eq!(test.span(key + 1).0, 0.0, "nothing is left above {next}");
        test.set(uneven(0..260));
        assert_eq!(test.span(0).0, 0.0, "what comes at the start shows");
    }
}

#[test]
fn what_shows_stays_when_that_above_it_goes() {
    for make in [fitted, fixed] {
        let mut test = show(uneven(0..200), make);
        test.scroll(1500.0);
        let shown = test.built(0..200);
        let visible: Vec<_> = shown.iter().filter(|(_, at)| *at >= 0.0).collect();
        let (next, at) = *visible[1];
        // All that is built above it, and some far away.
        let goes = |key: i32| (shown[0].0..next).contains(&key) || key < 20;
        test.set(uneven((0..200).filter(|&key| !goes(key))));
        near(test.span(next).0, at);
    }
}

#[test]
fn cells_keep_in_view_as_items_come() {
    let mut test = show(uneven(0..200), |items| {
        collection(keyed(items, |i| i.0), GridLayout::fitted_cells(60.0), boxed)
    });
    test.scroll(800.0);
    let (key, at) = *test
        .built(0..200)
        .iter()
        .find(|(_, at)| *at >= 0.0)
        .unwrap();
    let first_in_line = key - key % 3;
    test.set(uneven(-30..200));
    near(test.span(first_in_line).0, at);
}

#[test]
fn another_order_leaves_the_offset() {
    let mut test = show(uneven(0..200), fixed);
    test.scroll(1000.0);
    test.set(uneven((0..200).rev()));
    assert_eq!(test.span(149).0, 0.0);
}

#[test]
fn the_first_in_view_stays_as_the_width_changes() {
    let mut test = show(uneven(0..200), |items| {
        let words = |&(key, _): &Item, _: &mut ViewCx| {
            let words = "words ".repeat((key % 7 + 1) as usize * 6);
            column([text(words)]).label(&format!("{key}"))
        };
        collection(keyed(items, |i| i.0), ListLayout::fitted_rows(), words)
    });
    test.scroll_to(ScrollTarget::index(100));
    test.scroll_to(ScrollTarget::index(50));
    near(test.span(50).0, 0.0);
    for width in [120.0, 300.0, 90.0, 200.0] {
        test.app.resize(width, 100.0);
        near(test.span(50).0, 0.0);
    }
}

#[test]
fn the_end_is_followed_until_the_user_leaves_it() {
    for make in [fitted, fixed] {
        let mut test = show(Vec::new(), move |items| make(items).follow_end());
        test.set(uneven(0..2));
        assert_eq!(test.span(0).0, 0.0, "it starts at the top");
        test.set(uneven(0..100));
        near(test.span(99).1, 100.0);
        test.set(uneven(3..120));
        near(test.span(119).1, 100.0);
        test.app.resize(200.0, 60.0);
        near(test.span(119).1, 60.0);
        test.app.resize(200.0, 100.0);
        near(test.span(119).1, 100.0);

        test.scroll(-90.0);
        let (key, at) = *test
            .built(3..120)
            .iter()
            .find(|(_, at)| *at >= 0.0)
            .unwrap();
        test.set(uneven(10..140));
        near(test.span(key).0, at);
        test.scroll(1.0e6);
        near(test.span(139).1, 100.0);
        test.set(uneven(10..150));
        near(test.span(149).1, 100.0);
    }
}

#[test]
fn the_end_is_shown_first_and_as_the_last_grows() {
    let mut test = show(uneven(0..500), |items| fitted(items).follow_end());
    near(test.span(499).1, 100.0);
    let mut items = uneven(0..500);
    for height in [60.0, 90.0, 140.0] {
        items[499].1 = height;
        test.set(items.clone());
        assert_eq!(test.span(499), (100.0 - height, 100.0));
    }
}

#[test]
fn without_following_the_end_what_shows_stays_there() {
    let mut test = show(uneven(0..100), fitted);
    test.scroll_to(ScrollTarget::end());
    let at = test.span(99);
    test.set(uneven(0..120));
    assert_eq!(test.span(99), at);
}

#[test]
fn bars_that_always_show_take_room_only_where_they_are_needed() {
    let mut test = show(uneven(0..3), fitted);
    test.app.set_scrollbars(Scrollbars::Always);
    let width = |test: &mut Test, key: i32| test.app.find(&format!("'{key}'")).frame().width;
    let few = vec![(0, 20.0), (1, 30.0)];
    test.set(few.clone());
    assert_eq!(width(&mut test, 0), 200.0);
    test.set(uneven(0..100));
    assert_eq!(width(&mut test, 0), 188.0);
    test.scroll(30.0);
    assert_eq!(width(&mut test, 1), 188.0);
    test.set(few);
    assert_eq!(width(&mut test, 0), 200.0);
}

#[test]
fn a_flick_goes_on_past_what_is_not_measured() {
    let far = |make: fn(Vec<Item>) -> Rc<Collection<i32>>, height: fn(&Item) -> f32| {
        let mut test = show(uneven(0..2000), make);
        test.scroll_to(ScrollTarget::index(1500));
        test.scroll_to(ScrollTarget::index(1000));
        test.app.find("'list'").flick(0.0, 80.0);
        test.app.advance(Duration::from_secs(3));
        let (first, at) = test.built(900..1010)[0];
        at + uneven(first..1000).iter().map(height).sum::<f32>()
    };
    let (fitted, fixed) = (far(fitted, |item| item.1), far(fixed, |_| 20.0));
    assert!(fixed > 200.0, "{fixed}");
    assert!((fitted - fixed).abs() < 1.0, "{fitted} is not {fixed}");
}

fn headed(items: Vec<Item>) -> Rc<Collection<i32>> {
    let all = row([])
        .size(20.0, 10.0)
        .label("all")
        .focusable(Focusable::Tab);
    let header = row([all]).height(30.0).label("header");
    fixed(items).header(header)
}

#[test]
fn a_header_stays_above_the_items() {
    let mut test = show(uneven(0..100), headed);
    assert_eq!(
        test.app.find("'header'").frame(),
        Rect::new(0.0, 0.0, 200.0, 30.0)
    );
    assert_eq!(test.span(0), (30.0, 50.0));
    test.scroll(35.0);
    assert_eq!(test.app.find("'header'").frame().y, 0.0);
    assert_eq!(test.span(2), (35.0, 55.0));
    test.scroll_to(ScrollTarget::index(1));
    assert_eq!(test.span(1), (30.0, 50.0));
    test.scroll_to(ScrollTarget::index(50).align(ScrollAlign::Start));
    assert_eq!(test.span(50).0, 30.0);
    test.scroll_to(ScrollTarget::end());
    assert_eq!(test.span(99).1, 100.0);
    test.set(Vec::new());
    assert_eq!(test.app.find("'header'").frame().y, 0.0);
}

#[test]
fn a_header_goes_across_with_the_items() {
    let mut test = show(uneven(0..100), |items| {
        let header = row([]).height(30.0).label("header");
        collection(keyed(items, |i| i.0), ListLayout::columns(20.0), boxed).header(header)
    });
    test.app.find("'list'").scroll(50.0, 0.0);
    assert_eq!(
        test.app.find("'header'").frame(),
        Rect::new(-50.0, 0.0, 2000.0, 30.0)
    );
    assert_eq!(
        test.app.find("'3'").frame(),
        Rect::new(10.0, 30.0, 20.0, 70.0)
    );
}

#[test]
fn what_is_in_a_header_is_reached_without_scrolling() {
    let chosen = state(Selection::single());
    let picked = chosen.clone();
    let mut test = show(uneven(0..100), move |items| {
        let picked = picked.clone();
        headed(items).on_select(&picked.get(), move |next, _| picked.set(next))
    });
    test.scroll(35.0);
    // Item 1, which starts at 15, is below the header there.
    test.app.find("'header'").click();
    assert_eq!(chosen.get().len(), 0);
    test.app.key("tab");
    assert_eq!(test.app.find("focused").name(), "all");
    assert_eq!(test.span(2).0, 35.0);
    test.app.key("tab");
    assert_eq!(test.app.find("focused").name(), "0");
    assert_eq!(test.span(0).0, 30.0);
}

#[test]
fn a_header_comes_and_goes() {
    let headed_now = state(false);
    let is_headed = headed_now.clone();
    let mut test = show(uneven(0..100), move |items| {
        if is_headed.get() {
            headed(items)
        } else {
            fixed(items)
        }
    });
    assert_eq!(test.span(0).0, 0.0);
    for (on, start) in [(true, 30.0), (false, 0.0), (true, 30.0)] {
        headed_now.set(on);
        test.set(uneven(0..101 + on as i32));
        assert_eq!(test.span(0).0, start);
        assert_eq!(test.app.count("'header'"), on as usize);
    }
}

#[test]
fn keys_go_to_items_not_measured() {
    let mut test = show(uneven(0..500), |items| {
        let selection = Selection::single();
        fitted(items).on_select(&selection, |_, _| {})
    });
    test.app.find("'0'").click();
    test.app.key("end");
    assert_eq!(test.app.find("focused").name(), "499");
    near(test.span(499).1, 100.0);
    for _ in 0..20 {
        test.app.key("up");
        let frame = test.app.find("focused").frame();
        assert!(frame.y >= -0.01 && frame.y + frame.height <= 100.01);
    }
    test.app.key("pageup");
    let frame = test.app.find("focused").frame();
    assert!(frame.y >= -0.01, "{frame:?}");
    test.app.key("home");
    assert_eq!(test.span(0).0, 0.0);
}
