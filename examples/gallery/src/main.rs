/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

//! Everything lorius-ui offers in one window, with a plain look made here.

use std::rc::Rc;

use lorius::gesture::{
    GestureCx, GestureRecognizer, Input, PointerPhase, Response, Wants, WheelUse,
};
use lorius::gfx::{
    Alpha, Border, Cap, Color, Corners, LinearGradient, Path, Point, Rect, Shape, Size, Stroke,
};
use lorius::*;

const TITLE_BAR: f32 = 44.0;
const PHOTO: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../docs/images/kit.png");
const DRAWING: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24">
  <circle cx="12" cy="12" r="11" fill="#5b87f0"/>
  <path d="M7 12.5l3.5 3.5L17 9" fill="none" stroke="#fff" stroke-width="2.5"
    stroke-linecap="round" stroke-linejoin="round"/>
</svg>"##;

#[derive(Clone, Copy)]
struct Colors {
    ground: Color,
    raised: Color,
    line: Color,
    text: Color,
    dim: Color,
    accent: Color,
}

impl Colors {
    fn of(appearance: Appearance) -> Self {
        match appearance {
            Appearance::Light => Self {
                ground: Color::rgb(0xf7f7f8),
                raised: Color::rgb(0xffffff),
                line: Color::rgb(0xd4d4d8),
                text: Color::rgb(0x1c1c1f),
                dim: Color::rgb(0x6b6b73),
                accent: Color::rgb(0x3f6fe0),
            },
            Appearance::Dark => Self {
                ground: Color::rgb(0x1e1e21),
                raised: Color::rgb(0x2c2c30),
                line: Color::rgb(0x414147),
                text: Color::rgb(0xececef),
                dim: Color::rgb(0x9a9aa3),
                accent: Color::rgb(0x5b87f0),
            },
        }
    }
}

fn button(name: &str, colors: Colors, press: impl Fn(&mut EventCx) + 'static) -> Element {
    boxed(name, colors).on_press(press)
}

fn boxed(name: &str, colors: Colors) -> Rc<Flex> {
    row([text(name)])
        .padding_xy(10.0, 4.0)
        .align(Align::Center)
        .justify(Justify::Center)
        .radius(6.0)
        .background(colors.raised)
        .border(1.0, colors.line)
        .when(Condition::HOVERED, |v| v.border(1.0, colors.dim))
        .when(Condition::OPEN, |v| v.background(colors.line))
        .when(Condition::PRESSED, |v| v.background(colors.line))
        .when(Condition::FOCUS_VISIBLE, |v| {
            v.outline(2.0, 1.0, colors.accent)
        })
}

fn field(value: String, placeholder: &str, colors: Colors) -> Rc<TextInput> {
    text_input(value)
        .placeholder(placeholder)
        .padding_xy(8.0, 4.0)
        .radius(6.0)
        .background(colors.raised)
        .border(1.0, colors.line)
        .when(Condition::FOCUSED, |v| v.border(1.0, colors.accent))
}

fn heading(title: &str, colors: Colors) -> Element {
    text(title)
        .text_style(TextStyle {
            size: 11.0,
            weight: 600,
            line_height: 16.0,
            ..TextStyle::default()
        })
        .foreground(colors.dim)
}

/// Boxes that go on in another line, each with a dot over a corner.
fn tags(colors: Colors) -> Element {
    let names = ["stack", "wrap", "baseline", "grid", "split", "transformed"];
    let tags = names.map(|name| {
        let dot = row([]).size(8.0, 8.0).radius(4.0).background(colors.accent);
        stack([
            boxed(name, colors),
            dot.align_self_xy(Align::End, Align::Start),
        ])
    });
    row([]).children(tags).wrap().gap(6.0).label("tags")
}

