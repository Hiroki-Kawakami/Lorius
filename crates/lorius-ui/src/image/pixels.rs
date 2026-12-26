/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

//! Pixels in memory, and what of them goes to the GPU.

use std::borrow::Cow;

use lorius_gfx::gpu::level_size;
use lorius_gfx::{Alpha, ChromaSiting, TextureFormat, Yuv};

use super::Extent;

/// The longest side of a texture on any GPU.
pub(crate) const LONGEST: u32 = 16384;

/// How the pixels of a picture lie in memory. Colors are those of sRGB. Channels are in the order
/// of their names, and those of 16 bits have the byte order of the machine.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PixelFormat {
    Rgba8,
    Bgra8,
    Rgb8,
    Bgr8,
    Gray8,
    GrayAlpha8,
    Rgba16,
    Gray16,
    /// Luma, then Cb and Cr in turn, half as wide and high.
    Nv12(Yuv),
    /// Luma, then Cr and Cb in turn, half as wide and high.
    Nv21(Yuv),
    /// Luma, Cb and Cr, the latter two half as wide and high.
    I420(Yuv),
    /// Luma, Cb and Cr, the latter two half as wide.
    I422(Yuv),
    /// Luma, Cb and Cr.
    I444(Yuv),
    /// As `Nv12`, with 10 bits at the top of 16.
    P010(Yuv),
    /// Y, Cb, Y and Cr for each two pixels, in one plane.
    Yuy2(Yuv),
    /// Cb, Y, Cr and Y for each two pixels, in one plane.
    Uyvy(Yuv),
}

/// Rows from the top, each `bytes_per_row` after the one before. The last may end with its last
/// pixel.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Plane {
    pub data: Vec<u8>,
    pub bytes_per_row: usize,
}

/// A picture as pixels. Planes of chroma that are half as wide or high are so rounded up.
#[derive(Debug, Clone, PartialEq)]
pub struct Pixels {
    pub format: PixelFormat,
    /// Has no effect on formats without alpha.
    pub alpha: Alpha,
    pub width: u32,
    pub height: u32,
    pub planes: Vec<Plane>,
}

/// How a plane is made up: how many pixels of the picture one of its units is for across and
/// down, and the bytes in a unit.
struct Unit(u32, u32, usize);

impl PixelFormat {
    fn units(self) -> Vec<Unit> {
        match self {
            Self::Rgba8 | Self::Bgra8 => vec![Unit(1, 1, 4)],
            Self::Rgb8 | Self::Bgr8 => vec![Unit(1, 1, 3)],
            Self::Gray8 => vec![Unit(1, 1, 1)],
            Self::GrayAlpha8 | Self::Gray16 => vec![Unit(1, 1, 2)],
            Self::Rgba16 => vec![Unit(1, 1, 8)],
            Self::Nv12(_) | Self::Nv21(_) => vec![Unit(1, 1, 1), Unit(2, 2, 2)],
            Self::I420(_) => vec![Unit(1, 1, 1), Unit(2, 2, 1), Unit(2, 2, 1)],
            Self::I422(_) => vec![Unit(1, 1, 1), Unit(2, 1, 1), Unit(2, 1, 1)],
            Self::I444(_) => vec![Unit(1, 1, 1), Unit(1, 1, 1), Unit(1, 1, 1)],
            Self::P010(_) => vec![Unit(1, 1, 2), Unit(2, 2, 4)],
            Self::Yuy2(_) | Self::Uyvy(_) => vec![Unit(2, 1, 4)],
        }
    }
}

/// A level of a texture, without gaps between rows.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Level {
    pub(crate) width: u32,
    pub(crate) height: u32,
    pub(crate) bytes: Vec<u8>,
}

#[derive(Debug)]
pub(crate) struct Levels {
    pub(crate) format: TextureFormat,
    pub(crate) all: Vec<Level>,
}

/// What a picture is to the GPU.
#[derive(Debug)]
pub(crate) enum Raster {
    /// RGBA, premultiplied.
    Color(Levels),
    Yuv {
        yuv: Yuv,
        luma: Levels,
        chroma: ChromaLevels,
    },
}

#[derive(Debug)]
pub(crate) enum ChromaLevels {
    CbCr(Levels),
    CrCb(Levels),
    Apart(Levels, Levels),
}

