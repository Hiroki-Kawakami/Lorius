/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use lorius_gfx::{Alpha, Color, Device, Texture, TextureFormat};

use crate::automation::{TestApp, open};
use crate::*;

const RED: [u8; 4] = [0, 0, 255, 255];
const GREEN: [u8; 4] = [0, 255, 0, 255];
const BLUE: [u8; 4] = [255, 0, 0, 255];
const TICK: Duration = Duration::from_millis(20);

struct Page<F>(F);

impl<F: Fn(&mut ViewCx) -> Element + 'static> Component for Page<F> {
    type State = ();

    fn init(&self, _: &mut InitCx) {}

    fn view(&self, _: &(), cx: &mut ViewCx) -> Element {
        column([(self.0)(cx)])
    }
}

/// In a window of 200 by 100.
pub(super) fn show(view: impl Fn(&mut ViewCx) -> Element + 'static) -> TestApp {
    open(Page(view), 200.0, 100.0)
}

/// Of `width` by `height` pixels of one color, as RGBA.
fn plain(device: &Device, width: u32, height: u32, color: [u8; 4]) -> Texture {
    let texture = device.texture(width, height, TextureFormat::Rgba8).unwrap();
    let pixels = color.repeat((width * height) as usize);
    texture.write(0, 0, width, height, &pixels, width as usize * 4);
    texture
}

fn frame(device: &Device, color: [u8; 4]) -> SurfaceFrame {
    SurfaceFrame::new(plain(device, 10, 10, color), Alpha::Opaque)
}

#[test]
fn gestures_tell_the_place_on_the_picture() {
    let sender = surface_sender();
    let places = Rc::new(RefCell::new(Vec::new()));
    let mut app = show({
        let (sender, places) = (Rc::clone(&sender), Rc::clone(&places));
        move |_| {
            let places = Rc::clone(&places);
            let tap = gesture::tap().on_tap(move |tap, _| places.borrow_mut().push(tap.picture));
            // The picture is a square in the middle.
            let shown = surface(&sender).size(200.0, 100.0).fit(Fit::Contain);
            row([shown.gestures(tap).label("picture").into_element()]).into_element()
        }
    });
    app.advance(TICK);
    app.find("'picture'").tap();
    assert_eq!(places.take(), [None]);
    sender.send(frame(&sender.device().unwrap(), [255, 0, 0, 255]));
    app.advance(TICK);
    app.find("'picture'").tap();
    app.find("'picture'").tap_off(-50.0, 40.0);
    app.find("'picture'").tap_off(-60.0, 0.0);
    let at = |x, y| Some(lorius_gfx::Point { x, y });
    assert_eq!(places.take(), [at(5.0, 5.0), at(0.0, 9.0), at(-1.0, 5.0)]);
}

#[test]
fn what_is_sent_shows_without_running_views() {
    let sender = surface_sender();
    let views = Rc::new(Cell::new(0));
    let mut app = show({
        let (sender, views) = (Rc::clone(&sender), Rc::clone(&views));
        move |_| {
            views.set(views.get() + 1);
            row([surface(&sender).size(100.0, 100.0).into_element()]).into_element()
        }
    });
    app.advance(TICK);
    let device = sender.device().unwrap();
    let scale = app.first_window().tree.metrics.scale;
    let side = (100.0 * scale) as u32;
    assert_eq!(sender.size(), (side, side));

    let before = views.get();
    let from_afar = SurfaceSender::clone(&sender);
    std::thread::spawn(move || from_afar.send(frame(&device, [255, 0, 0, 255])))
        .join()
        .unwrap();
    app.advance(TICK);
    assert_eq!(app.colors([(50.0, 50.0)]), [RED]);
    sender.send(frame(&sender.device().unwrap(), [0, 255, 0, 255]));
    app.advance(TICK);
    assert_eq!(app.colors([(50.0, 50.0)]), [GREEN]);
    assert_eq!(views.get(), before);
}

#[test]
fn frames_fit_and_are_cut_off_as_the_element_says() {
    let sender = surface_sender();
    let mut app = show({
        let sender = Rc::clone(&sender);
        move |_| {
            let under = || surface(&sender).size(100.0, 100.0);
            row([
                under().background(Color::rgb(0x0000ff)).into_element(),
                under()
                    .background(Color::rgb(0x0000ff))
                    .fit(Fit::Cover)
                    .radius(50.0)
                    .into_element(),
            ])
            .into_element()
        }
    });
    app.advance(TICK);
    let device = sender.device().unwrap();
    let wide = plain(&device, 20, 10, [255, 0, 0, 255]);
    sender.send(SurfaceFrame::new(wide, Alpha::Opaque));
    app.advance(TICK);
    let [above, middle, covered, corner] =
        app.colors([(50.0, 10.0), (50.0, 50.0), (150.0, 10.0), (101.0, 1.0)]);
    assert_eq!([above, middle, covered], [BLUE, RED, RED]);
    assert_ne!(corner, RED);
}

