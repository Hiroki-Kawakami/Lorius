/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

//! Draws a button, a primary button, a text field and a menu, without their text, on a dark and
//! a light surface: `cargo run --example reference -- <directory>`. In 1x-linear.png, lines
//! thinner than a pixel fade in proportion to their width instead of as a canvas fades them.

use std::fs::File;
use std::io::BufWriter;
use std::path::Path;

use lorius_gfx::{
    Border, Canvas, Color, Corners, Device, Fill, LinearGradient, Point, Rect, Renderer, Shadow,
    Shape, TextureFormat,
};

const WHITE: Color = Color::rgb(0xffffff);
const BLACK: Color = Color::rgb(0);

const WIDTH: f32 = 320.0;
const HEIGHT: f32 = 172.0;

struct Theme {
    surface: Color,
    control: Color,
    sheen: [f32; 3],
    glow: f32,
    /// Its alpha is that of an outline away from the light.
    outline: Color,
    glint: f32,
    well: Color,
    well_outline: f32,
    primary: Color,
    accent: Color,
    float: Color,
    float_outline: [Color; 2],
    float_edge: Color,
    float_shadows: &'static [Shadow],
    line: Color,
}

const DARK: Theme = Theme {
    surface: Color::rgb(0x1b1d1f),
    control: WHITE.alpha(0.06),
    sheen: [0.042, 0.02, 0.03],
    glow: 0.05,
    outline: WHITE.alpha(0.2875),
    glint: 0.425,
    well: BLACK.alpha(0.28),
    well_outline: 0.4,
    primary: Color::rgb(0x3d6daa),
    accent: Color::rgb(0x82baff),
    float: Color::rgb(0x232629),
    float_outline: [WHITE.alpha(0.531), WHITE.alpha(0.359)],
    float_edge: BLACK.alpha(0.5),
    float_shadows: &[shadow(10.0, 28.0, 0.45)],
    line: WHITE.alpha(0.07),
};

const LIGHT: Theme = Theme {
    surface: Color::rgb(0xeaecee),
    control: WHITE.alpha(0.3),
    sheen: [0.67, 0.45, 0.55],
    glow: 0.9,
    outline: BLACK.alpha(0.45),
    glint: 0.3125,
    well: WHITE,
    well_outline: 0.475,
    primary: Color::rgb(0x376daf),
    accent: Color::rgb(0x4682cc),
    float: Color::rgb(0xf7f8f9),
    float_outline: [BLACK.alpha(0.08), BLACK.alpha(0.11)],
    float_edge: Color::TRANSPARENT,
    float_shadows: &[shadow(8.0, 24.0, 0.18), shadow(1.0, 3.0, 0.1)],
    line: BLACK.alpha(0.11),
};

const fn shadow(y: f32, blur: f32, alpha: f32) -> Shadow {
    Shadow {
        offset: Point { x: 0.0, y },
        blur,
        color: BLACK.alpha(alpha),
    }
}

struct Painter {
    canvas: Canvas,
    linear: bool,
}

impl Painter {
    fn fill(&mut self, rect: Rect, radius: f32, fill: impl Into<Fill>) {
        self.canvas.shape(
            rect,
            &Shape {
                radius: Corners::all(radius),
                fill: fill.into(),
                border: None,
            },
        );
    }

    /// Bright or dark toward the top left and the bottom right.
    fn outline(&mut self, rect: Rect, radius: f32, glint: Color, rest: Color) {
        let (mut width, mut fade) = (0.5, 1.0);
        let pixel = 1.0 / self.canvas.scale();
        if self.linear && width < pixel {
            (width, fade) = (pixel, width / pixel);
        }
        let [glint, rest] = [glint, rest].map(|c| c.alpha(c.a * fade));
        let reach = (64.0 / LinearGradient::length(135.0, rect.size())).min(0.48);
        let gradient = LinearGradient::new(
            135.0,
            &[
                (0.0, glint),
                (reach, rest),
                (1.0 - reach, rest),
                (1.0, glint),
            ],
        );
        self.canvas.shape(
            rect,
            &Shape {
                radius: Corners::all(radius),
                fill: Fill::default(),
                border: Some(Border {
                    width,
                    fill: gradient.into(),
                }),
            },
        );
    }

