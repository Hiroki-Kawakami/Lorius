/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

//! Lines and curves, compared with what each point of a pixel tells of itself.

mod common;

use common::{Gpu, Image, assert_golden};
use lorius_gfx::{
    Canvas, Cap, Color, Corners, Join, Layer, LayerPlace, LinearGradient, Path, Point, Rect, Shape,
    Stroke,
};

const DARK: Color = Color::rgb(0x1b1d1f);
const WHITE: Color = Color::rgb(0xffffff);
const BLACK: Color = Color::rgb(0);
const BLUE: Color = Color::rgb(0x3a6fb5);
const SIDE: u32 = 80;

fn at(x: f32, y: f32) -> Point {
    Point { x, y }
}

fn draw(gpu: &Gpu, scale: f32, draw: impl FnOnce(&mut Canvas)) -> Image {
    let mut canvas = Canvas::new(scale);
    draw(&mut canvas);
    gpu.draw(SIDE, SIDE, BLACK, &canvas)
}

/// That `image` is as white in each pixel as the share of its points that `covers` tells, but
/// for `most`.
fn assert_covers(name: &str, image: &Image, scale: f32, most: f32, covers: impl Fn(Point) -> bool) {
    assert_mostly_covers(name, image, scale, most, 0, covers);
}

/// As [`assert_covers`], but `few` pixels may be whiter: where edges of what overlaps share one,
/// both sides count in full.
fn assert_mostly_covers(
    name: &str,
    image: &Image,
    scale: f32,
    most: f32,
    few: usize,
    covers: impl Fn(Point) -> bool,
) {
    const FINE: u32 = 12;
    let (mut worst, mut whiter) = ((0.0, 0, 0, 0.0, 0.0), 0);
    for (x, y) in (0..SIDE).flat_map(|x| (0..SIDE).map(move |y| (x, y))) {
        let share = |fine: u32| {
            let points = (0..fine * fine).filter(|i| {
                let part = |i: u32| (i as f32 + 0.5) / fine as f32;
                let (across, down) = (part(i % fine), part(i / fine));
                covers(at((x as f32 + across) / scale, (y as f32 + down) / scale))
            });
            points.count() as f32 / (fine * fine) as f32
        };
        let drawn = f32::from(image.at(x, y)[1]) / 255.0;
        // Most pixels have no edge in them, which a few points tell.
        let expected = match share(3) {
            plain if plain == drawn && plain.fract() == 0.0 => plain,
            _ => share(FINE),
        };
        let off = (drawn - expected).abs();
        if drawn - expected > most && whiter < few {
            whiter += 1;
        } else if off > worst.0 {
            worst = (off, x, y, drawn, expected);
        }
    }
    let (off, x, y, drawn, expected) = worst;
    if off > most {
        let place = std::path::PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("path.png");
        image.save(&place);
        panic!(
            "{name}: {drawn} instead of {expected} at ({x}, {y}); drew {}",
            place.display()
        );
    }
}

fn star() -> Path {
    let corner = |i: i32| {
        let (sin, cos) = (i as f32 * 144.0).to_radians().sin_cos();
        at(20.3 + 17.0 * sin, 20.1 - 17.0 * cos)
    };
    Path::lines((0..5).map(corner)).close()
}

#[test]
fn fills_cover_what_is_in_them() {
    let gpu = Gpu::new();
    let ring = Path::arc(at(20.0, 20.0), 17.0, 0.0, 360.0);
    let hole = Path::arc(at(22.0, 19.0), 8.0, 360.0, 0.0);
    let drop = Path::from(at(20.0, 2.0))
        .curve_to(at(20.0, 14.0), at(38.0, 20.0), at(30.0, 32.0))
        .quad_to(at(20.0, 44.0), at(10.0, 32.0))
        .line_to(at(4.0, 11.0));
    let paths = [
        ("ring", ring.with(&hole)),
        ("star", star()),
        ("star with a hole", star().even_odd()),
        ("drop", drop),
        (
            "on pixels",
            Path::lines([at(0.0, 8.0), at(16.0, 8.0), at(16.0, 24.0), at(0.0, 24.0)]),
        ),
        (
            "sliver",
            Path::lines([at(1.0, 1.0), at(39.0, 20.0), at(1.0, 1.4)]),
        ),
        ("beyond", Path::arc(at(-20.0, 20.0), 45.0, 0.0, 360.0)),
    ];
    for (name, path) in &paths {
        for scale in [1.0, 2.0] {
            let image = draw(&gpu, scale, |canvas| canvas.fill(path, WHITE));
            assert_mostly_covers(name, &image, scale, 0.06, 10, |point| path.contains(point));
        }
    }
}

