/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

//! A window: hands events to its tree, and once per refresh of the display runs views, layout
//! and drawing where something changed.

use std::collections::BTreeMap;
use std::rc::Rc;

use lorius_gfx::gpu::Commands;
use lorius_gfx::{Canvas, Color, Device, Point, Rect, Renderer, Result, Texture};

use crate::core::component::{AnyComponent, EventCx};
use crate::core::events::{Click, CloseRequest, Drag, DragPhase};
use crate::core::keymap::Keymap;
use crate::core::popover::{Form, PopoverNode};
use crate::core::style::Condition;
use crate::core::tree::{NodeKind, Tree};
use crate::platform::{
    Button, Frame, KeyEvent, Metrics, Modifiers, Panel, Platform, PointerButton, TextState,
    WindowEvent, WindowId, WindowOptions,
};
use crate::render::{Drawer, ground};
use crate::text::TextSystem;

/// Around what is in a popover, for the shadow it draws. A dialog has the system's.
const PANEL_MARGIN: f32 = 32.0;

pub(crate) struct Gpu {
    pub(crate) device: Device,
    pub(crate) renderer: Renderer,
}

pub(crate) struct Drawing {
    gpu: Option<Gpu>,
    pub(crate) text: TextSystem,
}

impl Drawing {
    pub(crate) fn new() -> Self {
        Self {
            gpu: None,
            text: TextSystem::new(),
        }
    }

    pub(crate) fn open(&mut self) -> Result<(&Gpu, &mut TextSystem)> {
        if self.gpu.is_none() {
            let device = Device::new()?;
            self.gpu = Some(Gpu {
                renderer: Renderer::new(&device)?,
                device,
            });
        }
        let gpu = self.gpu.as_ref().expect("opened above");
        Ok((gpu, &mut self.text))
    }
}

pub(crate) struct Shared<'a> {
    pub(crate) drawing: &'a mut Drawing,
    pub(crate) keymap: &'a Keymap,
    pub(crate) platform: &'a dyn Platform,
}

/// The system's window a popover is drawn in.
struct Overlay {
    id: WindowId,
    /// In the window's coordinates, with the margin.
    frame: Rect,
    dialog: bool,
    stale: bool,
}

pub(crate) struct Window {
    pub(crate) id: WindowId,
    #[cfg(feature = "automation")]
    pub(crate) title: String,
    pub(crate) tree: Tree,
    /// By popover.
    overlays: BTreeMap<usize, Overlay>,
    /// What shows is not what the tree says.
    stale: bool,
    pointer: Option<Point>,
    hovered: Option<usize>,
    pressed: Option<(usize, Button)>,
    /// Of the press a drag started from; moves do not carry them.
    drag_modifiers: Modifiers,
    /// What the system was last told of the field with the focus, and for which of the window
    /// and its overlays.
    text_state: (WindowId, Option<TextState>),
    caret_shown: bool,
}

impl Window {
    pub(crate) fn open(
        platform: &dyn Platform,
        options: &WindowOptions,
        component: Rc<dyn AnyComponent>,
    ) -> Self {
        let mut tree = Tree::new();
        tree.now = platform.now();
        tree.dialog_title_bar = platform.dialog_title_bar();
        tree.show(component);
        let id = platform.open_window(options);
        Self {
            id,
            #[cfg(feature = "automation")]
            title: options.title.clone(),
            tree,
            overlays: BTreeMap::new(),
            stale: true,
            pointer: None,
            hovered: None,
            pressed: None,
            drag_modifiers: Modifiers::default(),
            text_state: (id, None),
            caret_shown: false,
        }
    }

    pub(crate) fn owns(&self, surface: WindowId) -> bool {
        self.overlays.values().any(|overlay| overlay.id == surface)
    }

    pub(crate) fn close(self, platform: &dyn Platform) {
        for overlay in self.overlays.values() {
            platform.close_window(overlay.id);
        }
        platform.close_window(self.id);
    }