/// Names and values in columns, with their text on one line, and a swatch down two rows.
fn facts(colors: Colors) -> Element {
    let name = |name: &str| text(name).foreground(colors.dim);
    let large = |value: &str| {
        text(value).text_style(TextStyle {
            size: 24.0,
            line_height: 30.0,
            ..TextStyle::default()
        })
    };
    let swatch = row([]).width(40.0).radius(6.0).background(colors.accent);
    grid([
        grid_row([
            name("Width"),
            row([large("1280"), text("pt")])
                .gap(4.0)
                .align(Align::Baseline),
            swatch.row_span(2).align_self(Align::Stretch),
        ]),
        grid_row([name("Scale"), large("2")]),
        grid_row([text("A note may go across all columns.").column_span(3)]),
    ])
    .columns([GridTrack::fitted().align(Align::End), GridTrack::share(1.0)])
    .align_xy(Align::Stretch, Align::Baseline)
    .gap_xy(12.0, 4.0)
    .label("facts")
}

/// The same facts scaled to boxes of one size.
fn fitted(colors: Colors) -> Element {
    let shown = |fit: Fit, degrees: f32| {
        transformed(facts(colors))
            .rotate(degrees)
            .fit(fit)
            .size(130.0, 70.0)
            .padding(6.0)
            .radius(6.0)
            .background(colors.raised)
    };
    row([
        shown(Fit::Contain, 0.0),
        shown(Fit::Cover, 0.0),
        shown(Fit::Contain, 90.0),
        shown(Fit::ScaleDown, -20.0),
    ])
    .wrap()
    .gap(6.0)
    .label("fitted")
}

/// Boxes in as many columns as there is room for.
fn cards(colors: Colors) -> Element {
    sized(SizedBy::WIDTH, move |width: f32, _: &mut ViewCx| {
        let columns = ((width / 120.0) as usize).clamp(1, 6);
        let names: Vec<_> = (1..=6).map(|i| format!("{i} of {columns}")).collect();
        let lines = names.chunks(columns).map(|line| {
            let cards = line.iter().map(|name| boxed(name, colors));
            grid_row([]).cells(cards)
        });
        grid([])
            .rows(lines)
            .columns(vec![GridTrack::share(1.0); columns])
            .gap(6.0)
    })
    .label("cards")
}

/// A few pixels, each of another color.
fn swatches() -> Image {
    const SIDE: u32 = 8;
    let shade = |at: u32| (at * 255 / (SIDE - 1)) as u8;
    let pixels = (0..SIDE * SIDE).flat_map(|i| [shade(i % SIDE), shade(i / SIDE), 160]);
    Image::pixels(Pixels {
        format: PixelFormat::Rgb8,
        alpha: Alpha::Opaque,
        width: SIDE,
        height: SIDE,
        planes: vec![Plane {
            data: pixels.collect(),
            bytes_per_row: SIDE as usize * 3,
        }],
    })
}

/// What part of the map shows, and what was marked on it.
#[derive(Clone, PartialEq)]
struct Map {
    offset: Point,
    scale: f32,
    marks: Vec<Point>,
}

/// Turns something in 3D with the secondary button or a finger. A click of the button that does
/// not move is one for a menu.
struct Orbit<F> {
    on_turn: F,
}

impl<F: Fn(Point) + 'static> GestureRecognizer for Orbit<F> {
    /// How far it went.
    type State = f32;

    fn wants(&self) -> Wants {
        Wants::none().button(Button::Secondary).fingers(1..=1)
    }

    fn input(&self, moved: &mut f32, input: &Input, cx: &mut GestureCx) -> Response {
        let Input::Pointer(pointer) = input else {
            return Response::Ignore;
        };
        match pointer.phase {
            PointerPhase::Down => *moved = 0.0,
            PointerPhase::Move => {
                *moved += pointer.delta.x.hypot(pointer.delta.y);
                if *moved > 3.0 {
                    (self.on_turn)(pointer.delta);
                }
            }
            PointerPhase::Up if *moved <= 3.0 => cx.secondary_click(pointer.position),
            _ => {}
        }
        Response::Claim
    }
}

struct Gallery;

struct GalleryState {
    name: State<String>,
    greeting: State<String>,
    picked: State<Selection<usize>>,
    dialog: State<bool>,
    level: State<f32>,
    map: State<Map>,
    /// Around the vertical and the horizontal axis, in radians.
    turned: State<(f32, f32)>,
    swatches: Image,
    list: NodeHandle,
}