#[test]
fn round_strokes_cover_what_is_near_their_lines() {
    let gpu = Gpu::new();
    let wild = Path::from(at(5.0, 30.0))
        .curve_to(at(60.0, -20.0), at(-20.0, -10.0), at(33.0, 33.0))
        .line_to(at(10.0, 34.0))
        .line_to(at(30.0, 35.0));
    let tight = Path::from(at(10.0, 20.0)).curve_to(at(40.0, 18.0), at(40.0, 22.0), at(10.0, 21.0));
    let dot = Path::from(at(20.0, 20.0)).line_to(at(20.0, 20.0));
    let paths = [
        ("wild", wild),
        ("tight", tight),
        ("small", Path::arc(at(20.0, 20.0), 3.0, 0.0, 360.0)),
        ("star", star()),
        ("dot", dot),
    ];
    for (name, path) in &paths {
        for (scale, width) in [(1.0, 1.0), (1.0, 5.0), (2.0, 2.5), (2.0, 11.0)] {
            let stroke = Stroke::width(width).cap(Cap::Round).join(Join::Round);
            let image = draw(&gpu, scale, |canvas| canvas.stroke(path, &stroke, WHITE));
            let name = format!("{name} of {width} at {scale}");
            assert_mostly_covers(&name, &image, scale, 0.08, 40, |point| {
                path.distance(point) <= width / 2.0
            });
        }
    }
}

#[test]
fn ends_and_corners_are_as_told() {
    let gpu = Gpu::new();
    let image =
        |stroke: Stroke, path: &Path| draw(&gpu, 1.0, |canvas| canvas.stroke(path, &stroke, WHITE));
    let within = |x: [f32; 2], y: [f32; 2]| {
        move |p: Point| x[0] <= p.x && p.x <= x[1] && y[0] <= p.y && p.y <= y[1]
    };
    let line = Path::lines([at(10.0, 20.0), at(30.0, 20.0)]);
    let butt = image(Stroke::width(6.0), &line);
    assert_covers("butt", &butt, 1.0, 0.01, within([10.0, 30.0], [17.0, 23.0]));
    let square = image(Stroke::width(6.0).cap(Cap::Square), &line);
    assert_covers(
        "square",
        &square,
        1.0,
        0.01,
        within([7.0, 33.0], [17.0, 23.0]),
    );

    let corner = Path::lines([at(10.0, 40.0), at(10.0, 10.0), at(40.0, 10.0)]);
    let both =
        |p: Point| within([7.0, 13.0], [10.0, 40.0])(p) || within([10.0, 40.0], [7.0, 13.0])(p);
    let miter = image(Stroke::width(6.0), &corner);
    let outer = within([7.0, 10.0], [7.0, 10.0]);
    assert_covers("miter", &miter, 1.0, 0.01, |p| both(p) || outer(p));
    let bevel = image(Stroke::width(6.0).join(Join::Bevel), &corner);
    assert_covers("bevel", &bevel, 1.0, 0.05, |p| {
        both(p) || outer(p) && p.x + p.y >= 17.0
    });
    let round = image(Stroke::width(6.0).join(Join::Round), &corner);
    assert_covers("round", &round, 1.0, 0.1, |p| {
        both(p) || (p.x - 10.0).hypot(p.y - 10.0) <= 3.0
    });

    let sharp = Path::lines([at(10.0, 20.0), at(40.0, 20.0), at(10.0, 22.0)]);
    assert_eq!(
        image(Stroke::width(4.0), &sharp).at(44, 20)[1],
        0,
        "too long a point"
    );
    let closed = Path::lines([
        at(10.0, 10.0),
        at(30.0, 10.0),
        at(30.0, 30.0),
        at(10.0, 30.0),
    ]);
    let closed = image(Stroke::width(4.0), &closed.close());
    let frame =
        |p: Point| within([8.0, 32.0], [8.0, 32.0])(p) && !within([12.0, 28.0], [12.0, 28.0])(p);
    assert_covers("closed", &closed, 1.0, 0.01, frame);
}

