/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

//! A system without a screen, for tests: windows are only sizes, and time passes when told.

use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, VecDeque};
use std::time::Duration;

use lorius_gfx::{Device, Rect, Result, Size};

use super::{
    Appearance, Controls, Event, Frame, Hold, KeyEvent, MenuEntry, Metrics, Panel, PanelPose,
    PickerId, Platform, SystemAction, TextEvent, TextState, Waker, WindowEvent, WindowId,
    WindowOptions,
};
use crate::core::cursor::Cursor;
use crate::core::geometry::{Insets, SafeArea};
use crate::files::picker::PickerOptions;

const SCREEN: Size = Size {
    width: 1600.0,
    height: 1000.0,
};

struct Opened {
    /// Of a panel, in its parent; of a window, at the origin.
    frame: Rect,
    metrics: Option<Metrics>,
}

#[derive(Default)]
pub(crate) struct Headless {
    now: Cell<Duration>,
    windows: RefCell<BTreeMap<WindowId, Opened>>,
    next: Cell<u64>,
    events: RefCell<VecDeque<Event>>,
    clipboard: RefCell<Option<String>>,
    sends_gestures: Cell<bool>,
    followed: Cell<Option<Hold>>,
    stopped_gliding: Cell<bool>,
    performed: RefCell<Vec<SystemAction>>,
    menu_bar: RefCell<Vec<MenuEntry>>,
    blocked: RefCell<Vec<WindowId>>,
    key: Cell<Option<WindowId>>,
    raised: RefCell<Vec<WindowId>>,
    activated: Cell<Option<WindowId>>,
    dragged: Cell<Option<WindowId>>,
    titled: RefCell<Option<(WindowId, String)>>,
    /// With what each is over.
    pickers: RefCell<BTreeMap<PickerId, (WindowId, PickerOptions)>>,
    activated_picker: Cell<Option<PickerId>>,
}

#[cfg(test)]
impl Headless {
    pub(crate) fn blocked(&self) -> Vec<WindowId> {
        self.blocked.borrow().clone()
    }

    /// Where the keyboard was last moved to.
    pub(crate) fn key(&self) -> Option<WindowId> {
        self.key.get()
    }

    /// The dialogs put over others since the last call.
    pub(crate) fn raised(&self) -> Vec<WindowId> {
        self.raised.take()
    }

    /// What was brought to the front since the last call.
    pub(crate) fn activated(&self) -> Option<WindowId> {
        self.activated.take()
    }

    /// What the user began to move since the last call.
    pub(crate) fn dragged(&self) -> Option<WindowId> {
        self.dragged.take()
    }

    /// The title set since the last call.
    pub(crate) fn titled(&self) -> Option<(WindowId, String)> {
        self.titled.take()
    }

    /// The file pickers that are open, with what each is over.
    pub(crate) fn pickers(&self) -> Vec<(PickerId, WindowId, PickerOptions)> {
        let pickers = self.pickers.borrow();
        let all = pickers.iter();
        all.map(|(&id, (over, options))| (id, *over, options.clone()))
            .collect()
    }

    /// The file picker brought to the front since the last call.
    pub(crate) fn activated_picker(&self) -> Option<PickerId> {
        self.activated_picker.take()
    }

    /// What the system was asked to do since the last call.
    pub(crate) fn performed(&self) -> Vec<SystemAction> {
        self.performed.take()
    }

    /// What was last to show outside of windows.
    pub(crate) fn menu_bar(&self) -> Vec<MenuEntry> {
        self.menu_bar.borrow().clone()
    }

    /// Leaves it to the test to send what fingers do.
    pub(crate) fn send_gestures(&self) {
        self.sends_gestures.set(true);
    }

    /// What a long press does where a finger last went down.
    pub(crate) fn followed(&self) -> Option<Hold> {
        self.followed.get()
    }

    pub(crate) fn stopped_gliding(&self) -> bool {
        self.stopped_gliding.get()
    }
}

impl Headless {
    /// Hands events that wait to `handle`, with those it brings about in turn.
    pub(crate) fn deliver(&self, mut handle: impl FnMut(&dyn Platform, Event)) {
        while let Some(event) = self.next_event() {
            handle(self, event);
        }
    }

    fn next_event(&self) -> Option<Event> {
        self.events.borrow_mut().pop_front()
    }

    pub(crate) fn send(&self, event: Event) {
        self.events.borrow_mut().push_back(event);
    }

    /// Lets `by` pass, then has every window draw.
    pub(crate) fn advance(&self, by: Duration) {
        self.now.set(self.now.get() + by);
        for (&window, opened) in self.windows.borrow().iter() {
            if opened.metrics.is_some() {
                self.send(Event::Window {
                    window,
                    event: WindowEvent::Frame,
                });
            }
        }
    }

    pub(crate) fn change(&self, window: WindowId, change: impl FnOnce(&mut Metrics)) {
        let mut windows = self.windows.borrow_mut();
        let opened = windows.get_mut(&window);
        if let Some(metrics) = opened.and_then(|opened| opened.metrics.as_mut()) {
            change(metrics);
            self.send(Event::Window {
                window,
                event: WindowEvent::Changed(*metrics),
            });
        }
    }

    fn add(&self, frame: Rect, metrics: Option<Metrics>) -> WindowId {
        let id = WindowId(self.next.get());
        self.next.set(id.0 + 1);
        self.windows
            .borrow_mut()
            .insert(id, Opened { frame, metrics });
        id
    }
}