    /// Asks the window's popovers to go away. Returns false when a handler asked to close the
    /// window.
    pub(crate) fn dismiss_popovers(&mut self) -> bool {
        self.tree.keyboard_last = false;
        self.tree.dismiss_topmost()
    }

    /// Takes an event of the window or, from `surface`, of one of its overlays. Returns false
    /// once the window should close.
    pub(crate) fn event(
        &mut self,
        surface: WindowId,
        event: WindowEvent,
        shared: &mut Shared,
    ) -> bool {
        self.tree.now = shared.platform.now();
        let own = surface == self.id;
        match event {
            WindowEvent::Moved => {
                if !own {
                    self.overlay_moved(surface, shared.platform);
                }
                return true;
            }
            WindowEvent::Changed(metrics) => return !own || self.change(metrics, shared),
            WindowEvent::Frame => return !own || self.frame(false, shared),
            WindowEvent::CloseRequested if !own => {
                let popover = self.overlays.iter().find(|(_, o)| o.id == surface);
                return match popover {
                    Some((&popover, _)) if self.takes_input(surface) => self.tree.dismiss(popover),
                    _ => true,
                };
            }
            _ => {}
        }
        if !self.takes_input(surface) {
            if let WindowEvent::PointerMoved(_) | WindowEvent::PointerLeft = event {
                self.pointer = None;
                self.hover();
            }
            return true;
        }
        let at = |point| self.in_window(surface, point);
        let button = |button: PointerButton| PointerButton {
            position: at(button.position),
            ..button
        };
        match event {
            WindowEvent::CloseRequested => !self.tree.may_close(CloseRequest::Window),
            WindowEvent::PointerMoved(point) => {
                let point = at(point);
                self.pointer_moved(point)
            }
            WindowEvent::PointerLeft => {
                self.pointer = None;
                self.hover();
                true
            }
            WindowEvent::PointerDown(down) => {
                let down = button(down);
                self.pointer_down(surface, down, shared.platform)
            }
            WindowEvent::PointerUp(up) => {
                let up = button(up);
                self.pointer_up(up)
            }
            WindowEvent::KeyDown(key) => self.key_down(&key, shared),
            WindowEvent::Text(text) => {
                let mut cx = EventCx::default();
                self.tree.text_event(text, &mut cx);
                self.sync_text(shared.platform);
                !cx.close
            }
            WindowEvent::Scroll { position, delta } => {
                let position = at(position);
                self.pointer = Some(position);
                self.tree.scroll_at(position, delta);
                true
            }
            WindowEvent::Changed(_) | WindowEvent::Frame | WindowEvent::Moved => true,
        }
    }

    fn change(&mut self, metrics: Metrics, shared: &mut Shared) -> bool {
        if metrics == self.tree.metrics {
            return true;
        }
        self.tree.window.appearance.set(metrics.appearance);
        self.tree.window.safe_area.set(metrics.safe_area);
        self.tree.metrics = metrics;
        self.tree.layout_dirty = true;
        self.frame(true, shared)
    }

    fn hover(&mut self) {
        let hit = self.pointer.and_then(|p| self.tree.hit(p));
        if hit != self.hovered {
            if let Some(old) = self.hovered {
                self.tree.set_condition(old, Condition::HOVERED, false);
            }
            if let Some(new) = hit {
                self.tree.set_condition(new, Condition::HOVERED, true);
            }
            self.hovered = hit;
        }
    }