#[test]
fn dashes_go_on_around_corners() {
    let gpu = Gpu::new();
    let line = Path::lines([at(0.0, 10.0), at(40.0, 10.0)]);
    let shown = |stroke: &Stroke, path: &Path, points: &[(u32, u32)]| {
        let image = draw(&gpu, 1.0, |canvas| canvas.stroke(path, stroke, WHITE));
        let is_white = |(x, y): &(u32, u32)| image.at(*x, *y)[1] > 127;
        points.iter().map(is_white).collect::<Vec<bool>>()
    };
    let across: Vec<(u32, u32)> = (0..12).map(|i| (i * 2, 10)).collect();
    let stroke = Stroke::width(2.0).dashes([4.0, 2.0]);
    let of_three = |i: usize, off: usize| (i * 2 + off) % 6 < 4;
    let expected: Vec<bool> = (0..12).map(|i| of_three(i, 0)).collect();
    assert_eq!(shown(&stroke, &line, &across), expected);
    let expected: Vec<bool> = (0..12).map(|i| of_three(i, 2)).collect();
    assert_eq!(
        shown(&stroke.clone().dash_offset(-4.0), &line, &across),
        expected
    );
    // Three lengths go on the other way around the second time.
    let odd = Stroke::width(2.0).dashes([4.0, 2.0, 2.0]);
    let expected = [true, true, false, true, false, false, true, false];
    assert_eq!(shown(&odd, &line, &across[..8]), expected);
    let none = Stroke::width(2.0).dashes([0.0, 0.0]);
    assert!(shown(&none, &line, &across).iter().all(|is| *is));

    let square = Path::lines([
        at(10.0, 10.0),
        at(30.0, 10.0),
        at(30.0, 30.0),
        at(10.0, 30.0),
    ]);
    let around = Stroke::width(4.0).dashes([10.0, 10.0]).dash_offset(5.0);
    let corners = [(8, 8), (31, 8), (31, 31), (8, 31)];
    assert_eq!(shown(&around, &square.clone().close(), &corners), [true; 4]);
    let between = [(20, 10), (30, 20), (20, 30), (10, 20)];
    assert_eq!(shown(&around, &square.close(), &between), [false; 4]);

    let dots = Stroke::width(4.0).cap(Cap::Round).dashes([0.0, 8.0]);
    let image = draw(&gpu, 1.0, |canvas| canvas.stroke(&line, &dots, WHITE));
    assert_covers("dots", &image, 1.0, 0.1, |p| {
        (0..5).any(|i| (p.x - i as f32 * 8.0).hypot(p.y - 10.0) <= 2.0)
    });
}

#[test]
fn a_line_that_crosses_itself_shines_through_once() {
    let gpu = Gpu::new();
    let cross = Path::lines([at(5.0, 5.0), at(35.0, 35.0), at(35.0, 5.0), at(5.0, 35.0)]);
    let image = draw(&gpu, 2.0, |canvas| {
        canvas.stroke(&cross, &Stroke::width(6.0), WHITE.alpha(0.5));
    });
    assert_eq!(image.at(40, 40), image.at(20, 20));
    assert_eq!(image.at(40, 40)[1], 128);
}

#[test]
fn thin_lines_are_a_pixel_wide_and_fainter() {
    let gpu = Gpu::new();
    let line = Path::lines([at(0.0, 10.5), at(40.0, 10.5)]);
    let image = draw(&gpu, 1.0, |canvas| {
        canvas.stroke(&line, &Stroke::width(0.5), WHITE);
        canvas.shape(
            Rect::new(0.0, 20.0, 40.0, 0.5),
            &Shape {
                fill: WHITE.into(),
                ..Shape::default()
            },
        );
    });
    assert_eq!(image.at(20, 10), image.at(20, 20));
    assert_eq!(image.at(20, 9)[1], 0);
}

