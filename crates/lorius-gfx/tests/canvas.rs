/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

mod common;

use std::sync::mpsc;
use std::time::Duration;

use common::{Gpu, assert_golden};
use lorius_gfx::gpu::level_size;
use lorius_gfx::{
    Alpha, Border, Canvas, Chroma, ChromaSiting, Color, Corners, Fill, Filter, ImageStyle, Layer,
    LayerPlace, LayerStyle, LinearGradient, Point, Rect, Shadow, Shape, Texture, TextureFormat,
    Yuv, YuvMatrix, YuvRange, YuvTextures,
};

const DARK: Color = Color::rgb(0x1b1d1f);
const LIGHT: Color = Color::rgb(0xeaecee);
const WHITE: Color = Color::rgb(0xffffff);
const BLACK: Color = Color::rgb(0);
const BLUE: Color = Color::rgb(0x3a6fb5);

const SCALES: [f32; 3] = [1.0, 1.5, 2.0];

fn golden_at_scales(
    name: &str,
    width: f32,
    height: f32,
    clear: Color,
    draw: impl Fn(&Gpu, &mut Canvas),
) {
    let gpu = Gpu::new();
    for scale in SCALES {
        let mut canvas = Canvas::new(scale);
        draw(&gpu, &mut canvas);
        let (width, height) = ((width * scale) as u32, (height * scale) as u32);
        let image = gpu.draw(width, height, clear, &canvas);
        assert_golden(&format!("{name}@{scale}x"), &image);
    }
}

fn border(width: f32, fill: impl Into<Fill>) -> Option<Border> {
    Some(Border {
        width,
        fill: fill.into(),
    })
}

/// 8 by 8 pixels, a checkerboard of 2-pixel squares, opaque red and half transparent green.
fn checkerboard(gpu: &Gpu) -> Texture {
    let texture = gpu.device.texture(8, 8, TextureFormat::Rgba8).unwrap();
    let pixels: Vec<u8> = (0..64)
        .flat_map(|i| match (i % 8 / 2 + i / 16) % 2 {
            0 => [255, 0, 0, 255],
            _ => [0, 255, 0, 128],
        })
        .collect();
    texture.write(0, 0, 8, 8, &pixels, 32);
    texture
}

#[test]
fn corners() {
    golden_at_scales("corners", 120.0, 60.0, DARK, |_, canvas| {
        let shape = |radius| Shape {
            radius,
            fill: BLUE.into(),
            border: border(2.0, WHITE.alpha(0.6)),
        };
        canvas.shape(Rect::new(4.0, 4.0, 32.0, 24.0), &shape(Corners::SQUARE));
        canvas.shape(Rect::new(44.0, 4.0, 32.0, 24.0), &shape(Corners::all(6.0)));
        canvas.shape(
            Rect::new(84.0, 4.0, 32.0, 24.0),
            &shape(Corners::all(100.0)),
        );
        let each = Corners {
            top_left: 0.0,
            top_right: 4.0,
            bottom_right: 8.0,
            bottom_left: 12.0,
        };
        canvas.shape(Rect::new(4.0, 32.0, 112.0, 24.0), &shape(each));
    });
}

#[test]
fn gradients() {
    golden_at_scales("gradients", 120.0, 60.0, DARK, |_, canvas| {
        let mut show = |x: f32, y: f32, fill: LinearGradient| {
            canvas.shape(
                Rect::new(x, y, 32.0, 24.0),
                &Shape {
                    fill: fill.into(),
                    ..Shape::default()
                },
            );
        };
        let two = [(0.0, BLACK), (1.0, WHITE)];
        show(4.0, 4.0, LinearGradient::new(90.0, &two));
        show(44.0, 4.0, LinearGradient::new(180.0, &two));
        show(84.0, 4.0, LinearGradient::new(135.0, &two));
        show(4.0, 32.0, LinearGradient::new(0.0, &two));
        let three = [(0.0, BLUE), (0.5, WHITE), (1.0, BLUE)];
        show(44.0, 32.0, LinearGradient::new(90.0, &three));
        let sharp = [
            (0.0, BLUE),
            (0.5, BLUE),
            (0.5, WHITE),
            (1.0, WHITE.alpha(0.0)),
        ];
        show(84.0, 32.0, LinearGradient::new(90.0, &sharp));
    });
}

