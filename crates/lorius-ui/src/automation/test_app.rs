/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

use std::cell::Cell;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::Duration;

use lorius_gfx::{Point, Rect, Size};

use super::operation::{Found, Operation, Operator, Reply};
use crate::core::app::{App, NewWindow, Runtime, window};
use crate::core::carry::DropEffect;
use crate::core::component::Component;
use crate::core::cursor::Cursor;
use crate::core::geometry::SafeArea;
use crate::core::scrollbar::Scrollbars;
use crate::core::transfer::{DataOffer, DataReceived, Outgoing};
use crate::image::decode::Decoders;
use crate::platform::headless::{Headless, Held};
use crate::platform::{
    Appearance, Board, Button, Controls, Dragged, Event, Metrics, Modifiers, Platform, WindowEvent,
    WindowId,
};

const FRAME: Duration = Duration::from_micros(16_667);

/// An app in a test, whose windows are on no screen. Time stands still but for
/// [`advance`](Self::advance). What cannot be done panics, telling what there is.
pub struct TestApp {
    platform: Headless,
    runtime: Runtime,
}

/// Shows `component` in a window of `width` by `height`.
pub fn open(component: impl Component, width: f32, height: f32) -> TestApp {
    open_window(window("Test", component).size(width, height))
}

/// Shows `window`.
pub fn open_window(window: NewWindow) -> TestApp {
    TestApp::start(move |app| {
        app.open(window);
    })
}

impl TestApp {
    /// Starts an app as [`run`](crate::run) does.
    pub fn start(start: impl FnOnce(&mut App) + 'static) -> Self {
        let mut app = Self {
            platform: Headless::default(),
            runtime: Runtime::new(Box::new(start)),
        };
        app.platform.send(Event::Started);
        app.advance(Duration::ZERO);
        app
    }

    #[cfg(test)]
    pub(crate) fn platform(&self) -> &Headless {
        &self.platform
    }

    #[cfg(test)]
    pub(crate) fn drawing(&self) -> &crate::core::window::Drawing {
        &self.runtime.drawing
    }

    /// Sends what the system would to the first window, which then draws.
    #[cfg(test)]
    pub(crate) fn send(&mut self, event: crate::platform::WindowEvent) {
        let window = crate::platform::WindowId(0);
        self.platform.send(Event::Window { window, event });
        self.advance(Duration::ZERO);
    }

    /// Whether the first window shows a motion that has an end, and one that has none.
    #[cfg(test)]
    pub(crate) fn motions(&self) -> (bool, bool) {
        let tree = &self.first_window().tree;
        (tree.moving, tree.cycling)
    }

    #[cfg(test)]
    pub(crate) fn first_window(&self) -> &crate::core::window::Window {
        self.runtime.windows.values().next().unwrap()
    }

    #[cfg(test)]
    pub(crate) fn panels(&self) -> Vec<crate::platform::WindowId> {
        self.first_window().panels()
    }

    /// The colors the first window now has at points in it, as BGRA, premultiplied.
    #[cfg(test)]
    pub(crate) fn colors<const N: usize>(&mut self, at: [(f32, f32); N]) -> [[u8; 4]; N] {
        let window = self.runtime.windows.values().next().unwrap();
        let picture = window.picture(&mut self.runtime.drawing);
        let (width, _, pixels) = picture.unwrap();
        let scale = window.tree.metrics.scale;
        at.map(|(x, y)| {
            let (x, y) = ((x * scale) as usize, (y * scale) as usize);
            let start = (y * width as usize + x) * 4;
            pixels[start..start + 4].try_into().unwrap()
        })
    }

    fn deliver(&mut self) {
        let runtime = &mut self.runtime;
        self.platform
            .deliver(|platform, event| runtime.handle(platform, event));
    }

