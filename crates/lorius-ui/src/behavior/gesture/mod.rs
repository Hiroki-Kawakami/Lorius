/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

//! Gestures on elements, for [`gestures`](crate::InteractExt::gestures): some that are common,
//! and what others are made with.

mod drag;
mod hover;
mod long_press;
mod pan_zoom;
mod tap;

use lorius_gfx::Point;

pub use crate::core::recognizer::{
    Buttons, GestureCx, GestureRecognizer, Input, InputState, KeyInput, KeyPhase, KeyPriority,
    PinchInput, PointerInput, PointerPhase, Response, Wants, WheelInput,
};
pub use drag::{DragGesture, DragMove, drag};
pub use hover::{HoverGesture, HoverMove, hover};
pub use long_press::{LongPress, LongPressGesture, long_press};
pub use pan_zoom::{Pan, PanZoomGesture, WheelUse, Zoom, pan_zoom};
pub use tap::{Tap, TapGesture, tap};

/// How far a pointer goes, in points, before it moves something. A finger scrolls only from
/// further on.
const MOVES_FROM: f32 = 4.0;
/// How far a pointer may go, in points, and still tap or be held.
const STAYS_WITHIN: f32 = 10.0;

fn between(from: Point, to: Point) -> Point {
    Point {
        x: to.x - from.x,
        y: to.y - from.y,
    }
}

fn distance(from: Point, to: Point) -> f32 {
    let by = between(from, to);
    by.x.hypot(by.y)
}

#[cfg(all(test, feature = "automation"))]
mod tests;
