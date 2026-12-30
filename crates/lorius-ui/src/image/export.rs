/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

//! Pictures as PNG files, for other apps.

use std::sync::Arc;

use lorius_gfx::{Yuv, YuvMatrix, YuvRange};

use super::decode::{Decoders, guarded};
use super::pixels::{ChromaLevels, Level, Raster};
use super::store::{Source, open};
use super::{Image, Origin, Surroundings, png};
use crate::core::language::language;
use crate::platform::Appearance;

const SIGNATURE: &[u8] = b"\x89PNG\r\n\x1a\n";

impl Image {
    pub(crate) fn png(&self, decoders: &Decoders) -> Result<Vec<u8>, String> {
        let image = self.pick(Surroundings {
            scale: 1.0,
            appearance: Appearance::Light,
            language: language(),
        });
        if let Origin::Encoded(data) = &image.origin
            && data.starts_with(SIGNATURE)
        {
            return Ok(data.to_vec());
        }
        let (width, height, pixels) = image.pixels_of(decoders)?;
        Ok(png::encode(width, height, &pixels))
    }

    /// The width and height in pixels, and the pixels as BGRA, premultiplied.
    #[cfg(windows)]
    pub(crate) fn bitmap(&self, decoders: &Decoders) -> Result<(u32, u32, Vec<u8>), String> {
        self.pick(Surroundings {
            scale: 1.0,
            appearance: Appearance::Light,
            language: language(),
        })
        .pixels_of(decoders)
    }

    fn pixels_of(&self, decoders: &Decoders) -> Result<(u32, u32, Vec<u8>), String> {
        let raster = match &self.origin {
            Origin::Pixels(pixels) => Arc::clone(pixels).raster((pixels.width, pixels.height)),
            origin => {
                let (source, size) = open(origin, decoders)?;
                match source {
                    Source::Picture(mut picture) => guarded(|| picture.draw(size))?.raster(size),
                    Source::Pixels(pixels) => pixels.raster(size),
                }
            }
        }?;
        let (width, height) = raster.size();
        Ok((width, height, bgra(&raster)))
    }
}

/// Premultiplied.
fn bgra(raster: &Raster) -> Vec<u8> {
    match raster {
        Raster::Color(levels) => {
            let pixels = levels.all[0].bytes.as_chunks::<4>().0.iter();
            pixels.flat_map(|&[r, g, b, a]| [b, g, r, a]).collect()
        }
        Raster::Yuv { yuv, luma, chroma } => {
            let luma = &luma.all[0];
            let (cb, cr) = match chroma {
                ChromaLevels::CbCr(both) => (
                    Plane::new(&both.all[0], 0, 2),
                    Plane::new(&both.all[0], 1, 2),
                ),
                ChromaLevels::CrCb(both) => (
                    Plane::new(&both.all[0], 1, 2),
                    Plane::new(&both.all[0], 0, 2),
                ),
                ChromaLevels::Apart(cb, cr) => {
                    (Plane::new(&cb.all[0], 0, 1), Plane::new(&cr.all[0], 0, 1))
                }
            };
            let shown = Plane::new(luma, 0, 1);
            let (across, down) = (
                luma.width.div_ceil(cb.level.width),
                luma.height.div_ceil(cb.level.height),
            );
            let mut out = Vec::with_capacity(luma.width as usize * luma.height as usize * 4);
            for y in 0..luma.height {
                for x in 0..luma.width {
                    let (u, v) = (x / across, y / down);
                    let [r, g, b] = rgb(*yuv, [shown.at(x, y), cb.at(u, v), cr.at(u, v)]);
                    out.extend([b, g, r, 255]);
                }
            }
            out
        }
    }
}

/// One channel of a level.
struct Plane<'a> {
    level: &'a Level,
    channel: usize,
    channels: usize,
    /// Bytes in a value.
    wide: usize,
}

impl<'a> Plane<'a> {
    fn new(level: &'a Level, channel: usize, channels: usize) -> Self {
        let values = level.width as usize * level.height as usize * channels;
        Self {
            level,
            channel,
            channels,
            wide: level.bytes.len() / values,
        }
    }

    /// From 0 to 255.
    fn at(&self, x: u32, y: u32) -> f32 {
        let pixel = y as usize * self.level.width as usize + x as usize;
        let at = (pixel * self.channels + self.channel) * self.wide;
        let bytes = &self.level.bytes[at..at + self.wide];
        match *bytes {
            [low, high] => f32::from(u16::from_ne_bytes([low, high])) / 256.0,
            _ => bytes[0].into(),
        }
    }
}

fn rgb(yuv: Yuv, [y, cb, cr]: [f32; 3]) -> [u8; 3] {
    let (y, cb, cr) = match yuv.range {
        YuvRange::Full => (y / 255.0, (cb - 128.0) / 255.0, (cr - 128.0) / 255.0),
        YuvRange::Limited => (
            (y - 16.0) / 219.0,
            (cb - 128.0) / 224.0,
            (cr - 128.0) / 224.0,
        ),
    };
    let (red, blue) = match yuv.matrix {
        YuvMatrix::Bt601 => (0.299, 0.114),
        YuvMatrix::Bt709 => (0.2126, 0.0722),
        YuvMatrix::Bt2020 => (0.2627, 0.0593),
    };
    let r = y + 2.0 * (1.0 - red) * cr;
    let b = y + 2.0 * (1.0 - blue) * cb;
    let g = (y - red * r - blue * b) / (1.0 - red - blue);
    [r, g, b].map(|c| (c * 255.0).round().clamp(0.0, 255.0) as u8)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn video_colors_become_rgb() {
        let yuv = |range| Yuv {
            matrix: YuvMatrix::Bt709,
            range,
            siting: Yuv::JPEG.siting,
        };
        let limited = yuv(YuvRange::Limited);
        assert_eq!(rgb(limited, [16.0, 128.0, 128.0]), [0, 0, 0]);
        assert_eq!(rgb(limited, [235.0, 128.0, 128.0]), [255, 255, 255]);
        // Whole numbers of the three only come near a pure red.
        let red = rgb(limited, [63.0, 102.0, 240.0]);
        assert!(red[0] == 255 && red[1] <= 1 && red[2] <= 1, "{red:?}");
        assert_eq!(rgb(yuv(YuvRange::Full), [128.0; 3]), [128; 3]);
    }
}
