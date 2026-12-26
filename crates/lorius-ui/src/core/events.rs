/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

use lorius_gfx::{Point, Size};

use crate::platform::{Button, Modifiers, PointerKind};

/// A button pressed and released on the same element, or a tap.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Click {
    pub pointer: PointerKind,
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
    /// The system took the pointer away. What the drag did so far should be undone.
    Cancel,
}

/// The pointer while the primary button is held after going down on an element.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Drag {
    pub phase: DragPhase,
    pub pointer: PointerKind,
    /// From the element's top left; outside the element when the pointer left it.
    pub position: Point,
    /// The element's size.
    pub size: Size,
    pub modifiers: Modifiers,
}

/// What the user asked to close, with all that is in it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CloseRequest {
    /// A dialog or an alert.
    Dialog,
    Window,
    /// The user asked to quit the app.
    Quit,
}
