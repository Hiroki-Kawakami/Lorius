/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

//! The icon of an app, in the formats systems have for it.

use std::path::Path;

#[cfg(feature = "bundle")]
use resvg::tiny_skia::{FillRule, Mask, Path as Shape, PathBuilder};
use resvg::tiny_skia::{FilterQuality, Pixmap, PixmapPaint, Transform};
use resvg::usvg::{Options, Tree};

use crate::Result;

/// Sides of the pictures Windows picks from, at the scales of its displays.
const WINDOWS_SIDES: [u32; 8] = [16, 20, 24, 32, 40, 48, 64, 256];

/// Of a picture for macOS with a side of 1: where the shape all icons have starts, and the radius
/// of its corners.
#[cfg(feature = "bundle")]
const MACOS_MARGIN: f32 = 100.0 / 1024.0;
#[cfg(feature = "bundle")]
const MACOS_RADIUS: f32 = 185.4 / 1024.0;

pub(crate) enum Art {
    Drawing(Box<Tree>),
    Picture(Pixmap),
}

impl Art {
    pub(crate) fn load(file: &Path) -> Result<Self> {
        let at = |e: String| format!("app.icon: {}: {e}", file.display());
        let data = std::fs::read(file).map_err(|e| at(e.to_string()))?;
        let extension = file.extension().unwrap_or_default().to_ascii_lowercase();
        match extension.to_str() {
            Some("svg") => {
                let tree = Tree::from_data(&data, &Options::default(), &Default::default());
                Ok(Self::Drawing(Box::new(
                    tree.map_err(|e| at(e.to_string()))?,
                )))
            }
            Some("png") => Ok(Self::Picture(decode(&data).map_err(at)?)),
            Some("icon") => Err(at("only macOS has icons of Icon Composer".into())),
            _ => Err(at("an icon is an SVG or PNG file".into())),
        }
    }

    /// In the middle of a square.
    fn draw(&self, side: u32) -> Pixmap {
        let mut to = Pixmap::new(side, side).expect("a size");
        let (width, height) = match self {
            Self::Drawing(tree) => (tree.size().width(), tree.size().height()),
            Self::Picture(picture) => (picture.width() as f32, picture.height() as f32),
        };
        let scale = side as f32 / width.max(height);
        let middle = |length: f32| (side as f32 - length * scale) / 2.0;
        let place =
            Transform::from_scale(scale, scale).post_translate(middle(width), middle(height));
        match self {
            Self::Drawing(tree) => resvg::render(tree, place, &mut to.as_mut()),
            Self::Picture(picture) => {
                let mut picture = picture.clone();
                let mut place = place;
                // Halves first: a filter sees only the pixels next to a place.
                while place.sx < 0.5 && picture.width() > 1 && picture.height() > 1 {
                    let (before, after) = (picture.width(), halved(&picture));
                    let by = before as f32 / after.width() as f32;
                    place = place.pre_scale(by, by);
                    picture = after;
                }
                let paint = PixmapPaint {
                    quality: FilterQuality::Bilinear,
                    ..PixmapPaint::default()
                };
                to.draw_pixmap(0, 0, picture.as_ref(), &paint, place, None);
            }
        }
        to
    }

    /// Pictures by their sides, as a resource of an executable has them.
    pub(crate) fn windows(&self) -> Result<Vec<(u32, Vec<u8>)>> {
        let picture = |side| {
            let drawn = self.draw(side);
            // Parts of Windows read only the largest as PNG.
            let data = if side == 256 {
                encode(&drawn)?
            } else {
                bitmap(&drawn)
            };
            Ok((side, data))
        };
        WINDOWS_SIDES.into_iter().map(picture).collect()
    }

    /// An `.icns` file, with the art in the shape all icons have.
    #[cfg(feature = "bundle")]
    pub(crate) fn macos(&self) -> Result<Vec<u8>> {
        // Each for a side and a scale.
        let kinds: [(&[u8; 4], u32); 10] = [
            (b"ic04", 16),
            (b"ic11", 32),
            (b"ic05", 32),
            (b"ic12", 64),
            (b"ic07", 128),
            (b"ic13", 256),
            (b"ic08", 256),
            (b"ic14", 512),
            (b"ic09", 512),
            (b"ic10", 1024),
        ];
        let mut entries = Vec::new();
        for (kind, side) in kinds {
            let drawn = self.shaped(side);
            let data = match kind {
                b"ic04" | b"ic05" => packed(&drawn),
                _ => encode(&drawn)?,
            };
            entries.extend_from_slice(kind);
            entries.extend((data.len() as u32 + 8).to_be_bytes());
            entries.extend(data);
        }
        let mut file = b"icns".to_vec();
        file.extend((entries.len() as u32 + 8).to_be_bytes());
        file.extend(entries);
        Ok(file)
    }