#[test]
fn nothing_comes_of_what_has_no_place() {
    let gpu = Gpu::new();
    let line = Path::lines([at(0.0, 10.0), at(f32::NAN, 10.0), at(40.0, 40.0)]);
    let far = Path::lines([at(1e9, 1e9), at(2e9, 1e9), at(1e9, 2e9)]);
    let image = draw(&gpu, 1.0, |canvas| {
        for path in [&line, &far, &Path::default(), &Path::from(at(5.0, 5.0))] {
            canvas.fill(path, WHITE);
            for width in [2.0, 0.0, -1.0, f32::NAN] {
                canvas.stroke(path, &Stroke::width(width).cap(Cap::Round), WHITE);
            }
        }
    });
    assert_covers("nothing", &image, 1.0, 0.0, |_| false);
}

#[test]
fn a_layer_with_paths_is_as_sharp_as_without_it() {
    let gpu = Gpu::new();
    let stroke = Stroke::width(2.0);
    let plain = draw(&gpu, 2.0, |canvas| canvas.stroke(&star(), &stroke, WHITE));
    let mut inner = Canvas::new(2.0);
    inner.stroke(&star(), &stroke, WHITE);
    let layer = Layer::new(inner);
    let layered = draw(&gpu, 2.0, |canvas| {
        let place = LayerPlace {
            from: at(0.0, 0.0),
            to: at(0.0, 0.0),
            scale: [1.0; 2],
            rotation: 0.0,
        };
        canvas.clip(Rect::new(0.0, 0.0, 40.0, 40.0), Corners::SQUARE, |canvas| {
            canvas.place_layer(&layer, &place);
        });
    });
    for (x, y) in (0..SIDE).flat_map(|x| (0..SIDE).map(move |y| (x, y))) {
        let (a, b) = (plain.at(x, y), layered.at(x, y));
        assert!(a[1].abs_diff(b[1]) <= 1, "at ({x}, {y}): {b:?} not {a:?}");
    }
}

#[test]
fn paths() {
    let gpu = Gpu::new();
    for scale in [1.0, 1.5, 2.0] {
        let mut canvas = Canvas::new(scale);
        let heights = [30.0, 12.0, 20.0, 44.0, 38.0, 8.0, 16.0, 33.0];
        let points = heights.iter().enumerate();
        let line = Path::smooth(points.map(|(i, &y)| at(4.0 + i as f32 * 12.0, y)));
        let chart = Rect::new(4.0, 4.0, 84.0, 48.0);
        let shade = LinearGradient::new(180.0, &[(0.0, BLUE), (1.0, BLUE.alpha(0.0))]);
        let below = line.clone().line_to(at(88.0, 52.0)).line_to(at(4.0, 52.0));
        canvas.fill(&below.close().gradient_box(chart), shade);
        canvas.stroke(&line, &Stroke::width(1.5).join(Join::Round), WHITE);

        let gauge = Path::arc(at(116.0, 28.0), 18.0, -135.0, 135.0);
        let colors = LinearGradient::new(90.0, &[(0.0, BLUE), (1.0, WHITE)]);
        let wide = Stroke::width(6.0).cap(Cap::Round);
        canvas.stroke(&gauge, &wide, WHITE.alpha(0.15));
        canvas.stroke(
            &Path::arc(at(116.0, 28.0), 18.0, -135.0, 40.0),
            &wide,
            colors,
        );

        let link =
            Path::from(at(4.0, 62.0)).curve_to(at(60.0, 62.0), at(60.0, 84.0), at(116.0, 84.0));
        canvas.stroke(&link, &Stroke::width(2.0), BLUE);
        let dashed = Stroke::width(1.0).dashes([4.0, 3.0]);
        canvas.stroke(&link.moved(at(16.0, 0.0)), &dashed, WHITE);
        canvas.clip(
            Rect::new(4.0, 66.0, 30.0, 20.0),
            Corners::all(6.0),
            |canvas| {
                canvas.fill(&star().moved(at(-2.0, 56.0)).even_odd(), WHITE.alpha(0.6));
            },
        );
        let (width, height) = ((140.0 * scale) as u32, (92.0 * scale) as u32);
        let image = gpu.draw(width, height, DARK, &canvas);
        assert_golden(&format!("paths@{scale}x"), &image);
    }
}
