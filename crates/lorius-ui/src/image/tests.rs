/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::channel;
use std::time::Duration;

use lorius_gfx::{Alpha, ChromaSiting, Color, Device, Rect, Size, Yuv, YuvMatrix, YuvRange};

use super::decode::{Decoders, Encoded};
use super::pixels::Raster;
use super::store::Images;
use super::{Extent, Image, ImageStatus};
use crate::automation::{TestApp, open};
use crate::*;

const PNG: &[u8] = include_bytes!("../../tests/pictures/colors.png");
const WEBP: &[u8] = include_bytes!("../../tests/pictures/colors.webp");
const TURNED_WEBP: &[u8] = include_bytes!("../../tests/pictures/turned.webp");
const WIDE: &[u8] = include_bytes!("../../tests/pictures/wide.png");

const RED: [u8; 4] = [0, 0, 255, 255];
const GREEN: [u8; 4] = [0, 255, 0, 255];
const BLUE: [u8; 4] = [255, 0, 0, 255];
const WHITE: [u8; 4] = [255; 4];

struct Page<F>(F);

impl<F: Fn(&mut ViewCx) -> Element + 'static> Component for Page<F> {
    type State = ();

    fn init(&self, _: &mut InitCx) {}

    fn view(&self, _: &(), cx: &mut ViewCx) -> Element {
        // The root is as large as the window.
        column([(self.0)(cx)])
    }
}

/// In a window of 200 by 100.
fn show(view: impl Fn(&mut ViewCx) -> Element + 'static) -> TestApp {
    open(Page(view), 200.0, 100.0)
}

/// Rows of colors as RGB, each `side` pixels wide and high.
fn squares<const N: usize>(rows: &[[[u8; 3]; N]], side: usize) -> Image {
    let row = |row: &[[u8; 3]; N]| row.iter().flat_map(|c| c.repeat(side)).collect::<Vec<u8>>();
    let data = rows.iter().flat_map(|r| row(r).repeat(side)).collect();
    Image::pixels(Pixels {
        format: PixelFormat::Rgb8,
        alpha: Alpha::Opaque,
        width: (N * side) as u32,
        height: (rows.len() * side) as u32,
        planes: vec![Plane {
            data,
            bytes_per_row: N * side * 3,
        }],
    })
}

fn red_green_blue() -> Image {
    squares(&[[[255, 0, 0], [0, 255, 0], [0, 0, 255]]], 10)
}

/// Decoded by what is always there, premultiplied.
fn decoded(data: &[u8]) -> (Extent, Vec<u8>) {
    let encoded = Encoded::new(Arc::new(data.to_vec().into()), None);
    let mut picture = Decoders::default().open(&encoded).unwrap();
    let size = picture.size();
    let pixels = picture.draw(size).unwrap();
    match pixels.raster(size).unwrap() {
        Raster::Color(levels) => (size, levels.all[0].bytes.clone()),
        other => panic!("{other:?}"),
    }
}

/// A picture of 2 by 3 pixels, which are 0, 40, 80, 120, 160 and 200 in rows.
fn tiff(orientation: u16) -> Vec<u8> {
    const ENTRIES: [(u16, u16, u32); 10] = [
        (256, 3, 2),
        (257, 3, 3),
        (258, 3, 8),
        (259, 3, 1),
        (262, 3, 1),
        (273, 4, 8),
        (274, 3, 0),
        (277, 3, 1),
        (278, 3, 3),
        (279, 4, 6),
    ];
    let mut file = b"II\x2a\0\x10\0\0\0\0\x28\x50\x78\xa0\xc8\0\0".to_vec();
    file.extend((ENTRIES.len() as u16).to_le_bytes());
    for (tag, kind, value) in ENTRIES {
        let value = if tag == 274 {
            orientation.into()
        } else {
            value
        };
        file.extend(tag.to_le_bytes());
        file.extend(kind.to_le_bytes());
        file.extend(1u32.to_le_bytes());
        file.extend(value.to_le_bytes());
    }
    file.extend([0; 4]);
    file
}

#[test]
fn files_are_decoded_with_their_alpha() {
    let expected = [255, 0, 0, 255, 0, 128, 0, 128, 0, 0, 255, 255, 0, 0, 0, 0];
    for data in [PNG, WEBP] {
        let (size, pixels) = decoded(data);
        assert_eq!(size, (2, 2));
        let near = |(a, b): (&u8, &u8)| a.abs_diff(*b) <= 1;
        assert!(pixels.iter().zip(&expected).all(near), "{pixels:?}");
    }
}