    /// Hands the pointer to the node's drag handler; `None` when it has none. Otherwise returns
    /// false when the handler asked to close the window.
    fn drag(
        &mut self,
        index: usize,
        phase: DragPhase,
        at: Point,
        modifiers: Modifiers,
    ) -> Option<bool> {
        let node = self.tree.node(index);
        let handler = node.on.on_drag.clone()?;
        let frame = node.frame;
        let drag = Drag {
            phase,
            position: Point {
                x: at.x - frame.x,
                y: at.y - frame.y,
            },
            size: frame.size(),
            modifiers,
        };
        let mut cx = EventCx::default();
        handler(&drag, &mut cx);
        if cx.end_drag && self.pressed.is_some_and(|(p, _)| p == index) {
            self.pressed = None;
            self.tree.set_condition(index, Condition::PRESSED, false);
        }
        self.tree.apply_focus_request(true);
        Some(!cx.close)
    }

    fn pointer_moved(&mut self, point: Point) -> bool {
        self.pointer = Some(point);
        self.hover();
        match self.pressed {
            Some((pressed, Button::Primary)) if self.tree.is_field(pressed) => {
                self.tree.field_drag(pressed, point);
                true
            }
            Some((pressed, Button::Primary)) if self.tree.is_live(pressed) => self
                .drag(pressed, DragPhase::Move, point, self.drag_modifiers)
                .unwrap_or(true),
            _ => true,
        }
    }

    fn pointer_down(
        &mut self,
        surface: WindowId,
        down: PointerButton,
        platform: &dyn Platform,
    ) -> bool {
        self.pointer = Some(down.position);
        self.hover();
        if self.pressed.is_some() {
            return true;
        }
        if let Some(&top) = self.tree.popovers().last()
            && !self.tree.is_dialog(top)
            && self.tree.pointer_root(down.position) != Some(top)
        {
            return self.dismiss_popovers();
        }
        let click = Click {
            button: down.button,
            modifiers: down.modifiers,
            count: down.count,
            position: down.position,
        };
        if down.button == Button::Secondary
            && let Some(node) = self.tree.secondary_at(down.position)
            && let Some(handler) = self.tree.node(node).on.on_secondary_click.clone()
        {
            let mut cx = EventCx::default();
            handler(&click, &mut cx);
            self.tree.apply_focus_request(true);
            return !cx.close;
        }
        self.tree.focus_at(down.position);
        let primary = down.button == Button::Primary;
        if primary && self.tree.drags_window(down.position) {
            if down.count == 2 && surface == self.id {
                platform.title_bar_double_click(surface);
            } else {
                platform.drag_window(surface);
            }
            return true;
        }
        self.pressed = self.tree.hit(down.position).map(|hit| (hit, down.button));
        let Some((pressed, _)) = self.pressed else {
            return true;
        };
        self.tree.set_condition(pressed, Condition::PRESSED, true);
        self.drag_modifiers = down.modifiers;
        if primary && self.tree.is_field(pressed) {
            let extend = down.modifiers.shift;
            self.tree
                .field_press(pressed, down.position, down.count, extend);
            self.sync_text(platform);
            return true;
        }
        if primary {
            let started = self.drag(pressed, DragPhase::Start, down.position, down.modifiers);
            return started.unwrap_or(true);
        }
        true
    }

    fn pointer_up(&mut self, up: PointerButton) -> bool {
        self.pointer = Some(up.position);
        let Some((pressed, button)) = self.pressed.filter(|(_, b)| *b == up.button) else {
            return true;
        };
        self.pressed = None;
        if !self.tree.is_live(pressed) {
            return true;
        }
        self.tree.set_condition(pressed, Condition::PRESSED, false);
        if button == Button::Primary
            && let Some(open) = self.drag(pressed, DragPhase::End, up.position, up.modifiers)
        {
            return open;
        }
        let handler = self.tree.node(pressed).on.on_click.clone();
        let Some(handler) = handler.filter(|_| self.tree.hit(up.position) == Some(pressed)) else {
            return true;
        };
        let click = Click {
            button: up.button,
            modifiers: up.modifiers,
            count: up.count,
            position: up.position,
        };
        let mut cx = EventCx::default();
        handler(&click, &mut cx);
        self.tree.apply_focus_request(true);
        !cx.close
    }

