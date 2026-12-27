/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

//! What the app is told of where scrollers are, and moving them from there.

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use lorius_ui::automation::{TestApp, open};
use lorius_ui::*;

const MOTION: Motion = Motion {
    duration: Duration::from_millis(100),
    easing: Easing::Linear,
};

/// The key of an item and its height.
type Item = (i32, f32);

type Told = Rc<RefCell<Vec<ScrollPosition>>>;

type View = dyn Fn(&[NodeHandle; 2], &mut ViewCx) -> Element;

struct Page {
    handles: Rc<RefCell<Option<[NodeHandle; 2]>>>,
    view: Box<View>,
}

impl Component for Page {
    type State = [NodeHandle; 2];

    fn init(&self, cx: &mut InitCx) -> [NodeHandle; 2] {
        let handles = [cx.node_handle(), cx.node_handle()];
        *self.handles.borrow_mut() = Some(handles.clone());
        handles
    }

    fn view(&self, handles: &[NodeHandle; 2], cx: &mut ViewCx) -> Element {
        (self.view)(handles, cx)
    }
}

/// In a window of 200 by 100.
fn show(
    view: impl Fn(&[NodeHandle; 2], &mut ViewCx) -> Element + 'static,
) -> (TestApp, [NodeHandle; 2]) {
    let handles = Rc::new(RefCell::new(None));
    let page = Page {
        handles: Rc::clone(&handles),
        view: Box::new(view),
    };
    let app = open(page, 200.0, 100.0);
    let handles = handles.take().unwrap();
    (app, handles)
}

fn list(items: Vec<Item>, layout: ListLayout) -> Rc<Collection<i32>> {
    collection(keyed(items, |i| i.0), layout, |&(key, height), _| {
        column([row([]).height(height)]).label(&format!("{key}"))
    })
    .label("list")
}

fn even(keys: impl IntoIterator<Item = i32>) -> Vec<Item> {
    keys.into_iter().map(|key| (key, 20.0)).collect()
}

fn uneven(keys: impl IntoIterator<Item = i32>) -> Vec<Item> {
    let height = |key: i32| 10.0 + (key * 7919).rem_euclid(50) as f32;
    keys.into_iter().map(|key| (key, height(key))).collect()
}

/// A list with what it tells.
fn told_list(items: State<Vec<Item>>, layout: ListLayout) -> (TestApp, NodeHandle, Told) {
    let told = Told::default();
    let telling = Rc::clone(&told);
    let (app, [handle, _]) = show(move |[handle, _], cx| {
        let told = Rc::clone(&telling);
        list(cx.read(&items).clone(), layout.clone())
            .track(handle)
            .on_scroll(move |at, _| told.borrow_mut().push(at.clone()))
            .into_element()
    });
    (app, handle, told)
}

fn frame(app: &mut TestApp) {
    app.advance(Duration::ZERO);
}

/// Where the item starts and ends.
#[track_caller]
fn span(app: &mut TestApp, key: i32) -> (f32, f32) {
    let frame = app.find(&format!("'{key}'")).frame();
    (frame.y, frame.y + frame.height)
}

#[track_caller]
fn near(a: f32, b: f32) {
    assert!((a - b).abs() < 0.01, "{a} is not {b}");
}

#[test]
fn the_app_is_told_where_a_list_is_when_that_changed() {
    let items = state(even(0..50));
    let (mut app, handle, told) = told_list(items.clone(), ListLayout::rows(20.0));
    {
        let told = told.take();
        assert_eq!(told.len(), 1);
        let at = &told[0];
        assert_eq!((at.offset().y, at.content().height), (0.0, 1000.0));
        assert_eq!((at.view().width, at.view().height), (200.0, 100.0));
        assert_eq!((at.items(), at.by()), (0..5, ScrolledBy::Layout));
        assert!(at.is_at_start() && !at.is_at_end());
    }

    app.find("'list'").scroll(0.0, 30.0);
    let at = told.take().pop().unwrap();
    assert_eq!((at.offset().y, at.items()), (30.0, 1..7));
    assert_eq!(at.by(), ScrolledBy::User);
    assert!(!at.is_at_start());

    for _ in 0..3 {
        app.advance(Duration::from_millis(50));
    }
    assert!(told.borrow().is_empty());

    handle.scroll_to(ScrollTarget::end());
    frame(&mut app);
    let at = told.take().pop().unwrap();
    assert_eq!((at.items(), at.by()), (45..50, ScrolledBy::App));
    assert!(at.is_at_end());

    items.set(even(0..60));
    frame(&mut app);
    let at = told.take().pop().unwrap();
    assert_eq!(at.by(), ScrolledBy::Layout);
    assert!(!at.is_at_end());

    app.resize(200.0, 200.0);
    frame(&mut app);
    let at = told.take().pop().unwrap();
    assert_eq!((at.view().height, at.by()), (200.0, ScrolledBy::Layout));
}