#[test]
fn files_are_turned_as_they_say() {
    let grays = |orientation| {
        let (size, pixels) = decoded(&tiff(orientation));
        let grays: Vec<u8> = pixels.iter().step_by(4).copied().collect();
        (size, grays)
    };
    let (a, b, c, d, e, f) = (0, 40, 80, 120, 160, 200);
    for (orientation, size, expected) in [
        (1, (2, 3), [a, b, c, d, e, f]),
        (2, (2, 3), [b, a, d, c, f, e]),
        (3, (2, 3), [f, e, d, c, b, a]),
        (4, (2, 3), [e, f, c, d, a, b]),
        (5, (3, 2), [a, c, e, b, d, f]),
        (6, (3, 2), [e, c, a, f, d, b]),
        (7, (3, 2), [f, d, b, e, c, a]),
        (8, (3, 2), [b, d, f, a, c, e]),
    ] {
        let (found, pixels) = grays(orientation);
        assert_eq!(found, size, "{orientation}");
        let near = |(a, b): (&u8, &u8)| a.abs_diff(*b) <= 1;
        assert!(
            pixels.iter().zip(&expected).all(near),
            "{orientation}: {pixels:?}"
        );
    }
    let (size, pixels) = decoded(TURNED_WEBP);
    assert_eq!(size, (1, 2));
    assert_eq!(pixels, [255, 0, 0, 255, 0, 0, 255, 255]);
}

#[test]
fn colors_of_a_profile_become_srgb() {
    let (_, pixels) = decoded(WIDE);
    let near = |(a, b): (&u8, &u8)| a.abs_diff(*b) <= 2;
    assert!(
        pixels.iter().zip(&[216, 92, 26, 255]).all(near),
        "{pixels:?}"
    );
}

#[test]
fn large_files_are_decoded_smaller() {
    let encoded = Encoded::new(Arc::new(tiff(6).into()), None);
    let mut picture = Decoders::default().open(&encoded).unwrap();
    let pixels = picture.draw((1, 1)).unwrap();
    assert!((pixels.width, pixels.height) <= (2, 1), "{pixels:?}");
    assert_eq!(pixels.raster((1, 1)).unwrap().size(), (1, 1));
}

#[test]
fn pictures_show_in_every_format() {
    let yuv = Yuv {
        matrix: YuvMatrix::Bt709,
        range: YuvRange::Limited,
        siting: ChromaSiting::Left,
    };
    // Green.
    let (y, cb, cr) = (173, 42, 26);
    let plane = |bytes: &[u8], times| (bytes.repeat(times), bytes.len() * times);
    let high = |bytes: &[u8]| -> Vec<u8> {
        let wide = bytes.iter().map(|&b| u16::from(b) << 8);
        wide.flat_map(u16::to_ne_bytes).collect()
    };
    for (format, planes) in [
        (PixelFormat::Rgba8, vec![plane(&[0, 255, 0, 255], 2)]),
        (
            PixelFormat::Nv12(yuv),
            vec![plane(&[y], 2), plane(&[cb, cr], 1)],
        ),
        (
            PixelFormat::Nv21(yuv),
            vec![plane(&[y], 2), plane(&[cr, cb], 1)],
        ),
        (
            PixelFormat::I420(yuv),
            vec![plane(&[y], 2), plane(&[cb], 1), plane(&[cr], 1)],
        ),
        (
            PixelFormat::I422(yuv),
            vec![plane(&[y], 2), plane(&[cb], 1), plane(&[cr], 1)],
        ),
        (
            PixelFormat::I444(yuv),
            vec![plane(&[y], 2), plane(&[cb], 2), plane(&[cr], 2)],
        ),
        (
            PixelFormat::P010(yuv),
            vec![plane(&high(&[y]), 2), plane(&high(&[cb, cr]), 1)],
        ),
        (PixelFormat::Yuy2(yuv), vec![plane(&[y, cb, y, cr], 1)]),
        (PixelFormat::Uyvy(yuv), vec![plane(&[cb, y, cr, y], 1)]),
    ] {
        let planes = planes.into_iter().map(|(data, bytes_per_row)| Plane {
            data,
            bytes_per_row,
        });
        let shown = Image::pixels(Pixels {
            format,
            alpha: Alpha::Opaque,
            width: 2,
            height: 1,
            planes: planes.collect(),
        });
        let mut app = show(move |_| image(shown.clone()).size(100.0, 50.0));
        let [color, beside] = app.colors([(50.0, 25.0), (50.0, 75.0)]);
        let near = color.iter().zip(&GREEN).all(|(a, b)| a.abs_diff(*b) <= 3);
        assert!(near, "{format:?}: {color:?}");
        assert_eq!(beside, WHITE);
    }
}