impl Component for Gallery {
    type State = GalleryState;

    fn init(&self, cx: &mut InitCx) -> GalleryState {
        GalleryState {
            name: state(String::new()),
            greeting: state("Nobody yet".into()),
            picked: state(Selection::multiple()),
            dialog: state(false),
            level: state(0.4),
            map: state(Map {
                offset: Point { x: 0.0, y: 0.0 },
                scale: 1.0,
                marks: Vec::new(),
            }),
            turned: state((0.6, 0.4)),
            swatches: swatches(),
            list: cx.node_handle(),
        }
    }

    fn view(&self, s: &GalleryState, cx: &mut ViewCx) -> Element {
        let appearance = cx.window().appearance;
        let colors = Colors::of(cx.read(&appearance));
        let list_handle = s.list.clone();
        column([
            title_bar([
                text("Gallery")
                    .text_style(TextStyle {
                        weight: 600,
                        ..TextStyle::default()
                    })
                    .grow(1.0),
                button("To the end", colors, move |_| {
                    list_handle.scroll_to(ScrollTarget::end());
                }),
                boxed("Menu", colors)
                    .drop_down(move |_| menu_items(&["New", "Open…", "Save"], colors)),
            ])
            .gap(8.0)
            .padding_xy(12.0, 0.0)
            .background(colors.ground),
            line(colors).height(1.0),
            row([
                self.list(s, colors, cx),
                line(colors).width(1.0),
                self.details(s, colors, cx),
            ])
            .grow(1.0)
            .min_height(0.0)
            .shrink(1.0),
        ])
        .background(colors.ground)
        .foreground(colors.text)
        .opens(&s.dialog, ask_name(s, colors))
    }
}

fn line(colors: Colors) -> Rc<Flex> {
    row([]).background(colors.line)
}

impl Gallery {
    fn list(&self, s: &GalleryState, colors: Colors, cx: &mut ViewCx) -> Element {
        let picked = s.picked.clone();
        collection(
            keyed(0..10_000, |i| *i),
            ListLayout::rows(26.0),
            move |i, _| {
                row([text(format!("Item {i}")).max_lines(1)])
                    .role("row")
                    .align(Align::Center)
                    .padding_xy(8.0, 0.0)
                    .radius(5.0)
                    .when(Condition::HOVERED, |v| v.background(colors.raised))
                    .when(Condition::SELECTED, |v| {
                        v.background(colors.accent).foreground(Color::rgb(0xffffff))
                    })
                    .when(Condition::INACTIVE, |v| {
                        v.background(colors.line).foreground(colors.text)
                    })
            },
        )
        .on_select(&cx.read(&s.picked), move |next, _| picked.set(next))
        .track(&s.list)
        .padding(8.0)
        .width(180.0)
        .scrollbar(colors.dim)
    }