    fn sheen(&mut self, rect: Rect, radius: f32, [from, middle, to]: [f32; 3]) {
        let stops = [
            (0.0, WHITE.alpha(from)),
            (0.5, WHITE.alpha(middle)),
            (1.0, WHITE.alpha(to)),
        ];
        self.fill(rect, radius, LinearGradient::new(135.0, &stops));
    }

    fn controls(&mut self, theme: &Theme, y: f32) {
        self.fill(Rect::new(0.0, y, WIDTH, HEIGHT), 0.0, theme.surface);

        let button = Rect::new(16.0, y + 16.0, 72.0, 24.0);
        self.fill(button, 5.0, theme.control);
        self.sheen(button, 5.0, theme.sheen);
        let glow = Shadow {
            offset: Point::default(),
            blur: 3.0,
            color: WHITE.alpha(theme.glow),
        };
        self.canvas.inner_shadow(button, Corners::all(5.0), &glow);
        let glint = theme.outline.alpha(theme.glint);
        self.outline(button, 5.0, glint, theme.outline);

        let primary = Rect::new(96.0, y + 16.0, 72.0, 24.0);
        self.fill(primary, 5.0, theme.primary);
        self.sheen(primary, 5.0, [0.055, 0.0, 0.025]);
        self.outline(primary, 5.0, WHITE.alpha(0.375), WHITE.alpha(0.225));

        let field = Rect::new(176.0, y + 16.0, 128.0, 24.0);
        self.fill(field, 5.0, theme.well);
        let outline = theme.outline.alpha(theme.well_outline);
        self.outline(field, 5.0, outline, outline);

        self.menu(theme, Rect::new(16.0, y + 52.0, 190.0, 105.0));
    }

    fn menu(&mut self, theme: &Theme, menu: Rect) {
        for shadow in theme.float_shadows {
            self.canvas.shadow(menu, Corners::all(8.0), shadow);
        }
        let around = Rect::new(
            menu.x - 1.0,
            menu.y - 1.0,
            menu.width + 2.0,
            menu.height + 2.0,
        );
        self.fill(around, 9.0, theme.float_edge);
        self.fill(menu, 8.0, theme.float);
        self.sheen(menu, 8.0, [0.012, 0.0, 0.0]);
        let selected = Rect::new(menu.x + 4.0, menu.y + 26.0, 182.0, 22.0);
        self.fill(selected, 4.0, theme.accent.alpha(0.24));
        let line = Rect::new(menu.x + 10.0, menu.y + 74.0, 170.0, 1.0);
        self.fill(line, 0.0, theme.line);
        let [glint, rest] = theme.float_outline;
        self.outline(menu, 8.0, glint, rest);
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let directory = std::env::args()
        .nth(1)
        .ok_or("usage: reference <directory>")?;
    let device = Device::new()?;
    let renderer = Renderer::new(&device)?;
    for (name, scale, linear) in [
        ("1x", 1.0, false),
        ("1x-linear", 1.0, true),
        ("1.5x", 1.5, false),
        ("2x", 2.0, false),
    ] {
        let mut painter = Painter {
            canvas: Canvas::new(scale),
            linear,
        };
        painter.controls(&DARK, 0.0);
        painter.controls(&LIGHT, HEIGHT);

        let (width, height) = ((WIDTH * scale) as u32, (HEIGHT * 2.0 * scale) as u32);
        let target = device.texture(width, height, TextureFormat::Target)?;
        let mut commands = device.commands()?;
        renderer.draw(&mut commands, &target, Some(BLACK), &painter.canvas)?;
        commands.commit_and_wait()?;

        let path = Path::new(&directory).join(format!("{name}.png"));
        save(&path, width, height, target.read())?;
        println!("{}", path.display());
    }
    Ok(())
}

fn save(
    path: &Path,
    width: u32,
    height: u32,
    mut pixels: Vec<u8>,
) -> Result<(), png::EncodingError> {
    for pixel in pixels.as_chunks_mut::<4>().0 {
        pixel.swap(0, 2);
    }
    let mut encoder = png::Encoder::new(BufWriter::new(File::create(path)?), width, height);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    encoder.write_header()?.write_image_data(&pixels)
}