#[test]
fn a_picture_has_its_own_size_or_keeps_its_shape() {
    let picture = red_green_blue();
    let mut app = show(move |_| {
        let shown = |name| image(picture.clone()).label(name);
        column([
            shown("own"),
            shown("wide").width(60.0),
            shown("high").height(5.0).padding(1.0),
            shown("most").max_width(15.0),
            image(picture.clone().density(2.0)).label("dense"),
            shown("both").size(12.0, 12.0),
        ])
    });
    for (name, width, height) in [
        ("own", 30.0, 10.0),
        ("wide", 60.0, 20.0),
        ("high", 11.0, 5.0),
        ("most", 15.0, 5.0),
        ("dense", 15.0, 5.0),
        ("both", 12.0, 12.0),
    ] {
        let frame = app.find(&format!("image '{name}'")).frame();
        assert_eq!((frame.width, frame.height), (width, height), "{name}");
    }
}

#[test]
fn a_picture_fits_its_box_as_it_says() {
    let picture = red_green_blue();
    let shown = move |fit: Fit, x: f32| {
        let picture = picture.clone();
        let mut app = show(move |_| {
            image(picture.clone())
                .fit(fit)
                .anchor(x, 0.5)
                .size(60.0, 60.0)
        });
        app.colors([(5.0, 30.0), (30.0, 30.0), (55.0, 30.0), (30.0, 5.0)])
    };
    assert_eq!(shown(Fit::Contain, 0.5), [RED, GREEN, BLUE, WHITE]);
    assert_eq!(shown(Fit::Cover, 0.5), [GREEN; 4]);
    assert_eq!(shown(Fit::Cover, 0.0), [RED; 4]);
    assert_eq!(shown(Fit::Stretch, 0.5), [RED, GREEN, BLUE, GREEN]);
    assert_eq!(shown(Fit::Natural, 0.5), [WHITE, GREEN, WHITE, WHITE]);
}

#[test]
fn a_picture_stays_inside_the_border_and_its_corners() {
    let picture = squares(&[[[255, 0, 0]]], 4);
    let mut app = show(move |_| {
        image(picture.clone())
            .size(80.0, 80.0)
            .radius(40.0)
            .border(4.0, Color::rgb(0x0000ff))
    });
    let points = [(40.0, 40.0), (3.0, 3.0), (2.0, 40.0), (6.0, 40.0)];
    assert_eq!(app.colors(points), [RED, WHITE, BLUE, RED]);
}

#[test]
fn enlarged_pixels_can_be_squares() {
    let picture = squares(&[[[255, 0, 0], [0, 0, 255]]], 1);
    let beside_the_edge = |pixelated: bool| {
        let picture = picture.clone();
        let mut app = show(move |_| {
            let shown = image(picture.clone()).size(100.0, 50.0);
            if pixelated { shown.pixelated() } else { shown }
        });
        app.colors([(48.0, 25.0), (52.0, 25.0)])
    };
    assert_eq!(beside_the_edge(true), [RED, BLUE]);
    assert_ne!(beside_the_edge(false), [RED, BLUE]);
}

#[test]
fn a_canvas_draws_pictures_too() {
    let picture = red_green_blue();
    let sizes = Rc::new(RefCell::new(Vec::new()));
    let seen = Rc::clone(&sizes);
    let mut app = show(move |_| {
        let (picture, seen) = (picture.clone(), Rc::clone(&seen));
        canvas(move |painter, size| {
            seen.borrow_mut().push(painter.picture_size(&picture));
            let half = Rect::new(size.width / 2.0, 0.0, size.width / 2.0, size.height);
            painter.picture(&picture, half, Fit::Cover);
        })
        .size(120.0, 60.0)
    });
    assert_eq!(app.colors([(30.0, 30.0), (90.0, 30.0)]), [WHITE, GREEN]);
    let own = Size {
        width: 30.0,
        height: 10.0,
    };
    assert_eq!(sizes.borrow()[0], Some(own));
}

#[test]
fn views_learn_how_far_a_picture_is() {
    let seen = Rc::new(RefCell::new(Vec::new()));
    let told = Rc::clone(&seen);
    let good = red_green_blue().density(2.0);
    let _app = show(move |cx| {
        let missing = Image::file("there/is/no/such.png");
        let garbage = Image::encoded(b"not a picture");
        *told.borrow_mut() = vec![
            cx.image_status(&good),
            cx.image_status(&missing),
            cx.image_status(&garbage),
        ];
        column([image(missing), image(garbage)])
    });
    let seen = seen.borrow();
    let own = Size {
        width: 15.0,
        height: 5.0,
    };
    assert_eq!(seen[0], ImageStatus::Ready(own));
    assert!(matches!(seen[1], ImageStatus::Failed(_)));
    assert!(matches!(seen[2], ImageStatus::Failed(_)));
}