impl Platform for Headless {
    fn now(&self) -> Duration {
        self.now.get()
    }

    fn waker(&self) -> Option<Waker> {
        None
    }

    fn open_window(&self, options: &WindowOptions) -> WindowId {
        let Size { width, height } = options.size;
        let hidden = Insets {
            top: options.title_bar.unwrap_or(0.0),
            ..Insets::ZERO
        };
        let metrics = Metrics {
            size: options.size,
            scale: 2.0,
            safe_area: SafeArea {
                hidden,
                margin: Insets::ZERO,
            },
            controls: Controls {
                leading: if options.title_bar.is_some() {
                    72.0
                } else {
                    0.0
                },
                trailing: 0.0,
            },
            appearance: Appearance::Light,
            has_system_menu_bar: cfg!(target_os = "macos"),
            ..Metrics::default()
        };
        let id = self.add(Rect::new(0.0, 0.0, width, height), Some(metrics));
        self.change(id, |_| {});
        id
    }

    fn set_title(&self, window: WindowId, title: &str) {
        self.titled.replace(Some((window, title.into())));
    }

    fn open_panel(&self, _: WindowId, frame: Rect, pose: PanelPose, _: Panel) -> WindowId {
        self.add(pose.of(frame), None)
    }

    fn panel_frame(&self, _: WindowId, panel: WindowId) -> Option<Rect> {
        self.windows.borrow().get(&panel).map(|panel| panel.frame)
    }

    fn place_panel(&self, _: WindowId, panel: WindowId, frame: Rect, pose: PanelPose) {
        if let Some(panel) = self.windows.borrow_mut().get_mut(&panel) {
            panel.frame = pose.of(frame);
        }
    }

    fn retire_panel(&self, _: WindowId) {}

    fn set_blocked(&self, window: WindowId, blocked: bool) {
        self.blocked.borrow_mut().retain(|&other| other != window);
        if blocked {
            self.blocked.borrow_mut().push(window);
        }
    }

    fn set_key(&self, window: WindowId) {
        self.key.set(Some(window));
    }

    fn raise_panel(&self, panel: WindowId) {
        self.raised.borrow_mut().push(panel);
    }

    fn dialog_title_bar(&self) -> (f32, Controls) {
        let controls = Controls {
            leading: 28.0,
            trailing: 0.0,
        };
        (28.0, controls)
    }

    fn screen_area(&self, window: WindowId) -> Option<Rect> {
        let windows = self.windows.borrow();
        let Size { width, height } = windows.get(&window)?.metrics?.size;
        Some(Rect::new(
            (width - SCREEN.width) / 2.0,
            (height - SCREEN.height) / 2.0,
            SCREEN.width,
            SCREEN.height,
        ))
    }

    fn has_screen(&self) -> bool {
        false
    }

    fn draw(&self, _: WindowId, _: &Device, _: Frame) -> Result<bool> {
        Ok(true)
    }

    fn interpret_key(&self, window: WindowId, key: &KeyEvent) {
        if let Some(text) = TextEvent::of(key) {
            self.send(Event::Window {
                window,
                event: WindowEvent::Text(text),
            });
        }
    }

    fn set_text_state(&self, _: WindowId, _: Option<TextState>) {}

    fn set_cursor(&self, _: WindowId, _: Cursor) {}

    fn show_keyboard(&self, _: WindowId) {}

    fn follow_finger(&self, _: WindowId, hold: Hold) -> bool {
        self.followed.set(Some(hold));
        self.sends_gestures.get()
    }

    fn stop_gliding(&self) {
        self.stopped_gliding.set(true);
    }

    fn is_key(&self, _: WindowId) -> bool {
        true
    }

    fn close_window(&self, window: WindowId) {
        self.windows.borrow_mut().remove(&window);
    }

    fn activate_window(&self, window: WindowId) {
        self.activated.set(Some(window));
    }

    fn open_picker(&self, picker: PickerId, over: WindowId, options: &PickerOptions) {
        let mut pickers = self.pickers.borrow_mut();
        pickers.insert(picker, (over, options.clone()));
    }

    fn activate_picker(&self, picker: PickerId) {
        self.activated_picker.set(Some(picker));
    }

    fn close_picker(&self, picker: PickerId) {
        self.pickers.borrow_mut().remove(&picker);
    }

    fn drag_window(&self, window: WindowId) {
        self.dragged.set(Some(window));
    }

    fn title_bar_double_click(&self, _: WindowId) {}

    fn languages(&self) -> Vec<String> {
        vec!["en".into()]
    }

    fn app_name(&self) -> String {
        "App".into()
    }

    fn performs(&self, _: SystemAction) -> bool {
        true
    }

    fn perform(&self, _: WindowId, action: SystemAction) {
        self.performed.borrow_mut().push(action);
    }

    fn set_menu_bar(&self, _: WindowId, menus: &[MenuEntry]) {
        *self.menu_bar.borrow_mut() = menus.to_vec();
    }

    fn read_clipboard(&self) -> Option<String> {
        self.clipboard.borrow().clone()
    }

    fn write_clipboard(&self, text: &str) {
        *self.clipboard.borrow_mut() = Some(text.into());
    }

    fn quit(&self) {}
}