#[test]
fn gradient_ends_keep_their_length() {
    let gpu = Gpu::new();
    let draw = |fill: LinearGradient| {
        let mut canvas = Canvas::new(1.0);
        let shape = Shape {
            fill: fill.into(),
            ..Shape::default()
        };
        canvas.shape(Rect::new(0.0, 0.0, 200.0, 8.0), &shape);
        gpu.draw(200, 8, DARK, &canvas)
    };
    let stops = |reach: f32| {
        [
            (0.0, WHITE),
            (reach, BLUE),
            (1.0 - reach, BLUE),
            (1.0, WHITE),
        ]
    };
    let within = |length: f32| LinearGradient::new(90.0, &stops(0.4)).ends_within(length);
    assert!(draw(within(20.0)) == draw(LinearGradient::new(90.0, &stops(0.1))));
    assert!(draw(within(500.0)) == draw(LinearGradient::new(90.0, &stops(0.4))));
}

#[test]
fn borders_over_fills() {
    golden_at_scales("borders", 120.0, 60.0, DARK, |_, canvas| {
        let glint = |angle| {
            LinearGradient::new(
                angle,
                &[
                    (0.0, WHITE.alpha(0.9)),
                    (0.4, WHITE.alpha(0.2)),
                    (0.6, WHITE.alpha(0.2)),
                    (1.0, WHITE.alpha(0.9)),
                ],
            )
        };
        let mut show = |x: f32, y: f32, fill: Color, border| {
            canvas.shape(
                Rect::new(x, y, 32.0, 24.0),
                &Shape {
                    radius: Corners::all(5.0),
                    fill: fill.into(),
                    border,
                },
            );
        };
        show(4.0, 4.0, BLUE, border(0.5, glint(135.0)));
        show(44.0, 4.0, BLUE, border(1.0, glint(135.0)));
        show(84.0, 4.0, BLUE, border(4.0, glint(135.0)));
        show(4.0, 32.0, Color::TRANSPARENT, border(0.5, WHITE));
        show(44.0, 32.0, WHITE, border(1.0, BLACK.alpha(0.4)));
        show(84.0, 32.0, BLUE, border(40.0, WHITE.alpha(0.5)));
    });
}

#[test]
fn shadows() {
    golden_at_scales("shadows", 160.0, 80.0, LIGHT, |_, canvas| {
        let white = Shape {
            radius: Corners::all(8.0),
            fill: WHITE.into(),
            border: None,
        };
        let shadow = |y, blur, a| Shadow {
            offset: Point { x: 0.0, y },
            blur,
            color: BLACK.alpha(a),
        };
        let left = Rect::new(20.0, 16.0, 40.0, 40.0);
        canvas.shadow(left, white.radius, &shadow(1.0, 3.0, 0.1));
        canvas.shadow(left, white.radius, &shadow(8.0, 24.0, 0.5));
        canvas.shape(left, &white);
        let hard = Rect::new(76.0, 16.0, 20.0, 40.0);
        canvas.shadow(hard, white.radius, &shadow(6.0, 0.0, 0.5));
        canvas.shape(hard, &white);
        let right = Rect::new(108.0, 16.0, 40.0, 40.0);
        canvas.shape(right, &white);
        canvas.inner_shadow(right, white.radius, &shadow(3.0, 10.0, 0.8));
    });
}

