/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

use std::ops::{BitAnd, BitOr};

use lorius_gfx::{Point, Rect};

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Insets {
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
    pub left: f32,
}

impl Insets {
    pub const ZERO: Self = Self::all(0.0);

    pub const fn all(value: f32) -> Self {
        Self::xy(value, value)
    }

    pub const fn xy(x: f32, y: f32) -> Self {
        Self {
            top: y,
            right: x,
            bottom: y,
            left: x,
        }
    }

    pub(crate) fn zip(self, other: Self, f: impl Fn(f32, f32) -> f32) -> Self {
        Self {
            top: f(self.top, other.top),
            right: f(self.right, other.right),
            bottom: f(self.bottom, other.bottom),
            left: f(self.left, other.left),
        }
    }

    /// Zero on the sides not in `sides`.
    pub(crate) fn only(self, sides: Sides) -> Self {
        let on = |side, value| if sides.contains(side) { value } else { 0.0 };
        Self {
            top: on(Sides::TOP, self.top),
            right: on(Sides::RIGHT, self.right),
            bottom: on(Sides::BOTTOM, self.bottom),
            left: on(Sides::LEFT, self.left),
        }
    }

    pub(crate) fn zero_sides(self) -> Sides {
        let zero = |side, value| if value <= 0.0 { side } else { Sides::NONE };
        zero(Sides::TOP, self.top)
            | zero(Sides::RIGHT, self.right)
            | zero(Sides::BOTTOM, self.bottom)
            | zero(Sides::LEFT, self.left)
    }

    pub(crate) fn horizontal(self) -> f32 {
        self.left + self.right
    }

    pub(crate) fn vertical(self) -> f32 {
        self.top + self.bottom
    }
}

/// A set of the sides of a box.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Sides(u8);

impl Sides {
    pub const NONE: Self = Self(0);
    pub const TOP: Self = Self(1);
    pub const RIGHT: Self = Self(2);
    pub const BOTTOM: Self = Self(4);
    pub const LEFT: Self = Self(8);
    pub const HORIZONTAL: Self = Self(2 | 8);
    pub const VERTICAL: Self = Self(1 | 4);
    pub const ALL: Self = Self(15);

    pub const fn contains(self, other: Self) -> bool {
        self.0 & other.0 == other.0
    }

    pub(crate) const fn without(self, other: Self) -> Self {
        Self(self.0 & !other.0)
    }
}

impl BitOr for Sides {
    type Output = Self;

    fn bitor(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }
}

impl BitAnd for Sides {
    type Output = Self;

    fn bitand(self, other: Self) -> Self {
        Self(self.0 & other.0)
    }
}

/// What lies over the edges of a region, such as a bar over its top: how much of the region it
/// hides, and the room it wants between itself and what is in the region.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct SafeArea {
    pub hidden: Insets,
    pub margin: Insets,
}

pub(crate) trait RectExt {
    fn contains(&self, point: Point) -> bool;
    fn contains_rounded(&self, point: Point, radius: f32) -> bool;
    fn intersection(&self, other: Rect) -> Rect;
    fn inset(&self, by: Insets) -> Rect;
    fn is_empty(&self) -> bool;
    fn center(&self) -> Point;
    fn moved(&self, by: Point) -> Rect;
}

impl RectExt for Rect {
    fn contains(&self, point: Point) -> bool {
        point.x >= self.x
            && point.y >= self.y
            && point.x < self.x + self.width
            && point.y < self.y + self.height
    }

    fn contains_rounded(&self, point: Point, radius: f32) -> bool {
        let r = radius.min(self.width / 2.0).min(self.height / 2.0).max(0.0);
        let beyond = |at: f32, from: f32, length: f32| {
            (from + r - at).max(at - (from + length - r)).max(0.0)
        };
        let dx = beyond(point.x, self.x, self.width);
        let dy = beyond(point.y, self.y, self.height);
        self.contains(point) && dx * dx + dy * dy <= r * r
    }

    fn intersection(&self, other: Rect) -> Rect {
        let x = self.x.max(other.x);
        let y = self.y.max(other.y);
        let right = (self.x + self.width).min(other.x + other.width);
        let bottom = (self.y + self.height).min(other.y + other.height);
        Rect::new(x, y, (right - x).max(0.0), (bottom - y).max(0.0))
    }

    fn inset(&self, by: Insets) -> Rect {
        Rect::new(
            self.x + by.left,
            self.y + by.top,
            (self.width - by.horizontal()).max(0.0),
            (self.height - by.vertical()).max(0.0),
        )
    }

    fn is_empty(&self) -> bool {
        self.width <= 0.0 || self.height <= 0.0
    }

    fn center(&self) -> Point {
        Point {
            x: self.x + self.width / 2.0,
            y: self.y + self.height / 2.0,
        }
    }

    fn moved(&self, by: Point) -> Rect {
        Rect {
            x: self.x + by.x,
            y: self.y + by.y,
            ..*self
        }
    }
}