    fn details(&self, s: &GalleryState, colors: Colors, cx: &mut ViewCx) -> Element {
        let (typed, submitted, greeting) = (s.name.clone(), s.name.clone(), s.greeting.clone());
        let asking = s.dialog.clone();
        let content = column([
            heading("Text", colors),
            text(
                "Text wraps where it lacks room. 日本語の文章は単語の間でなくても折り返します。\
                 Emoji keep their colors: 🍎 👨‍👩‍👧 🇯🇵 👍🏽",
            ),
            text("One line only, however long it is, ends with an ellipsis where the room does.")
                .max_lines(1)
                .foreground(colors.dim),
            heading("Input", colors),
            row([
                field(cx.read(&s.name), "Your name", colors)
                    .on_change(move |text, _| typed.set(text.into()))
                    .on_submit(move |_| greeting.set(format!("Hello, {}", submitted.get())))
                    .grow(1.0),
                button("Ask…", colors, move |_| asking.set(true)),
            ])
            .gap(8.0),
            text(cx.read(&s.greeting)).label("greeting"),
            heading("Layout", colors),
            tags(colors),
            facts(colors),
            fitted(colors),
            cards(colors),
            heading("Drawing", colors),
            self.slider(s, colors, cx),
            canvas(move |painter, size| draw_wave(painter, size, colors))
                .height(80.0)
                .radius(6.0)
                .border(1.0, colors.line)
                .clip(),
            canvas(move |painter, size| draw_graph(painter, size, colors)).height(96.0),
            heading("Gestures", colors),
            row([self.map(s, colors, cx), self.cube(s, colors, cx)]).gap(8.0),
            heading("Images", colors),
            row([
                image(Image::file(PHOTO)).height(72.0).label("whole"),
                image(Image::file(PHOTO))
                    .fit(Fit::Cover)
                    .size(72.0, 72.0)
                    .radius(12.0)
                    .border(1.0, colors.line)
                    .label("covering"),
                image(Image::encoded(DRAWING.as_bytes()))
                    .size(72.0, 72.0)
                    .label("drawing"),
                image(s.swatches.clone())
                    .pixelated()
                    .size(72.0, 72.0)
                    .label("swatches"),
            ])
            .gap(8.0),
            heading("Context menu", colors),
            row([text("Click here with the secondary button")])
                .label("ground")
                .padding(12.0)
                .radius(6.0)
                .border(1.0, colors.line)
                .context_menu(move |_| menu_items(&["Copy", "Delete"], colors)),
        ])
        .gap(8.0);
        scroll(Direction::Column, content)
            .padding(16.0)
            .grow(1.0)
            .basis(0.0)
            .scrollbar(colors.dim)
    }

    fn slider(&self, s: &GalleryState, colors: Colors, cx: &mut ViewCx) -> Element {
        let (level, sliding) = (cx.read(&s.level), s.level.clone());
        canvas(move |painter, size| {
            let track = |width: f32| Rect::new(0.0, size.height / 2.0 - 2.0, width, 4.0);
            let filled = |color: Color| Shape {
                radius: Corners::all(2.0),
                fill: color.into(),
                border: None,
            };
            painter.shape(track(size.width), &filled(colors.line));
            painter.shape(track(size.width * level), &filled(colors.accent));
            let knob = Shape {
                radius: Corners::all(7.0),
                fill: Color::rgb(0xffffff).into(),
                border: Some(Border {
                    width: 1.0,
                    fill: colors.dim.into(),
                }),
            };
            let x = level * (size.width - 14.0);
            painter.shape(Rect::new(x, size.height / 2.0 - 7.0, 14.0, 14.0), &knob);
        })
        .role("slider")
        .value(&format!("{:.0}%", level * 100.0))
        .height(20.0)
        .on_drag(move |drag, _| sliding.set((drag.position.x / drag.size.width).clamp(0.0, 1.0)))
    }

    /// Taps mark places, drags and two fingers move it, and pinches and the wheel with a
    /// modifier zoom.
    fn map(&self, s: &GalleryState, colors: Colors, cx: &mut ViewCx) -> Element {
        let map = cx.read(&s.map);
        let value = format!("{:.0}%, {} marks", map.scale * 100.0, map.marks.len());
        let (marking, dragging) = (s.map.clone(), s.map.clone());
        let (panning, zooming) = (s.map.clone(), s.map.clone());
        let shift = |map: &mut Map, by: Point| {
            map.offset.x += by.x;
            map.offset.y += by.y;
        };
        let tap = gesture::tap().on_tap(move |tap, _| {
            marking.update(|map| {
                map.marks.push(Point {
                    x: (tap.position.x - map.offset.x) / map.scale,
                    y: (tap.position.y - map.offset.y) / map.scale,
                });
            });
        });
        let drag = gesture::drag()
            .threshold(4.0)
            .along(Direction::Row)
            .on_drag(move |drag, _| dragging.update(|map| shift(map, drag.delta)));
        let pan_zoom = gesture::pan_zoom()
            .wheel(WheelUse::Scroll)
            .on_pan(move |pan, _| panning.update(|map| shift(map, pan.delta)))
            .on_zoom(move |zoom, _| {
                zooming.update(|map| {
                    let scale = (map.scale * zoom.scale).clamp(0.25, 8.0);
                    let (at, by) = (zoom.position, scale / map.scale);
                    map.offset.x = at.x - (at.x - map.offset.x) * by;
                    map.offset.y = at.y - (at.y - map.offset.y) * by;
                    map.scale = scale;
                });
            });
        canvas(move |painter, size| draw_map(painter, size, &map, colors))
            .label("map")
            .value(&value)
            .height(120.0)
            .grow(1.0)
            .radius(6.0)
            .border(1.0, colors.line)
            .clip()
            .cursor(Cursor::Crosshair)
            .gestures((tap, drag, pan_zoom))
    }