    #[cfg(feature = "bundle")]
    fn shaped(&self, side: u32) -> Pixmap {
        let margin = MACOS_MARGIN * side as f32;
        let inside = side as f32 - margin * 2.0;
        let whole = inside.ceil() as u32;
        let art = self.draw(whole);
        let mut to = Pixmap::new(side, side).expect("a size");
        let mut mask = Mask::new(side, side).expect("a size");
        let shape = corners(margin, inside, MACOS_RADIUS * side as f32);
        mask.fill_path(&shape, FillRule::Winding, true, Transform::identity());
        let paint = PixmapPaint {
            quality: FilterQuality::Bilinear,
            ..PixmapPaint::default()
        };
        let scale = inside / whole as f32;
        let place = Transform::from_scale(scale, scale).post_translate(margin, margin);
        to.draw_pixmap(0, 0, art.as_ref(), &paint, place, Some(&mask));
        to
    }
}

fn halved(picture: &Pixmap) -> Pixmap {
    let (width, height) = (picture.width() as usize, picture.height() as usize);
    let (half_width, half_height) = (width.div_ceil(2), height.div_ceil(2));
    let mut to = Pixmap::new(half_width as u32, half_height as u32).expect("a size");
    let from = picture.data();
    for (at, pixel) in to.data_mut().as_chunks_mut::<4>().0.iter_mut().enumerate() {
        let (x, y) = (at % half_width * 2, at / half_width * 2);
        let (right, below) = ((x + 1).min(width - 1), (y + 1).min(height - 1));
        for (channel, value) in pixel.iter_mut().enumerate() {
            let all = [(x, y), (right, y), (x, below), (right, below)];
            let sum: u32 = all
                .iter()
                .map(|(x, y)| u32::from(from[(y * width + x) * 4 + channel]))
                .sum();
            *value = ((sum + 2) / 4) as u8;
        }
    }
    to
}

/// A square from `start` with corners that bend gradually, as those of the system do.
#[cfg(feature = "bundle")]
fn corners(start: f32, side: f32, radius: f32) -> Shape {
    // From the corner along one edge and in from it, in radii.
    const BEND: [[(f32, f32); 3]; 3] = [
        [(1.08849, 0.0), (0.86841, 0.0), (0.63149, 0.07491)],
        [(0.37282, 0.16906), (0.16906, 0.37282), (0.07491, 0.63149)],
        [(0.0, 0.86841), (0.0, 1.08849), (0.0, 1.52866)],
    ];
    let end = start + side;
    let mut path = PathBuilder::new();
    for quarter in 0..4 {
        let place = |(along, inward): (f32, f32)| {
            let (along, inward) = (along * radius, inward * radius);
            match quarter {
                0 => (end - along, start + inward),
                1 => (end - inward, end - along),
                2 => (start + along, end - inward),
                _ => (start + inward, start + along),
            }
        };
        let (x, y) = place((1.52866, 0.0));
        if quarter == 0 {
            path.move_to(x, y);
        } else {
            path.line_to(x, y);
        }
        for bend in BEND {
            let [(ax, ay), (bx, by), (x, y)] = bend.map(place);
            path.cubic_to(ax, ay, bx, by, x, y);
        }
    }
    path.close();
    path.finish().expect("a shape")
}

fn decode(data: &[u8]) -> Result<Pixmap> {
    let mut decoder = png::Decoder::new(std::io::Cursor::new(data));
    decoder.set_transformations(
        png::Transformations::normalize_to_color8() | png::Transformations::ALPHA,
    );
    let mut reader = decoder.read_info().map_err(|e| e.to_string())?;
    let size = reader.output_buffer_size().ok_or("it is too large")?;
    let mut pixels = vec![0; size];
    let info = reader.next_frame(&mut pixels).map_err(|e| e.to_string())?;
    let channels = info.color_type.samples();
    let mut picture = Pixmap::new(info.width, info.height).ok_or("it has no size")?;
    let from = pixels.chunks_exact(channels);
    for (to, from) in picture
        .data_mut()
        .as_chunks_mut::<4>()
        .0
        .iter_mut()
        .zip(from)
    {
        let alpha = from[channels - 1];
        for (channel, value) in to[..3].iter_mut().enumerate() {
            let own = from[if channels == 4 { channel } else { 0 }];
            *value = ((u32::from(own) * u32::from(alpha) + 127) / 255) as u8;
        }
        to[3] = alpha;
    }
    Ok(picture)
}

