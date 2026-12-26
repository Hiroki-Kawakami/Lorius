/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

//! Follows the menu bar and the title bar that AppKit moves over a window in full screen. The
//! title bar, with the window's buttons, is in a window of AppKit's own then.

use std::ffi::c_void;
use std::ptr;

use objc2::rc::Retained;
use objc2::runtime::{AnyObject, NSObject};
use objc2::{DefinedClass, MainThreadOnly, define_class, msg_send};
use objc2_app_kit::{NSApplication, NSWindow, NSWindowButton};
use objc2_foundation::{
    MainThreadMarker, NSKeyValueObservingOptions, NSObjectNSKeyValueObserverRegistration,
    NSObjectProtocol, NSString,
};
use objc2_quartz_core::CACurrentMediaTime;

use super::WINDOWS;
use super::window::window_changed;
use crate::platform::WindowId;

/// Changes further apart, in seconds, do not tell how fast the bars move.
const SAME_MOVE: f64 = 0.05;
/// The bars rest once they have not changed for so long.
const REST: f64 = 0.03;

pub(super) struct Cover {
    watcher: Retained<Watcher>,
    title_bar: Option<Retained<NSWindow>>,
    /// How far down the bars reach over the window; below zero while they are off the screen.
    reach: f64,
    before: f64,
    changed_at: f64,
    /// How far down they will reach by the time a picture drawn now shows.
    pub(super) ahead: f64,
}

impl Cover {
    pub(super) fn new(mtm: MainThreadMarker, id: WindowId) -> Self {
        Self {
            watcher: Watcher::new(mtm, id),
            title_bar: None,
            reach: 0.0,
            before: 0.0,
            changed_at: 0.0,
            ahead: 0.0,
        }
    }

    pub(super) fn follow(&mut self, window: &NSWindow) {
        let Some((title_bar, reach, most)) = bars_over(window) else {
            self.stop();
            return;
        };
        self.watch(title_bar);
        let now = CACurrentMediaTime();
        if reach != self.reach {
            let moving = now - self.changed_at < SAME_MOVE;
            self.before = if moving { self.reach } else { reach };
            self.reach = reach;
            self.changed_at = now;
        }
        let step = if now - self.changed_at > REST {
            0.0
        } else {
            self.reach - self.before
        };
        self.ahead = (reach + step).min(most.max(reach)).max(0.0);
    }

    fn watch(&mut self, title_bar: Retained<NSWindow>) {
        let known = self.title_bar.as_ref().map(Retained::as_ptr);
        if known == Some(Retained::as_ptr(&title_bar)) {
            return;
        }
        self.stop();
        unsafe {
            title_bar.addObserver_forKeyPath_options_context(
                &self.watcher,
                &NSString::from_str("frame"),
                NSKeyValueObservingOptions::empty(),
                ptr::null_mut(),
            );
        }
        self.title_bar = Some(title_bar);
    }

    pub(super) fn stop(&mut self) {
        self.ahead = 0.0;
        if let Some(title_bar) = self.title_bar.take() {
            let frame = NSString::from_str("frame");
            unsafe { title_bar.removeObserver_forKeyPath(&self.watcher, &frame) };
        }
    }
}

impl Drop for Cover {
    fn drop(&mut self) {
        self.stop();
    }
}

/// The window of the title bar over `window`, how far down it reaches, and how far it does once
/// it is all there.
fn bars_over(window: &NSWindow) -> Option<(Retained<NSWindow>, f64, f64)> {
    let close = window.standardWindowButton(NSWindowButton::CloseButton)?;
    let title_bar = close.window()?;
    if Retained::as_ptr(&title_bar) == ptr::from_ref(window) {
        return None;
    }
    let around = unsafe { close.superview() }?;
    let in_window = around.convertRect_toView(around.bounds(), None);
    let bar = title_bar.convertRectToScreen(in_window);
    let frame = window.frame();
    let top = frame.origin.y + frame.size.height;
    let screen = window.screen()?.frame();
    let menu = NSApplication::sharedApplication(window.mtm()).mainMenu();
    let menu = menu.map_or(0.0, |menu| menu.menuBarHeight());
    let lowest = screen.origin.y + screen.size.height - menu - bar.size.height;
    Some((title_bar, top - bar.origin.y, top - lowest))
}

/// Has the content of window `id` know how far the bars reach.
pub(super) fn follow(mtm: MainThreadMarker, id: WindowId) {
    // AppKit may move them while the windows are being drawn; the next frame comes back to it.
    let changed = WINDOWS.with(|windows| {
        let mut windows = windows.try_borrow_mut().ok()?;
        Some(windows.get_mut(&id)?.follow_cover())
    });
    if changed == Some(true) {
        window_changed(mtm, id);
    }
}

define_class!(
    // SAFETY: NSObject has no subclassing requirements, and the class does not implement Drop.
    #[unsafe(super = NSObject)]
    #[thread_kind = MainThreadOnly]
    #[ivars = WindowId]
    struct Watcher;

    unsafe impl NSObjectProtocol for Watcher {}

    impl Watcher {
        #[unsafe(method(observeValueForKeyPath:ofObject:change:context:))]
        fn observe_value(
            &self,
            _key_path: Option<&NSString>,
            _object: Option<&AnyObject>,
            _change: Option<&AnyObject>,
            _context: *mut c_void,
        ) {
            follow(self.mtm(), *self.ivars());
        }
    }
);

impl Watcher {
    fn new(mtm: MainThreadMarker, id: WindowId) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(id);
        unsafe { msg_send![super(this), init] }
    }
}