#[test]
fn clips_nest() {
    golden_at_scales("clips", 80.0, 60.0, DARK, |_, canvas| {
        let all = Rect::new(0.0, 0.0, 80.0, 60.0);
        let fill = |color: Color| Shape {
            fill: color.into(),
            ..Shape::default()
        };
        let outer = Rect::new(4.0, 4.0, 48.0, 52.0);
        canvas.clip(outer, Corners::all(16.0), |canvas| {
            canvas.shape(all, &fill(BLUE));
            let inner = Rect::new(4.0, 4.0, 72.0, 30.0);
            canvas.clip(inner, Corners::all(4.0), |canvas| {
                canvas.shape(all, &fill(WHITE));
            });
        });
        canvas.shape(Rect::new(60.0, 40.0, 16.0, 16.0), &fill(WHITE));
    });
}

#[test]
fn images() {
    golden_at_scales("images", 120.0, 40.0, DARK, |gpu, canvas| {
        let texture = checkerboard(gpu);
        let all = Rect::new(0.0, 0.0, 8.0, 8.0);
        let mut show = |x: f32, src: Rect, style: ImageStyle| {
            canvas.image(&texture, src, Rect::new(x, 4.0, 24.0, 32.0), &style);
        };
        let nearest = ImageStyle {
            filter: Filter::Nearest,
            ..ImageStyle::default()
        };
        show(4.0, all, nearest);
        show(32.0, all, ImageStyle::default());
        show(
            60.0,
            Rect::new(0.0, 0.0, 4.0, 4.0),
            ImageStyle {
                radius: Corners::all(8.0),
                opacity: 0.5,
                ..nearest
            },
        );
        show(
            88.0,
            all,
            ImageStyle {
                alpha: Alpha::Premultiplied,
                ..nearest
            },
        );
    });
}

#[test]
fn levels_show_where_a_texture_is_drawn_small() {
    let gpu = Gpu::new();
    let levels = 5;
    let texture = gpu
        .device
        .texture_with_levels(16, 9, TextureFormat::Rgba8, levels)
        .unwrap();
    assert_eq!(texture.levels(), levels);
    for level in 0..levels {
        let (width, height) = level_size(16, 9, level);
        let gray = [level as u8 * 50, level as u8 * 50, level as u8 * 50, 255];
        texture.write_level(
            level,
            &gray.repeat((width * height) as usize),
            width as usize * 4,
        );
    }
    assert_eq!(level_size(16, 9, 4), (1, 1));
    let draw = |side: f32, filter: Filter| {
        let mut canvas = Canvas::new(1.0);
        let style = ImageStyle {
            filter,
            ..ImageStyle::default()
        };
        let src = Rect::new(0.0, 0.0, 8.0, 8.0);
        canvas.image(&texture, src, Rect::new(0.0, 0.0, side, side), &style);
        gpu.draw(32, 32, WHITE, &canvas).at(0, 0)[0]
    };
    assert_eq!(draw(16.0, Filter::Linear), 0);
    assert_eq!(draw(8.0, Filter::Linear), 0);
    assert_eq!(draw(4.0, Filter::Linear), 50);
    assert_eq!(draw(2.0, Filter::Linear), 100);
    assert!((60..90).contains(&draw(3.0, Filter::Linear)));
    assert_eq!(draw(2.0, Filter::Nearest), 0);
}

const MATRICES: [(YuvMatrix, f32, f32); 3] = [
    (YuvMatrix::Bt601, 0.299, 0.114),
    (YuvMatrix::Bt709, 0.2126, 0.0722),
    (YuvMatrix::Bt2020, 0.2627, 0.0593),
];

/// The Y, Cb and Cr of `color`, in `bits` bits.
fn encoded(color: [u8; 3], (red, blue): (f32, f32), range: YuvRange, bits: u32) -> [u16; 3] {
    let [r, g, b] = color.map(|c| f32::from(c) / 255.0);
    let y = red * r + (1.0 - red - blue) * g + blue * b;
    let (cb, cr) = ((b - y) / (2.0 - 2.0 * blue), (r - y) / (2.0 - 2.0 * red));
    let finer = (1 << (bits - 8)) as f32;
    let highest = ((1 << bits) - 1) as f32;
    match range {
        YuvRange::Limited => [
            (16.0 + 219.0 * y) * finer,
            (128.0 + 224.0 * cb) * finer,
            (128.0 + 224.0 * cr) * finer,
        ],
        YuvRange::Full => [
            y * highest,
            cb * highest + 128.0 * finer,
            cr * highest + 128.0 * finer,
        ],
    }
    .map(|value| value.round().clamp(0.0, highest) as u16)
}