impl Raster {
    pub(crate) fn size(&self) -> (u32, u32) {
        let (Self::Color(levels) | Self::Yuv { luma: levels, .. }) = self;
        (levels.all[0].width, levels.all[0].height)
    }
}

impl Pixels {
    /// Tells what is wrong with the planes.
    pub(crate) fn check(&self) -> Result<(), String> {
        let (width, height) = (self.width, self.height);
        if width == 0 || height == 0 {
            return Err("the picture has no pixels".into());
        }
        let units = self.format.units();
        if units.len() != self.planes.len() {
            let (has, needs) = (self.planes.len(), units.len());
            return Err(format!("{:?} has {needs} planes, not {has}", self.format));
        }
        for (at, (&Unit(across, down, bytes), plane)) in units.iter().zip(&self.planes).enumerate()
        {
            let row = width.div_ceil(across) as usize * bytes;
            let (has, stride) = (plane.data.len(), plane.bytes_per_row);
            let needs = (height.div_ceil(down) as usize - 1)
                .checked_mul(stride)
                .and_then(|above| above.checked_add(row));
            if stride < row || needs.is_none_or(|needs| has < needs) {
                return Err(format!(
                    "plane {at} of {width}x{height} {:?} is too small: {has} bytes, {stride} per row",
                    self.format
                ));
            }
        }
        Ok(())
    }

    /// The planes without gaps.
    fn tight(&self) -> Vec<Tight<'_>> {
        let units = self.format.units();
        let planes = units.iter().zip(&self.planes);
        planes
            .map(|(&Unit(across, down, bytes), plane)| {
                let (wide, high) = (self.width.div_ceil(across), self.height.div_ceil(down));
                let row = wide as usize * bytes;
                let data = if plane.bytes_per_row == row {
                    Cow::Borrowed(&plane.data[..row * high as usize])
                } else {
                    let rows = plane.data.chunks(plane.bytes_per_row).take(high as usize);
                    Cow::Owned(rows.flat_map(|line| &line[..row]).copied().collect())
                };
                (wide, high, data)
            })
            .collect()
    }

    /// The levels to show the picture `wanted` large: without those that are larger than needed.
    pub(crate) fn raster(&self, wanted: (u32, u32)) -> Result<Raster, String> {
        self.check()?;
        let planes = self.tight();
        let skip = skipped((self.width, self.height), wanted);
        // Pixels of chroma lie in the middle of those they are for once these are averaged.
        let settled = |yuv: Yuv| Yuv {
            siting: if skip > 0 {
                ChromaSiting::Center
            } else {
                yuv.siting
            },
            ..yuv
        };
        let count = level_count(self.width, self.height);
        let levels = |(width, height, bytes): &Tight, format| {
            make_levels((*width, *height), bytes.to_vec(), format, skip, count)
        };
        let (r8, rg8) = (TextureFormat::R8, TextureFormat::Rg8);
        Ok(match self.format {
            PixelFormat::Nv12(yuv) => Raster::Yuv {
                yuv: settled(yuv),
                luma: levels(&planes[0], r8),
                chroma: ChromaLevels::CbCr(levels(&planes[1], rg8)),
            },
            PixelFormat::Nv21(yuv) => Raster::Yuv {
                yuv: settled(yuv),
                luma: levels(&planes[0], r8),
                chroma: ChromaLevels::CrCb(levels(&planes[1], rg8)),
            },
            PixelFormat::P010(yuv) => Raster::Yuv {
                yuv: settled(yuv),
                luma: levels(&planes[0], TextureFormat::R16),
                chroma: ChromaLevels::CbCr(levels(&planes[1], TextureFormat::Rg16)),
            },
            PixelFormat::I420(yuv) | PixelFormat::I422(yuv) | PixelFormat::I444(yuv) => {
                Raster::Yuv {
                    yuv: settled(yuv),
                    luma: levels(&planes[0], r8),
                    chroma: ChromaLevels::Apart(levels(&planes[1], r8), levels(&planes[2], r8)),
                }
            }
            PixelFormat::Yuy2(yuv) | PixelFormat::Uyvy(yuv) => {
                let luma_first = matches!(self.format, PixelFormat::Yuy2(_));
                let (luma, chroma) = apart(&planes[0], self.width, luma_first);
                Raster::Yuv {
                    yuv: settled(yuv),
                    luma: levels(&luma, r8),
                    chroma: ChromaLevels::CbCr(levels(&chroma, rg8)),
                }
            }
            _ => {
                let color = rgba(self.format, self.alpha, &planes[0].2);
                let (size, format) = ((self.width, self.height), TextureFormat::Rgba8);
                Raster::Color(make_levels(size, color, format, skip, count))
            }
        })
    }
}