    /// Whether every window shows what it would, had it been drawn as a whole.
    #[cfg(test)]
    fn check_screen(&mut self) {
        for (surface, shown) in self.platform.pixels() {
            let mut windows = self.runtime.windows.values();
            let window = windows.find(|window| window.id == surface || window.owns(surface));
            let Some(window) = window.filter(|window| !window.is_stale()) else {
                continue;
            };
            let whole = window.drawn_anew(surface, &mut self.runtime.drawing);
            assert_eq!(shown.len(), whole.len(), "{surface:?} has another size");
            let wrong = shown.iter().zip(&whole).position(|(a, b)| a != b);
            assert!(wrong.is_none(), "{surface:?} is wrong at byte {wrong:?}");
        }
    }

    /// Lets time pass, drawing 60 frames a second.
    pub fn advance(&mut self, by: Duration) {
        self.deliver();
        let mut left = by;
        loop {
            let step = left.min(FRAME);
            self.platform.advance(step);
            self.deliver();
            #[cfg(test)]
            self.check_screen();
            left -= step;
            if left.is_zero() {
                return;
            }
        }
    }

    /// Does `operation`, or tells why it cannot be done.
    pub fn try_run(&mut self, operation: &Operation) -> Result<Reply, String> {
        let mut operator = Operator {
            runtime: &mut self.runtime,
            platform: &self.platform,
        };
        let reply = operator.run(operation);
        self.advance(Duration::ZERO);
        match reply {
            Reply::Failed(why) => Err(why),
            reply => Ok(reply),
        }
    }

    /// The window or overlay with the middle of `query`, and where in it that is.
    fn place_of(&mut self, query: &str) -> Result<(WindowId, Point), String> {
        let mut operator = Operator {
            runtime: &mut self.runtime,
            platform: &self.platform,
        };
        let (window, at) = operator.point_at(query, false)?;
        Ok(self.runtime.windows[&window].surface_at(at))
    }

    #[track_caller]
    fn run(&mut self, operation: Operation) -> Reply {
        match self.try_run(&operation) {
            Ok(reply) => reply,
            Err(why) => panic!("{why}"),
        }
    }

