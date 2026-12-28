/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

//! Pictures of which only what changed is drawn. Once an app shows them, each is compared with
//! one drawn as a whole.

use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

use lorius_gfx::{Alpha, Color, Path, Point, Rect, Shape, Stroke, TextureFormat};

use crate::automation::{TestApp, open};
use crate::platform::WindowId;
use crate::*;

const WINDOW: WindowId = WindowId(0);
const TICK: Duration = Duration::from_micros(16_667);
const RED: Color = Color::rgb(0xff0000);
const BLUE: Color = Color::rgb(0x0000ff);
const BLACK: Color = Color::rgb(0x000000);

struct Shown<F> {
    value: State<i32>,
    view: F,
}

impl<F: Fn(i32, &mut ViewCx) -> Element + 'static> Component for Shown<F> {
    type State = ();

    fn init(&self, _: &mut InitCx) {}

    fn view(&self, _: &(), cx: &mut ViewCx) -> Element {
        let value = cx.read(&self.value);
        (self.view)(value, cx)
    }
}

struct Test {
    app: TestApp,
    value: State<i32>,
}

/// Shows `view` of 0 in a window of 200 by 120.
fn show(view: impl Fn(i32, &mut ViewCx) -> Element + 'static) -> Test {
    let value = state(0);
    let shown = Shown {
        value: value.clone(),
        view,
    };
    let mut app = open(shown, 200.0, 120.0);
    app.platform().show();
    app.set_appearance(Appearance::Dark);
    Test { app, value }
}

impl Test {
    fn set(&mut self, value: i32) {
        self.value.set(value);
        self.app.advance(Duration::ZERO);
    }

    fn frames(&mut self, count: u32) {
        self.app.advance(TICK * count);
    }

    fn taken(&self) -> u64 {
        self.app.platform().taken(WINDOW)
    }
}

fn motion(ms: u64) -> Motion {
    Motion::new(Duration::from_millis(ms))
}

fn square(color: Color) -> Rc<Flex> {
    row([]).size(20.0, 20.0).background(color)
}

/// One that goes to and fro, turning around.
fn going() -> Element {
    let way = keyframes(Duration::from_millis(400))
        .at(0.0, |f| f.travel(0.0, 0.0))
        .at(0.5, |f| f.travel(1.0, 0.0).rotate(45.0))
        .at(1.0, |f| f.travel(0.0, 0.0).rotate(90.0));
    row([square(RED).animate(way)])
        .size(80.0, 24.0)
        .radius(6.0)
        .clip()
        .into_element()
}

#[test]
fn what_moves_shows_as_when_all_is_drawn() {
    let mut test = show(|value, _| {
        let on = value == 1;
        let shadow = if on { BLUE } else { RED };
        let fading = keyframes(Duration::from_millis(300))
            .at(0.0, |f| f.opacity(0.2).scale(0.5))
            .at(1.0, |f| f.opacity(1.0).scale(1.2))
            .alternate();
        column([
            going(),
            row([text("fades"), square(BLUE).into_element()])
                .shadow(Point { x: 3.0, y: 4.0 }, 8.0, BLACK)
                .animate(fading)
                .into_element(),
            row([text(if on { "on" } else { "off" })])
                .padding(if on { 8.0 } else { 2.0 })
                .shadow(Point::default(), 10.0, shadow)
                .animate(transition(
                    Animated::COLOR | Animated::POSITION | Animated::SIZE,
                    motion(100),
                ))
                .into_element(),
            text("stays"),
        ])
        .gap(6.0)
        .into_element()
    });
    test.frames(15);
    test.set(1);
    test.frames(15);
    assert!(test.taken() > 25, "{}", test.taken());
}

