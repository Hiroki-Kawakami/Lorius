/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

//! How the user has the system show scrollbars, and what it has at their ends.

use std::cell::RefCell;
use std::mem::ManuallyDrop;

use windows::Foundation::TypedEventHandler;
use windows::UI::ViewManagement::UISettings;
use windows::core::Result;

use super::window::window_changed;
use super::{WINDOWS, on_main};
use crate::core::scrollbar::Scrollbars;
use crate::core::style::Icon;
use crate::platform::{ScrollButtons, WindowId};
use crate::text::SYMBOL_FAMILY;

thread_local! {
    /// Not dropped as the process ends, as with all that the system made.
    static SETTINGS: RefCell<ManuallyDrop<Option<UISettings>>> = RefCell::default();
}

/// Has windows told when the user changes how scrollbars show.
pub(super) fn watch() {
    let watched = || -> Result<UISettings> {
        let settings = UISettings::new()?;
        // It is called on a thread of the system.
        settings.AutoHideScrollBarsChanged(&TypedEventHandler::new(|_, _| {
            on_main(changed);
            Ok(())
        }))?;
        Ok(settings)
    };
    match watched() {
        Ok(settings) => SETTINGS.set(ManuallyDrop::new(Some(settings))),
        Err(e) => eprintln!("[lorius] watching how scrollbars show: {e}"),
    }
}

pub(super) fn stop() {
    drop(SETTINGS.with_borrow_mut(|settings| settings.take()));
}

fn changed() {
    let windows: Vec<WindowId> = WINDOWS.with_borrow(|windows| windows.keys().copied().collect());
    for window in windows {
        window_changed(window);
    }
}

pub(super) fn shown() -> Scrollbars {
    let hides = SETTINGS.with_borrow(|settings| settings.as_ref().map(|s| s.AutoHideScrollBars()));
    match hides {
        Some(Ok(false)) => Scrollbars::Always,
        Some(Err(e)) => {
            eprintln!("[lorius] AutoHideScrollBars: {e}");
            Scrollbars::Hover
        }
        _ => Scrollbars::Hover,
    }
}

/// Buttons that scroll by `step`.
pub(super) fn buttons(step: f32) -> ScrollButtons {
    let icon = |character| Icon::new(SYMBOL_FAMILY, character);
    ScrollButtons {
        step,
        down: [icon('\u{eddb}'), icon('\u{eddc}')],
        across: [icon('\u{edd9}'), icon('\u{edda}')],
    }
}