    fn key_down(&mut self, key: &KeyEvent, shared: &mut Shared) -> bool {
        let mut cx = EventCx::default();
        let handled = self.tree.key_down(key, shared.keymap, &mut cx);
        self.tree.exchange_clipboard(shared.platform, &mut cx);
        self.sync_text(shared.platform);
        if !handled && self.tree.focused_field().is_some() {
            shared.platform.interpret_key(self.key_surface(), key);
        }
        !cx.close
    }

    /// Brings what shows up to date. With `with_window`, it shows together with the window's
    /// own change.
    pub(crate) fn frame(&mut self, with_window: bool, shared: &mut Shared) -> bool {
        let platform = shared.platform;
        self.tree.drain_inboxes();
        self.tree.run_intervals();
        self.tree.rebuild_dirty();
        // Handles may name items a collection builds only in layout, below.
        self.tree.apply_focus_request(true);
        if !self.tree.apply_action_requests(true) {
            return false;
        }
        if self.pressed.is_some_and(|(p, _)| !self.tree.is_live(p)) {
            self.pressed = None;
        }
        // Another window or app took the keyboard: popovers go, as menus do.
        if !self.tree.popovers().is_empty() && !platform.is_key(self.key_surface()) {
            if !self.dismiss_popovers() {
                return false;
            }
            self.tree.rebuild_dirty();
        }
        if self.tree.layout_dirty || !self.tree.requests.scroll.borrow().is_empty() {
            self.tree.screen = platform.screen_area(self.id);
            self.tree.lay_out(&mut shared.drawing.text);
            self.hover();
            self.sync_overlays(platform);
            self.sync_text(platform);
        }
        self.tree.apply_focus_request(false);
        if !self.tree.apply_action_requests(false) {
            return false;
        }
        let caret = self.tree.focused_field().is_some() && self.tree.caret_on();
        self.tree.paint_dirty |= std::mem::replace(&mut self.caret_shown, caret) != caret;
        self.tree.paint_dirty |= self.tree.fade_scrollbars();
        if std::mem::take(&mut self.tree.paint_dirty) {
            self.stale = true;
            for overlay in self.overlays.values_mut() {
                overlay.stale = true;
            }
        }
        if platform.has_screen() {
            self.draw(with_window, shared);
        }
        true
    }

    fn draw(&mut self, with_window: bool, shared: &mut Shared) {
        let any = self.stale || self.overlays.values().any(|overlay| overlay.stale);
        if !any || self.tree.metrics.scale <= 0.0 {
            return;
        }
        let (gpu, text) = match shared.drawing.open() {
            Ok(opened) => opened,
            Err(e) => {
                eprintln!("[lorius] no GPU to draw with: {e}");
                self.stale = false;
                return;
            }
        };
        let scale = self.tree.metrics.scale;
        let mut put = |surface, with_window, clear, make: &dyn Fn(&mut Drawer) -> Canvas| {
            let finished = text.begin_frame();
            let mut drawer = Drawer {
                tree: &self.tree,
                text: &mut *text,
                device: &gpu.device,
            };
            let mut record = |commands: &mut Commands, target: &Texture| {
                let canvas = make(&mut drawer);
                gpu.renderer.draw(commands, target, Some(clear), &canvas)
            };
            let frame = Frame {
                with_window,
                finished,
                record: &mut record,
            };
            let shown = shared.platform.draw(surface, &gpu.device, frame);
            shown.unwrap_or_else(|e| {
                eprintln!("[lorius] draw: {e}");
                true
            })
        };
        if self.stale {
            let clear = ground(self.tree.metrics.appearance);
            let shown = put(self.id, with_window, clear, &|drawer| drawer.window(scale));
            self.stale = !shown;
        }
        for (&popover, overlay) in &mut self.overlays {
            if !overlay.stale {
                continue;
            }
            let from = Point {
                x: overlay.frame.x,
                y: overlay.frame.y,
            };
            let clear = if overlay.dialog {
                ground(self.tree.metrics.appearance)
            } else {
                Color::TRANSPARENT
            };
            let shown = put(overlay.id, false, clear, &|drawer| {
                drawer.popover(popover, from, scale)
            });
            overlay.stale = !shown;
        }
    }