#[test]
fn what_comes_and_goes_shows_as_when_all_is_drawn() {
    let mut test = show(|value, _| {
        let squares = (0..value).map(|i| {
            square(if i % 2 == 0 { RED } else { BLUE })
                .key(i as u64)
                .animate(appear(motion(80), |f| f.opacity(0.0).offset(9.5, 3.0)))
                .animate(transition(Animated::POSITION, motion(80)))
        });
        column([row([]).children(squares).gap(3.0).into_element(), going()]).into_element()
    });
    for count in [5, 2, 9, 0, 3] {
        test.set(count);
        test.frames(3);
    }
    test.frames(10);
    test.app.resize(150.0, 90.0);
    test.frames(3);
}

#[test]
fn panels_are_drawn_only_as_they_change() {
    let mut test = show(|value, _| {
        let inside = move || {
            row([going(), text(value.to_string())])
                .shadow(Point { x: 0.0, y: 4.0 }, 12.0, BLACK)
                .animate(appear(motion(50), |f| f.opacity(0.0).scale(0.9)))
        };
        let mut all = column([text("below")]);
        if value > 0 {
            all = all.children([popover_at(Point { x: 20.0, y: 20.0 }, inside())]);
        }
        all.into_element()
    });
    test.set(1);
    test.frames(5);
    let panel = test.app.panels()[0];
    let (window, before) = (test.taken(), test.app.platform().taken(panel));
    test.frames(10);
    assert_eq!(test.taken(), window);
    assert!(test.app.platform().taken(panel) >= before + 10);
    test.set(2);
    test.frames(2);
    test.set(0);
    test.frames(6);
}

#[test]
fn nothing_is_drawn_where_nothing_changes() {
    let mut test = show(|value, _| text(if value < 2 { "same" } else { "other" }));
    let before = test.taken();
    test.set(1);
    test.frames(3);
    assert_eq!(test.taken(), before);
    test.set(2);
    assert_eq!(test.taken(), before + 1);
}

#[test]
fn room_to_draw_in_is_kept_only_while_it_is_of_use() {
    let mut test = show(|value, _| text(value.to_string()));
    for value in 1..5 {
        test.set(value);
        test.frames(30);
        assert!(test.app.drawing().has_spare());
    }
    test.frames(40);
    assert!(!test.app.drawing().has_spare());
    test.set(5);
    test.frames(2);
    assert!(test.app.drawing().has_spare());
}

#[test]
fn a_picture_that_was_refused_is_not_lost() {
    let mut test = show(|value, _| {
        let color = if value % 2 == 1 { RED } else { BLUE };
        column([square(color).into_element(), going()]).into_element()
    });
    for value in 1..6 {
        test.app.platform().refuse_pictures(value % 3);
        test.set(value as i32);
        test.frames(1);
    }
    test.app.platform().refuse_pictures(0);
    test.frames(2);
}

#[test]
fn lines_and_curves_show_as_when_all_is_drawn() {
    let mut test = show(|value, _| {
        let curve = canvas(move |painter, size| {
            let points = (0..6).map(|i| Point {
                x: i as f32 * size.width / 5.0,
                y: ((i * 7 + value * i) % 10) as f32 * size.height / 10.0,
            });
            let path = Path::smooth(points);
            painter.fill(&path, RED.alpha(0.3));
            painter.stroke(&path, &Stroke::width(2.0), BLUE);
        });
        let turned = curve.clone().size(40.0, 20.0);
        column([
            curve.size(80.0, 30.0).into_element(),
            going(),
            transformed(turned).rotate(30.0).scale(1.5).into_element(),
        ])
        .into_element()
    });
    test.frames(3);
    for value in [1, 2, 0] {
        test.set(value);
        test.frames(2);
    }
}

#[test]
fn a_canvas_is_drawn_once_for_each_view() {
    let draws = Rc::new(Cell::new(0));
    let count = Rc::clone(&draws);
    let mut test = show(move |value, _| {
        let count = Rc::clone(&count);
        let drawn = canvas(move |painter, size| {
            count.set(count.get() + 1);
            let shape = Shape {
                fill: if value == 0 { RED } else { BLUE }.into(),
                ..Shape::default()
            };
            painter.shape(Rect::new(0.0, 0.0, size.width / 2.0, size.height), &shape);
        });
        column([
            drawn.size(50.0, 20.0).into_element(),
            going(),
            text("hovered").on_press(|_| {}),
        ])
        .into_element()
    });
    // Each comparison draws it too.
    draws.set(0);
    test.frames(5);
    assert_eq!(draws.take(), 5);
    test.set(1);
    assert_eq!(draws.take(), 2);
}