    /// Names the one element `query` means, such as `button 'Add'`, whenever it is used.
    pub fn find(&mut self, query: &str) -> Target<'_> {
        Target {
            app: self,
            query: query.into(),
        }
    }

    /// How many elements `query` means.
    #[track_caller]
    pub fn count(&mut self, query: &str) -> usize {
        let target = query.into();
        match self.run(Operation::Count { target }) {
            Reply::Count(count) => count,
            reply => unreachable!("{reply:?}"),
        }
    }

    /// The text selected in the window that got input last; empty without any.
    #[track_caller]
    pub fn selected_text(&mut self) -> String {
        match self.run(Operation::Selected) {
            Reply::Selected(text) => text,
            reply => unreachable!("{reply:?}"),
        }
    }

    /// The shape of the mouse pointer in the window that got input last.
    #[track_caller]
    pub fn cursor(&mut self) -> Cursor {
        match self.run(Operation::Cursor) {
            Reply::Cursor(cursor) => cursor,
            reply => unreachable!("{reply:?}"),
        }
    }

    /// What every window shows, a line for each element.
    #[track_caller]
    pub fn outline(&mut self) -> String {
        match self.run(Operation::Outline) {
            Reply::Outline(outline) => outline,
            reply => unreachable!("{reply:?}"),
        }
    }

    /// Presses a key, such as `mod-shift-s` or `enter`, or `alt` alone.
    #[track_caller]
    pub fn key(&mut self, key: &str) {
        self.run(Operation::Key { key: key.into() });
    }

    /// Has a key, or modifiers such as `shift`, go down and stay so.
    #[track_caller]
    pub fn hold_key(&mut self, key: &str) {
        self.run(Operation::HoldKey { key: key.into() });
    }

    /// Lets go of what [`hold_key`](Self::hold_key) held.
    #[track_caller]
    pub fn release_key(&mut self, key: &str) {
        self.run(Operation::ReleaseKey { key: key.into() });
    }

    /// Types into the field with the focus, in place of what is composed there.
    #[track_caller]
    pub fn type_text(&mut self, text: &str) {
        self.run(Operation::Type { text: text.into() });
    }

    /// Has an input method compose `text` in the field with the focus.
    #[track_caller]
    pub fn compose(&mut self, text: &str) {
        self.run(Operation::Compose { text: text.into() });
    }

    /// Picks `paths` in the file picker that opened last. For one that saves, that is where to.
    #[track_caller]
    pub fn choose_files<P: Into<PathBuf>>(&mut self, paths: impl IntoIterator<Item = P>) {
        self.run(Operation::ChooseFiles {
            paths: paths.into_iter().map(Into::into).collect(),
        });
    }

    /// Closes the file picker that opened last without picking.
    #[track_caller]
    pub fn cancel_files(&mut self) {
        self.run(Operation::CancelFiles);
    }

    /// Writes a picture of the window as PNG, as it is amid what moves. It needs a GPU.
    #[track_caller]
    pub fn snapshot(&mut self, path: impl AsRef<Path>) {
        self.run(Operation::Snapshot {
            path: path.as_ref().into(),
            target: None,
        });
    }

    pub fn resize(&mut self, width: f32, height: f32) {
        self.change(|metrics| metrics.size = Size { width, height });
    }

    /// Has the display have `scale` pixels to a point. Without it, that is 2.
    pub fn set_scale(&mut self, scale: f32) {
        self.change(|metrics| metrics.scale = scale);
    }

    pub fn set_appearance(&mut self, appearance: Appearance) {
        self.change(|metrics| metrics.appearance = appearance);
    }

    /// Has the user ask the system for less to move about.
    pub fn set_reduced_motion(&mut self, reduced: bool) {
        self.change(|metrics| metrics.reduced_motion = reduced);
    }

    /// Has the user ask the system to show scrollbars so. Without it, they show while something
    /// scrolls.
    pub fn set_scrollbars(&mut self, scrollbars: Scrollbars) {
        self.change(|metrics| metrics.scrollbars = scrollbars);
    }

    /// Whether the system has a place outside of windows for menu bars, to try both on any.
    /// Without it, that is as on the system the test runs on.
    pub fn set_has_system_menu_bar(&mut self, has: bool) {
        self.change(|metrics| metrics.has_system_menu_bar = has);
    }

    /// Has the buttons of the system reach so far into the title bar.
    pub fn set_controls(&mut self, controls: Controls) {
        self.change(|metrics| metrics.controls = controls);
    }

    /// Has the system lie over the content for a moment, down to `covered`, as with bars that
    /// come and go in full screen.
    pub fn set_covered_top(&mut self, covered: f32) {
        self.change(|metrics| metrics.covered_top = covered);
    }

    /// Has the system lie over the edges of the window.
    pub fn set_safe_area(&mut self, area: SafeArea) {
        self.change(|metrics| metrics.safe_area = area);
    }

    pub(crate) fn change(&mut self, change: impl Fn(&mut Metrics)) {
        for &window in self.runtime.windows.keys() {
            self.platform.change(window, &change);
        }
        self.advance(Duration::ZERO);
    }

    /// The text in the clipboard.
    pub fn clipboard(&self) -> Option<String> {
        self.platform.clipboard().text()
    }

    /// Has another app copy `offer`, which can be text as it is. It has no
    /// [`value`](DataOffer::value).
    pub fn set_clipboard(&self, offer: impl Into<DataOffer>) {
        let outgoing = Outgoing {
            offer: offer.into(),
            decoders: Decoders::default(),
        };
        self.platform.clipboard.put(outgoing, false);
    }

    /// Has another app take what was dragged out of a window, with `effect`. Returns what that
    /// app gets, or `None` if nothing was dragged out that other apps can take.
    pub fn take_dragged(&mut self, effect: DropEffect) -> Option<DataReceived> {
        let (window, lending) = self.platform.lent.take()?;
        let is_private = lending.outgoing.is_private();
        let held = Held::default();
        held.put(lending.outgoing, false);
        let board: Rc<dyn Board> = Rc::new(held);
        let effect = match effect {
            _ if is_private => DropEffect::Refuse,
            DropEffect::Move if !lending.moves => DropEffect::Copy,
            effect => effect,
        };
        let event = WindowEvent::DragEnded(effect);
        self.platform.send(Event::Window { window, event });
        self.advance(Duration::ZERO);
        (!is_private).then(|| DataReceived::on_board(&board))
    }

    /// How many windows are open.
    pub fn windows(&self) -> usize {
        self.runtime.windows.len()
    }
}