    /// The window as it shows with what is over it, off screen: the width and height in pixels
    /// and the pixels as BGRA, premultiplied.
    #[cfg(feature = "automation")]
    pub(crate) fn picture(&self, drawing: &mut Drawing) -> Result<(u32, u32, Vec<u8>)> {
        let (gpu, text) = drawing.open()?;
        let finished = text.begin_frame();
        let scale = self.tree.metrics.scale;
        let lorius_gfx::Size { width, height } = self.tree.metrics.size;
        let popovers = self.tree.popovers();
        let (mut left, mut top, mut right, mut bottom) = (0.0f32, 0.0f32, width, height);
        for &popover in &popovers {
            let frame = self.tree.node(popover).frame;
            left = left.min(frame.x);
            top = top.min(frame.y);
            right = right.max(frame.x + frame.width);
            bottom = bottom.max(frame.y + frame.height);
        }
        let pixels = |length: f32| (length * scale).round().max(1.0) as u32;
        let (wide, high) = (pixels(right - left), pixels(bottom - top));
        let target = gpu
            .device
            .texture(wide, high, lorius_gfx::TextureFormat::Target)?;
        let origin = Point { x: -left, y: -top };
        let ground = ground(self.tree.metrics.appearance);
        let fill = |canvas: &mut Canvas, rect: Rect, color: Color| {
            let rect = Rect {
                x: rect.x - left,
                y: rect.y - top,
                ..rect
            };
            let shape = lorius_gfx::Shape {
                fill: color.into(),
                ..Default::default()
            };
            canvas.shape(rect, &shape);
        };
        let mut drawer = Drawer {
            tree: &self.tree,
            text,
            device: &gpu.device,
        };
        let mut canvas = Canvas::new(scale);
        let content = Rect::new(0.0, 0.0, width, height);
        fill(&mut canvas, content, ground);
        if let Some(root) = self.tree.root {
            drawer.draw(&mut canvas, root, origin);
        }
        for popover in popovers {
            if self.tree.modal() == Some(popover)
                && let Some(scrim) = self.tree.scrim()
            {
                fill(&mut canvas, content, scrim);
            }
            if self.tree.is_dialog(popover) {
                fill(&mut canvas, self.tree.node(popover).frame, ground);
            }
            drawer.draw(&mut canvas, popover, origin);
        }
        let mut commands = gpu.device.commands()?;
        let clear = Some(Color::TRANSPARENT);
        gpu.renderer.draw(&mut commands, &target, clear, &canvas)?;
        commands.commit_and_wait()?;
        finished();
        Ok((wide, high, target.read()))
    }

    /// Opens an overlay for each popover that has none, moves those whose popover moved, and
    /// closes those whose popover is gone.
    fn sync_overlays(&mut self, platform: &dyn Platform) {
        let mut before = std::mem::take(&mut self.overlays);
        for popover in self.tree.popovers() {
            let node = self.tree.node(popover);
            let NodeKind::Popover(PopoverNode { form, .. }) = &node.kind else {
                continue;
            };
            let (panel, margin) = match form {
                Form::Popover { .. } => (Panel::Popover, PANEL_MARGIN),
                Form::Dialog {
                    title, closable, ..
                } => {
                    let panel = Panel::Dialog {
                        title: title.clone(),
                        closable: *closable,
                    };
                    (panel, 0.0)
                }
            };
            let frame = Rect::new(
                node.frame.x - margin,
                node.frame.y - margin,
                node.frame.width + 2.0 * margin,
                node.frame.height + 2.0 * margin,
            );
            let dialog = self.tree.is_dialog(popover);
            // A node made anew may have the index of one that is gone.
            let kept = before.remove(&popover).filter(|overlay| {
                let same = overlay.dialog == dialog;
                if !same {
                    platform.close_window(overlay.id);
                }
                same
            });
            let overlay = match kept {
                Some(mut overlay) => {
                    if overlay.frame != frame {
                        platform.set_panel_frame(self.id, overlay.id, frame);
                        overlay.frame = frame;
                    }
                    overlay
                }
                None => Overlay {
                    id: platform.open_panel(self.id, frame, panel),
                    frame,
                    dialog,
                    stale: true,
                },
            };
            self.overlays.insert(popover, overlay);
        }
        for overlay in before.into_values() {
            platform.close_window(overlay.id);
        }
    }