/// Takes what starts with its name, and draws one color just as large as asked.
struct Plain {
    name: &'static [u8],
    color: [u8; 3],
    opened: Arc<AtomicU32>,
    drawn: Arc<AtomicU32>,
}

impl Plain {
    fn new(name: &'static [u8], color: [u8; 3]) -> Self {
        Self {
            name,
            color,
            opened: Arc::default(),
            drawn: Arc::default(),
        }
    }
}

struct PlainPicture([u8; 3], Arc<AtomicU32>);

impl Decoder for Plain {
    fn accepts(&self, encoded: &Encoded) -> bool {
        encoded.data().starts_with(self.name)
    }

    fn open(&self, encoded: Encoded) -> Result<Box<dyn Picture>, String> {
        self.opened.fetch_add(1, Ordering::Relaxed);
        match encoded.data().last() {
            Some(b'!') => panic!("on purpose"),
            Some(b'?') => Err("on purpose".into()),
            _ => Ok(Box::new(PlainPicture(self.color, Arc::clone(&self.drawn)))),
        }
    }
}

impl Picture for PlainPicture {
    fn size(&self) -> (u32, u32) {
        (20, 20)
    }

    fn draw(&mut self, (width, height): (u32, u32)) -> Result<Pixels, String> {
        self.1.fetch_add(1, Ordering::Relaxed);
        Ok(Pixels {
            format: PixelFormat::Rgb8,
            alpha: Alpha::Opaque,
            width,
            height,
            planes: vec![Plane {
                data: self.0.repeat((width * height) as usize),
                bytes_per_row: width as usize * 3,
            }],
        })
    }
}

#[test]
fn the_decoder_registered_last_goes_first_and_alone() {
    let mut app = TestApp::start(|app| {
        app.register_decoder(Plain::new(b"", [255, 0, 0]));
        app.register_decoder(Plain::new(b"b", [0, 0, 255]));
        let page = Page(|_: &mut ViewCx| -> Element {
            let shown = |data: &'static [u8]| image(Image::encoded(data));
            row([
                shown(b"b"),
                shown(b"a"),
                shown(PNG),
                shown(b"b?").size(20.0, 20.0),
                shown(b"b!").size(20.0, 20.0),
            ])
        });
        app.open(window("Test").size(200.0, 100.0), page);
    });
    let shown = app.colors([10.0, 30.0, 50.0, 70.0, 90.0].map(|x| (x, 10.0)));
    assert_eq!(shown, [BLUE, RED, RED, WHITE, WHITE]);
}

#[test]
fn windows_change_to_the_variant_for_them() {
    let one = |color| squares(&[[color]], 40);
    let all = [
        Variant::new(one([255, 0, 0])),
        Variant::new(one([0, 255, 0])).scale(2.0),
        Variant::new(one([0, 0, 255])).appearance(Appearance::Dark),
        Variant::new(Image::file("there/is/no/such.png")).language("ja"),
    ];
    let picture = Image::variants(all);
    let sizes = Rc::new(RefCell::new(Vec::new()));
    let told = Rc::clone(&sizes);
    let mut app = show(move |cx| {
        told.borrow_mut().push(cx.image_status(&picture));
        image(picture.clone())
    });
    let ready = |side| {
        let own = Size {
            width: side,
            height: side,
        };
        Some(ImageStatus::Ready(own))
    };
    app.change(|metrics| metrics.scale = 1.0);
    assert_eq!(app.colors([(5.0, 5.0)]), [RED]);
    assert_eq!(sizes.borrow().last().cloned(), ready(40.0));
    app.change(|metrics| metrics.scale = 2.0);
    assert_eq!(app.colors([(5.0, 5.0)]), [GREEN]);
    assert_eq!(sizes.borrow().last().cloned(), ready(20.0));
    app.set_appearance(Appearance::Dark);
    assert_eq!(app.colors([(5.0, 5.0)]), [BLUE]);
    app.set_appearance(Appearance::Light);
    assert_eq!(app.colors([(5.0, 5.0)]), [GREEN]);
}