#[test]
fn yuv_shows_the_color_it_stands_for() {
    let gpu = Gpu::new();
    let texture = |side: u32, format: TextureFormat, pixel: &[u8]| {
        let texture = gpu.device.texture(side, side, format).unwrap();
        let pixels = pixel.repeat((side * side) as usize);
        texture.write(0, 0, side, side, &pixels, side as usize * pixel.len());
        texture
    };
    let colors = [
        [255, 255, 255],
        [0, 0, 0],
        [255, 0, 0],
        [0, 255, 0],
        [0, 0, 255],
        [200, 120, 40],
    ];
    for (matrix, red, blue) in MATRICES {
        for range in [YuvRange::Limited, YuvRange::Full] {
            for color in colors {
                let [y, cb, cr] = encoded(color, (red, blue), range, 8).map(|v| v as u8);
                let wide = encoded(color, (red, blue), range, 10).map(|v| (v << 6).to_le_bytes());
                let luma = texture(4, TextureFormat::R8, &[y]);
                let joined = |pixel| texture(2, TextureFormat::Rg8, pixel);
                let single = |pixel| texture(2, TextureFormat::R8, &[pixel]);
                let shown = [
                    (luma.clone(), Chroma::CbCr(joined(&[cb, cr]))),
                    (luma.clone(), Chroma::CrCb(joined(&[cr, cb]))),
                    (luma, Chroma::Apart(single(cb), single(cr))),
                    (
                        texture(4, TextureFormat::R16, &wide[0]),
                        Chroma::CbCr(texture(
                            2,
                            TextureFormat::Rg16,
                            &[wide[1], wide[2]].concat(),
                        )),
                    ),
                ];
                for (at, (luma, chroma)) in shown.into_iter().enumerate() {
                    let siting = ChromaSiting::Left;
                    let textures = YuvTextures {
                        luma,
                        chroma,
                        yuv: Yuv {
                            matrix,
                            range,
                            siting,
                        },
                    };
                    let mut canvas = Canvas::new(1.0);
                    let all = Rect::new(0.0, 0.0, 4.0, 4.0);
                    canvas.yuv(&textures, all, all, &ImageStyle::default());
                    let drawn = gpu.draw(4, 4, BLACK, &canvas).at(1, 2);
                    let near = (0..3).all(|i| drawn[i].abs_diff(color[i]) <= 3);
                    assert!(
                        near && drawn[3] == 255,
                        "{matrix:?} {range:?} {at}: {drawn:?} for {color:?}"
                    );
                }
            }
        }
    }
}

