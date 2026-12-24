/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

use lorius_gfx::{Point, Size};

use crate::platform::{Button, Modifiers};

/// A button pressed and released on the same element.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Click {
    pub button: Button,
    pub modifiers: Modifiers,
    /// 2 for a double click, and so on.
    pub count: u32,
    /// In the window's coordinates.
    pub position: Point,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DragPhase {
    Start,
    Move,
    /// The button went up, wherever the pointer is.
    End,
}

/// The pointer while the primary button is held after going down on an element.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Drag {
    pub phase: DragPhase,
    /// From the element's top left; outside the element when the pointer left it.
    pub position: Point,
    /// The element's size.
    pub size: Size,
    pub modifiers: Modifiers,
}

/// Why a window is asked whether it may close.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CloseRequest {
    Window,
    /// The user asked to quit the app.
    Quit,
}