#[test]
fn what_is_transformed_shows_as_when_all_is_drawn() {
    let mut test = show(|value, _| {
        let turned = transformed(
            row([
                text(if value % 2 == 0 { "even" } else { "odd" }).into_element(),
                square(BLUE).into_element(),
                transformed(going()).scale(0.5).into_element(),
            ])
            .gap(2.0),
        );
        column([
            row([
                turned.clone().rotate(90.0 * value as f32).into_element(),
                turned.scale_xy(-0.7, 0.7).rotate(20.0).into_element(),
            ])
            .into_element(),
            square(RED).width(value as f32 * 5.0).into_element(),
        ])
        .padding(value as f32 / 3.0)
        .into_element()
    });
    for value in 1..6 {
        test.set(value);
        test.frames(3);
    }
    assert!(test.taken() > 15, "{}", test.taken());
}

#[test]
fn what_fits_a_box_shows_as_when_all_is_drawn() {
    let mut test = show(|value, _| {
        let content = row([
            text("fitted").into_element(),
            square(BLUE).into_element(),
            transformed(going()).scale(0.5).into_element(),
        ])
        .gap(2.0);
        let fits = [Fit::Contain, Fit::Cover, Fit::Stretch, Fit::Natural];
        column(fits.map(|fit| {
            transformed(content.clone())
                .rotate(if value > 3 { 90.0 } else { 0.0 })
                .fit(fit)
                .anchor(value as f32 / 6.0, 0.0)
                .size(40.0 + value as f32 * 3.0, 24.0)
                .into_element()
        }))
    });
    for value in 1..6 {
        test.set(value);
        test.frames(3);
    }
}

#[test]
fn what_is_made_for_a_size_shows_as_when_all_is_drawn() {
    let mut test = show(|value, _| {
        let content = |width: f32, _: &mut ViewCx| {
            let parts = [
                text(format!("{width} wide")).into_element(),
                square(BLUE).into_element(),
                going(),
            ];
            if width < 100.0 {
                column(parts)
            } else {
                row(parts)
            }
        };
        column([
            sized(SizedBy::WIDTH, content)
                .width(70.0 + value as f32 * 20.0)
                .into_element(),
            square(RED).into_element(),
        ])
        .align(Align::Start)
        .into_element()
    });
    for value in [1, 2, 3, 1, 0] {
        test.set(value);
        test.frames(3);
    }
}

#[test]
fn a_table_shows_as_when_all_is_drawn() {
    let mut test = show(|value, _| {
        let columns = ["a", "b", "c"].map(|id| {
            let shown = move |i: &usize, _: &mut ViewCx| text(format!("{id} {i}"));
            table_column(id, id, shown).width(70.0)
        });
        let [first, second, third] = columns;
        let state = ColumnState {
            id: "b",
            width: 70.0 + value as f32,
            hidden: false,
        };
        table(0..40, &[state], [first.pinned(), second, third])
            .rows(ListLayout::rows(18.0))
            .row_style(style().background(Color::rgb(0x204060)))
            .header_style(style().height(20.0).background(RED.alpha(0.3)))
            .pinned_line(1.0, row([]).background(BLUE))
            .label("table")
            .into_element()
    });
    for step in 0..6 {
        test.app.find("'table'").scroll(9.0, 0.0);
        test.app.find("'table'").scroll(0.0, 7.0);
        test.frames(2);
        test.set(step);
    }
    assert!(test.taken() > 6, "{}", test.taken());
}