/// Red, green, blue and alpha, not multiplied.
fn straight(picture: &Pixmap) -> impl Iterator<Item = [u8; 4]> + '_ {
    picture.pixels().iter().map(|pixel| {
        let color = pixel.demultiply();
        [color.red(), color.green(), color.blue(), color.alpha()]
    })
}

fn encode(picture: &Pixmap) -> Result<Vec<u8>> {
    let mut data = Vec::new();
    let mut encoder = png::Encoder::new(&mut data, picture.width(), picture.height());
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    encoder.set_source_srgb(png::SrgbRenderingIntent::Perceptual);
    let pixels: Vec<u8> = straight(picture).flatten().collect();
    let written = encoder
        .write_header()
        .and_then(|mut writer| writer.write_image_data(&pixels));
    written.map_err(|e| e.to_string())?;
    Ok(data)
}

/// As a bitmap in an icon: from the bottom up, and with a mask that alpha makes up for.
fn bitmap(picture: &Pixmap) -> Vec<u8> {
    let side = picture.width();
    let mut data = Vec::new();
    let mask_row = side.div_ceil(32) * 4;
    data.extend(40u32.to_le_bytes());
    data.extend(side.to_le_bytes());
    // Of the picture and the mask together.
    data.extend((side * 2).to_le_bytes());
    data.extend(1u16.to_le_bytes());
    data.extend(32u16.to_le_bytes());
    data.extend(0u32.to_le_bytes());
    data.extend((side * side * 4 + mask_row * side).to_le_bytes());
    data.extend([0; 16]);
    let pixels: Vec<[u8; 4]> = straight(picture).collect();
    for row in pixels.chunks_exact(side as usize).rev() {
        data.extend(row.iter().flat_map(|[r, g, b, a]| [*b, *g, *r, *a]));
    }
    data.resize(data.len() + (mask_row * side) as usize, 0);
    data
}

/// Alpha, red, green and blue one after another, each with runs of a value made short.
#[cfg(feature = "bundle")]
fn packed(picture: &Pixmap) -> Vec<u8> {
    let pixels: Vec<[u8; 4]> = straight(picture).collect();
    let mut data = b"ARGB".to_vec();
    for channel in [3, 0, 1, 2] {
        let values: Vec<u8> = pixels.iter().map(|pixel| pixel[channel]).collect();
        let run = |at: usize| {
            let same = values[at..]
                .iter()
                .take(130)
                .take_while(|v| **v == values[at]);
            same.count()
        };
        let mut at = 0;
        while at < values.len() {
            let same = run(at);
            if same >= 3 {
                data.extend([(same + 125) as u8, values[at]]);
                at += same;
                continue;
            }
            let start = at;
            while at < values.len() && at - start < 128 && run(at) < 3 {
                at += 1;
            }
            data.push((at - start - 1) as u8);
            data.extend(&values[start..at]);
        }
    }
    data
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::Directory;

    fn art(name: &str, data: &[u8]) -> Art {
        let directory = Directory::new("icon");
        let file = directory.path().join(name);
        std::fs::write(&file, data).unwrap();
        Art::load(&file).unwrap()
    }

    #[test]
    fn pictures_and_drawings_fill_the_icon() {
        let svg = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 8 8">
            <path fill="#36a" d="M0 0h8v8H0z"/></svg>"##;
        let drawing = art("icon.svg", svg);
        let png = encode(&drawing.draw(300)).unwrap();
        for art in [drawing, art("icon.png", &png)] {
            for (side, data) in art.windows().unwrap() {
                // The first pixel of a bitmap follows its header.
                match side {
                    256 => assert_eq!(decode(&data).unwrap().pixels()[0].blue(), 0xaa),
                    _ => assert_eq!(data[40..44], [0xaa, 0x66, 0x33, 0xff], "{side}"),
                }
            }
        }
    }

    #[cfg(feature = "bundle")]
    #[test]
    fn small_icons_are_packed() {
        let mut picture = Pixmap::new(16, 16).unwrap();
        picture.fill(resvg::tiny_skia::Color::WHITE);
        // 256 of each channel, as 130 and 126.
        let channel = [255, 255, 251, 255];
        assert_eq!(
            packed(&picture),
            [&b"ARGB"[..], &channel.repeat(4)].concat()
        );
    }
}
