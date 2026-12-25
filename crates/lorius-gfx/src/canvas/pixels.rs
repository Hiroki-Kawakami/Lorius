/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

//! From points to physical pixels.

use crate::{Color, Corners, Rect};

#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Snapped {
    pub(super) rect: [f32; 4],
    /// The part of the pixels it covers that a rect thinner than a pixel would, else 1.
    pub(super) thickness: f32,
}

pub(super) fn snap(rect: Rect, scale: f32) -> Snapped {
    let (x, width, across) = snap_side(rect.x * scale, rect.width * scale);
    let (y, height, down) = snap_side(rect.y * scale, rect.height * scale);
    Snapped {
        rect: [x, y, width, height],
        thickness: across * down,
    }
}

fn snap_side(start: f32, length: f32) -> (f32, f32, f32) {
    if length <= 0.0 {
        (start.round(), 0.0, 1.0)
    } else if length < 1.0 {
        (start.round(), 1.0, length)
    } else {
        let snapped = start.round();
        (snapped, (start + length).round() - snapped, 1.0)
    }
}

/// `color` for a line of `thickness` pixels drawn a pixel wide.
///
/// Fading in proportion would be right for light that adds up, but encoded colors do not: light
/// lines would come out too faint. Dark lines would come out too strong, and are left so, to stay
/// easy to see.
pub(super) fn thinned(color: Color, thickness: f32) -> Color {
    if thickness >= 1.0 {
        return color;
    }
    let lightness = 0.2126 * color.r + 0.7152 * color.g + 0.0722 * color.b;
    color.alpha(color.a * thickness.powf(1.0 - 0.3 * lightness))
}

/// The radii in pixels, clockwise from the top left, scaled down to fit `rect`.
pub(super) fn radii(corners: Corners, scale: f32, rect: [f32; 4]) -> [f32; 4] {
    let radii = [
        corners.top_left,
        corners.top_right,
        corners.bottom_right,
        corners.bottom_left,
    ]
    .map(|r| (r * scale).max(0.0));
    let [top_left, top_right, bottom_right, bottom_left] = radii;
    let [_, _, width, height] = rect;
    let fit = [
        (width, top_left + top_right),
        (width, bottom_left + bottom_right),
        (height, top_left + bottom_left),
        (height, top_right + bottom_right),
    ]
    .into_iter()
    .filter(|(side, sum)| sum > side)
    .fold(1.0f32, |fit, (side, sum)| fit.min(side / sum));
    radii.map(|r| r * fit)
}

pub(super) fn intersection(a: [f32; 4], b: [f32; 4]) -> [f32; 4] {
    let (x, y) = (a[0].max(b[0]), a[1].max(b[1]));
    let right = (a[0] + a[2]).min(b[0] + b[2]);
    let bottom = (a[1] + a[3]).min(b[1] + b[3]);
    [x, y, (right - x).max(0.0), (bottom - y).max(0.0)]
}

pub(super) fn union(a: [f32; 4], b: [f32; 4]) -> [f32; 4] {
    let (x, y) = (a[0].min(b[0]), a[1].min(b[1]));
    let right = (a[0] + a[2]).max(b[0] + b[2]);
    let bottom = (a[1] + a[3]).max(b[1] + b[3]);
    [x, y, right - x, bottom - y]
}

/// What `rect` reaches turned around its middle by `turn`.
pub(super) fn around_turned([x, y, width, height]: [f32; 4], turn: f32) -> [f32; 4] {
    let (sin, cos) = (turn.sin().abs(), turn.cos().abs());
    let (wide, high) = (width * cos + height * sin, width * sin + height * cos);
    [
        x + (width - wide) / 2.0,
        y + (height - high) / 2.0,
        wide,
        high,
    ]
}

pub(super) fn is_empty(rect: [f32; 4]) -> bool {
    rect[2] <= 0.0 || rect[3] <= 0.0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn edges_land_on_pixels() {
        let snapped = snap(Rect::new(10.3, 5.2, 20.0, 8.6), 1.0);
        assert_eq!(snapped.rect, [10.0, 5.0, 20.0, 9.0]);
        assert_eq!(snapped.thickness, 1.0);
    }

    #[test]
    fn a_thin_rect_takes_a_whole_pixel_wherever_it_lies() {
        for x in [0.0, 0.3, 0.5, 0.9] {
            let snapped = snap(Rect::new(x, 0.0, 0.5, 10.0), 1.0);
            assert_eq!(snapped.rect[2], 1.0);
            assert_eq!(snapped.thickness, 0.5);
        }
        assert_eq!(snap(Rect::new(0.0, 0.0, 0.5, 10.0), 2.0).thickness, 1.0);
        assert_eq!(snap(Rect::new(0.0, 0.0, 0.0, 10.0), 1.0).rect[2], 0.0);
    }

    #[test]
    fn light_lines_fade_less_than_dark_ones() {
        let light = thinned(Color::rgb(0xffffff), 0.5).a;
        let dark = thinned(Color::rgb(0), 0.5).a;
        assert!((light - 0.616).abs() < 0.001, "{light}");
        assert_eq!(dark, 0.5);
        assert_eq!(thinned(Color::rgb(0xffffff), 1.0).a, 1.0);
    }

    #[test]
    fn radii_shrink_together_to_fit() {
        let corners = Corners {
            top_left: 30.0,
            top_right: 10.0,
            bottom_right: 0.0,
            bottom_left: 0.0,
        };
        assert_eq!(
            radii(corners, 1.0, [0.0, 0.0, 20.0, 40.0]),
            [15.0, 5.0, 0.0, 0.0]
        );
        assert_eq!(
            radii(Corners::all(4.0), 2.0, [0.0, 0.0, 100.0, 100.0]),
            [8.0; 4]
        );
    }
}
