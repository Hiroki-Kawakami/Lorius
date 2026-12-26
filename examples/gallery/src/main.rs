/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

//! Everything lorius-ui offers in one window, with a plain look made here.

use lorius::gfx::{Alpha, Border, Color, Corners, LinearGradient, Point, Rect, Shape, Size};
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

fn boxed(name: &str, colors: Colors) -> Box<Flex> {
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

fn field(value: String, placeholder: &str, colors: Colors) -> Box<TextInput> {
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

struct Gallery;

struct GalleryState {
    name: State<String>,
    greeting: State<String>,
    picked: State<Selection<usize>>,
    dialog: State<bool>,
    level: State<f32>,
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
                    list_handle.scroll_to(ScrollTarget::End);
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
            self.dialog(s, colors, cx),
        ])
        .background(colors.ground)
        .foreground(colors.text)
    }
}

fn line(colors: Colors) -> Box<Flex> {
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
            heading("Drawing", colors),
            self.slider(s, colors, cx),
            canvas(move |painter, size| draw_wave(painter, size, colors))
                .height(80.0)
                .radius(6.0)
                .border(1.0, colors.line)
                .clip(),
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

    fn dialog(&self, s: &GalleryState, colors: Colors, cx: &mut ViewCx) -> Element {
        if !cx.read(&s.dialog) {
            return empty();
        }
        let (typed, cancelled, dismissed) = (s.name.clone(), s.dialog.clone(), s.dialog.clone());
        let (greeting, name, open) = (s.greeting.clone(), s.name.clone(), s.dialog.clone());
        let confirm = move || {
            greeting.set(format!("Hello, {}", name.get()));
            open.set(false);
        };
        let confirmed = confirm.clone();
        let content = column([
            text("Who are you?").text_style(TextStyle {
                weight: 600,
                ..TextStyle::default()
            }),
            field(cx.read(&s.name), "Your name", colors)
                .on_change(move |text, _| typed.set(text.into())),
            row([
                button("Cancel", colors, move |_| cancelled.set(false)),
                button("OK", colors, move |_| confirm()),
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
        .on_action(move |_: &action::Confirm, _| confirmed());
        dialog("Your name", content)
            .closable()
            .scrim(Color::rgb(0x000000).alpha(0.25))
            .on_dismiss(move |_| dismissed.set(false))
    }
}

fn menu_items(names: &[&str], colors: Colors) -> Element {
    let item = |name: &&str| {
        row([text(*name)])
            .role("menu-item")
            .padding_xy(10.0, 4.0)
            .radius(4.0)
            .when(Condition::FOCUSED, |v| v.background(colors.line))
            .on_press(|cx| cx.close_popover())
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

fn main() -> lorius::gfx::Result<()> {
    run(|app| {
        let options = window("Gallery")
            .size(720.0, 520.0)
            .min_size(480.0, 320.0)
            .hidden_title_bar(TITLE_BAR);
        app.open(options, Gallery)
    })
}
