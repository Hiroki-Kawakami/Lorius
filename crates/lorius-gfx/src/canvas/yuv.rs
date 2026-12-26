/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

use crate::Texture;

/// How brightness and color differences stand for a color.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Yuv {
    pub matrix: YuvMatrix,
    pub range: YuvRange,
    pub siting: ChromaSiting,
}

impl Yuv {
    /// As in JPEG files.
    pub const JPEG: Self = Self {
        matrix: YuvMatrix::Bt601,
        range: YuvRange::Full,
        siting: ChromaSiting::Center,
    };
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum YuvMatrix {
    Bt601,
    Bt709,
    /// With non-constant luminance. Its primaries are taken for those of sRGB.
    Bt2020,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum YuvRange {
    /// Of 8 bits, 16 to 235 for luma and 16 to 240 for chroma.
    Limited,
    /// All there is.
    Full,
}

/// Where a pixel of chroma lies among the pixels it is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ChromaSiting {
    Center,
    /// On the left ones, between those above and below.
    Left,
    TopLeft,
}

/// A picture with its luma and chroma in textures of their own. Those of chroma can be half as
/// wide or high, rounded up. Clones refer to the same textures.
#[derive(Clone)]
pub struct YuvTextures {
    /// Of a format with one channel. In one of 16 bits, a value of fewer has them at the top.
    pub luma: Texture,
    pub chroma: Chroma,
    pub yuv: Yuv,
}

#[derive(Clone)]
pub enum Chroma {
    /// Both in one texture with two channels.
    CbCr(Texture),
    /// As `CbCr`, in the other order.
    CrCb(Texture),
    /// Cb and Cr, each in a texture with one channel.
    Apart(Texture, Texture),
}
