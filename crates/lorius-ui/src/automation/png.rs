/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

//! Writes pictures as PNG, compressing only runs, which UIs are mostly made of.

/// `pixels` are BGRA, premultiplied.
pub(super) fn encode(width: u32, height: u32, pixels: &[u8]) -> Vec<u8> {
    let row = width as usize * 4;
    assert_eq!(pixels.len(), row * height as usize);
    let straight: Vec<u8> = pixels
        .as_chunks::<4>()
        .0
        .iter()
        .flat_map(|&[b, g, r, a]| {
            let whole = |c: u8| match a {
                0 => 0,
                a => ((u32::from(c) * 255 + u32::from(a) / 2) / u32::from(a)).min(255) as u8,
            };
            [whole(r), whole(g), whole(b), a]
        })
        .collect();
    // Each byte as the difference to the one above, so that what does not change is zeros.
    let mut filtered = Vec::with_capacity(straight.len() + height as usize);
    for y in 0..height as usize {
        filtered.push(2);
        for x in 0..row {
            let above = if y > 0 {
                straight[(y - 1) * row + x]
            } else {
                0
            };
            filtered.push(straight[y * row + x].wrapping_sub(above));
        }
    }
    let mut png = b"\x89PNG\r\n\x1a\n".to_vec();
    let mut header = Vec::new();
    header.extend(width.to_be_bytes());
    header.extend(height.to_be_bytes());
    // 8 bits, RGBA, and the only compression, filtering and no interlacing.
    header.extend([8, 6, 0, 0, 0]);
    chunk(&mut png, b"IHDR", &header);
    chunk(&mut png, b"sRGB", &[0]);
    chunk(&mut png, b"IDAT", &compress(&filtered));
    chunk(&mut png, b"IEND", &[]);
    png
}

fn chunk(png: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
    png.extend((data.len() as u32).to_be_bytes());
    let start = png.len();
    png.extend(kind);
    png.extend(data);
    let crc = crc(&png[start..]);
    png.extend(crc.to_be_bytes());
}

fn crc(data: &[u8]) -> u32 {
    let table: [u32; 256] = std::array::from_fn(|n| {
        (0..8).fold(n as u32, |c, _| {
            if c & 1 == 1 {
                0xedb8_8320 ^ (c >> 1)
            } else {
                c >> 1
            }
        })
    });
    !data.iter().fold(!0, |c, &byte| {
        table[((c ^ u32::from(byte)) & 0xff) as usize] ^ (c >> 8)
    })
}

struct Bits {
    out: Vec<u8>,
    held: u64,
    count: u32,
}

impl Bits {
    /// The low bit first.
    fn push(&mut self, bits: u32, count: u32) {
        self.held |= u64::from(bits) << self.count;
        self.count += count;
        while self.count >= 8 {
            self.out.push(self.held as u8);
            self.held >>= 8;
            self.count -= 8;
        }
    }

    /// Codes go the high bit first.
    fn push_code(&mut self, code: u32, count: u32) {
        self.push(code.reverse_bits() >> (32 - count), count);
    }

    /// In the fixed code of deflate.
    fn push_symbol(&mut self, symbol: u32) {
        match symbol {
            0..=143 => self.push_code(0x30 + symbol, 8),
            144..=255 => self.push_code(0x190 + symbol - 144, 9),
            256..=279 => self.push_code(symbol - 256, 7),
            _ => self.push_code(0xc0 + symbol - 280, 8),
        }
    }

    /// The last byte again, `length` times, from 3 to 258.
    fn push_run(&mut self, length: u32) {
        if length == 258 {
            self.push_symbol(285);
        } else {
            // From 11 on, four lengths share each number of extra bits.
            let from = length - 3;
            let extra = from.max(4).ilog2() - 2;
            let symbol = 257 + 4 * extra + (from >> extra);
            self.push_symbol(symbol);
            self.push(from & ((1 << extra) - 1), extra);
        }
        // From one byte back.
        self.push_code(0, 5);
    }
}

fn compress(data: &[u8]) -> Vec<u8> {
    let mut bits = Bits {
        out: vec![0x78, 0x01],
        held: 0,
        count: 0,
    };
    // One last block in the fixed code.
    bits.push(0b011, 3);
    let mut at = 0;
    while at < data.len() {
        let byte = data[at];
        bits.push_symbol(byte.into());
        at += 1;
        let mut run = data[at..].iter().take_while(|&&b| b == byte).count();
        while run >= 3 {
            let length = run.min(258);
            bits.push_run(length as u32);
            at += length;
            run -= length;
        }
    }
    bits.push_symbol(256);
    bits.push(0, 7);
    let mut out = bits.out;
    let (mut a, mut b) = (1u32, 0u32);
    for &byte in data {
        a = (a + u32::from(byte)) % 65521;
        b = (b + a) % 65521;
    }
    out.extend((b << 16 | a).to_be_bytes());
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn checksums_match_known_ones() {
        assert_eq!(crc(b"123456789"), 0xcbf4_3926);
        assert_eq!(compress(b"")[..], [0x78, 0x01, 0x03, 0x00, 0, 0, 0, 1]);
    }

    #[test]
    fn runs_compress() {
        let png = encode(400, 300, &[255; 400 * 300 * 4]);
        assert!(png.len() < 5000, "{}", png.len());
    }

    /// The system's reader takes it, with every length of run.
    #[cfg(target_os = "macos")]
    #[test]
    fn the_system_reads_it() {
        use objc2::AnyThread;
        use objc2_app_kit::NSBitmapImageRep;
        use objc2_foundation::NSData;

        let mut pixels = Vec::new();
        for run in 1..300usize {
            for _ in 0..run {
                pixels.extend([run as u8, (run / 2) as u8, 7, 255]);
            }
        }
        let width = 130;
        let height = pixels.len() / 4 / width;
        pixels.truncate(width * height * 4);
        let png = encode(width as u32, height as u32, &pixels);
        let image =
            NSBitmapImageRep::initWithData(NSBitmapImageRep::alloc(), &NSData::with_bytes(&png))
                .expect("a picture");
        assert_eq!(image.pixelsWide(), width as isize);
        let row = image.bytesPerRow() as usize;
        let read = |x: usize, y: usize| unsafe {
            let at = image.bitmapData().add(y * row + x * 4);
            [*at, *at.add(1), *at.add(2), *at.add(3)]
        };
        for (i, &[b, g, r, a]) in pixels.as_chunks::<4>().0.iter().enumerate() {
            assert_eq!(read(i % width, i / width), [r, g, b, a], "pixel {i}");
        }
    }
}