    fn cube(&self, s: &GalleryState, colors: Colors, cx: &mut ViewCx) -> Element {
        let (turned, turning) = (cx.read(&s.turned), s.turned.clone());
        let on_turn = move |by: Point| {
            turning.update(|(across, down)| {
                *across += by.x * 0.01;
                *down += by.y * 0.01;
            });
        };
        canvas(move |painter, size| draw_cube(painter, size, turned, colors))
            .label("cube")
            .size(120.0, 120.0)
            .radius(6.0)
            .border(1.0, colors.line)
            .clip()
            .gestures(Orbit { on_turn })
            .context_menu(move |_| menu_items(&["Front", "Back"], colors))
    }
}

fn dot(painter: &mut Painter, at: Point, radius: f32, color: Color) {
    let frame = Rect::new(at.x - radius, at.y - radius, radius * 2.0, radius * 2.0);
    let shape = Shape {
        radius: Corners::all(radius),
        fill: color.into(),
        border: None,
    };
    painter.shape(frame, &shape);
}

fn draw_map(painter: &mut Painter, size: Size, map: &Map, colors: Colors) {
    const STEP: f32 = 24.0;
    let step = STEP * map.scale.log2().rem_euclid(1.0).exp2();
    let from = |offset: f32| offset.rem_euclid(step);
    let mut y = from(map.offset.y);
    while y < size.height {
        let mut x = from(map.offset.x);
        while x < size.width {
            dot(painter, Point { x, y }, 1.0, colors.dim);
            x += step;
        }
        y += step;
    }
    for mark in &map.marks {
        let at = Point {
            x: mark.x * map.scale + map.offset.x,
            y: mark.y * map.scale + map.offset.y,
        };
        dot(painter, at, 4.0, colors.accent);
    }
}

fn draw_cube(painter: &mut Painter, size: Size, (across, down): (f32, f32), colors: Colors) {
    /// On each edge.
    const DOTS: u8 = 8;
    let place = |x: f32, y: f32, z: f32| {
        let (x, z) = (
            x * across.cos() + z * across.sin(),
            z * across.cos() - x * across.sin(),
        );
        let (y, z) = (
            y * down.cos() + z * down.sin(),
            z * down.cos() - y * down.sin(),
        );
        let near = size.height / (4.5 - z);
        let at = Point {
            x: size.width / 2.0 + x * near,
            y: size.height / 2.0 + y * near,
        };
        (at, near / 20.0)
    };
    for step in 0..=DOTS {
        let t = f32::from(step) / f32::from(DOTS) * 2.0 - 1.0;
        for (a, b) in [(-1.0, -1.0), (-1.0, 1.0), (1.0, -1.0), (1.0, 1.0)] {
            for (at, radius) in [place(t, a, b), place(a, t, b), place(a, b, t)] {
                dot(painter, at, radius, colors.accent);
            }
        }
    }
}

fn ask_name(s: &GalleryState, colors: Colors) -> Dialog {
    let (name, greeting) = (s.name.clone(), s.greeting.clone());
    dialog("Your name", move |cx| {
        let (typed, given, greeting) = (name.clone(), name.clone(), greeting.clone());
        column([
            text("Who are you?").text_style(TextStyle {
                weight: 600,
                ..TextStyle::default()
            }),
            field(cx.read(&name), "Your name", colors)
                .on_change(move |text, _| typed.set(text.into())),
            row([
                button("Cancel", colors, |cx| cx.close()),
                boxed("OK", colors)
                    .on_press(move |cx| {
                        greeting.set(format!("Hello, {}", given.get()));
                        cx.close();
                    })
                    .confirms(),
            ])
            .justify(Justify::End)
            .gap(8.0),
        ])
        .gap(12.0)
        .width(280.0)
        .padding(16.0)
        .safe_area()
        .background(colors.ground)
        .foreground(colors.text)
    })
}