/// The first and the last column and row of the window's top left, in points, that have a pixel
/// which is `like` that.
fn bounds(test: &mut Test, like: impl Fn([u8; 4]) -> bool) -> Option<[usize; 4]> {
    let at = std::array::from_fn::<_, { 120 * 40 }, _>(|i| {
        ((i % 120) as f32 + 0.5, (i / 120) as f32 + 0.5)
    });
    let colors = test.app.colors(at);
    let found = (0..colors.len()).filter(|&i| like(colors[i]));
    found.fold(None, |bounds, i| {
        let (x, y) = (i % 120, i / 120);
        let [left, right, top, bottom] = bounds.unwrap_or([x, x, y, y]);
        Some([left.min(x), right.max(x), top.min(y), bottom.max(y)])
    })
}

fn is_red([b, g, r, _]: [u8; 4]) -> bool {
    r > 150 && g < 90 && b < 90
}

fn is_blue([b, g, r, _]: [u8; 4]) -> bool {
    b > 200 && g < 90 && r < 90
}

#[test]
fn parts_of_a_text_look_as_they_say() {
    let part = |value| match value {
        0 => span("HHH"),
        1 => span("HHH").foreground(RED),
        2 => span("HHH").background(BLUE),
        3 => span("HHH").foreground(RED).underline(),
        4 => span("   ").foreground(RED).strikethrough(),
        _ => span("HHH").foreground(RED).background(BLUE).underline(),
    };
    let mut test = show(move |value, _| {
        let shown = text(rich_text([span("HHH"), part(value), span("HHH")]));
        column([shown.without_colors(value == 6).text_style(TextStyle {
            family: Family::SystemMono,
            size: 20.0,
            line_height: 30.0,
            ..TextStyle::default()
        })])
        .align(Align::Start)
        .into_element()
    });
    assert_eq!(bounds(&mut test, is_red), None);

    test.set(1);
    let [left, right, top, bottom] = bounds(&mut test, is_red).unwrap();
    assert!(left >= 34 && right <= 76, "{left} {right}");

    test.set(2);
    let [from, to, first, last] = bounds(&mut test, is_blue).unwrap();
    assert!(from <= left && right <= to, "{from} {to}");
    assert_eq!((first, last), (0, 29));

    test.set(3);
    let under = bounds(&mut test, is_red).unwrap()[3];
    assert!(under > bottom && under < 30, "{under}");

    test.set(4);
    let through = bounds(&mut test, is_red).unwrap();
    assert!(top + 3 < through[2] && through[3] + 3 < bottom);
    assert!(through[3] - through[2] <= 1);

    test.set(6);
    assert_eq!(bounds(&mut test, is_red), None);
    assert_eq!(bounds(&mut test, is_blue), None);
}

#[test]
fn what_is_selected_shows_over_the_background_of_a_part() {
    let mut test = show(|value, _| {
        let part = span("HHH").background(RED);
        let shown = text(rich_text([part])).selectable();
        let shown = if value == 1 {
            shown.selection(BLUE)
        } else {
            shown
        };
        column([shown]).align(Align::Start).into_element()
    });
    test.set(1);
    assert!(bounds(&mut test, is_red).is_some());
    test.app.key("mod-a");
    assert_eq!(test.app.selected_text(), "HHH");
    assert_eq!(bounds(&mut test, is_red), None);
    assert!(bounds(&mut test, is_blue).is_some());
}

#[test]
fn a_surface_shows_anew_where_it_is() {
    let sender = surface_sender();
    let shown = Rc::clone(&sender);
    let mut test = show(move |_, _| {
        let half = row([surface(&shown).size(40.0, 40.0).into_element()]).opacity(0.5);
        column([half.into_element(), text("beside")]).into_element()
    });
    test.frames(1);
    let device = sender.device().unwrap();
    for shade in [50u8, 150, 250] {
        let texture = device.texture(4, 4, TextureFormat::Rgba8).unwrap();
        texture.write(0, 0, 4, 4, &[shade, 0, 0, 255].repeat(16), 16);
        let before = test.taken();
        sender.send(SurfaceFrame::new(texture, Alpha::Opaque));
        test.frames(1);
        assert_eq!(test.taken(), before + 1);
    }
}