const SVG: &str = r##"<?xml version="1.0"?>
<svg xmlns="http://www.w3.org/2000/svg" width="40" height="20">
  <rect width="20" height="20" fill="#f00"/>
  <rect x="20" width="20" height="20" fill="#00f" fill-opacity="0.5"/>
</svg>"##;

#[test]
fn svg_is_drawn_as_large_as_it_shows() {
    let picture = Image::encoded(SVG.as_bytes());
    let mut app = show(move |_| image(picture.clone()).width(160.0));
    let [left, right, below] = app.colors([(79.0, 40.0), (81.0, 40.0), (80.0, 90.0)]);
    assert_eq!([left, below], [RED, WHITE]);
    assert!(right[0] == 255 && right[2].abs_diff(127) <= 2, "{right:?}");
}

#[test]
fn svg_reads_no_other_files_but_shows_those_within() {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/pictures/colors.png");
    let within = "data:image/svg+xml,%3Csvg xmlns='http://www.w3.org/2000/svg' width='9' \
        height='9'%3E%3Crect width='9' height='9' fill='red'/%3E%3C/svg%3E";
    for (href, expected) in [(path, 0), (within, 255)] {
        let svg = format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="8" height="8">
            <image href="{href}" width="8" height="8"/></svg>"#
        );
        let (_, pixels) = decoded(svg.as_bytes());
        assert_eq!(pixels[3], expected, "{href}");
    }
}

#[test]
fn a_picture_is_read_once_and_let_go_when_nothing_shows_it() {
    let decoder = Plain::new(b"plain", [0, 255, 0]);
    let (opened, drawn) = (Arc::clone(&decoder.opened), Arc::clone(&decoder.drawn));
    let count = |of: &AtomicU32| of.load(Ordering::Relaxed);
    let images = Images::default();
    images.register(decoder);
    let device = Device::new().unwrap();
    let picture = Image::encoded(b"plain");

    let entry = images.entry(&picture);
    assert!(Rc::ptr_eq(&entry, &images.entry(&Image::encoded(b"plain"))));
    assert_eq!((count(&opened), count(&drawn)), (1, 0));

    let show = |size| images.drawn(&entry, size, &device).unwrap();
    let shown = show((30, 30));
    assert!(Rc::ptr_eq(&shown, &show((30, 30))));
    assert_eq!(shown.size, (30, 30));
    assert_eq!(show((31, 31)).size, (31, 31));
    assert_eq!(count(&drawn), 2);

    for _ in 0..500 {
        images.begin_frame();
    }
    assert!(Rc::ptr_eq(&shown, &show((30, 30))), "it is still held");
    images.forget_device();
    assert!(!Rc::ptr_eq(&shown, &show((30, 30))));
    assert_eq!(count(&drawn), 3);

    drop(entry);
    images.begin_frame();
    images.entry(&picture);
    assert_eq!(count(&opened), 1, "it may show again soon");
    for _ in 0..500 {
        images.begin_frame();
    }
    images.entry(&picture);
    assert_eq!(count(&opened), 2);
}

#[test]
fn pixels_are_not_drawn_again_for_each_size() {
    let images = Images::default();
    let device = Device::new().unwrap();
    let entry = images.entry(&squares(&[[[9; 3]; 2]], 50));
    let show = |size| images.drawn(&entry, size, &device).unwrap();
    let small = show((40, 20));
    assert_eq!(small.size, (50, 25));
    assert!(Rc::ptr_eq(&small, &show((45, 22))));
    let whole = show((90, 45));
    assert_eq!(whole.size, (100, 50));
    let larger = show((400, 200));
    assert_eq!(larger.size, (100, 50));
    assert!(Rc::ptr_eq(&larger, &show((500, 250))));
}

#[test]
fn threads_read_pictures_and_tell() {
    let images = Images::default();
    let (waker, woken) = channel();
    images.start(Arc::new(move || {
        let _ = waker.send(());
    }));
    let device = Device::new().unwrap();
    let wait = || {
        woken.recv_timeout(Duration::from_secs(20)).unwrap();
        images.receive();
    };
    let entry = images.entry(&Image::encoded(PNG));
    assert_eq!(entry.size(), None);
    assert!(images.is_loading());
    wait();
    assert_eq!(entry.size(), Some((2, 2)));
    assert!(!images.is_loading());
    let before = images.changes();
    assert!(images.drawn(&entry, (2, 2), &device).is_none());
    assert!(images.drawn(&entry, (2, 2), &device).is_none());
    wait();
    assert_ne!(images.changes(), before);
    let shown = images.drawn(&entry, (2, 2), &device).unwrap();
    assert_eq!(shown.size, (2, 2));
}
