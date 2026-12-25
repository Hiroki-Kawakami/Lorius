/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

use objc2::MainThreadMarker;
use objc2::rc::Retained;
use objc2_app_kit::{
    NSCursor, NSCursorFrameResizeDirections, NSCursorFrameResizePosition, NSEvent, NSWindow,
};

use super::WINDOWS;
use crate::core::cursor::{Cursor, Grip};
use crate::platform::WindowId;

fn system_cursor(cursor: Cursor) -> Retained<NSCursor> {
    match cursor {
        Cursor::Arrow => NSCursor::arrowCursor(),
        Cursor::Text => NSCursor::IBeamCursor(),
        Cursor::Hand => NSCursor::pointingHandCursor(),
        Cursor::Crosshair => NSCursor::crosshairCursor(),
        Cursor::NotAllowed => NSCursor::operationNotAllowedCursor(),
        Cursor::ResizeColumn => NSCursor::columnResizeCursor(),
        Cursor::ResizeRow => NSCursor::rowResizeCursor(),
        Cursor::ResizeFrame(grip) => NSCursor::frameResizeCursorFromPosition_inDirections(
            position(grip),
            NSCursorFrameResizeDirections::All,
        ),
        Cursor::Grab => NSCursor::openHandCursor(),
        Cursor::Grabbing => NSCursor::closedHandCursor(),
    }
}

fn position(grip: Grip) -> NSCursorFrameResizePosition {
    match grip {
        Grip::Top => NSCursorFrameResizePosition::Top,
        Grip::TopRight => NSCursorFrameResizePosition::TopRight,
        Grip::Right => NSCursorFrameResizePosition::Right,
        Grip::BottomRight => NSCursorFrameResizePosition::BottomRight,
        Grip::Bottom => NSCursorFrameResizePosition::Bottom,
        Grip::BottomLeft => NSCursorFrameResizePosition::BottomLeft,
        Grip::Left => NSCursorFrameResizePosition::Left,
        Grip::TopLeft => NSCursorFrameResizePosition::TopLeft,
    }
}

/// Shows the shape `id` has, as the pointer comes over it.
pub(super) fn show(id: WindowId) {
    let cursor = WINDOWS.with_borrow(|windows| windows.get(&id).map(|open| open.cursor));
    if let Some(cursor) = cursor {
        system_cursor(cursor).set();
    }
}

pub(super) fn set(mtm: MainThreadMarker, id: WindowId, cursor: Cursor) {
    let window = WINDOWS.with_borrow_mut(|windows| {
        let open = windows.get_mut(&id)?;
        open.cursor = cursor;
        Some(open.window.clone())
    });
    if window.is_some_and(|window| has_pointer(mtm, &window)) {
        system_cursor(cursor).set();
    }
}

/// Whether the mouse itself is over the content of `window`, which it is not where input is
/// simulated, or may be held from there on.
fn has_pointer(mtm: MainThreadMarker, window: &NSWindow) -> bool {
    if NSEvent::pressedMouseButtons() != 0 {
        return true;
    }
    let at = NSEvent::mouseLocation();
    let on_top = NSWindow::windowNumberAtPoint_belowWindowWithWindowNumber(at, 0, mtm);
    let content = window.contentRectForFrameRect(window.frame());
    on_top == window.windowNumber()
        && at.x >= content.origin.x
        && at.y >= content.origin.y
        && at.x < content.origin.x + content.size.width
        && at.y < content.origin.y + content.size.height
}