#[test]
fn yuv() {
    golden_at_scales("yuv", 120.0, 40.0, DARK, |gpu, canvas| {
        // An odd number of pixels, whose colors change with each pixel of chroma.
        let luma = gpu.device.texture(5, 7, TextureFormat::R8).unwrap();
        let gray: Vec<u8> = (0..35).map(|i| 90 + i % 5 * 20 + i / 5 * 5).collect();
        luma.write(0, 0, 5, 7, &gray, 5);
        let chroma = gpu.device.texture(3, 4, TextureFormat::Rg8).unwrap();
        let colors: Vec<u8> = (0..12)
            .flat_map(|i| match (i % 3 + i / 3) % 3 {
                0 => [90, 200],
                1 => [200, 100],
                _ => [80, 80],
            })
            .collect();
        chroma.write(0, 0, 3, 4, &colors, 6);
        let mut show = |x: f32, siting, style: ImageStyle| {
            let textures = YuvTextures {
                luma: luma.clone(),
                chroma: Chroma::CbCr(chroma.clone()),
                yuv: Yuv {
                    siting,
                    ..Yuv::JPEG
                },
            };
            let src = Rect::new(0.0, 0.0, 5.0, 7.0);
            canvas.yuv(&textures, src, Rect::new(x, 4.0, 24.0, 32.0), &style);
        };
        show(4.0, ChromaSiting::Center, ImageStyle::default());
        show(32.0, ChromaSiting::Left, ImageStyle::default());
        show(60.0, ChromaSiting::TopLeft, ImageStyle::default());
        let style = ImageStyle {
            opacity: 0.5,
            radius: Corners::all(8.0),
            filter: Filter::Nearest,
            ..ImageStyle::default()
        };
        show(88.0, ChromaSiting::Center, style);
    });
}

#[test]
fn a_mask_is_copied_pixel_by_pixel() {
    let gpu = Gpu::new();
    let mask = gpu.device.texture(4, 2, TextureFormat::R8).unwrap();
    mask.write(0, 0, 4, 2, &[0, 0, 255, 128, 0, 0, 0, 255], 4);
    let mut canvas = Canvas::new(2.0);
    let src = Rect::new(2.0, 0.0, 2.0, 2.0);
    canvas.mask(&mask, src, Rect::new(1.0, 1.0, 1.0, 1.0), WHITE);
    let image = gpu.draw(6, 6, BLACK, &canvas);
    assert_eq!(image.at(2, 2), [255, 255, 255, 255]);
    assert_eq!(image.at(3, 2), [128, 128, 128, 255]);
    assert_eq!(image.at(2, 3), [0, 0, 0, 255]);
    assert_eq!(image.at(3, 3), [255, 255, 255, 255]);
    assert_eq!(image.at(4, 3), [0, 0, 0, 255]);
}

#[test]
fn a_thin_border_is_even_on_all_sides() {
    let gpu = Gpu::new();
    for (scale, faint) in [(1.0, 0.616), (1.25, 0.72), (1.5, 0.818), (2.0, 1.0)] {
        for offset in [0.0, 0.3, 0.5, 0.7] {
            let mut canvas = Canvas::new(scale);
            canvas.shape(
                Rect::new(2.0 + offset, 2.0 + offset, 20.0, 16.0),
                &Shape {
                    border: border(0.5, WHITE),
                    ..Shape::default()
                },
            );
            let image = gpu.draw(50, 50, BLACK, &canvas);
            let across: Vec<u8> = (0..50).map(|x| image.at(x, 14)[0]).collect();
            let down: Vec<u8> = (0..50).map(|y| image.at(14, y)[0]).collect();
            for line in [across, down] {
                let lit: Vec<u8> = line.into_iter().filter(|v| *v > 0).collect();
                let expected = (faint * 255.0f32).round() as i32;
                assert_eq!(lit.len(), 2, "scale {scale}, offset {offset}: {lit:?}");
                for value in lit {
                    assert!(
                        (i32::from(value) - expected).abs() <= 2,
                        "scale {scale}, offset {offset}: {value} instead of {expected}"
                    );
                }
            }
        }
    }
}

#[test]
fn primitives_overlap_in_the_order_added() {
    let gpu = Gpu::new();
    let texture = checkerboard(&gpu);
    let red = Rect::new(0.0, 0.0, 2.0, 2.0);
    let all = Rect::new(0.0, 0.0, 10.0, 10.0);
    let blue = Shape {
        fill: BLUE.into(),
        ..Shape::default()
    };
    let mut canvas = Canvas::new(1.0);
    canvas.shape(all, &blue);
    canvas.image(
        &texture,
        red,
        Rect::new(0.0, 0.0, 6.0, 6.0),
        &ImageStyle {
            filter: Filter::Nearest,
            ..ImageStyle::default()
        },
    );
    canvas.shape(Rect::new(0.0, 0.0, 3.0, 3.0), &blue);
    let image = gpu.draw(10, 10, BLACK, &canvas);
    assert_eq!(image.at(1, 1), [0x3a, 0x6f, 0xb5, 255]);
    assert_eq!(image.at(4, 4), [255, 0, 0, 255]);
    assert_eq!(image.at(8, 8), [0x3a, 0x6f, 0xb5, 255]);
}

