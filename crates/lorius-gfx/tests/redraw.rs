/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

//! Drawing again only what changed, and from what was drawn before.

use lorius_gfx::{
    Area, Canvas, Color, Corners, Device, Layer, LayerStyle, LinearGradient, Path, Point, Position,
    Rect, Renderer, Shadow, Shape, Stroke, Texture, TextureFormat,
};

/// Large enough for what changes to take less than half.
const SIDE: u32 = 160;
const DARK: Color = Color::rgb(0x1b1d1f);
const WHITE: Color = Color::rgb(0xffffff);
const BLUE: Color = Color::rgb(0x3a6fb5);

struct Gpu {
    device: Device,
    renderer: Renderer,
}

impl Gpu {
    fn new() -> Self {
        let device = Device::new().unwrap();
        Self {
            renderer: Renderer::new(&device).unwrap(),
            device,
        }
    }
}

fn filled(color: Color) -> Shape {
    Shape {
        radius: Corners::all(4.0),
        fill: color.into(),
        border: None,
    }
}

/// Boxes that shine through, some with what else there is, `at` telling where one of them is.
fn scene(canvas: &mut Canvas, at: f32) {
    let gradient = LinearGradient::new(45.0, &[(0.0, BLUE), (1.0, WHITE.alpha(0.2))]);
    for i in 0..5 {
        let shape = Shape {
            fill: gradient.into(),
            ..filled(BLUE)
        };
        canvas.shape(Rect::new(i as f32 * 8.3, 3.0, 12.0, 40.0), &shape);
    }
    let path = Path::arc(Point { x: 20.0, y: 20.0 }, 14.0, 0.0, 270.0);
    let shade = gradient.ends_within(at);
    canvas.fill(&path, WHITE.alpha(0.2 + at / 100.0));
    canvas.stroke(&path, &Stroke::width(3.0), shade);
    let shadow = Shadow {
        offset: Point { x: 1.0, y: 2.0 },
        blur: 5.0,
        color: Color::rgb(0),
    };
    let moving = Rect::new(at, 10.0, 9.0, 9.0);
    canvas.shadow(moving, Corners::all(4.0), &shadow);
    canvas.shape(moving, &filled(WHITE.alpha(0.7)));
    canvas.clip(
        Rect::new(5.0, 20.0, 30.0, 20.0),
        Corners::all(7.0),
        |canvas| {
            canvas.shape(
                Rect::new(at - 4.0, 18.0, 20.0, 12.0),
                &filled(BLUE.alpha(0.6)),
            );
            let style = LayerStyle {
                opacity: 0.6,
                rotation: at,
                pivot: Point { x: 20.0, y: 32.0 },
                ..LayerStyle::default()
            };
            canvas.layer(&style, |canvas| {
                canvas.shape(Rect::new(12.0, 28.0, 16.0, 8.0), &filled(WHITE));
            });
        },
    );
}

fn of(draw: impl FnOnce(&mut Canvas)) -> (Canvas, Position) {
    let mut canvas = Canvas::new(2.0);
    draw(&mut canvas);
    let end = canvas.position();
    (canvas, end)
}

fn start() -> Position {
    Position::default()
}

fn target(gpu: &Gpu) -> Texture {
    let made = gpu.device.texture(SIDE, SIDE, TextureFormat::Target);
    made.unwrap()
}

fn draw_in(gpu: &Gpu, area: &Area, target: &Texture, clear: Color, canvas: &Canvas) {
    let mut commands = gpu.device.commands().unwrap();
    let drawn = gpu
        .renderer
        .draw_in(area, &mut commands, target, clear, canvas);
    drawn.unwrap();
    commands.commit_and_wait().unwrap();
}

fn drawn(gpu: &Gpu, clear: Color, canvas: &Canvas) -> Vec<u8> {
    let target = target(gpu);
    draw_in(gpu, &Area::everything(), &target, clear, canvas);
    target.read()
}

#[test]
fn drawing_where_it_changed_is_as_drawing_all() {
    let gpu = Gpu::new();
    for clear in [DARK, Color::TRANSPARENT] {
        let target = target(&gpu);
        let (mut before, mut end) = of(|canvas| scene(canvas, 0.0));
        draw_in(&gpu, &Area::everything(), &target, clear, &before);
        for at in [0.5, 7.25, 30.0, 31.0] {
            let (now, now_end) = of(|canvas| scene(canvas, at));
            let mut area = Area::default();
            now.add_changes(start()..now_end, &before, start()..end, &mut area);
            assert!(!area.is_empty() && !area.is_everything());
            draw_in(&gpu, &area, &target, clear, &now);
            assert!(target.read() == drawn(&gpu, clear, &now), "at {at}");
            (before, end) = (now, now_end);
        }
    }
}

