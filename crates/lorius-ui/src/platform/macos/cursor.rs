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
        Cursor::DragCopy => NSCursor::dragCopyCursor(),
        Cursor::DragLink => NSCursor::dragLinkCursor(),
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
    NSEvent::pressedMouseButtons() != 0 || is_over(mtm, window)
}

/// Whether the mouse itself is over the content of the window `id` is or is of, or of a panel
/// of that.
pub(super) fn is_over_any(mtm: MainThreadMarker, id: WindowId) -> bool {
    let windows: Vec<_> = WINDOWS.with_borrow(|windows| {
        let whole = windows.get(&id).and_then(|open| open.panel_of);
        let whole = whole.unwrap_or(id);
        let of_it = windows
            .iter()
            .filter(|&(&id, open)| id == whole || open.panel_of == Some(whole));
        of_it.map(|(_, open)| open.window.clone()).collect()
    });
    windows.iter().any(|window| is_over(mtm, window))
}

fn is_over(mtm: MainThreadMarker, window: &NSWindow) -> bool {
    let at = NSEvent::mouseLocation();
    let on_top = NSWindow::windowNumberAtPoint_belowWindowWithWindowNumber(at, 0, mtm);
    let content = window.contentRectForFrameRect(window.frame());
    on_top == window.windowNumber()
        && at.x >= content.origin.x
        && at.y >= content.origin.y
        && at.x < content.origin.x + content.size.width
        && at.y < content.origin.y + content.size.height
}