#[test]
fn what_was_drawn_is_there_when_told_so() {
    let gpu = Gpu::new();
    let target = gpu.device.texture(4, 4, TextureFormat::Target).unwrap();
    let mut commands = gpu.device.commands().unwrap();
    gpu.renderer
        .draw(&mut commands, &target, Some(BLUE), &Canvas::new(1.0))
        .unwrap();
    let (sender, receiver) = mpsc::channel();
    let drawn = target.clone();
    commands.commit_then(move |result| sender.send(result.map(|()| drawn.read())).unwrap());
    let pixels = receiver
        .recv_timeout(Duration::from_secs(5))
        .unwrap()
        .unwrap();
    let image = common::Image::from_bgra(4, 4, pixels);
    assert_eq!(image.at(3, 3), [0x3a, 0x6f, 0xb5, 255]);
}

#[test]
fn drawing_without_clearing_keeps_what_is_there() {
    let gpu = Gpu::new();
    let target = gpu.device.texture(4, 4, TextureFormat::Target).unwrap();
    let mut commands = gpu.device.commands().unwrap();
    let mut canvas = Canvas::new(1.0);
    gpu.renderer
        .draw(&mut commands, &target, Some(BLUE), &canvas)
        .unwrap();
    canvas.shape(
        Rect::new(0.0, 0.0, 2.0, 4.0),
        &Shape {
            fill: WHITE.into(),
            ..Shape::default()
        },
    );
    gpu.renderer
        .draw(&mut commands, &target, None, &canvas)
        .unwrap();
    commands.commit_and_wait().unwrap();
    let image = common::Image::from_bgra(4, 4, target.read());
    assert_eq!(image.at(0, 0), [255, 255, 255, 255]);
    assert_eq!(image.at(3, 0), [0x3a, 0x6f, 0xb5, 255]);
}

#[test]
fn layers() {
    golden_at_scales("layers", 160.0, 60.0, DARK, |_, canvas| {
        let show = |canvas: &mut Canvas, x: f32, style: LayerStyle| {
            let pivot = Point {
                x: x + 16.0,
                y: 30.0,
            };
            canvas.layer(&LayerStyle { pivot, ..style }, |canvas| {
                let shape = |fill: Color| Shape {
                    radius: Corners::all(5.0),
                    fill: fill.into(),
                    border: None,
                };
                let below = Rect::new(x, 18.0, 24.0, 16.0);
                let shadow = Shadow {
                    offset: Point { x: 0.0, y: 2.0 },
                    blur: 4.0,
                    color: BLACK,
                };
                canvas.shadow(below, Corners::all(5.0), &shadow);
                canvas.shape(below, &shape(BLUE));
                canvas.shape(Rect::new(x + 8.0, 26.0, 24.0, 16.0), &shape(WHITE));
            });
        };
        let style = LayerStyle::default();
        show(
            canvas,
            4.0,
            LayerStyle {
                opacity: 0.5,
                ..style
            },
        );
        show(
            canvas,
            44.0,
            LayerStyle {
                scale: 0.7,
                ..style
            },
        );
        show(
            canvas,
            84.0,
            LayerStyle {
                rotation: 30.0,
                ..style
            },
        );
        let clip = Rect::new(124.0, 12.0, 20.0, 30.0);
        canvas.clip(clip, Corners::all(8.0), |canvas| {
            show(
                canvas,
                124.0,
                LayerStyle {
                    scale: 1.2,
                    opacity: 0.8,
                    ..style
                },
            );
        });
    });
}