#[test]
fn what_fits_is_at_its_start_and_its_end() {
    let (_, _, told) = told_list(state(even(0..2)), ListLayout::rows(20.0));
    let at = told.take().pop().unwrap();
    assert!(at.is_at_start() && at.is_at_end());
    assert_eq!(at.items(), 0..2);

    let (_, _, told) = told_list(state(Vec::new()), ListLayout::fitted_rows());
    assert_eq!(told.take().pop().unwrap().items(), 0..0);
}

#[test]
fn lists_that_follow_each_other_move_together() {
    let count = Rc::new(RefCell::new(0));
    let counted = Rc::clone(&count);
    let (mut app, _) = show(move |handles, _| {
        let lists = [0, 1].map(|i| {
            let other = handles[1 - i].clone();
            let count = Rc::clone(&counted);
            collection(0..100, ListLayout::rows(20.0), move |n, _| {
                column([]).label(&format!("{i}-{n}"))
            })
            .label(&format!("list-{i}"))
            .grow(1.0)
            .track(&handles[i])
            .on_scroll(move |at, _| {
                *count.borrow_mut() += 1;
                if at.by() == ScrolledBy::User {
                    other.scroll_to(ScrollTarget::offset(0.0, at.offset().y));
                }
            })
            .into_element()
        });
        row(lists).into_element()
    });
    count.take();
    app.find("'list-0'").scroll(0.0, 45.0);
    assert_eq!(app.find("'0-3'").frame().y, 15.0);
    assert_eq!(app.find("'1-3'").frame().y, 15.0);
    app.find("'list-1'").scroll(0.0, -25.0);
    assert_eq!(app.find("'0-3'").frame().y, 40.0);
    app.advance(Duration::from_millis(100));
    assert_eq!(count.take(), 4);
}

#[test]
fn a_handler_that_always_changes_something_does_not_hang() {
    let extra = state(0.0);
    let (mut app, _) = show(move |_, cx| {
        let height = 500.0 + cx.read(&extra);
        let extra = extra.clone();
        scroll(Direction::Column, row([]).height(height).into_element())
            .on_scroll(move |at, _| extra.set(at.content().height))
            .into_element()
    });
    app.advance(Duration::from_millis(50));
}

#[test]
fn what_scrolls_goes_to_an_offset() {
    let (mut app, [handle, _]) = show(|[handle, _], _| {
        scroll(
            Direction::Column,
            column([row([]).height(500.0).label("tall")]).into_element(),
        )
        .track(handle)
        .into_element()
    });
    let mut top = |target| {
        handle.scroll_to(target);
        frame(&mut app);
        app.find("'tall'").frame().y
    };
    assert_eq!(top(ScrollTarget::offset(0.0, 120.0)), -120.0);
    assert_eq!(top(ScrollTarget::by(0.0, 30.0)), -150.0);
    assert_eq!(top(ScrollTarget::by(0.0, -1000.0)), 0.0);
    assert_eq!(top(ScrollTarget::offset(0.0, 1000.0)), -400.0);
    assert_eq!(top(ScrollTarget::start()), 0.0);
    // It has no items.
    assert_eq!(top(ScrollTarget::index(3)), 0.0);
}

#[test]
fn a_text_area_tells_and_moves() {
    let told = Told::default();
    let telling = Rc::clone(&told);
    let (mut app, [handle, _]) = show(move |[handle, _], _| {
        let told = Rc::clone(&telling);
        text_area("line\n".repeat(50))
            .height(60.0)
            .track(handle)
            .on_scroll(move |at, _| told.borrow_mut().push(at.clone()))
            .into_element()
    });
    assert!(told.take().pop().unwrap().is_at_start());
    handle.scroll_to(ScrollTarget::end());
    frame(&mut app);
    assert!(told.take().pop().unwrap().is_at_end());
    handle.scroll_to(ScrollTarget::offset(0.0, 40.0));
    frame(&mut app);
    assert_eq!(told.take().pop().unwrap().offset().y, 40.0);
}

#[test]
fn an_item_goes_where_it_is_aligned() {
    for (items, layout) in [
        (even(0..1000), ListLayout::rows(20.0)),
        (uneven(0..1000), ListLayout::fitted_rows()),
    ] {
        let (mut app, handle, _) = told_list(state(items), layout);
        for key in [500, 502, 100, 101, 900] {
            let mut go = |align| {
                handle.scroll_to(ScrollTarget::key(key).align(align));
                frame(&mut app);
                span(&mut app, key)
            };
            near(go(ScrollAlign::Start).0, 0.0);
            near(go(ScrollAlign::End).1, 100.0);
            let (start, end) = go(ScrollAlign::Center);
            near(start, 100.0 - end);
        }
    }
}

#[test]
fn an_element_is_shown_by_all_that_scrolls_around_it() {
    let (mut app, [handle, _]) = show(|[handle, _], _| {
        let inner = column([
            row([]).height(300.0).into_element(),
            row([])
                .height(20.0)
                .label("heading")
                .track(handle)
                .into_element(),
            row([]).height(300.0).into_element(),
        ]);
        let inner = scroll(Direction::Column, inner.into_element()).height(80.0);
        let outer = column([row([]).height(200.0).into_element(), inner.into_element()]);
        scroll(Direction::Column, outer.into_element()).into_element()
    });
    handle.reveal();
    frame(&mut app);
    let heading = app.find("'heading'").frame();
    assert_eq!((heading.y, heading.height), (80.0, 20.0));
}

