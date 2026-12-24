/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

/// sRGB-encoded components from 0 to 1, not premultiplied. Colors blend as encoded.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Color {
    pub r: f32,
    pub g: f32,
    pub b: f32,
    pub a: f32,
}

impl Color {
    pub const TRANSPARENT: Self = Self::rgb(0).alpha(0.0);

    /// An opaque color from `0xRRGGBB`.
    pub const fn rgb(hex: u32) -> Self {
        Self {
            r: ((hex >> 16) & 0xff) as f32 / 255.0,
            g: ((hex >> 8) & 0xff) as f32 / 255.0,
            b: (hex & 0xff) as f32 / 255.0,
            a: 1.0,
        }
    }

    /// An opaque color of OKLCH: lightness from 0 to 1, chroma, and hue in degrees. What sRGB
    /// cannot show is cut off at its limits.
    pub fn oklch(lightness: f32, chroma: f32, hue: f32) -> Self {
        let (sin, cos) = hue.to_radians().sin_cos();
        from_oklab([lightness, chroma * cos, chroma * sin], 1.0)
    }

    /// The same color with `a` in place of its alpha.
    pub const fn alpha(self, a: f32) -> Self {
        Self { a, ..self }
    }

    /// `amount` of `other` from 0 to 1 and the rest of `self`, mixed in OKLab as CSS does.
    pub fn mix(self, other: Self, amount: f32) -> Self {
        let a = self.a + (other.a - self.a) * amount;
        if a <= 0.0 {
            return self.alpha(0.0);
        }
        let (from, to) = (to_oklab(self), to_oklab(other));
        let part = |i: usize| (from[i] * self.a * (1.0 - amount) + to[i] * other.a * amount) / a;
        from_oklab([part(0), part(1), part(2)], a)
    }

    /// What shows when `self` is drawn over `under`.
    pub fn over(self, under: Self) -> Self {
        let a = self.a + under.a * (1.0 - self.a);
        if a <= 0.0 {
            return Self::TRANSPARENT;
        }
        let part = |over: f32, under_part: f32| {
            (over * self.a + under_part * under.a * (1.0 - self.a)) / a
        };
        Self {
            r: part(self.r, under.r),
            g: part(self.g, under.g),
            b: part(self.b, under.b),
            a,
        }
    }
}

fn to_oklab(color: Color) -> [f32; 3] {
    let linear = |c: f32| {
        if c <= 0.04045 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    };
    let (r, g, b) = (linear(color.r), linear(color.g), linear(color.b));
    let l = (0.412_221_46 * r + 0.536_332_55 * g + 0.051_445_995 * b).cbrt();
    let m = (0.211_903_5 * r + 0.680_699_5 * g + 0.107_396_96 * b).cbrt();
    let s = (0.088_302_46 * r + 0.281_718_85 * g + 0.629_978_7 * b).cbrt();
    [
        0.210_454_26 * l + 0.793_617_8 * m - 0.004_072_047 * s,
        1.977_998_5 * l - 2.428_592_2 * m + 0.450_593_7 * s,
        0.025_904_037 * l + 0.782_771_77 * m - 0.808_675_77 * s,
    ]
}

fn from_oklab([lightness, a, b]: [f32; 3], alpha: f32) -> Color {
    let l = (lightness + 0.396_337_78 * a + 0.215_803_76 * b).powi(3);
    let m = (lightness - 0.105_561_346 * a - 0.063_854_17 * b).powi(3);
    let s = (lightness - 0.089_484_18 * a - 1.291_485_5 * b).powi(3);
    let encoded = |c: f32| {
        let c = if c <= 0.003_130_8 {
            c * 12.92
        } else {
            1.055 * c.powf(1.0 / 2.4) - 0.055
        };
        c.clamp(0.0, 1.0)
    };
    Color {
        r: encoded(4.076_741_7 * l - 3.307_711_6 * m + 0.230_969_94 * s),
        g: encoded(-1.268_438 * l + 2.609_757_4 * m - 0.341_319_38 * s),
        b: encoded(-0.004_196_086_3 * l - 0.703_418_6 * m + 1.707_614_7 * s),
        a: alpha,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[track_caller]
    fn assert_close(color: Color, hex: u32, alpha: f32) {
        let wanted = Color::rgb(hex).alpha(alpha);
        let near = |a: f32, b: f32| (a - b).abs() <= 1.0 / 255.0;
        assert!(
            near(color.r, wanted.r)
                && near(color.g, wanted.g)
                && near(color.b, wanted.b)
                && near(color.a, wanted.a),
            "{color:?} is not {wanted:?}"
        );
    }

    #[test]
    fn oklch_gives_what_css_does() {
        assert_close(Color::oklch(0.628, 0.2577, 29.23), 0xff0000, 1.0);
        assert_close(Color::oklch(0.53, 0.11, 255.0), 0x3d6daa, 1.0);
        assert_close(Color::oklch(0.78, 0.12, 255.0), 0x82baff, 1.0);
        assert_close(Color::oklch(1.0, 0.0, 0.0), 0xffffff, 1.0);
    }

    #[test]
    fn mixing_goes_from_one_to_the_other() {
        let (red, blue) = (Color::rgb(0xff0000), Color::rgb(0x0000ff));
        assert_close(red.mix(blue, 0.0), 0xff0000, 1.0);
        assert_close(red.mix(blue, 1.0), 0x0000ff, 1.0);
        assert_close(red.mix(blue, 0.5), 0x8c53a2, 1.0);
        assert_close(red.mix(Color::TRANSPARENT, 0.25), 0xff0000, 0.75);
    }

    #[test]
    fn over_gives_what_drawing_both_does() {
        let white = Color::rgb(0xffffff);
        assert_close(white.alpha(0.5).over(Color::rgb(0)), 0x808080, 1.0);
        assert_close(white.alpha(0.5).over(white.alpha(0.5)), 0xffffff, 0.75);
        assert_eq!(white.alpha(0.0).over(Color::TRANSPARENT).a, 0.0);
    }
}