/// The width, height and bytes of a plane without gaps.
type Tight<'a> = (u32, u32, Cow<'a, [u8]>);

/// How many levels are larger than needed for `wanted`, or than a texture can be.
pub(super) fn skipped((width, height): (u32, u32), wanted: (u32, u32)) -> u32 {
    let mut skip = 0;
    loop {
        let now = level_size(width, height, skip);
        let next = level_size(width, height, skip + 1);
        let enough = next.0 >= wanted.0.max(1) && next.1 >= wanted.1.max(1) && next != now;
        if !enough && now.0.max(now.1) <= LONGEST {
            return skip;
        }
        skip += 1;
    }
}

fn level_count(width: u32, height: u32) -> u32 {
    width.max(height).ilog2() + 1
}

/// Splits a plane of luma and chroma in turn.
fn apart(plane: &Tight, width: u32, luma_first: bool) -> (Tight<'static>, Tight<'static>) {
    let (pairs, height, bytes) = plane;
    let (mut luma, mut chroma) = (Vec::new(), Vec::new());
    for row in bytes.chunks_exact(*pairs as usize * 4) {
        let start = luma.len();
        for &[a, b, c, d] in row.as_chunks::<4>().0 {
            if luma_first {
                luma.extend([a, c]);
                chroma.extend([b, d]);
            } else {
                luma.extend([b, d]);
                chroma.extend([a, c]);
            }
        }
        luma.truncate(start + width as usize);
    }
    (
        (width, *height, Cow::Owned(luma)),
        (*pairs, *height, Cow::Owned(chroma)),
    )
}

/// As RGBA of 8 bits, premultiplied.
fn rgba(format: PixelFormat, alpha: Alpha, bytes: &[u8]) -> Vec<u8> {
    let wide = |[a, b]: [u8; 2]| ((u32::from(u16::from_ne_bytes([a, b])) + 128) / 257) as u8;
    let mut out: Vec<u8> = match format {
        PixelFormat::Rgba8 => bytes.to_vec(),
        PixelFormat::Bgra8 => {
            let pixels = bytes.as_chunks::<4>().0.iter();
            pixels.flat_map(|&[b, g, r, a]| [r, g, b, a]).collect()
        }
        PixelFormat::Rgb8 => {
            let pixels = bytes.as_chunks::<3>().0.iter();
            pixels.flat_map(|&[r, g, b]| [r, g, b, 255]).collect()
        }
        PixelFormat::Bgr8 => {
            let pixels = bytes.as_chunks::<3>().0.iter();
            pixels.flat_map(|&[b, g, r]| [r, g, b, 255]).collect()
        }
        PixelFormat::Gray8 => bytes.iter().flat_map(|&g| [g, g, g, 255]).collect(),
        PixelFormat::GrayAlpha8 => {
            let pixels = bytes.as_chunks::<2>().0.iter();
            pixels.flat_map(|&[g, a]| [g, g, g, a]).collect()
        }
        PixelFormat::Rgba16 => bytes.as_chunks::<2>().0.iter().map(|&c| wide(c)).collect(),
        PixelFormat::Gray16 => {
            let pixels = bytes.as_chunks::<2>().0.iter();
            pixels
                .flat_map(|&g| {
                    let g = wide(g);
                    [g, g, g, 255]
                })
                .collect()
        }
        _ => unreachable!("a format with chroma"),
    };
    for pixel in out.as_chunks_mut::<4>().0 {
        match alpha {
            Alpha::Opaque => pixel[3] = 255,
            Alpha::Straight if pixel[3] < 255 => {
                let a = u32::from(pixel[3]);
                for channel in &mut pixel[..3] {
                    *channel = ((u32::from(*channel) * a + 127) / 255) as u8;
                }
            }
            _ => {}
        }
    }
    out
}