#[test]
fn an_animated_way_goes_bit_by_bit_and_ends_exactly() {
    let (mut app, handle, told) = told_list(state(even(0..100)), ListLayout::rows(20.0));
    told.take();
    handle.scroll_to(ScrollTarget::offset(0.0, 200.0).animate(MOTION));
    frame(&mut app);
    assert_eq!(span(&mut app, 0).0, 0.0);
    app.advance(Duration::from_millis(50));
    let half = told.borrow().last().unwrap().clone();
    assert!((90.0..=120.0).contains(&half.offset().y), "{half:?}");
    assert_eq!(half.by(), ScrolledBy::App);
    app.advance(Duration::from_millis(100));
    assert_eq!(told.take().pop().unwrap().offset().y, 200.0);
    app.advance(Duration::from_millis(100));
    assert!(told.borrow().is_empty());
}

#[test]
fn the_user_ends_an_animated_way() {
    let (mut app, handle, told) = told_list(state(even(0..100)), ListLayout::rows(20.0));
    handle.scroll_to(ScrollTarget::offset(0.0, 200.0).animate(MOTION));
    frame(&mut app);
    app.advance(Duration::from_millis(50));
    app.find("'list'").scroll(0.0, 10.0);
    let at = told.take().pop().unwrap();
    assert_eq!(at.by(), ScrolledBy::User);
    app.advance(Duration::from_millis(200));
    assert!(told.borrow().is_empty());
}

#[test]
fn of_a_long_animated_way_only_the_end_shows() {
    for (items, layout) in [
        (even(0..5000), ListLayout::rows(20.0)),
        (uneven(0..5000), ListLayout::fitted_rows()),
    ] {
        let (mut app, handle, told) = told_list(state(items), layout);
        let target = ScrollTarget::key(4000).align(ScrollAlign::Center);
        handle.scroll_to(target.animate(MOTION));
        frame(&mut app);
        let first = told.borrow().last().unwrap().items().start;
        assert!((3900..4000).contains(&first), "{first}");
        app.advance(Duration::from_millis(200));
        let (start, end) = span(&mut app, 4000);
        near(start, 100.0 - end);
    }
}

#[test]
fn an_animated_way_goes_to_its_item_where_others_come_before_it() {
    let items = state(uneven(0..200));
    let (mut app, handle, _) = told_list(items.clone(), ListLayout::fitted_rows());
    let target = ScrollTarget::index(100).align(ScrollAlign::Start);
    handle.scroll_to(target.animate(MOTION));
    frame(&mut app);
    app.advance(Duration::from_millis(50));
    items.set(uneven(-40..200));
    app.advance(Duration::from_millis(200));
    near(span(&mut app, 100).0, 0.0);
}

/// A log that goes to `target` before it first shows.
fn log_at(items: Vec<Item>, target: ScrollTarget) -> (TestApp, Told) {
    let told = Told::default();
    let telling = Rc::clone(&told);
    let (app, _) = show(move |[handle, _], _| {
        handle.scroll_to(target);
        let told = Rc::clone(&telling);
        list(items.clone(), ListLayout::fitted_rows())
            .follow_end()
            .track(handle)
            .on_scroll(move |at, _| told.borrow_mut().push(at.clone()))
            .into_element()
    });
    (app, told)
}

#[test]
fn a_list_is_returned_to_where_it_was_left() {
    let (mut app, told) = log_at(uneven(0..300), ScrollTarget::offset(0.0, 3333.0));
    let left = told.take().pop().unwrap();
    let first = left.items().start as i32;
    let before = span(&mut app, first).0;
    assert!(before < 0.0);

    let (mut app, told) = log_at(uneven(-50..299), ScrollTarget::place(left.place()));
    let told = told.take();
    assert_eq!(told.len(), 1);
    assert_eq!(told[0].items().start as i32, first + 50);
    near(span(&mut app, first).0, before);
}

#[test]
fn a_log_left_at_its_end_is_returned_to_at_its_end() {
    let (_, told) = log_at(uneven(0..300), ScrollTarget::end());
    let place = told.take().pop().unwrap().place();
    let (mut app, _) = log_at(uneven(0..320), ScrollTarget::place(place));
    near(span(&mut app, 319).1, 100.0);
}

#[test]
fn a_list_without_the_item_it_was_left_at_goes_as_far_as_it_was() {
    let (_, told) = log_at(even(0..300), ScrollTarget::offset(0.0, 1010.0));
    let place = told.take().pop().unwrap().place();
    let (_, told) = log_at(even(400..700), ScrollTarget::place(place));
    near(told.take().pop().unwrap().offset().y, 1010.0);
}
