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

    /// `amount` of `other` from 0 to 1 and the rest of `self`, by [`Color::mix`]. Between two
    /// gradients, the angle and the stops are those of `other`.
    pub fn mix(self, other: Self, amount: f32) -> Self {
        let along = match (self, other) {
            (Self::Solid(from), Self::Solid(to)) => {
                return Self::Solid(from.mix(to, amount));
            }
            (_, Self::Linear(gradient)) | (Self::Linear(gradient), _) => gradient,
        };
        let color = |fill: Self, i: usize| match fill {
            Self::Solid(color) => color,
            Self::Linear(gradient) if gradient.stops == along.stops => gradient.colors[i],
            Self::Linear(gradient) => gradient.color_at(along.stops[i]),
        };
        Self::Linear(LinearGradient {
            colors: std::array::from_fn(|i| color(self, i).mix(color(other, i), amount)),
            ..along
        })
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

    fn color_at(&self, at: f32) -> Color {
        let Some(next) = self.stops.iter().position(|&stop| stop >= at) else {
            return self.colors[3];
        };
        let Some(before) = next.checked_sub(1) else {
            return self.colors[0];
        };
        let (from, to) = (self.stops[before], self.stops[next]);
        self.colors[before].mix(self.colors[next], (at - from) / (to - from))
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

/// How a [`layer`](crate::Canvas::layer) shows: scaled and turned around `pivot`, then faded.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LayerStyle {
    pub opacity: f32,
    pub scale: f32,
    /// In degrees, clockwise.
    pub rotation: f32,
    pub pivot: Point,
}

impl Default for LayerStyle {
    fn default() -> Self {
        Self {
            opacity: 1.0,
            scale: 1.0,
            rotation: 0.0,
            pivot: Point { x: 0.0, y: 0.0 },
        }
    }
}

/// Where a [`Layer`](crate::Layer) that has a scale of its own goes: scaled, then turned, with
/// `from` of it at `to`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LayerPlace {
    /// In points of the layer.
    pub from: Point,
    pub to: Point,
    /// Across and down, of the points of the layer. A negative one mirrors it.
    pub scale: [f32; 2],
    /// In degrees, clockwise.
    pub rotation: f32,
}

/// How a texture's colors relate to its alpha.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Alpha {
    Straight,
    /// As in what a [`Renderer`](crate::Renderer) draws.
    Premultiplied,
    /// There is none, whatever the channel holds.
    Opaque,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Filter {
    Linear,
    Nearest,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mixed_fills_start_and_end_as_the_two() {
        let (black, white) = (Color::rgb(0x000000), Color::rgb(0xffffff));
        let gray = black.mix(white, 0.5);
        let up = LinearGradient::new(0.0, &[(0.0, black), (1.0, white)]);
        let across = LinearGradient::new(90.0, &[(0.0, black), (0.5, white), (1.0, black)]);
        let near = |a: Color, b: Color| {
            let off = [a.r - b.r, a.g - b.g, a.b - b.b, a.a - b.a];
            assert!(off.iter().all(|by| by.abs() < 1.0e-3), "{a:?} is not {b:?}");
        };
        for (from, to) in [
            (Fill::from(up), Fill::from(across)),
            (up.into(), gray.into()),
            (gray.into(), up.into()),
        ] {
            for (amount, one) in [(0.0, from), (1.0, to)] {
                let Fill::Linear(mixed) = from.mix(to, amount) else {
                    panic!("no gradient");
                };
                for at in [0.0, 0.5, 1.0] {
                    let color = match one {
                        Fill::Solid(color) => color,
                        Fill::Linear(gradient) => gradient.color_at(at),
                    };
                    near(mixed.color_at(at), color);
                }
            }
        }
    }
}