/// The levels of a plane from `skip` on, of a picture that has `count`. A plane of chroma may be
/// down to a pixel before that, and has one level then.
fn make_levels(
    (width, height): (u32, u32),
    bytes: Vec<u8>,
    format: TextureFormat,
    skip: u32,
    count: u32,
) -> Levels {
    let mut level = Level {
        width,
        height,
        bytes,
    };
    let mut all = Vec::new();
    for at in 0..count {
        let last = level.width == 1 && level.height == 1;
        let next = (at + 1 < count && !last).then(|| halved(&level, format));
        if at >= skip || next.is_none() {
            all.push(level);
        }
        let Some(next) = next else {
            break;
        };
        level = next;
    }
    Levels { format, all }
}

fn halved(level: &Level, format: TextureFormat) -> Level {
    match format {
        TextureFormat::R8 => halve::<1>(level),
        TextureFormat::Rg8 => halve::<2>(level),
        TextureFormat::R16 => halve_wide::<1>(level),
        TextureFormat::Rg16 => halve_wide::<2>(level),
        TextureFormat::Rgba8 | TextureFormat::Target => halve::<4>(level),
    }
}

/// Which three pixels in a line of `from` pixel `at` of the half as long one covers, and how much
/// of each. An odd length has each cover a little more than two.
fn shares(from: u32, at: u32) -> ([usize; 3], [u64; 3]) {
    let half = (from / 2).max(1);
    let first = (at * 2) as usize;
    let last = from as usize - 1;
    let pixels = [first, (first + 1).min(last), (first + 2).min(last)];
    let (half, at) = (u64::from(half), u64::from(at));
    match from {
        1 => (pixels, [1, 0, 0]),
        _ if from.is_multiple_of(2) => (pixels, [1, 1, 0]),
        _ => (pixels, [half - at, half, at + 1]),
    }
}

fn halve_by<const N: usize>(
    level: &Level,
    channel: impl Fn(usize) -> u64,
    mut put: impl FnMut([u64; N]),
) -> (u32, u32) {
    let (width, height) = level_size(level.width, level.height, 1);
    let across: Vec<_> = (0..width).map(|x| shares(level.width, x)).collect();
    for y in 0..height {
        let (rows, row_shares) = shares(level.height, y);
        for (columns, column_shares) in &across {
            let mut sums = [0; N];
            let mut whole = 0;
            for (row, down) in rows.iter().zip(row_shares) {
                for (column, right) in columns.iter().zip(column_shares) {
                    let share = down * right;
                    if share == 0 {
                        continue;
                    }
                    whole += share;
                    let start = (row * level.width as usize + column) * N;
                    for (i, sum) in sums.iter_mut().enumerate() {
                        *sum += channel(start + i) * share;
                    }
                }
            }
            put(sums.map(|sum| (sum + whole / 2) / whole));
        }
    }
    (width, height)
}

fn halve<const N: usize>(level: &Level) -> Level {
    let mut bytes = Vec::with_capacity(level.bytes.len() / 4 + N);
    let (width, height) = halve_by::<N>(
        level,
        |at| level.bytes[at].into(),
        |pixel| bytes.extend(pixel.map(|channel| channel as u8)),
    );
    Level {
        width,
        height,
        bytes,
    }
}

fn halve_wide<const N: usize>(level: &Level) -> Level {
    let mut bytes = Vec::with_capacity(level.bytes.len() / 4 + 2 * N);
    let channels = level.bytes.as_chunks::<2>().0;
    let (width, height) = halve_by::<N>(
        level,
        |at| u16::from_ne_bytes(channels[at]).into(),
        |pixel| {
            for channel in pixel {
                bytes.extend((channel as u16).to_ne_bytes());
            }
        },
    );
    Level {
        width,
        height,
        bytes,
    }
}

/// How a file says its picture is to be turned and mirrored, from 1 to 8 as EXIF has it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Orientation(u16);

impl Orientation {
    pub(super) const AS_IS: Self = Self(1);

    pub(super) fn new(value: u16) -> Option<Self> {
        (1..=8).contains(&value).then_some(Self(value))
    }

    /// The size a picture of `size` has once turned, and the other way round.
    pub(super) fn turned(self, (width, height): Extent) -> Extent {
        if self.0 >= 5 {
            (height, width)
        } else {
            (width, height)
        }
    }