#[test]
fn a_line_that_changes_is_as_when_all_is_drawn() {
    let gpu = Gpu::new();
    let graph = |last: f32| {
        of(|canvas| {
            let heights = [30.0, 8.0, 22.0, 60.0, 41.0, 50.0, last];
            let points = heights.iter().enumerate();
            let points = points.map(|(i, &y)| Point {
                x: i as f32 * 12.0,
                y,
            });
            canvas.stroke(&Path::smooth(points), &Stroke::width(1.5), WHITE.alpha(0.5));
        })
    };
    let target = target(&gpu);
    let (mut before, mut end) = graph(50.0);
    draw_in(&gpu, &Area::everything(), &target, DARK, &before);
    for last in [20.0, 21.0, 70.0] {
        let (now, now_end) = graph(last);
        let mut area = Area::default();
        now.add_changes(start()..now_end, &before, start()..end, &mut area);
        assert!(!area.is_empty() && !area.is_everything());
        draw_in(&gpu, &area, &target, DARK, &now);
        assert!(target.read() == drawn(&gpu, DARK, &now), "at {last}");
        (before, end) = (now, now_end);
    }
}

#[test]
fn what_is_drawn_the_same_changes_nothing() {
    let draw = |canvas: &mut Canvas| {
        let line = Path::lines([Point { x: 2.0, y: 2.0 }, Point { x: 50.0, y: 31.0 }]);
        canvas.stroke(&line, &Stroke::width(2.0), WHITE);
        let clip = Rect::new(1.0, 1.0, 20.0, 20.0);
        canvas.clip(clip, Corners::all(2.0), |canvas| {
            canvas.shape(Rect::new(3.0, 3.0, 9.0, 9.0), &filled(BLUE));
        });
    };
    let (before, end) = of(draw);
    let (now, now_end) = of(draw);
    let mut area = Area::default();
    now.add_changes(start()..now_end, &before, start()..end, &mut area);
    assert!(area.is_empty(), "{area:?}");
}

#[test]
fn parts_can_be_drawn_again_and_replaced() {
    let gpu = Gpu::new();
    let around = Rect::new(2.0, 2.0, 36.0, 38.0);
    let whole = |at: f32| {
        let mut part = start()..start();
        let mut clip = None;
        let (canvas, _) = of(|canvas| {
            canvas.shape(Rect::new(0.0, 0.0, 45.0, 6.0), &filled(BLUE));
            canvas.clip(around, Corners::all(9.0), |canvas| {
                clip = Some(canvas.current_clip());
                part.start = canvas.position();
                scene(canvas, at);
                part.end = canvas.position();
            });
            canvas.shape(Rect::new(0.0, 36.0, 45.0, 6.0), &filled(WHITE));
        });
        (canvas, part, clip.unwrap())
    };
    let (mut first, part, clip) = whole(3.0);

    let (again, _) = of(|canvas| {
        canvas.shape(Rect::new(0.0, 0.0, 45.0, 6.0), &filled(BLUE));
        // Others of each kind before it.
        canvas.clip(Rect::new(0.0, 0.0, 0.0, 0.0), Corners::SQUARE, |canvas| {
            scene(canvas, 0.0);
        });
        canvas.clip(around, Corners::all(9.0), |canvas| {
            assert!(canvas.is_same_clip(canvas.current_clip(), &first, clip));
            canvas.append(&first, part.clone());
        });
        canvas.shape(Rect::new(0.0, 36.0, 45.0, 6.0), &filled(WHITE));
    });
    assert!(drawn(&gpu, DARK, &again) == drawn(&gpu, DARK, &first));

    let mut other = Canvas::new(1.0);
    other.clear_within(&first, clip);
    scene(&mut other, 20.0);
    assert!(other.position() == part.end - part.start);
    first.replace(part.start, &other);
    assert!(drawn(&gpu, DARK, &first) == drawn(&gpu, DARK, &whole(20.0).0));
}

#[test]
fn a_layer_can_be_put_somewhere_else() {
    let gpu = Gpu::new();
    let inside = |canvas: &mut Canvas, x: f32| {
        canvas.shape(Rect::new(x, 5.0, 12.0, 12.0), &filled(BLUE));
        canvas.shape(Rect::new(x + 6.0, 9.0, 12.0, 12.0), &filled(WHITE));
    };
    let layer = Layer::new(of(|canvas| inside(canvas, 4.0)).0);
    let style = |x: f32, opacity: f32| LayerStyle {
        opacity,
        rotation: 20.0 * opacity,
        pivot: Point { x, y: 13.0 },
        ..LayerStyle::default()
    };
    for (by, opacity) in [(0, 0.5), (15, 0.8), (15, 0.0), (30, 1.0)] {
        let (kept, _) = of(|canvas| {
            let style = style(13.0 + by as f32 / 2.0, opacity);
            canvas.put_layer(&layer, &style, [by, 0]);
        });
        let (anew, _) = of(|canvas| {
            let by = by as f32 / 2.0;
            canvas.layer(&style(13.0 + by, opacity), |canvas| {
                inside(canvas, 4.0 + by)
            });
        });
        let both = [drawn(&gpu, DARK, &kept), drawn(&gpu, DARK, &anew)];
        let near = |(a, b): (&u8, &u8)| a.abs_diff(*b) <= 1;
        assert!(both[0].iter().zip(&both[1]).all(near), "by {by}");
    }
}
