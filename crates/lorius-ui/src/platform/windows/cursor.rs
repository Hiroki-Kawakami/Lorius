/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

use windows::Win32::Foundation::{HWND, LPARAM, POINT};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::KeyboardAndMouse::GetCapture;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{PCWSTR, w};

use super::window::{Kind, part_at, update};
use super::{WINDOWS, native};
use crate::core::cursor::{Cursor, Grip};
use crate::platform::WindowId;

fn show_shape(cursor: Cursor) {
    // The shapes of drags are only in the library that carries those.
    let shape_of_drag = |number: usize| unsafe {
        let library = GetModuleHandleW(w!("ole32.dll")).ok()?;
        LoadCursorW(Some(library.into()), PCWSTR(number as _)).ok()
    };
    let shape = match cursor {
        Cursor::DragCopy => shape_of_drag(3),
        Cursor::DragLink => shape_of_drag(4),
        _ => None,
    };
    if shape.is_some() {
        unsafe { SetCursor(shape) };
        return;
    }
    let name = match cursor {
        Cursor::DragCopy | Cursor::DragLink => IDC_ARROW,
        Cursor::Arrow => IDC_ARROW,
        Cursor::Text => IDC_IBEAM,
        Cursor::Hand => IDC_HAND,
        Cursor::Crosshair => IDC_CROSS,
        Cursor::NotAllowed => IDC_NO,
        Cursor::ResizeColumn | Cursor::ResizeFrame(Grip::Left | Grip::Right) => IDC_SIZEWE,
        Cursor::ResizeRow | Cursor::ResizeFrame(Grip::Top | Grip::Bottom) => IDC_SIZENS,
        Cursor::ResizeFrame(Grip::TopLeft | Grip::BottomRight) => IDC_SIZENWSE,
        Cursor::ResizeFrame(Grip::TopRight | Grip::BottomLeft) => IDC_SIZENESW,
        // The system has no hand that grabs.
        Cursor::Grab | Cursor::Grabbing => IDC_SIZEALL,
    };
    match unsafe { LoadCursorW(None, name) } {
        Ok(shape) => {
            unsafe { SetCursor(Some(shape)) };
        }
        Err(e) => eprintln!("[lorius] LoadCursorW for {cursor:?}: {e}"),
    }
}

/// Shows the shape `id` has, as the pointer moves over its content.
pub(super) fn show(id: WindowId) {
    let cursor = WINDOWS.with_borrow(|windows| windows.get(&id).map(|open| open.cursor));
    show_shape(cursor.unwrap_or_default());
}

pub(super) fn set(id: WindowId, cursor: Cursor) {
    let kind = update(id, |open| {
        open.cursor = cursor;
        open.kind
    });
    if let Some((hwnd, kind)) = native(id).zip(kind)
        && has_pointer(id, hwnd, kind)
    {
        show_shape(cursor);
    }
}

/// Whether the mouse itself is over the content of `hwnd`, which it is not where input is
/// simulated, or is held from there on.
fn has_pointer(id: WindowId, hwnd: HWND, kind: Kind) -> bool {
    let held = unsafe { GetCapture() } == hwnd;
    held || is_over(id, hwnd, kind)
}

/// Whether the mouse itself is over the content of the window `id` is or is of, or of a panel
/// of that.
pub(super) fn is_over_any(id: WindowId) -> bool {
    let windows: Vec<_> = WINDOWS.with_borrow(|windows| {
        let whole = windows.get(&id).and_then(|open| open.kind.parent());
        let whole = whole.unwrap_or(id);
        let of_it = windows
            .iter()
            .filter(|&(&id, open)| id == whole || open.kind.parent() == Some(whole));
        of_it
            .map(|(&id, open)| (id, open.hwnd, open.kind))
            .collect()
    });
    windows
        .into_iter()
        .any(|(id, hwnd, kind)| is_over(id, hwnd, kind))
}

fn is_over(id: WindowId, hwnd: HWND, kind: Kind) -> bool {
    let mut at = POINT::default();
    if unsafe { GetCursorPos(&mut at) }.is_err() || unsafe { WindowFromPoint(at) } != hwnd {
        return false;
    }
    let place = LPARAM((at.y as isize) << 16 | (at.x as isize & 0xffff));
    part_at(id, hwnd, kind, place) == HTCLIENT
}
