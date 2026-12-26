/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

//! Decodes WebP, which the system does only with an extension from its store. Of an animation,
//! that is the first frame.

use std::io::Cursor;

use image_webp::WebPDecoder;
use lorius_gfx::Alpha;

use super::Extent;
use super::decode::{Decoder, Encoded, Picture};
use super::pixels::{Orientation, PixelFormat, Pixels, Plane};
use super::windows::to_srgb;

pub(super) struct WebP;

impl Decoder for WebP {
    fn accepts(&self, encoded: &Encoded) -> bool {
        let data = encoded.data();
        data.starts_with(b"RIFF") && data.get(8..12) == Some(b"WEBP")
    }

    fn open(&self, encoded: Encoded) -> Result<Box<dyn Picture>, String> {
        let mut decoder = decoder(&encoded)?;
        let exif = decoder.exif_metadata().ok().flatten();
        let orientation = exif.and_then(|exif| orientation(&exif));
        let orientation = orientation.unwrap_or(Orientation::AS_IS);
        let size = orientation.turned(decoder.dimensions());
        Ok(Box::new(File {
            encoded,
            orientation,
            size,
        }))
    }
}

fn decoder(encoded: &Encoded) -> Result<WebPDecoder<Cursor<&[u8]>>, String> {
    WebPDecoder::new(Cursor::new(encoded.data())).map_err(|e| e.to_string())
}

struct File {
    encoded: Encoded,
    orientation: Orientation,
    size: Extent,
}

impl Picture for File {
    fn size(&self) -> Extent {
        self.size
    }

    fn draw(&mut self, _: Extent) -> Result<Pixels, String> {
        let mut decoder = decoder(&self.encoded)?;
        let (width, height) = decoder.dimensions();
        let mut data = vec![0; decoder.output_buffer_size().ok_or("too large to decode")?];
        let read = decoder.read_image(&mut data);
        read.map_err(|e| e.to_string())?;
        if !decoder.has_alpha() {
            let pixels = data.as_chunks::<3>().0.iter();
            data = pixels.flat_map(|&[r, g, b]| [r, g, b, 255]).collect();
        }
        if let Ok(Some(profile)) = decoder.icc_profile() {
            match to_srgb(&data, (width, height), &profile) {
                Ok(converted) => data = converted,
                Err(e) => eprintln!("[lorius] the color profile of an image: {e}"),
            }
        }
        let data = self.orientation.turn(data, (width, height));
        let (width, height) = self.size;
        Ok(Pixels {
            format: PixelFormat::Rgba8,
            alpha: Alpha::Straight,
            width,
            height,
            planes: vec![Plane {
                data,
                bytes_per_row: width as usize * 4,
            }],
        })
    }
}

fn orientation(exif: &[u8]) -> Option<Orientation> {
    const TAG: u16 = 0x0112;
    let exif = exif.strip_prefix(b"Exif\0\0").unwrap_or(exif);
    let little = match exif.get(..2)? {
        b"II" => true,
        b"MM" => false,
        _ => return None,
    };
    let short = |at: usize| {
        let bytes = exif.get(at..at.checked_add(2)?)?.try_into().ok()?;
        Some(if little {
            u16::from_le_bytes(bytes)
        } else {
            u16::from_be_bytes(bytes)
        })
    };
    let (high, low) = if little { (6, 4) } else { (4, 6) };
    let directory = usize::from(short(high)?) << 16 | usize::from(short(low)?);
    let count = usize::from(short(directory)?);
    let mut entries = (0..count).map(|entry| directory + 2 + entry * 12);
    let entry = entries.find(|&entry| short(entry) == Some(TAG))?;
    Orientation::new(short(entry + 8)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_orientation_is_read_in_either_byte_order() {
        let little = b"II\x2a\0\x08\0\0\0\x02\0\
            \x0f\x01\x03\0\x01\0\0\0\x05\0\0\0\
            \x12\x01\x03\0\x01\0\0\0\x06\0\0\0";
        let big = b"MM\0\x2a\0\0\0\x08\0\x01\x01\x12\0\x03\0\0\0\x01\0\x08\0\0";
        assert_eq!(orientation(little), Orientation::new(6));
        let prefixed = [b"Exif\0\0", &big[..]].concat();
        assert_eq!(orientation(&prefixed), Orientation::new(8));
        assert_eq!(orientation(&little[..20]), None);
        assert_eq!(orientation(b""), None);
    }
}