#[test]
fn alpha_is_as_the_frame_says() {
    let sender = surface_sender();
    let mut app = show({
        let sender = Rc::clone(&sender);
        move |_| {
            let on = surface(&sender).size(100.0, 100.0);
            on.background(Color::rgb(0x0000ff)).into_element()
        }
    });
    app.advance(TICK);
    let device = sender.device().unwrap();
    for (alpha, color) in [
        (Alpha::Opaque, [0, 0, 128, 255]),
        (Alpha::Premultiplied, [127, 0, 128, 255]),
        (Alpha::Straight, [127, 0, 64, 255]),
    ] {
        let texture = plain(&device, 10, 10, [128, 0, 0, 128]);
        sender.send(SurfaceFrame::new(texture, alpha));
        app.advance(TICK);
        let [found] = app.colors([(50.0, 50.0)]);
        let near = found.iter().zip(&color).all(|(a, b)| a.abs_diff(*b) <= 1);
        assert!(near, "{alpha:?}: {found:?}");
    }
    sender.send(SurfaceFrame::empty());
    app.advance(TICK);
    assert_eq!(app.colors([(50.0, 50.0)]), [BLUE]);
}

#[test]
fn what_a_frame_keeps_goes_with_it() {
    let sender = surface_sender();
    let shown = state(true);
    let mut app = show({
        let (sender, shown) = (Rc::clone(&sender), shown.clone());
        move |cx| {
            if cx.read(&shown) {
                surface(&sender).size(100.0, 100.0).into_element()
            } else {
                empty().into_element()
            }
        }
    });
    app.advance(TICK);
    let device = sender.device().unwrap();
    let (first, second) = (Arc::new(()), Arc::new(()));
    sender.send(frame(&device, [255; 4]).keep(Arc::clone(&first)));
    app.advance(TICK);
    sender.send(frame(&device, [255; 4]).keep(Arc::clone(&second)));
    assert_eq!(Arc::strong_count(&first), 2);
    app.advance(TICK);
    assert_eq!(Arc::strong_count(&first), 1);

    sender.send(SurfaceFrame::empty());
    assert_eq!(Arc::strong_count(&second), 2);
    shown.set(false);
    app.advance(TICK);
    assert_eq!(Arc::strong_count(&second), 1);
}

/// Tells what it was asked, and gives the same frame to whoever does not show it.
#[derive(Default)]
struct Asked {
    times: RefCell<Vec<Duration>>,
    given: Cell<usize>,
    frame: RefCell<Option<SurfaceFrame>>,
}

impl SurfaceSource for Asked {
    fn frame(&self, cx: &SurfaceCx) -> Option<SurfaceFrame> {
        self.times.borrow_mut().push(cx.time());
        let mut kept = self.frame.borrow_mut();
        let kept = kept.get_or_insert_with(|| frame(cx.device(), [255, 0, 0, 255]));
        let new = !cx.shows(kept);
        self.given.set(self.given.get() + usize::from(new));
        new.then(|| kept.clone())
    }
}

#[test]
fn a_source_can_show_in_several_places() {
    let source = Rc::new(Asked::default());
    let mut app = show({
        let source = Rc::clone(&source);
        move |_| {
            let place = |width| surface(&source).size(width, 50.0).into_element();
            row([place(50.0), place(50.0), place(0.0)]).into_element()
        }
    });
    app.advance(TICK * 3);
    assert_eq!(source.given.get(), 2);
    let times = source.times.borrow();
    assert!(times.len() > 4 && times.is_sorted());
    drop(times);
    assert_eq!(app.colors([(25.0, 25.0), (75.0, 25.0)]), [RED, RED]);
}

#[test]
fn another_source_takes_the_place_of_the_first() {
    let (first, second) = (surface_sender(), surface_sender());
    let other = state(false);
    let mut app = show({
        let (first, second, other) = (Rc::clone(&first), Rc::clone(&second), other.clone());
        move |cx| {
            let source = if cx.read(&other) { &second } else { &first };
            let on = surface(source).size(100.0, 100.0);
            on.background(Color::rgb(0x0000ff)).into_element()
        }
    });
    app.advance(TICK);
    first.send(frame(&first.device().unwrap(), [255, 0, 0, 255]));
    app.advance(TICK);
    assert_eq!(app.colors([(50.0, 50.0)]), [RED]);
    other.set(true);
    app.advance(TICK);
    assert_eq!(app.colors([(50.0, 50.0)]), [BLUE]);
}
