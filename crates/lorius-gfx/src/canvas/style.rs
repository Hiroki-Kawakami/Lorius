/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

use crate::{Color, Corners, Point, Size};

/// A box: `border` lies inside its edge, over `fill`.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Shape {
    pub radius: Corners,
    pub fill: Fill,
    pub border: Option<Border>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Fill {
    Solid(Color),
    Linear(LinearGradient),
}

impl Fill {
    /// The same fill with every alpha multiplied by `by`.
    pub fn fade(self, by: f32) -> Self {
        let fade = |color: Color| color.alpha(color.a * by);
        match self {
            Self::Solid(color) => Self::Solid(fade(color)),
            Self::Linear(gradient) => Self::Linear(LinearGradient {
                colors: gradient.colors.map(fade),
                ..gradient
            }),
        }
    }
}

impl Default for Fill {
    fn default() -> Self {
        Self::Solid(Color::TRANSPARENT)
    }
}

impl From<Color> for Fill {
    fn from(color: Color) -> Self {
        Self::Solid(color)
    }
}

impl From<LinearGradient> for Fill {
    fn from(gradient: LinearGradient) -> Self {
        Self::Linear(gradient)
    }
}

/// A line of `width` points. One thinner than a pixel is drawn a pixel wide and fainter.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Border {
    pub width: f32,
    pub fill: Fill,
}

/// Colors along a straight line through the middle of a box, just long enough for its first and
/// last color to reach the box's corners.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LinearGradient {
    pub(super) angle: f32,
    pub(super) colors: [Color; 4],
    pub(super) stops: [f32; 4],
    /// In points, the longest the first and the last step between colors may be.
    pub(super) ends: f32,
}

impl LinearGradient {
    /// Runs toward `angle`, in degrees clockwise from upward. `stops` are 1 to 4 colors, each
    /// with its place from 0 to 1 along the line, in order.
    pub fn new(angle: f32, stops: &[(f32, Color)]) -> Self {
        assert!((1..=4).contains(&stops.len()), "1 to 4 stops");
        assert!(stops.is_sorted_by_key(|(at, _)| *at), "stops in order");
        let stop = |i: usize| stops[i.min(stops.len() - 1)];
        Self {
            angle,
            colors: std::array::from_fn(|i| stop(i).1),
            stops: std::array::from_fn(|i| stop(i).0),
            ends: f32::INFINITY,
        }
    }

    /// Of 4 stops, moves the middle two toward the ends where they are further from them than
    /// `length` points, so that what is at the ends does not grow with the box.
    pub fn ends_within(self, length: f32) -> Self {
        Self {
            ends: length,
            ..self
        }
    }

    /// The stops along a line of `length` points.
    pub(super) fn stops_along(&self, length: f32) -> [f32; 4] {
        let [start, first, last, end] = self.stops;
        let reach = self.ends / length;
        [start, first.min(start + reach), last.max(end - reach), end]
    }

    /// How long the line toward `angle` is in a box of `size`, in points.
    pub fn length(angle: f32, size: Size) -> f32 {
        let (sin, cos) = angle.to_radians().sin_cos();
        (size.width * sin).abs() + (size.height * cos).abs()
    }
}

/// The blur is a Gaussian that reaches about `blur` points to each side of the edge.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Shadow {
    pub offset: Point,
    pub blur: f32,
    pub color: Color,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ImageStyle {
    pub opacity: f32,
    pub radius: Corners,
    pub alpha: Alpha,
    pub filter: Filter,
}

impl Default for ImageStyle {
    fn default() -> Self {
        Self {
            opacity: 1.0,
            radius: Corners::SQUARE,
            alpha: Alpha::Straight,
            filter: Filter::Linear,
        }
    }
}

/// How a texture's colors relate to its alpha.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Alpha {
    Straight,
    /// As in what a [`Renderer`](crate::Renderer) draws.
    Premultiplied,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Filter {
    Linear,
    Nearest,
}