#[test]
fn a_layer_that_changes_nothing_is_as_without_it() {
    let gpu = Gpu::new();
    let draw = |canvas: &mut Canvas| {
        let outer = Rect::new(3.0, 3.0, 30.0, 20.0);
        canvas.clip(outer, Corners::all(6.0), |canvas| {
            let shape = Shape {
                radius: Corners::all(4.0),
                fill: BLUE.into(),
                border: border(1.0, WHITE),
            };
            canvas.shape(Rect::new(5.3, 5.0, 40.0, 12.0), &shape);
        });
    };
    let (mut plain, mut layered) = (Canvas::new(1.5), Canvas::new(1.5));
    draw(&mut plain);
    layered.layer(&LayerStyle::default(), |canvas| {
        canvas.layer(&LayerStyle::default(), draw);
    });
    let (plain, layered) = (
        gpu.draw(60, 40, DARK, &plain),
        gpu.draw(60, 40, DARK, &layered),
    );
    for (x, y) in (0..60).flat_map(|x| (0..40).map(move |y| (x, y))) {
        let (a, b) = (plain.at(x, y), layered.at(x, y));
        let near = a.iter().zip(b).all(|(a, b)| a.abs_diff(b) <= 1);
        assert!(near, "at ({x}, {y}): {b:?} instead of {a:?}");
    }
}

#[test]
fn a_layer_turned_by_quarters_keeps_its_pixels() {
    let gpu = Gpu::new();
    // Of 1.5 pixels for each point, half as large on a canvas of 3.
    let mut inner = Canvas::new(1.5);
    let shape = Shape {
        radius: Corners {
            top_left: 6.0,
            ..Corners::SQUARE
        },
        fill: LinearGradient::new(30.0, &[(0.0, BLUE), (1.0, WHITE)]).into(),
        border: border(1.0, WHITE),
    };
    inner.shape(Rect::new(0.0, 0.0, 20.0, 12.0), &shape);
    inner.shape(Rect::new(3.0, 6.0, 5.3, 2.0), &shape);
    let plain = gpu.draw(30, 18, DARK, &inner);
    let layer = Layer::new(inner);

    // Where the pixel at the top left goes, and the way to the next across and down.
    type Way = (i32, i32);
    let cases: [(f32, [f32; 2], Way, Way, Way); 5] = [
        (0.0, [0.5, 0.5], (30, 30), (1, 0), (0, 1)),
        (90.0, [0.5, 0.5], (29, 30), (0, 1), (-1, 0)),
        (180.0, [0.5, 0.5], (29, 29), (-1, 0), (0, -1)),
        (-90.0, [0.5, 0.5], (30, 29), (0, -1), (1, 0)),
        (90.0, [-0.5, 0.5], (29, 29), (0, -1), (-1, 0)),
    ];
    for (rotation, scale, start, across, down) in cases {
        let place = LayerPlace {
            from: Point { x: 0.0, y: 0.0 },
            // Not quite on a pixel.
            to: Point { x: 10.1, y: 9.9 },
            scale,
            rotation,
        };
        let mut canvas = Canvas::new(3.0);
        canvas.clip(Rect::new(0.0, 0.0, 20.0, 20.0), Corners::SQUARE, |canvas| {
            canvas.place_layer(&layer, &place)
        });
        let image = gpu.draw(60, 60, DARK, &canvas);
        for (x, y) in (0..30).flat_map(|x| (0..18).map(move |y| (x, y))) {
            let at = |from: i32, right: i32, down: i32| (from + right * x + down * y) as u32;
            let there = image.at(at(start.0, across.0, down.0), at(start.1, across.1, down.1));
            let here = plain.at(x as u32, y as u32);
            let near = here.iter().zip(there).all(|(a, b)| a.abs_diff(b) <= 1);
            assert!(
                near,
                "{place:?} at ({x}, {y}): {there:?} instead of {here:?}"
            );
        }
    }
}
