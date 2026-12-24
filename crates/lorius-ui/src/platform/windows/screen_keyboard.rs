/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

//! The on-screen keyboard: shows for fields that a finger points at, and covers windows.

use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::mem::ManuallyDrop;

use windows::UI::ViewManagement::InputPane;
use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
use windows::Win32::System::WinRT::IInputPaneInterop;
use windows::Win32::UI::Shell::{
    FrameworkInputPane, IFrameworkInputPane, IFrameworkInputPaneHandler,
    IFrameworkInputPaneHandler_Impl,
};
use windows::core::{BOOL, IUnknown, Result, factory, implement};

use super::window::{native, window_changed};
use super::{WINDOWS, on_main, text_store};
use crate::platform::WindowId;
use crate::platform::queue::{after_handler, automated};

#[derive(Default)]
struct State {
    pane: Option<IFrameworkInputPane>,
    /// By window, what ends telling of the keyboard.
    told: BTreeMap<WindowId, u32>,
}

thread_local! {
    /// Not dropped as the process ends, as with all that the system made.
    static STATE: RefCell<ManuallyDrop<State>> = RefCell::default();
    /// On the screen; empty while the keyboard does not show.
    static PLACE: Cell<RECT> = Cell::default();
    static ASKED: Cell<bool> = const { Cell::new(false) };
}

/// Has the keyboard tell window `id` when it comes and goes.
pub(super) fn watch(id: WindowId, hwnd: HWND) {
    if automated() {
        return;
    }
    let watched = STATE.with_borrow_mut(|state| -> Result<()> {
        if state.pane.is_none() {
            let pane = unsafe {
                CoCreateInstance(&FrameworkInputPane, None::<&IUnknown>, CLSCTX_INPROC_SERVER)
            }?;
            state.pane = Some(pane);
        }
        if let Some(pane) = &state.pane {
            let handler: IFrameworkInputPaneHandler = Handler.into();
            let cookie = unsafe { pane.AdviseWithHWND(hwnd, &handler) }?;
            state.told.insert(id, cookie);
        }
        Ok(())
    });
    if let Err(e) = watched {
        eprintln!("[lorius] watching the on-screen keyboard: {e}");
    }
}

pub(super) fn forget(id: WindowId) {
    STATE.with_borrow_mut(|state| {
        let told = state.told.remove(&id);
        if let Some((pane, cookie)) = state.pane.as_ref().zip(told) {
            let _ = unsafe { pane.Unadvise(cookie) };
        }
    });
}

pub(super) fn stop() {
    let state = STATE.with_borrow_mut(|state| std::mem::take(&mut **state));
    drop(state);
}

/// Shows it for the field in `id`.
pub(super) fn show(id: WindowId) {
    if automated() {
        return;
    }
    ASKED.set(true);
    after_handler(move || {
        if let Some(Err(e)) = native(id).map(|hwnd| pane_of(hwnd)?.TryShow()) {
            eprintln!("[lorius] showing the on-screen keyboard: {e}");
        }
    });
}

/// Hides it, if it was asked for, unless another field has the focus by then.
pub(super) fn hide(id: WindowId) {
    after_handler(move || {
        if text_store::has_field() || !ASKED.replace(false) {
            return;
        }
        if let Some(hwnd) = native(id) {
            let _ = pane_of(hwnd).and_then(|pane| pane.TryHide());
        }
    });
}

fn pane_of(hwnd: HWND) -> Result<InputPane> {
    let interop = factory::<InputPane, IInputPaneInterop>()?;
    unsafe { interop.GetForWindow(hwnd) }
}

/// How much of `area`, on the screen, the keyboard covers from the bottom up.
pub(super) fn covers(area: RECT) -> i32 {
    covered(area, PLACE.get())
}

fn covered(area: RECT, keyboard: RECT) -> i32 {
    let beside = keyboard.right <= area.left || area.right <= keyboard.left;
    // One that floats leaves the bottom free, and the user moves it.
    if beside || keyboard.bottom < area.bottom {
        return 0;
    }
    (area.bottom - keyboard.top.max(area.top)).max(0)
}

fn moved(place: RECT) {
    PLACE.set(place);
    let windows: Vec<WindowId> = WINDOWS.with_borrow(|windows| windows.keys().copied().collect());
    for window in windows {
        window_changed(window);
    }
}

#[implement(IFrameworkInputPaneHandler)]
struct Handler;

impl IFrameworkInputPaneHandler_Impl for Handler_Impl {
    fn Showing(&self, place: *const RECT, _: BOOL) -> Result<()> {
        let place = unsafe { *place };
        on_main(move || moved(place));
        Ok(())
    }

    fn Hiding(&self, _: BOOL) -> Result<()> {
        on_main(|| moved(RECT::default()));
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_keyboard_at_the_bottom_covers_a_window() {
        let rect = |left, top, right, bottom| RECT {
            left,
            top,
            right,
            bottom,
        };
        let keyboard = rect(0, 700, 1600, 1000);
        assert_eq!(covered(rect(100, 100, 900, 960), keyboard), 260);
        assert_eq!(covered(rect(100, 100, 900, 600), keyboard), 0);
        assert_eq!(covered(rect(100, 800, 900, 900), keyboard), 100);
        let floating = rect(200, 300, 800, 500);
        assert_eq!(covered(rect(100, 100, 900, 960), floating), 0);
        assert_eq!(covered(rect(0, 0, 1600, 1000), RECT::default()), 0);
    }
}