    /// Turns `pixels` of 4 bytes each, of a picture of `size`.
    pub(super) fn turn(self, pixels: Vec<u8>, size: Extent) -> Vec<u8> {
        if self == Self::AS_IS {
            return pixels;
        }
        let (wide, high) = self.turned(size);
        let width = size.0 as usize;
        let (right, bottom) = (width - 1, size.1 as usize - 1);
        let from = pixels.as_chunks::<4>().0;
        let mut out = Vec::with_capacity(pixels.len());
        for y in 0..high as usize {
            for x in 0..wide as usize {
                let (column, row) = match self.0 {
                    2 => (right - x, y),
                    3 => (right - x, bottom - y),
                    4 => (x, bottom - y),
                    5 => (y, x),
                    6 => (y, bottom - x),
                    7 => (right - y, bottom - x),
                    _ => (right - y, x),
                };
                out.extend(from[row * width + column]);
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use lorius_gfx::{YuvMatrix, YuvRange};

    use super::*;

    const YUV: Yuv = Yuv {
        matrix: YuvMatrix::Bt709,
        range: YuvRange::Limited,
        siting: ChromaSiting::Left,
    };

    fn pixels(format: PixelFormat, size: (u32, u32), planes: &[(&[u8], usize)]) -> Pixels {
        Pixels {
            format,
            alpha: Alpha::Straight,
            width: size.0,
            height: size.1,
            planes: planes
                .iter()
                .map(|&(data, bytes_per_row)| Plane {
                    data: data.to_vec(),
                    bytes_per_row,
                })
                .collect(),
        }
    }

    fn color(pixels: &Pixels) -> Vec<u8> {
        match pixels.raster((pixels.width, pixels.height)) {
            Ok(Raster::Color(levels)) => levels.all[0].bytes.clone(),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn every_order_of_colors_comes_out_the_same() {
        let wide = |channels: &[u16]| -> Vec<u8> {
            channels
                .iter()
                .flat_map(|c| (c * 257).to_ne_bytes())
                .collect()
        };
        for (format, bytes) in [
            (PixelFormat::Rgba8, vec![10, 20, 30, 255]),
            (PixelFormat::Bgra8, vec![30, 20, 10, 255]),
            (PixelFormat::Rgb8, vec![10, 20, 30]),
            (PixelFormat::Bgr8, vec![30, 20, 10]),
            (PixelFormat::Rgba16, wide(&[10, 20, 30, 255])),
        ] {
            let row = bytes.len();
            assert_eq!(
                color(&pixels(format, (1, 1), &[(&bytes, row)])),
                [10, 20, 30, 255],
                "{format:?}"
            );
        }
        let gray = [
            (PixelFormat::Gray8, vec![40]),
            (PixelFormat::GrayAlpha8, vec![40, 255]),
            (PixelFormat::Gray16, wide(&[40])),
        ];
        for (format, bytes) in gray {
            let row = bytes.len();
            let shown = color(&pixels(format, (1, 1), &[(&bytes, row)]));
            assert_eq!(shown, [40, 40, 40, 255], "{format:?}");
        }
    }

    #[test]
    fn alpha_is_multiplied_in_as_it_says() {
        let mut one = pixels(PixelFormat::Rgba8, (1, 1), &[(&[200, 100, 0, 51], 4)]);
        assert_eq!(color(&one), [40, 20, 0, 51]);
        one.alpha = Alpha::Premultiplied;
        assert_eq!(color(&one), [200, 100, 0, 51]);
        one.alpha = Alpha::Opaque;
        assert_eq!(color(&one), [200, 100, 0, 255]);
    }

    #[test]
    fn rows_may_have_gaps_but_for_the_last() {
        let gaps = pixels(PixelFormat::Gray8, (2, 2), &[(&[1, 2, 9, 9, 3, 4], 4)]);
        let shown: Vec<u8> = color(&gaps).iter().step_by(4).copied().collect();
        assert_eq!(shown, [1, 2, 3, 4]);
    }

    #[test]
    fn what_does_not_fit_is_refused() {
        let nv12 = PixelFormat::Nv12(YUV);
        for wrong in [
            pixels(PixelFormat::Rgba8, (0, 1), &[(&[], 0)]),
            pixels(PixelFormat::Rgba8, (1, 1), &[(&[0; 3], 4)]),
            pixels(PixelFormat::Rgba8, (2, 1), &[(&[0; 8], 4)]),
            pixels(PixelFormat::Gray8, (1, 9), &[(&[0; 8], usize::MAX)]),
            pixels(nv12, (2, 2), &[(&[0; 4], 2)]),
            pixels(nv12, (3, 3), &[(&[0; 9], 3), (&[0; 7], 4)]),
        ] {
            assert!(wrong.raster((1, 1)).is_err(), "{wrong:?}");
        }
        assert!(
            pixels(nv12, (3, 3), &[(&[0; 9], 3), (&[0; 8], 4)])
                .raster((3, 3))
                .is_ok()
        );
    }

    #[test]
    fn luma_and_chroma_in_turn_are_taken_apart() {
        let yuy2 = [1, 101, 2, 102, 3, 103, 99, 104];
        let uyvy = [101, 1, 102, 2, 103, 3, 104, 99];
        for (format, bytes) in [
            (PixelFormat::Yuy2(YUV), yuy2),
            (PixelFormat::Uyvy(YUV), uyvy),
        ] {
            let raster = pixels(format, (3, 1), &[(&bytes, 8)]).raster((3, 1));
            let Ok(Raster::Yuv {
                luma,
                chroma: ChromaLevels::CbCr(chroma),
                yuv,
            }) = raster
            else {
                panic!("{raster:?}");
            };
            assert_eq!(luma.all[0].bytes, [1, 2, 3]);
            assert_eq!(chroma.all[0].bytes, [101, 102, 103, 104]);
            assert_eq!(yuv, YUV);
        }
    }

    #[test]
    fn levels_average_the_one_before() {
        let level = |width, height, bytes: &[u8]| Level {
            width,
            height,
            bytes: bytes.to_vec(),
        };
        let even = halve::<1>(&level(4, 2, &[0, 10, 20, 30, 10, 20, 30, 40]));
        assert_eq!(even, level(2, 1, &[10, 30]));
        let odd = halve::<1>(&level(5, 1, &[0, 0, 100, 200, 200]));
        assert_eq!(odd, level(2, 1, &[20, 180]));
        let line = halve::<1>(&level(1, 2, &[10, 20]));
        assert_eq!(line, level(1, 1, &[15]));
        let wide: Vec<u8> = [1000u16, 3000].map(u16::to_ne_bytes).concat();
        let wide = halve_wide::<1>(&level(2, 1, &wide));
        assert_eq!(wide.bytes, 2000u16.to_ne_bytes());
    }

    #[test]
    fn only_levels_that_are_needed_are_kept() {
        let bytes = vec![7; 100 * 60];
        let picture = pixels(PixelFormat::Gray8, (100, 60), &[(&bytes, 100)]);
        let size = |wanted| picture.raster(wanted).unwrap().size();
        assert_eq!(size((100, 60)), (100, 60));
        assert_eq!(size((400, 240)), (100, 60));
        assert_eq!(size((51, 30)), (100, 60));
        assert_eq!(size((50, 30)), (50, 30));
        assert_eq!(size((20, 12)), (25, 15));
        assert_eq!(size((1, 1)), (1, 1));
        let Ok(Raster::Color(levels)) = picture.raster((25, 15)) else {
            panic!("no color");
        };
        let sizes: Vec<_> = levels.all.iter().map(|l| (l.width, l.height)).collect();
        assert_eq!(sizes, [(25, 15), (12, 7), (6, 3), (3, 1), (1, 1)]);
        assert_eq!(skipped((40000, 10), (40000, 10)), 2);
    }

    #[test]
    fn every_plane_has_as_many_levels_as_its_texture_can() {
        let (y, uv) = (vec![0; 35], vec![0; 32]);
        let nv12 = pixels(PixelFormat::Nv12(YUV), (7, 5), &[(&y, 7), (&uv, 8)]);
        for wanted in [(7, 5), (3, 2), (1, 1)] {
            let Ok(Raster::Yuv {
                luma,
                chroma: ChromaLevels::CbCr(chroma),
                ..
            }) = nv12.raster(wanted)
            else {
                panic!("no planes");
            };
            for levels in [&luma, &chroma] {
                let first = &levels.all[0];
                for (at, level) in levels.all.iter().enumerate() {
                    let size = level_size(first.width, first.height, at as u32);
                    assert_eq!((level.width, level.height), size);
                }
            }
        }
    }
}
