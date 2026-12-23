/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

use std::fs::{self, File};
use std::io::{BufReader, BufWriter};
use std::path::{Path, PathBuf};

use lorius_gfx::{Canvas, Color, Device, Renderer, TextureFormat};

/// How far a channel may be from the golden image's: GPUs round differently.
const TOLERANCE: u8 = 2;

pub struct Gpu {
    pub device: Device,
    pub renderer: Renderer,
}

impl Gpu {
    pub fn new() -> Self {
        let device = Device::new().unwrap();
        Self {
            renderer: Renderer::new(&device).unwrap(),
            device,
        }
    }

    /// Draws `canvas` over `clear` in a target of `width` by `height` pixels.
    pub fn draw(&self, width: u32, height: u32, clear: Color, canvas: &Canvas) -> Image {
        let target = self
            .device
            .texture(width, height, TextureFormat::Target)
            .unwrap();
        let mut commands = self.device.commands().unwrap();
        self.renderer
            .draw(&mut commands, &target, Some(clear), canvas)
            .unwrap();
        commands.commit_and_wait().unwrap();
        Image::from_bgra(width, height, target.read())
    }
}

#[derive(PartialEq)]
pub struct Image {
    pub width: u32,
    pub height: u32,
    rgba: Vec<u8>,
}

impl Image {
    pub fn from_bgra(width: u32, height: u32, mut pixels: Vec<u8>) -> Self {
        for pixel in pixels.as_chunks_mut::<4>().0 {
            pixel.swap(0, 2);
        }
        Self {
            width,
            height,
            rgba: pixels,
        }
    }

    pub fn at(&self, x: u32, y: u32) -> [u8; 4] {
        let start = (y * self.width + x) as usize * 4;
        self.rgba[start..start + 4].try_into().unwrap()
    }

    pub fn save(&self, path: &Path) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        let file = BufWriter::new(File::create(path).unwrap());
        let mut encoder = png::Encoder::new(file, self.width, self.height);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder.write_header().unwrap();
        writer.write_image_data(&self.rgba).unwrap();
    }

    fn load(path: &Path) -> Option<Self> {
        let decoder = png::Decoder::new(BufReader::new(File::open(path).ok()?));
        let mut reader = decoder.read_info().unwrap();
        let mut rgba = vec![0; reader.output_buffer_size().unwrap()];
        let info = reader.next_frame(&mut rgba).unwrap();
        assert_eq!(info.color_type, png::ColorType::Rgba);
        Some(Self {
            width: info.width,
            height: info.height,
            rgba,
        })
    }

    fn difference(&self, other: &Image) -> Option<String> {
        if (self.width, self.height) != (other.width, other.height) {
            return Some(format!(
                "{}x{} instead of {}x{}",
                self.width, self.height, other.width, other.height
            ));
        }
        let apart = |i: &usize| self.rgba[*i].abs_diff(other.rgba[*i]) > TOLERANCE;
        let wrong: Vec<usize> = (0..self.rgba.len()).filter(apart).collect();
        let first = *wrong.first()? as u32 / 4;
        let (x, y) = (first % self.width, first / self.width);
        Some(format!(
            "{} channels differ, first at ({x}, {y}): {:?} instead of {:?}",
            wrong.len(),
            self.at(x, y),
            other.at(x, y)
        ))
    }
}

/// Compares `image` with tests/golden/`name`.png, or replaces that with it if
/// `LORIUS_UPDATE_GOLDEN` is set. A wrong image is left in the target directory.
pub fn assert_golden(name: &str, image: &Image) {
    let golden = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/golden")
        .join(format!("{name}.png"));
    if std::env::var_os("LORIUS_UPDATE_GOLDEN").is_some() {
        image.save(&golden);
        return;
    }
    let difference = match Image::load(&golden) {
        Some(expected) => image.difference(&expected),
        None => Some("no golden image".into()),
    };
    if let Some(difference) = difference {
        let actual = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("{name}.png"));
        image.save(&actual);
        panic!("{name}: {difference}; drew {}", actual.display());
    }
}
