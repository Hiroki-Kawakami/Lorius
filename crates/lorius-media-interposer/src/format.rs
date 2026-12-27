/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

use serde::{Deserialize, Serialize};

use crate::{Error, Result};

const LONGEST_SIDE: u32 = 65_535;

/// What the pictures of a flow are.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VideoFormat {
    pub width: u32,
    pub height: u32,
    pub pixel_format: PixelFormat,
    /// [`Alpha::Opaque`] for formats without alpha.
    pub alpha: Alpha,
    pub color: ColorSpace,
    /// Given exactly for formats with chroma. Those without have the full range.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub yuv: Option<Yuv>,
}

/// Channels are in the order of their names. Those of 10 bits are at the top of 16, in the byte
/// order of the machine. Planes of chroma are rounded up where they are half as wide or high.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PixelFormat {
    Rgba8,
    Bgra8,
    /// Luma, then Cb and Cr in turn, half as wide and high.
    Nv12,
    /// As `Nv12`, with 10 bits.
    P010,
    /// Luma, then Cb and Cr in turn, half as wide, with 10 bits.
    P210,
}

/// How colors relate to alpha.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Alpha {
    /// There is none, whatever the channel holds.
    Opaque,
    Straight,
    Premultiplied,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ColorSpace {
    pub primaries: Primaries,
    pub transfer: Transfer,
}

impl ColorSpace {
    pub const SRGB: Self = Self {
        primaries: Primaries::Bt709,
        transfer: Transfer::Srgb,
    };
    pub const BT709: Self = Self {
        primaries: Primaries::Bt709,
        transfer: Transfer::Bt709,
    };
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Primaries {
    /// Those of sRGB too.
    Bt709,
    Bt2020,
    DisplayP3,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Transfer {
    Srgb,
    /// That of BT.2020 in SDR too.
    Bt709,
    Pq,
    Hlg,
}

/// How luma and chroma stand for a color.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Yuv {
    pub matrix: YuvMatrix,
    pub range: YuvRange,
    pub siting: ChromaSiting,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum YuvMatrix {
    Bt601,
    Bt709,
    /// With non-constant luminance.
    Bt2020,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum YuvRange {
    /// Of 8 bits, 16 to 235 for luma and 16 to 240 for chroma.
    Limited,
    /// All there is.
    Full,
}

/// Where a sample of chroma lies among the pixels it is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChromaSiting {
    Center,
    /// On the left ones, between those above and below.
    Left,
    TopLeft,
}

/// A part of a picture in host memory, with rows tightly packed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Plane {
    /// From the start of the grain, in bytes.
    pub offset: usize,
    pub width: u32,
    pub height: u32,
    pub bytes_per_pixel: usize,
}

impl Plane {
    pub fn bytes_per_row(&self) -> usize {
        self.width as usize * self.bytes_per_pixel
    }

    pub fn size(&self) -> usize {
        self.bytes_per_row() * self.height as usize
    }
}

impl PixelFormat {
    pub fn has_alpha(self) -> bool {
        matches!(self, Self::Rgba8 | Self::Bgra8)
    }

    pub fn has_chroma(self) -> bool {
        matches!(self, Self::Nv12 | Self::P010 | Self::P210)
    }
}

impl VideoFormat {
    /// The planes of a grain in host memory, one after the other.
    pub fn planes(&self) -> Vec<Plane> {
        let (width, height) = (self.width, self.height);
        let (half_width, half_height) = (width.div_ceil(2), height.div_ceil(2));
        let shapes: &[(u32, u32, usize)] = match self.pixel_format {
            PixelFormat::Rgba8 | PixelFormat::Bgra8 => &[(width, height, 4)],
            PixelFormat::Nv12 => &[(width, height, 1), (half_width, half_height, 2)],
            PixelFormat::P010 => &[(width, height, 2), (half_width, half_height, 4)],
            PixelFormat::P210 => &[(width, height, 2), (half_width, height, 4)],
        };
        let mut offset = 0;
        shapes
            .iter()
            .map(|&(width, height, bytes_per_pixel)| {
                let plane = Plane {
                    offset,
                    width,
                    height,
                    bytes_per_pixel,
                };
                offset += plane.size();
                plane
            })
            .collect()
    }

    /// Of a grain in host memory, in bytes.
    pub fn size(&self) -> usize {
        self.planes().iter().map(Plane::size).sum()
    }

    pub(crate) fn validate(&self) -> Result<()> {
        let err = |message: &str| Err(Error::InvalidDefinition(message.to_owned()));
        let sides = 1..=LONGEST_SIDE;
        if !sides.contains(&self.width) || !sides.contains(&self.height) {
            return err("width and height must be between 1 and 65535");
        }
        if self.alpha != Alpha::Opaque && !self.pixel_format.has_alpha() {
            return err("a pixel format without alpha must be opaque");
        }
        match self.yuv {
            None if self.pixel_format.has_chroma() => err("a pixel format with chroma needs yuv"),
            Some(_) if !self.pixel_format.has_chroma() => {
                err("yuv is only for pixel formats with chroma")
            }
            _ => Ok(()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn format(pixel_format: PixelFormat) -> VideoFormat {
        VideoFormat {
            width: 5,
            height: 3,
            pixel_format,
            alpha: Alpha::Opaque,
            color: ColorSpace::BT709,
            yuv: pixel_format.has_chroma().then_some(Yuv {
                matrix: YuvMatrix::Bt709,
                range: YuvRange::Limited,
                siting: ChromaSiting::Left,
            }),
        }
    }

    #[test]
    fn planes_follow_each_other_with_chroma_rounded_up() {
        for (pixel_format, planes) in [
            (PixelFormat::Rgba8, vec![(0, 5, 3, 4)]),
            (PixelFormat::Bgra8, vec![(0, 5, 3, 4)]),
            (PixelFormat::Nv12, vec![(0, 5, 3, 1), (15, 3, 2, 2)]),
            (PixelFormat::P010, vec![(0, 5, 3, 2), (30, 3, 2, 4)]),
            (PixelFormat::P210, vec![(0, 5, 3, 2), (30, 3, 3, 4)]),
        ] {
            let format = format(pixel_format);
            format.validate().unwrap();
            let found: Vec<_> = format
                .planes()
                .iter()
                .map(|p| (p.offset, p.width, p.height, p.bytes_per_pixel))
                .collect();
            assert_eq!(found, planes, "{pixel_format:?}");
        }
        assert_eq!(format(PixelFormat::P210).size(), 30 + 36);
    }

    #[test]
    fn what_does_not_go_together_is_rejected() {
        let rgba = format(PixelFormat::Rgba8);
        let nv12 = format(PixelFormat::Nv12);
        for bad in [
            VideoFormat { width: 0, ..rgba },
            VideoFormat {
                height: 65_536,
                ..rgba
            },
            VideoFormat {
                yuv: nv12.yuv,
                ..rgba
            },
            VideoFormat { yuv: None, ..nv12 },
            VideoFormat {
                alpha: Alpha::Straight,
                ..nv12
            },
        ] {
            assert!(bad.validate().is_err(), "{bad:?}");
        }
    }
}