fn menu_items(names: &[&str], colors: Colors) -> Element {
    let item = |name: &&str| {
        row([text(*name)])
            .role("menu-item")
            .padding_xy(10.0, 4.0)
            .radius(4.0)
            .when(Condition::FOCUSED, |v| v.background(colors.line))
            .on_press(|cx| cx.close())
            .focusable(Focusable::TabAndHover)
    };
    column([])
        .children(names.iter().map(item))
        .padding(4.0)
        .min_width(140.0)
        .radius(8.0)
        .background(colors.raised)
        .border(1.0, colors.line)
        .foreground(colors.text)
        .shadow(
            Point { x: 0.0, y: 4.0 },
            16.0,
            Color::rgb(0x000000).alpha(0.2),
        )
}

fn draw_wave(painter: &mut Painter, size: Size, colors: Colors) {
    let sky = LinearGradient::new(180.0, &[(0.0, colors.raised), (1.0, colors.ground)]);
    let whole = Rect::new(0.0, 0.0, size.width, size.height);
    let ground = Shape {
        fill: sky.into(),
        ..Shape::default()
    };
    painter.shape(whole, &ground);
    let bars = (size.width / 6.0) as usize;
    for i in 0..bars {
        let height = (0.55 + 0.4 * (i as f32 * 0.25).sin()) * size.height * 0.8;
        let bar = Rect::new(i as f32 * 6.0 + 1.0, size.height - height, 4.0, height);
        let shape = Shape {
            radius: Corners::all(2.0),
            fill: colors.accent.alpha(0.7).into(),
            border: None,
        };
        painter.shape(bar, &shape);
    }
}

/// A graph with a limit, and a gauge right of it.
fn draw_graph(painter: &mut Painter, size: Size, colors: Colors) {
    const HEIGHTS: [f32; 9] = [0.3, 0.55, 0.4, 0.8, 0.95, 0.5, 0.45, 0.7, 0.6];
    let area = Rect::new(0.0, 0.0, size.width - size.height - 16.0, size.height);
    let at = |x: f32, y: f32| Point {
        x: area.width * x,
        y: area.height * (1.0 - y),
    };
    let points = HEIGHTS.iter().enumerate();
    let line = Path::smooth(points.map(|(i, &y)| at(i as f32 / 8.0, y)));
    let below = line.clone().line_to(at(1.0, 0.0)).line_to(at(0.0, 0.0));
    let shade = LinearGradient::new(
        180.0,
        &[
            (0.0, colors.accent.alpha(0.5)),
            (1.0, colors.accent.alpha(0.0)),
        ],
    );
    painter.fill(&below.close().gradient_box(area), shade);
    painter.stroke(&line, &Stroke::width(2.0), colors.accent);
    let limit = Path::lines([at(0.0, 0.75), at(1.0, 0.75)]);
    let dashes = Stroke::width(1.0).dashes([4.0, 3.0]);
    painter.stroke(&limit, &dashes, colors.dim);

    let radius = size.height / 2.0 - 6.0;
    let center = Point {
        x: size.width - size.height / 2.0,
        y: size.height / 2.0,
    };
    let thick = Stroke::width(8.0).cap(Cap::Round);
    let gauge = |to: f32| Path::arc(center, radius, -135.0, to);
    painter.stroke(&gauge(135.0), &thick, colors.line);
    painter.stroke(&gauge(50.0), &thick, colors.accent);
}

fn main() -> lorius::gfx::Result<()> {
    run(|app| {
        let gallery = window("Gallery", Gallery)
            .size(720.0, 520.0)
            .min_size(480.0, 320.0)
            .hidden_title_bar(TITLE_BAR);
        app.open(gallery)
    })
}