/// An element of a [`TestApp`], looked for each time something is done with it.
pub struct Target<'a> {
    app: &'a mut TestApp,
    query: String,
}

impl Target<'_> {
    #[track_caller]
    pub fn click(self) {
        self.click_with(false, 1, "");
    }

    /// Clicks while the modifiers `held` are down, such as `mod` or `mod-shift`.
    #[track_caller]
    pub fn click_holding(self, held: &str) {
        self.click_with(false, 1, held);
    }

    #[track_caller]
    pub fn double_click(self) {
        self.click_with(false, 2, "");
    }

    #[track_caller]
    pub fn secondary_click(self) {
        self.click_with(true, 1, "");
    }

    #[track_caller]
    fn click_with(self, secondary: bool, count: u32, held: &str) {
        self.app.run(Operation::Click {
            target: self.query,
            secondary,
            count,
            held: held.into(),
        });
    }

    /// Touches its middle with a finger and lifts it.
    #[track_caller]
    pub fn tap(self) {
        self.tap_off(0.0, 0.0);
    }

    /// Touches `x` and `y` away from its middle, which may be outside it.
    #[track_caller]
    pub fn tap_off(self, x: f32, y: f32) {
        let target = self.query;
        self.app.run(Operation::Tap { target, x, y });
    }

    /// Touches its middle for as long as a long press takes.
    #[track_caller]
    pub fn long_press(self) {
        let target = self.query;
        self.app.run(Operation::LongPress { target });
    }

    /// Moves a finger from its middle by `x` and `y`, and has it rest there before it is
    /// lifted.
    #[track_caller]
    pub fn swipe(self, x: f32, y: f32) {
        self.swipe_with((0.0, 0.0), (x, y), false);
    }

    /// Swipes by `by` from a place `from` away from its middle, which may be outside it.
    #[track_caller]
    pub fn swipe_off(self, from: (f32, f32), by: (f32, f32)) {
        self.swipe_with(from, by, false);
    }

    /// Swipes, and has the system take the finger away before it is lifted.
    #[track_caller]
    pub fn cancelled_swipe(self, x: f32, y: f32) {
        self.swipe_with((0.0, 0.0), (x, y), true);
    }

    #[track_caller]
    fn swipe_with(self, from: (f32, f32), by: (f32, f32), cancel: bool) {
        let target = self.query;
        self.app.run(Operation::Swipe {
            target,
            from_x: from.0,
            from_y: from.1,
            x: by.0,
            y: by.1,
            cancel,
        });
    }

    /// Moves a finger from its middle by `x` and `y` within a tenth of a second, and lifts it
    /// while it moves. What scrolls goes on as time [advances](TestApp::advance).
    #[track_caller]
    pub fn flick(self, x: f32, y: f32) {
        let target = self.query;
        self.app.run(Operation::Flick { target, x, y });
    }

    #[track_caller]
    pub fn hover(self) {
        let target = self.query;
        self.app.run(Operation::Hover { target });
    }

    /// Holds the primary button from its middle on, moving by `x` and `y`.
    #[track_caller]
    pub fn drag(self, x: f32, y: f32) {
        self.drag_off((0.0, 0.0), (x, y));
    }

    /// Drags by `by` from a place `from` away from its middle.
    #[track_caller]
    pub fn drag_off(self, from: (f32, f32), by: (f32, f32)) {
        self.drag_from(from, by, Button::Primary, "");
    }

    /// Drags with `button` while the modifiers `held` are down, such as `mod`.
    #[track_caller]
    pub fn drag_with(self, button: Button, held: &str, x: f32, y: f32) {
        self.drag_from((0.0, 0.0), (x, y), button, held);
    }

    #[track_caller]
    fn drag_from(self, from: (f32, f32), by: (f32, f32), button: Button, held: &str) {
        let target = self.query;
        self.app.run(Operation::Drag {
            target,
            from_x: from.0,
            from_y: from.1,
            x: by.0,
            y: by.1,
            button,
            held: held.into(),
        });
    }

    /// Has the user drop `offer` in its middle, from another app, and returns what that did.
    #[track_caller]
    pub fn drop_from_outside(self, offer: impl Into<DataOffer>) -> DropEffect {
        let outgoing = Outgoing {
            offer: offer.into(),
            decoders: Decoders::default(),
        };
        if outgoing.is_private() {
            return DropEffect::Refuse;
        }
        let held = Held::default();
        held.put(outgoing, false);
        self.drop_held(Rc::new(held))
    }

    /// Has the user go on over its middle with what was dragged out of a window, and drop it.
    #[track_caller]
    pub fn drop_dragged(self) -> DropEffect {
        let Some((source, lending)) = self.app.platform.lent.take() else {
            panic!("nothing was dragged out of a window");
        };
        let held = Held::default();
        held.put(lending.outgoing, true);
        let app = &mut *self.app;
        let effect = Target {
            app,
            query: self.query,
        }
        .drop_held(Rc::new(held));
        let event = WindowEvent::DragEnded(effect);
        let window = source;
        self.app.platform.send(Event::Window { window, event });
        self.app.advance(Duration::ZERO);
        effect
    }

    #[track_caller]
    fn drop_held(self, board: Rc<dyn Board>) -> DropEffect {
        let (window, position) = match self.app.place_of(&self.query) {
            Ok(place) => place,
            Err(why) => panic!("{why}"),
        };
        let dragged = Dragged {
            position,
            modifiers: Modifiers::default(),
            board,
            effect: Rc::new(Cell::new(DropEffect::Refuse)),
        };
        let effect = Rc::clone(&dragged.effect);
        let over = WindowEvent::DragOver(dragged.clone());
        self.app.platform.send(Event::Window {
            window,
            event: over,
        });
        self.app.advance(Duration::ZERO);
        let event = match effect.get() {
            DropEffect::Refuse => WindowEvent::DragLeft,
            _ => WindowEvent::Dropped(dragged),
        };
        self.app.platform.send(Event::Window { window, event });
        self.app.advance(Duration::ZERO);
        effect.get()
    }

    /// Turns the wheel over it, to show what is `x` further right and `y` further down.
    #[track_caller]
    pub fn scroll(self, x: f32, y: f32) {
        self.scroll_holding("", x, y);
    }

    /// Turns the wheel while the modifiers `held` are down.
    #[track_caller]
    pub fn scroll_holding(self, held: &str, x: f32, y: f32) {
        let (target, held) = (self.query, held.into());
        self.app.run(Operation::Scroll { target, x, y, held });
    }

    /// Pinches on a touchpad over it, for things to be `scale` times as large.
    #[track_caller]
    pub fn pinch(self, scale: f32) {
        let target = self.query;
        self.app.run(Operation::Pinch { target, scale });
    }

    /// Touches it with two fingers, which move by `x` and `y` and end `scale` times as far
    /// apart.
    #[track_caller]
    pub fn two_fingers(self, x: f32, y: f32, scale: f32) {
        let target = self.query;
        self.app.run(Operation::TwoFingers {
            target,
            x,
            y,
            scale,
        });
    }

    #[track_caller]
    pub fn get(self) -> Found {
        let target = self.query;
        match self.app.run(Operation::Find { target }) {
            Reply::Found(found) => found,
            reply => unreachable!("{reply:?}"),
        }
    }

    #[track_caller]
    pub fn name(self) -> String {
        self.get().name
    }

    #[track_caller]
    pub fn value(self) -> Option<String> {
        self.get().value
    }

    /// In its window.
    #[track_caller]
    pub fn frame(self) -> Rect {
        let [x, y, width, height] = self.get().frame;
        Rect::new(x, y, width, height)
    }

    /// Whether it is `focusable`, `focused`, `selected` or `disabled`.
    #[track_caller]
    pub fn is(self, state: &str) -> bool {
        self.get().states.iter().any(|s| s == state)
    }
}