    /// Tells the system what the field with the focus holds, when that changed, for where the
    /// keyboard goes.
    fn sync_text(&mut self, platform: &dyn Platform) {
        let surface = self.key_surface();
        let state = self.tree.text_state().map(|mut state| {
            let origin = self.in_window(surface, Point::default());
            state.caret.x -= origin.x;
            state.caret.y -= origin.y;
            state
        });
        let next = (surface, state);
        if next != self.text_state {
            if self.text_state.0 != surface {
                platform.set_text_state(self.text_state.0, None);
            }
            platform.set_text_state(surface, next.1.clone());
            self.text_state = next;
        }
    }

    /// `point` of `surface`, in the window's coordinates.
    fn in_window(&self, surface: WindowId, point: Point) -> Point {
        let overlay = self.overlays.values().find(|overlay| overlay.id == surface);
        overlay.map_or(point, |overlay| Point {
            x: point.x + overlay.frame.x,
            y: point.y + overlay.frame.y,
        })
    }

    /// Which of the window and its overlays takes the pointer at `at` of the window, and where
    /// in it that is.
    #[cfg(feature = "automation")]
    pub(crate) fn surface_at(&self, at: Point) -> (WindowId, Point) {
        let taker = self.tree.pointer_root(at);
        match taker.and_then(|index| self.overlays.get(&index)) {
            Some(overlay) => {
                let at = Point {
                    x: at.x - overlay.frame.x,
                    y: at.y - overlay.frame.y,
                };
                (overlay.id, at)
            }
            None => (self.id, at),
        }
    }

    /// Where the keyboard goes: the topmost dialog, else the window itself.
    pub(crate) fn key_surface(&self) -> WindowId {
        let modal = self.tree.modal();
        let overlay = modal.and_then(|modal| self.overlays.get(&modal));
        overlay.map_or(self.id, |overlay| overlay.id)
    }

    /// Whether events from `surface` reach the tree: not those from under the topmost dialog.
    fn takes_input(&self, surface: WindowId) -> bool {
        self.tree.modal().is_none()
            || self.tree.active_popovers().iter().any(|popover| {
                let overlay = self.overlays.get(popover);
                overlay.is_some_and(|overlay| overlay.id == surface)
            })
    }

    /// Takes where the user dragged a dialog to.
    fn overlay_moved(&mut self, surface: WindowId, platform: &dyn Platform) {
        let moved = self
            .overlays
            .iter_mut()
            .find(|(_, overlay)| overlay.id == surface && overlay.dialog);
        let Some((&popover, overlay)) = moved else {
            return;
        };
        let Some(now) = platform.panel_frame(self.id, surface) else {
            return;
        };
        let by = Point {
            x: now.x - overlay.frame.x,
            y: now.y - overlay.frame.y,
        };
        // The system keeps windows on whole pixels.
        if by.x.abs() < 0.5 && by.y.abs() < 0.5 {
            return;
        }
        overlay.frame.x = now.x;
        overlay.frame.y = now.y;
        self.tree.move_dialog(popover, by);
    }
}
