/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

//! A window: hands events to its tree, and once per refresh of the display runs views, layout
//! and drawing where something changed.

use std::collections::BTreeMap;
use std::rc::Rc;
use std::time::Duration;

#[cfg(feature = "automation")]
use lorius_gfx::LayerStyle;
use lorius_gfx::gpu::Commands;
use lorius_gfx::{Canvas, Color, Device, Point, Rect, Renderer, Result, Texture};

use crate::behavior::menu::MenuItem;
use crate::core::app::{NewWindow, Token};
use crate::core::carry::{DropEffect, away};
use crate::core::component::{EventCx, Held};
use crate::core::cursor::Cursor;
use crate::core::events::{Click, CloseRequest, Drag, DragPhase};
use crate::core::flyout::{Opens, Resting};
use crate::core::geometry::RectExt;
use crate::core::gesture::TAP_REACH;
use crate::core::gestures::Gestures;
use crate::core::keymap::Keymap;
use crate::core::language::language;
use crate::core::popover::{Form, PopoverNode};
use crate::core::recognizer::KeyPriority;
use crate::core::redraw::Redraw;
use crate::core::style::Condition;
use crate::core::touch::{Finger, Glide};
use crate::core::tree::{NodeKind, Tree};
use crate::image::Surroundings;
use crate::image::store::Images;
use crate::platform::{
    Button, Frame, Key, KeyEvent, MenuEntry, Metrics, Panel, PanelPose, Platform, Pointer,
    PointerButton, SystemAction, TextEvent, TextState, WindowEvent, WindowId,
};
use crate::render::{Drawer, Kept, Picture, Shows, ground, title_bar_color};
use crate::text::TextSystem;

/// Around what is in a popover, for the shadow it draws. A dialog has the system's.
const PANEL_MARGIN: f32 = 32.0;
const SPARE_KEPT: Duration = Duration::from_secs(1);
/// How far the pointer goes, in points, before it drags and no longer clicks.
pub(crate) const DRAG_REACH: f32 = 3.0;

pub(crate) struct Gpu {
    pub(crate) device: Device,
    pub(crate) renderer: Renderer,
}

pub(crate) struct Drawing {
    gpu: Option<Gpu>,
    pub(crate) text: TextSystem,
    pub(crate) images: Images,
    /// How many times the GPU was lost.
    losses: u64,
    /// For pictures to be made in.
    spare: Option<Kept>,
    /// When it was last of use.
    spare_used: Duration,
}

impl Drawing {
    /// Lets go of the room to make pictures in once no window needed it for a while.
    fn rest(&mut self, now: Duration) {
        if now.saturating_sub(self.spare_used) >= SPARE_KEPT {
            self.spare = None;
        }
    }

    #[cfg(all(test, feature = "automation"))]
    pub(crate) fn has_spare(&self) -> bool {
        self.spare.is_some()
    }

    pub(crate) fn new() -> Self {
        Self {
            gpu: None,
            text: TextSystem::new(),
            images: Images::default(),
            losses: 0,
            spare: None,
            spare_used: Duration::ZERO,
        }
    }

    /// Lets go of a GPU that was lost, and tells how many times that happened: what windows
    /// show was lost with it.
    fn losses(&mut self) -> u64 {
        if let Some(Err(e)) = self.gpu.as_ref().map(|gpu| gpu.device.check()) {
            eprintln!("[lorius] {e}; drawing anew");
            self.gpu = None;
            self.text.forget_device();
            self.images.forget_device();
            self.losses += 1;
        }
        self.losses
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
    pub(crate) keymap: &'a Rc<Keymap>,
    pub(crate) platform: &'a dyn Platform,
}

/// The system's window a popover is drawn in.
pub(super) struct Overlay {
    pub(super) id: WindowId,
    /// In the window's coordinates, with the margin.
    frame: Rect,
    pose: PanelPose,
    /// Of its popover.
    serial: u64,
    dialog: bool,
    title: Option<String>,
    /// Its popover is only a picture any more.
    retired: bool,
    stale: bool,
    picture: Picture,
}

/// A button or finger that is down on a node.
pub(super) struct Press {
    pub(super) node: usize,
    /// As it went down.
    down: PointerButton,
    /// It may still become a tap or a drag, or end for what else a finger does.
    undecided: bool,
    /// It went so far that letting go is no click on what is dragged.
    moved: bool,
    held: Option<Held>,
}

impl Press {
    fn follow(&mut self, to: Point) {
        let reach = if self.down.pointer.is_touch() {
            TAP_REACH
        } else {
            DRAG_REACH
        };
        self.moved |= away(self.down.pointer.position, to) >= reach;
    }
}

pub(crate) struct Window {
    pub(crate) id: WindowId,
    /// The title it was opened with, which a view may have replaced.
    given: String,
    pub(crate) title: String,
    pub(crate) tree: Tree,
    /// By popover.
    pub(super) overlays: BTreeMap<usize, Overlay>,
    /// What shows is not what the tree says.
    stale: bool,
    picture: Picture,
    /// How many times the GPU had been lost when it was last looked at.
    losses: u64,
    pub(super) pointer: Option<Point>,
    hovered: Option<usize>,
    /// The nodes in [`Condition::HOVER_WITHIN`].
    hovered_within: Vec<usize>,
    pub(super) resting: Resting,
    pub(super) pressed: Option<Press>,
    pub(super) finger: Option<Finger>,
    pub(super) glide: Option<Glide>,
    pub(super) gestures: Gestures,
    /// What the system was last told of the field with the focus, and for which of the window
    /// and its overlays.
    text_state: (WindowId, Option<TextState>),
    /// Which of the window and its overlays had the keyboard last.
    keyed: WindowId,
    /// Those that the system was told take no input.
    blocked: Vec<WindowId>,
    /// Which of the window and its overlays the pointer was on last.
    pub(super) pointed: WindowId,
    /// The innermost node under the pointer, or where it was as a button went down.
    over: Option<usize>,
    /// The shape the system was last told, and for which of the window and its overlays.
    pub(crate) cursor: (WindowId, Cursor),
    caret_shown: bool,
    /// What the system was last told to show in the menu bar outside of the window, and the
    /// items its entries stand for.
    pub(super) system_menus: Vec<MenuEntry>,
    pub(super) system_items: Vec<MenuItem>,
    /// One of those menus is open.
    menus_held: bool,
}

impl Window {
    pub(crate) fn open(
        platform: &dyn Platform,
        window: NewWindow,
        images: Images,
        token: Token,
    ) -> Self {
        let NewWindow {
            mut options,
            component,
            key,
            ..
        } = window;
        token.set(true);
        let mut tree = Tree::new();
        tree.images = images;
        tree.token = token;
        tree.now = platform.now();
        tree.clipboard = Some(platform.clipboard());
        tree.dialog_title_bar = platform.dialog_title_bar();
        tree.app_name = platform.app_name().into();
        let known = [
            SystemAction::About,
            SystemAction::Hide,
            SystemAction::HideOthers,
            SystemAction::ShowAll,
            SystemAction::BringAllToFront,
            SystemAction::Minimize,
            SystemAction::Zoom,
            SystemAction::ToggleFullScreen,
        ];
        let sizes = [SystemAction::Zoom, SystemAction::ToggleFullScreen];
        tree.performs = known
            .into_iter()
            .filter(|action| platform.performs(*action))
            .filter(|action| options.resizable || !sizes.contains(action))
            .collect();
        tree.window.size.set(options.size);
        tree.show(component, key);
        let given = options.title.clone();
        if let Some(title) = tree.title.take() {
            options.title = title;
        }
        let id = platform.open_window(&options);
        Self {
            id,
            given,
            title: options.title,
            tree,
            overlays: BTreeMap::new(),
            stale: true,
            picture: Picture::new(),
            losses: 0,
            pointer: None,
            hovered: None,
            hovered_within: Vec::new(),
            resting: Resting::default(),
            pressed: None,
            finger: None,
            glide: None,
            gestures: Gestures::default(),
            text_state: (id, None),
            keyed: id,
            blocked: Vec::new(),
            pointed: id,
            over: None,
            cursor: (id, Cursor::Arrow),
            caret_shown: false,
            system_menus: Vec::new(),
            system_items: Vec::new(),
            menus_held: false,
        }
    }

    /// Shows the title and the component of `window` from now on.
    pub(crate) fn show(&mut self, window: NewWindow) {
        self.tree.show(window.component, window.key);
        let title = window.options.title;
        if self.tree.title.is_none() && title != self.given {
            self.tree.title = Some(title.clone());
        }
        self.given = title;
    }

    /// Brings the window or `dialog` to the front with the keyboard, which a dialog that blocks
    /// it keeps. Returns false when a handler asked to close the window.
    pub(crate) fn activate(&mut self, dialog: Option<usize>, platform: &dyn Platform) -> bool {
        self.tree.now = platform.now();
        let mut open = true;
        match dialog {
            Some(dialog) if !self.tree.active_popovers().contains(&dialog) => {
                for dialog in self.tree.raise_blocked(dialog) {
                    if let Some(overlay) = self.overlay_of(dialog) {
                        platform.raise_panel(overlay.id);
                    }
                }
            }
            None if self.tree.modal().is_some() => {}
            _ if self.tree.key_dialog() == dialog => {}
            _ => open = self.turn_to(dialog),
        }
        self.sync_key(platform);
        platform.activate_window(self.key_surface());
        open
    }

    pub(crate) fn owns(&self, surface: WindowId) -> bool {
        self.overlays.values().any(|overlay| overlay.id == surface)
    }

    /// Has the system show the file pickers there are to be, and no others.
    pub(crate) fn sync_pickers(&mut self, platform: &dyn Platform) {
        let (overlays, id) = (&self.overlays, self.id);
        let changes = self
            .tree
            .picker_changes(|dialog| overlays.contains_key(&dialog));
        for picker in changes.closed {
            platform.close_picker(picker);
        }
        for (picker, dialog, spec) in changes.opened {
            let over = dialog.and_then(|dialog| self.overlay_of(dialog));
            platform.open_picker(picker, over.map_or(id, |over| over.id), &spec.options);
        }
    }

    pub(crate) fn close(self, platform: &dyn Platform) {
        let closed = self.tree.closed_pickers.iter().copied();
        for picker in self.tree.shown_pickers().chain(closed) {
            platform.close_picker(picker);
        }
        for &surface in &self.blocked {
            platform.set_blocked(surface, false);
        }
        if self.keyed != self.id && platform.is_key(self.keyed) {
            platform.set_key(self.id);
        }
        for overlay in self.overlays.values() {
            platform.close_window(overlay.id);
        }
        platform.close_window(self.id);
    }

    /// Asks the window's popovers to go away. Returns false when a handler asked to close the
    /// window.
    pub(crate) fn dismiss_popovers(&mut self) -> bool {
        self.tree.keyboard_last = false;
        self.hide_hint();
        self.tree.dismiss_menus()
    }

    /// Takes an event of the window or, from `surface`, of one of its overlays. Returns false
    /// once the window should close.
    pub(crate) fn event(
        &mut self,
        surface: WindowId,
        event: WindowEvent,
        shared: &mut Shared,
    ) -> bool {
        let points = matches!(
            event,
            WindowEvent::PointerMoved(_)
                | WindowEvent::PointerLeft
                | WindowEvent::PointerDown(_)
                | WindowEvent::PointerUp(_)
                | WindowEvent::PointerCancelled(_)
        );
        if points && !matches!(event, WindowEvent::PointerLeft) {
            self.pointed = surface;
        }
        if !Rc::ptr_eq(&self.tree.keymap, shared.keymap) {
            self.tree.keymap = Rc::clone(shared.keymap);
            self.tree.menus_dirty = true;
        }
        let open = self.take(surface, event, shared) && self.follow_gestures(shared.platform);
        if points {
            self.lend(shared);
            self.sync_cursor(shared.platform);
        }
        for action in self.tree.requests.system.take() {
            shared.platform.perform(self.id, action);
        }
        if open {
            self.sync_key(shared.platform);
        }
        open
    }

    fn take(&mut self, surface: WindowId, event: WindowEvent, shared: &mut Shared) -> bool {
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
            WindowEvent::Redraw => {
                self.tree.touched = true;
                return true;
            }
            WindowEvent::CloseRequested if !own => {
                let popover = self.overlays.iter().find(|(_, o)| o.id == surface);
                return match popover {
                    Some((&popover, overlay)) if !overlay.retired && self.takes_input(surface) => {
                        self.tree.dismiss(popover)
                    }
                    _ => true,
                };
            }
            WindowEvent::BecameKey => return self.became_key(surface, shared.platform),
            WindowEvent::MenuOpening => {
                let open = self.dismiss_popovers();
                self.sync_menus(shared.platform);
                return open;
            }
            WindowEvent::MenusHeld(held) => {
                self.menus_held = held;
                self.tree.menus_dirty = true;
                return true;
            }
            WindowEvent::MenuChosen(id) => {
                let item = self.system_items.get(id).cloned();
                return item.is_none_or(|item| self.choose(&item, shared.platform));
            }
            #[cfg(feature = "automation")]
            WindowEvent::MenuPicked { bar, at } => {
                let item = self.tree.item_in_menus(bar, &at);
                return item.is_none_or(|item| self.choose(&item, shared.platform));
            }
            WindowEvent::AltHeld(held) => {
                self.tree.alt_held = held;
                self.tree.paint_dirty = true;
                return true;
            }
            WindowEvent::ModifiersChanged(modifiers) => {
                self.modifiers_changed(modifiers);
                return true;
            }
            WindowEvent::KeyUp(key) => {
                self.key_up(&key);
                return true;
            }
            WindowEvent::DragLeft => {
                self.tree.drop_nowhere();
                return true;
            }
            WindowEvent::DragEnded(effect) => return self.drag_ended(effect),
            _ => {}
        }
        if !self.takes_input(surface) {
            if let WindowEvent::DragOver(dragged) | WindowEvent::Dropped(dragged) = &event {
                self.tree.drop_nowhere();
                dragged.effect.set(DropEffect::Refuse);
            }
            if let WindowEvent::PointerMoved(_) | WindowEvent::PointerLeft = event {
                self.pointer = None;
                self.hover();
            }
            if let WindowEvent::PointerUp(PointerButton { pointer, .. })
            | WindowEvent::PointerCancelled(pointer) = event
            {
                self.finger = None;
                self.tree.drop_nowhere();
                self.tree.release_bar(&pointer);
                if self.gesture_has(&pointer) {
                    self.cancel_gesture();
                }
            }
            if let WindowEvent::PointerDown(down) = event
                && down.button == Button::Primary
                && down.count == 1
                && self.drags_blocked(surface, down.pointer.position)
            {
                shared.platform.drag_window(surface);
            }
            return true;
        }
        let at = |point| self.in_window(surface, point);
        let pointed = |pointer: Pointer| Pointer {
            position: at(pointer.position),
            ..pointer
        };
        let button = |button: PointerButton| PointerButton {
            pointer: pointed(button.pointer),
            ..button
        };
        match event {
            WindowEvent::CloseRequested => !self.tree.may_close(CloseRequest::Window, None),
            WindowEvent::PointerMoved(pointer) => {
                let pointer = pointed(pointer);
                self.pointer_moved(pointer, shared.platform)
            }
            WindowEvent::Gesture(gesture) => self.platform_gesture(gesture, shared.platform),
            WindowEvent::PointerCancelled(pointer) => {
                let pointer = pointed(pointer);
                self.pointer_cancelled(pointer)
            }
            WindowEvent::DragOver(dragged) => {
                self.dragged_over(&dragged, at(dragged.position));
                true
            }
            WindowEvent::Dropped(dragged) => {
                self.dragged_over(&dragged, at(dragged.position));
                self.let_go()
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
                self.pointer_up(up, shared.platform)
            }
            WindowEvent::KeyDown(key) => {
                let (handled, open) = self.key_down(&key, shared);
                if !handled && self.tree.focused_field().is_some() {
                    shared.platform.interpret_key(self.key_surface(), &key);
                } else if !handled {
                    self.gesture_key(&key, KeyPriority::AfterShortcuts);
                }
                open
            }
            WindowEvent::KeyOffered(key, taken) => {
                self.key_was_offered(None);
                let (handled, open) = self.key_down(&key, shared);
                taken.set(handled);
                if !handled {
                    self.key_was_offered(Some(key));
                }
                open
            }
            WindowEvent::AltTapped => {
                self.hide_hint();
                self.with_bar(shared.platform, |tree, _| {
                    tree.toggle_bar();
                })
            }
            WindowEvent::Text(text) => {
                if let TextEvent::Command(command) = &text
                    && command.needs_lines()
                    && self.tree.layout_dirty
                {
                    self.tree.lay_out(&mut shared.drawing.text);
                    // The rest of a frame has yet to follow it.
                    self.tree.layout_dirty = true;
                }
                let mut cx = self.tree.event_cx(None);
                self.tree.text_event(text, &mut cx);
                self.tree.follow(&mut cx);
                self.sync_text(shared.platform);
                !cx.close_window
            }
            WindowEvent::Scroll {
                position,
                delta,
                precise,
                momentum,
            } => {
                let position = at(position);
                self.pointer = Some(position);
                self.hide_hint();
                self.glide = None;
                if self.tree.popover_away_from(position).is_none() {
                    self.turn_wheel(position, delta, precise, momentum);
                }
                true
            }
            WindowEvent::Pinch {
                position,
                phase,
                scale,
            } => {
                let position = at(position);
                self.pointer = Some(position);
                self.hide_hint();
                if phase != DragPhase::Start || self.tree.popover_away_from(position).is_none() {
                    self.pinch(position, phase, scale);
                }
                true
            }
            WindowEvent::Changed(_)
            | WindowEvent::Frame
            | WindowEvent::Redraw
            | WindowEvent::Moved
            | WindowEvent::BecameKey
            | WindowEvent::MenuOpening
            | WindowEvent::MenusHeld(_)
            | WindowEvent::MenuChosen(_)
            | WindowEvent::AltHeld(_)
            | WindowEvent::ModifiersChanged(_)
            | WindowEvent::KeyUp(_)
            | WindowEvent::DragLeft
            | WindowEvent::DragEnded(_) => true,
            #[cfg(feature = "automation")]
            WindowEvent::MenuPicked { .. } => true,
        }
    }

    fn change(&mut self, metrics: Metrics, shared: &mut Shared) -> bool {
        if metrics == self.tree.metrics {
            return true;
        }
        self.tree.window.size.set(metrics.size);
        self.tree.window.scale.set(metrics.scale);
        self.tree.window.appearance.set(metrics.appearance);
        self.tree.window.reduced_motion.set(metrics.reduced_motion);
        self.tree.window.safe_area.set(metrics.safe_area);
        self.tree.window.controls.set(metrics.controls);
        let system = metrics.has_system_menu_bar;
        self.tree.window.has_system_menu_bar.set(system);
        self.tree.menus_dirty |= system != self.tree.metrics.has_system_menu_bar;
        // Such as an on-screen keyboard, which came for the field.
        if metrics.safe_area.hidden.bottom > self.tree.metrics.safe_area.hidden.bottom {
            self.tree.reveal = self.tree.focused_field().or(self.tree.reveal);
        }
        self.tree.metrics = metrics;
        self.tree.surround(Surroundings {
            scale: metrics.scale,
            appearance: metrics.appearance,
            language: language(),
        });
        self.tree.settle_looks();
        self.tree.layout_dirty = true;
        self.frame(true, shared)
    }

    pub(super) fn hover(&mut self) {
        let path = self.path_under_pointer();
        self.hover_on(&path);
    }

    /// The nodes the pointer is on, up to the scroller whose bar it is on.
    fn path_under_pointer(&mut self) -> Vec<usize> {
        let path = self.pointer.map(|p| self.tree.path_at(p));
        let mut path = path.unwrap_or_default();
        let free = !self.is_pressing() && self.tree.carried.is_none();
        let reached = self.tree.point_at_bars(self.pointer, &path, free);
        path.truncate(reached);
        path
    }

    fn hover_on(&mut self, path: &[usize]) {
        let path = if self.tree.carried.is_some() {
            &[]
        } else {
            path
        };
        if !self.is_pressing() {
            self.over = path.last().copied();
        }
        self.rest_on(path);
        let hit = self.tree.hit_on(path);
        let around = path.iter().position(|&i| Some(i) == hit);
        let within = around.map_or(&[][..], |at| &path[..=at]);
        for &old in self.hovered_within.iter().filter(|i| !within.contains(i)) {
            self.tree.set_condition(old, Condition::HOVER_WITHIN, false);
        }
        for &index in within {
            self.tree
                .set_condition(index, Condition::HOVER_WITHIN, true);
        }
        self.hovered_within = within.to_vec();
        if hit != self.hovered {
            if let Some(old) = self.hovered {
                self.tree.set_condition(old, Condition::HOVERED, false);
            }
            if let Some(new) = hit {
                self.tree.set_condition(new, Condition::HOVERED, true);
            }
            self.hovered = hit;
        }
        self.hover_gestures(path);
    }

    /// Whether anything is pressed, for a recognizer or not.
    pub(super) fn is_pressing(&self) -> bool {
        self.pressed.is_some() || self.in_gesture()
    }

    /// Hands the pointer to the drag handler of the node pressed; `None` when it has none.
    fn drag(&mut self, press: &mut Press, phase: DragPhase, at: Point) -> Option<EventCx> {
        if press.down.button != Button::Primary {
            return None;
        }
        let node = self.tree.node(press.node);
        let handler = node.on.on_drag.clone()?;
        let frame = node.frame;
        let at = self.tree.point_at(press.node, at);
        let drag = Drag {
            phase,
            pointer: press.down.pointer.kind,
            position: Point {
                x: at.x - frame.x,
                y: at.y - frame.y,
            },
            size: frame.size(),
            modifiers: press.down.modifiers,
        };
        let mut cx = self.tree.event_cx(Some(press.node));
        cx.held = press.held;
        handler(&drag, &mut cx);
        press.held = cx.held;
        self.tree.follow(&mut cx);
        self.tree.apply_focus_request(true);
        Some(cx)
    }

    /// Goes on with the press as its drag handler asked in `told`. Returns false when that was
    /// to close the window.
    fn keep(&mut self, press: Press, told: Option<EventCx>) -> bool {
        if told.as_ref().is_some_and(|cx| cx.end_drag) {
            self.tree
                .set_condition(press.node, Condition::PRESSED, false);
        } else {
            self.pressed = Some(press);
        }
        !told.is_some_and(|cx| cx.close_window)
    }

    /// Hovers what is under the pointer, or nothing for a finger. Returns false when that asked
    /// to close the window.
    fn point(&mut self, pointer: Pointer) -> bool {
        self.pointer = (!pointer.is_touch()).then_some(pointer.position);
        let path = self.path_under_pointer();
        self.hover_on(&path);
        let mut cx = self.tree.event_cx(None);
        if !self.is_pressing() && !self.tree.is_on_bar() {
            self.tree.focus_follows(&path);
            self.tree.bar_follows(&path, &mut cx);
            self.tree.follow(&mut cx);
        }
        !cx.close_window
    }

    /// Remembers whether a finger gives the input, which selected text shows.
    fn touched(&mut self, touch: bool) {
        self.tree.paint_dirty |= std::mem::replace(&mut self.tree.touch_last, touch) != touch;
    }

    pub(super) fn pointer_moved(&mut self, pointer: Pointer, platform: &dyn Platform) -> bool {
        if !self.point(pointer) {
            return false;
        }
        if self.gesture_has(&pointer) {
            self.gesture_moved(pointer);
            if pointer.is_touch() {
                // It may still turn out to scroll, or to be held.
                self.finger_moved(pointer, platform);
            }
            return true;
        }
        if !pointer.is_touch() {
            self.gesture_hovered(pointer);
        }
        if self.tree.drag_bar(pointer)
            || pointer.is_touch() && self.finger_moved(pointer, platform)
            || self.carry(pointer)
        {
            return true;
        }
        let at = pointer.position;
        let Some(mut press) = self.pressed.take_if(|p| p.down.pointer.is(&pointer)) else {
            return true;
        };
        if !self.tree.is_live(press.node) {
            return true;
        }
        if let Some(giver) = self.picks_up(press.node, &press.down, at) {
            self.tree
                .set_condition(press.node, Condition::PRESSED, false);
            self.pick_up(giver, press.down.pointer.position, pointer);
            return true;
        }
        press.follow(at);
        if press.undecided {
            press.undecided = false;
            press.moved = true;
            let from = press.down.pointer.position;
            let started = self.drag(&mut press, DragPhase::Start, from);
            let ends = |cx: &EventCx| cx.close_window || cx.end_drag;
            if started.as_ref().is_some_and(ends) {
                return self.keep(press, started);
            }
        }
        if self.tree.holds_text(press.node) {
            if press.down.button == Button::Primary && !pointer.is_touch() {
                self.tree.drag_selection(press.node, at);
            }
            return self.keep(press, None);
        }
        let moved = self.drag(&mut press, DragPhase::Move, at);
        self.keep(press, moved)
    }

    fn pointer_down(
        &mut self,
        surface: WindowId,
        down: PointerButton,
        platform: &dyn Platform,
    ) -> bool {
        if !self.point(down.pointer) {
            return false;
        }
        let at = down.pointer.position;
        let touch = down.pointer.is_touch();
        if self.gesture_joined(&down) {
            return true;
        }
        if self.pressed.is_some()
            || self.finger.is_some()
            || self.tree.carried.is_some()
            || self.tree.holds_bar()
        {
            return true;
        }
        self.touched(touch);
        self.hide_hint();
        if down.button == Button::Primary
            && let Some(title) = self.tree.title_at(at)
            && (self.tree.bar.is_some() || self.tree.top().is_none())
        {
            self.glide = None;
            return self.with_bar(platform, |tree, cx| tree.press_title(title, cx));
        }
        if let Some(top) = self.tree.popover_away_from(at) {
            let open = self.dismiss_popovers();
            // The secondary button opens the menu of what is there at once, unless a view has
            // yet to take the last one away.
            let gone = !self.tree.is_live(top);
            if !open || !gone || down.button != Button::Secondary {
                return open;
            }
        }
        if touch && self.finger_down(surface, down, platform) {
            return true;
        }
        self.glide = None;
        if self.tree.is_on_bar() {
            if down.button == Button::Primary {
                self.tree.press_bar(down.pointer);
            }
            return true;
        }
        if self.gesture_begins(&down) {
            if self.finger_taps() {
                self.follow_finger(platform);
            }
            return true;
        }
        if down.button == Button::Secondary
            && let Some(node) = self.tree.secondary_at(at)
        {
            return self.secondary(node, &down, platform);
        }
        let hit = if touch {
            self.tree.touch_hit(at)
        } else {
            self.tree.focus_at(at);
            self.tree.hit(at)
        };
        let primary = down.button == Button::Primary;
        if primary && !touch {
            let top = self.tree.top();
            if !self.select(&self.tree.path_at(at), &down, false) {
                return false;
            }
            if self.tree.top() != top {
                return true;
            }
        }
        if primary && !(touch && hit.is_some()) && self.tree.drags_window(at) {
            self.finger = None;
            if down.count == 2 && surface == self.id {
                platform.title_bar_double_click(surface);
            } else {
                platform.drag_window(surface);
            }
            return true;
        }
        if primary && !touch {
            if let Some(node) = self.tree.text_press(at, down.count, down.modifiers.shift) {
                self.pressed = Some(Press {
                    node,
                    down,
                    undecided: false,
                    moved: false,
                    held: None,
                });
                return true;
            }
            self.tree.text_leave(at);
        }
        let Some(node) = hit else {
            if touch {
                self.follow_finger(platform);
            }
            return true;
        };
        self.tree.set_condition(node, Condition::PRESSED, true);
        let on = &self.tree.node(node).on;
        let mut press = Press {
            node,
            down,
            undecided: touch && (on.on_drag.is_none() || on.drag_along.is_some()),
            moved: false,
            held: None,
        };
        if press.undecided {
            let open = self.keep(press, None);
            self.follow_finger(platform);
            return open;
        }
        if touch {
            self.finger_presses();
            self.tree.focus_pressed(node);
        }
        if primary && self.tree.is_field(node) {
            let extend = down.modifiers.shift;
            self.tree.field_press(node, at, down.count, extend);
            self.sync_text(platform);
            return self.keep(press, None);
        }
        let started = self.drag(&mut press, DragPhase::Start, at);
        self.keep(press, started) && (touch || self.went_down(node, &down, platform))
    }

    /// Tells node `index` that `by` went down on it. Returns false when a handler asked to close
    /// the window.
    pub(super) fn went_down(
        &mut self,
        index: usize,
        by: &PointerButton,
        platform: &dyn Platform,
    ) -> bool {
        match self.tree.node(index).on.on_down.clone() {
            Some(handler) if by.button == Button::Primary => {
                self.click(index, &*handler, by, platform)
            }
            _ => true,
        }
    }

    fn pointer_up(&mut self, up: PointerButton, platform: &dyn Platform) -> bool {
        let at = up.pointer.position;
        let touch = up.pointer.is_touch();
        if !touch {
            self.pointer = Some(at);
        }
        if up.button == Button::Primary && self.tree.release_bar(&up.pointer) {
            self.hover();
            return true;
        }
        let carried = self.tree.carried.as_ref();
        if up.button == Button::Primary && carried.is_some_and(|c| c.is_by(&up.pointer)) {
            self.carry(up.pointer);
            return if touch {
                self.finger_lets_go(platform)
            } else {
                self.let_go()
            };
        }
        let tap = touch && self.finger_taps();
        if tap {
            self.tree.text_leave(at);
        }
        if self.gesture_has(&up.pointer) {
            self.gesture_lifted(&up);
            if touch {
                self.finger_up(up.pointer, platform);
            }
            return !tap || self.select(&self.tree.path_at(at), &up, false);
        }
        if touch && self.finger_up(up.pointer, platform) {
            return true;
        }
        let Some(mut press) = self
            .pressed
            .take_if(|p| p.down.button == up.button && p.down.pointer.is(&up.pointer))
        else {
            return !tap || self.select(&self.tree.path_at(at), &up, false);
        };
        let node = press.node;
        if !self.tree.is_live(node) {
            return true;
        }
        self.tree.set_condition(node, Condition::PRESSED, false);
        if press.undecided {
            self.tree.focus_pressed(node);
            if self.tree.is_field(node) {
                self.tree.field_press(node, at, up.count, false);
                self.sync_text(platform);
                platform.show_keyboard(self.key_surface());
                return true;
            }
            let from = press.down.pointer.position;
            let started = self.drag(&mut press, DragPhase::Start, from);
            if let Some(cx) = started.filter(|cx| cx.close_window || cx.end_drag) {
                return !cx.close_window;
            }
        }
        press.down.modifiers = up.modifiers;
        press.follow(at);
        if let Some(cx) = self.drag(&mut press, DragPhase::End, at) {
            let clicks = !press.moved
                && !cx.end_drag
                && self.tree.is_live(node)
                && self.tree.node(node).on.on_click.is_some();
            if cx.close_window || !clicks {
                return !cx.close_window;
            }
        }
        let on_it = if touch {
            self.tree.touch_reaches(node, at)
        } else {
            self.tree.hit(at) == Some(node)
        };
        if !on_it {
            return true;
        }
        let primary = up.button == Button::Primary;
        if touch && primary && !self.select(&self.tree.path_to(node), &up, false) {
            return false;
        }
        if !self.tree.is_live(node) {
            return true;
        }
        if touch && !self.went_down(node, &up, platform) {
            return false;
        }
        let on = &self.tree.node(node).on;
        let opens = on.opens.as_ref().map(|(opens, _)| *opens);
        let opens_item = primary && up.count == 2 && self.tree.node(node).item.is_some();
        if let Some(handler) = on.on_click.clone()
            && !self.click(node, &*handler, &up, platform)
        {
            return false;
        }
        if opens_item && self.tree.is_live(node) {
            let mut cx = self.tree.event_cx(None);
            self.tree.open_item(&self.tree.path_to(node), &mut cx);
            self.tree.follow(&mut cx);
            self.tree.apply_focus_request(true);
            if cx.close_window {
                return false;
            }
        }
        match opens {
            Some(opens) if up.button == Button::Primary && self.tree.is_live(node) => {
                // What the pointer opened by resting there stays.
                self.tree.node(node).shown.is_some()
                    || self.show_flyout(node, opens.into(), opens == Opens::DropDown, platform)
            }
            _ => true,
        }
    }

    fn pointer_cancelled(&mut self, pointer: Pointer) -> bool {
        if pointer.is_touch() {
            self.finger = None;
        }
        if self.gesture_has(&pointer) {
            self.cancel_gesture();
            return true;
        }
        if self.tree.release_bar(&pointer) {
            return true;
        }
        let carried = self.tree.carried.as_ref();
        if carried.is_some_and(|carried| carried.is_by(&pointer)) {
            self.tree.drop_nowhere();
            return true;
        }
        let Some(mut press) = self.pressed.take_if(|p| p.down.pointer.is(&pointer)) else {
            return true;
        };
        if !self.tree.is_live(press.node) {
            return true;
        }
        self.tree
            .set_condition(press.node, Condition::PRESSED, false);
        if press.undecided {
            return true;
        }
        let told = self.drag(&mut press, DragPhase::Cancel, pointer.position);
        !told.is_some_and(|cx| cx.close_window)
    }

    /// Selects what a press on `path` is for. Returns false when a handler asked to close the
    /// window.
    pub(super) fn select(&mut self, path: &[usize], by: &PointerButton, secondary: bool) -> bool {
        let mut cx = self.tree.event_cx(None);
        let (at, modifiers) = (by.pointer.position, by.modifiers);
        self.tree
            .select_pressed(path, at, secondary, modifiers, &mut cx);
        self.tree.follow(&mut cx);
        self.tree.apply_focus_request(true);
        !cx.close_window
    }

    /// Runs `handler` of node `index`. Returns false when it asked to close the window.
    pub(super) fn click(
        &mut self,
        index: usize,
        handler: &dyn Fn(&Click, &mut EventCx),
        by: &PointerButton,
        platform: &dyn Platform,
    ) -> bool {
        let click = Click {
            pointer: by.pointer.kind,
            button: by.button,
            modifiers: by.modifiers,
            count: by.count,
            position: by.pointer.position,
        };
        let mut cx = self.tree.event_cx(Some(index));
        handler(&click, &mut cx);
        self.tree.follow(&mut cx);
        self.tree.exchange_clipboard(platform, &mut cx);
        self.tree.apply_focus_request(true);
        !cx.close_window
    }

    /// Returns whether something took the key, and false as the second when a handler asked to
    /// close the window.
    fn key_down(&mut self, key: &KeyEvent, shared: &mut Shared) -> (bool, bool) {
        self.touched(false);
        self.hide_hint();
        self.glide = None;
        if key.key == Key::Escape && self.tree.drop_nowhere() {
            self.hover();
            return (true, true);
        }
        if !self.is_offered_again(key) && self.gesture_key(key, KeyPriority::BeforeShortcuts) {
            return (true, true);
        }
        let mut cx = self.tree.event_cx(None);
        let handled = self.tree.key_down(key, &mut cx);
        self.tree.exchange_clipboard(shared.platform, &mut cx);
        self.sync_text(shared.platform);
        (handled, !cx.close_window)
    }

    /// Goes on selecting text that scrolls under the pointer.
    fn select_time(&mut self) {
        let Some((node, ..)) = self.tree.selecting else {
            return;
        };
        let by_finger = self.finger_selects() == Some(node);
        let pressed = self.pressed.as_ref().map(|press| press.node);
        if !self.tree.holds_text(node) || !(by_finger || pressed == Some(node)) {
            self.tree.selecting = None;
            return;
        }
        if let Some((node, at)) = self.tree.scroll_selecting() {
            if by_finger {
                self.tree.select_to(node, at);
            } else {
                self.tree.drag_selection(node, at);
            }
        }
    }

    /// Returns whether there was anything to lay out.
    fn lay_out(&mut self, shared: &mut Shared) -> bool {
        if !self.tree.layout_dirty && self.tree.requests.scroll.borrow().is_empty() {
            return false;
        }
        self.tree.screen = shared.platform.screen_area(self.id);
        self.tree.lay_out(&mut shared.drawing.text);
        // Items that layout built or let go of may have opened or closed dialogs.
        self.tree.check_focus();
        self.tree.aim();
        self.hover();
        true
    }

    /// Tells the app where scrollers are now. Returns false when a handler asked to close the
    /// window.
    fn tell_scrolled(&mut self, platform: &dyn Platform) -> bool {
        for (index, handler, position) in self.tree.take_scrolled() {
            let mut cx = self.tree.event_cx(Some(index));
            handler(&position, &mut cx);
            self.tree.follow(&mut cx);
            self.tree.exchange_clipboard(platform, &mut cx);
            if cx.close_window {
                return false;
            }
        }
        self.tree.rebuild_dirty();
        true
    }

    /// Brings what shows up to date. With `with_window`, it shows together with the window's
    /// own change.
    pub(crate) fn frame(&mut self, with_window: bool, shared: &mut Shared) -> bool {
        let platform = shared.platform;
        self.tree.drain_inboxes();
        self.tree.see_images();
        self.tree.run_intervals();
        self.tree.rebuild_dirty();
        if let Some(title) = self.tree.title.take()
            && title != self.title
        {
            platform.set_title(self.id, &title);
            self.title = title;
        }
        // Handles may name items a collection builds only in layout, below.
        self.tree.apply_focus_request(true);
        if !self.tree.apply_action_requests(true) {
            return false;
        }
        self.tree.follow_asked();
        self.pressed.take_if(|press| !self.tree.is_live(press.node));
        self.gesture_time();
        if !self.finger_time(platform) {
            return false;
        }
        self.carry_time();
        self.tree.bar_time();
        self.select_time();
        self.rest();
        // Another window or app took the keyboard: popovers go, as menus do.
        let holds_keys = self.tree.bar.is_some() || self.tree.top().is_some();
        if holds_keys && !self.has_key(platform) {
            if !self.dismiss_popovers() {
                return false;
            }
            self.tree.leave_bar();
            self.tree.rebuild_dirty();
        }
        self.tree.layout_dirty |= !self.tree.scrolling.is_empty();
        let mut laid_out = self.lay_out(shared);
        if !self.tell_scrolled(platform) {
            return false;
        }
        // Once only, as handlers may keep changing what they are told of.
        laid_out |= self.lay_out(shared);
        if self.tree.is_animated() {
            self.tree.animate();
            self.sync_overlays(platform);
        }
        if laid_out {
            self.sync_text(platform);
        }
        let paint_dirty = std::mem::take(&mut self.tree.paint_dirty);
        let touched = std::mem::take(&mut self.tree.touched);
        self.tree.apply_focus_request(false);
        if !self.tree.apply_action_requests(false) {
            return false;
        }
        if (self.tree.paint_dirty || self.tree.touched) && !self.tree.layout_dirty {
            // Else the new looks would show for a frame before they are moved to.
            self.tree.animate();
        }
        self.tree.paint_dirty |= paint_dirty;
        self.tree.touched |= touched;
        let field = self.tree.focused_field();
        let caret = field.is_some() && self.tree.caret_on();
        if std::mem::replace(&mut self.caret_shown, caret) != caret {
            match field {
                Some(field) => self.tree.redraw(field, Redraw::CHANGED),
                None => self.tree.paint_dirty = true,
            }
        }
        self.tree.fade_scrollbars();
        let losses = shared.drawing.losses();
        if std::mem::replace(&mut self.losses, losses) != losses {
            self.tree.forget_surfaces();
            self.tree.paint_dirty = true;
            self.forget_pictures();
        }
        if !self.tree.surfaces.is_empty()
            && let Ok((gpu, _)) = shared.drawing.open()
        {
            let until_shown = platform.until_shown(self.id);
            self.tree.ask_surfaces(&gpu.device, until_shown);
        }
        let all = std::mem::take(&mut self.tree.paint_dirty);
        if std::mem::take(&mut self.tree.touched) || all {
            self.sync_cursor(platform);
            self.stale = true;
            for overlay in self.overlays.values_mut() {
                overlay.stale = true;
            }
        }
        if self.tree.menus_dirty && !self.menus_held {
            self.sync_menus(platform);
        }
        if platform.has_screen() {
            self.draw(all, with_window, shared);
        }
        self.tree.drawn();
        true
    }

    fn forget_pictures(&mut self) {
        self.picture.forget();
        for overlay in self.overlays.values_mut() {
            overlay.picture.forget();
        }
    }

    /// Draws what is stale. Unless it is `all`, only what is to be drawn again changed.
    fn draw(&mut self, all: bool, with_window: bool, shared: &mut Shared) {
        let any = self.stale || self.overlays.values().any(|overlay| overlay.stale);
        if !any {
            shared.drawing.rest(self.tree.now);
            return;
        }
        if self.tree.metrics.scale <= 0.0 {
            self.forget_pictures();
            return;
        }
        let mut spare = shared.drawing.spare.take();
        let (gpu, text) = match shared.drawing.open() {
            Ok(opened) => opened,
            Err(e) => {
                eprintln!("[lorius] no GPU to draw with: {e}");
                self.stale = false;
                self.forget_pictures();
                return;
            }
        };
        let tree = &self.tree;
        let mut put = |surface, with_window, picture: &mut Picture, shows: Shows| {
            let (drawn, frames) = (text.begin_frame(), tree.surface_frames());
            let finished: Box<dyn FnOnce() + Send> = Box::new(move || {
                drop(frames);
                drawn();
            });
            tree.images.begin_frame();
            let mut drawer = Drawer {
                tree,
                text: &mut *text,
                device: &gpu.device,
            };
            let over = |canvas: &mut Canvas| {
                let ink = title_bar_color(tree);
                shared.platform.draw_over(surface, &gpu.device, canvas, ink);
            };
            picture.update(&mut drawer, &shows, &over, all, &mut spare);
            if !picture.is_new() {
                finished();
                return true;
            }
            let mut record = |commands: &mut Commands, target: &Texture, held: u64| {
                picture.draw(&gpu.renderer, commands, target, held)
            };
            let frame = Frame {
                with_window,
                finished,
                number: picture.number(),
                changed: picture.changed(),
                record: &mut record,
            };
            match shared.platform.draw(surface, &gpu.device, frame) {
                Ok(shown) => {
                    if shown {
                        picture.has_shown();
                    }
                    shown
                }
                Err(e) => {
                    eprintln!("[lorius] draw: {e}");
                    picture.forget();
                    true
                }
            }
        };
        if self.stale {
            let shows = Self::shows(tree, None);
            self.stale = !put(self.id, with_window, &mut self.picture, shows);
        }
        for (&popover, overlay) in &mut self.overlays {
            if !overlay.stale {
                continue;
            }
            let shows = Self::shows(tree, Some((popover, overlay)));
            overlay.stale = !put(overlay.id, false, &mut overlay.picture, shows);
        }
        shared.drawing.spare = spare;
        shared.drawing.spare_used = tree.now;
    }

    /// What is in the window, or in the `overlay` of a popover.
    fn shows(tree: &Tree, overlay: Option<(usize, &Overlay)>) -> Shows {
        let ground = ground(tree.metrics.appearance);
        let Some((popover, overlay)) = overlay else {
            return Shows {
                root: tree.root,
                from: Point::default(),
                size: tree.metrics.size,
                ground,
                is_window: true,
            };
        };
        let frame = overlay.frame;
        Shows {
            root: Some(popover),
            from: Point {
                x: frame.x,
                y: frame.y,
            },
            size: frame.size(),
            ground: if overlay.dialog {
                ground
            } else {
                Color::TRANSPARENT
            },
            is_window: false,
        }
    }

    /// Whether something has yet to show.
    #[cfg(all(test, feature = "automation"))]
    pub(crate) fn is_stale(&self) -> bool {
        let tree = &self.tree;
        tree.layout_dirty
            || tree.paint_dirty
            || tree.touched
            || self.stale
            || self.overlays.values().any(|overlay| overlay.stale)
    }

    /// The pixels of the window or its panel `surface`, had it never been drawn before.
    #[cfg(all(test, feature = "automation"))]
    pub(crate) fn drawn_anew(&self, surface: WindowId, drawing: &mut Drawing) -> Vec<u8> {
        let overlay = self.overlays.iter().find(|(_, o)| o.id == surface);
        let shows = Self::shows(&self.tree, overlay.map(|(&popover, o)| (popover, o)));
        let (gpu, text) = drawing.open().unwrap();
        let finished = text.begin_frame();
        let mut drawer = Drawer {
            tree: &self.tree,
            text,
            device: &gpu.device,
        };
        let mut picture = Picture::new();
        picture.update(&mut drawer, &shows, &|_| {}, true, &mut None);
        let pixels = |length: f32| (length * self.tree.metrics.scale).round() as u32;
        let (width, height) = (pixels(shows.size.width), pixels(shows.size.height));
        let format = lorius_gfx::TextureFormat::Target;
        let target = gpu.device.texture(width, height, format).unwrap();
        let mut commands = gpu.device.commands().unwrap();
        let drawn = picture.draw(&gpu.renderer, &mut commands, &target, 0);
        drawn.unwrap();
        commands.commit_and_wait().unwrap();
        finished();
        target.read()
    }

    #[cfg(all(test, feature = "automation"))]
    pub(crate) fn panels(&self) -> Vec<WindowId> {
        self.overlays.values().map(|overlay| overlay.id).collect()
    }

    /// The window as it shows with what is over it, off screen: the width and height in pixels
    /// and the pixels as BGRA, premultiplied.
    #[cfg(feature = "automation")]
    pub(crate) fn picture(&self, drawing: &mut Drawing) -> Result<(u32, u32, Vec<u8>)> {
        drawing.losses();
        let (gpu, text) = drawing.open()?;
        let finished = text.begin_frame();
        let scale = self.tree.metrics.scale;
        let lorius_gfx::Size { width, height } = self.tree.metrics.size;
        let shown = self.tree.popovers().into_iter();
        let popovers: Vec<usize> = shown.chain(self.tree.leaving.iter().copied()).collect();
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
        let alert = popovers.iter().rposition(|&p| self.tree.is_alert(p));
        for (at, popover) in popovers.into_iter().enumerate() {
            if alert == Some(at)
                && let Some(scrim) = self.tree.scrim()
            {
                fill(&mut canvas, content, scrim);
            }
            let Some(pose) = self.tree.panel_pose(popover) else {
                drawer.draw(&mut canvas, popover, origin);
                continue;
            };
            let frame = self.tree.node(popover).frame;
            let origin = Point {
                x: origin.x + pose.offset.x,
                y: origin.y + pose.offset.y,
            };
            let mut draw = |canvas: &mut Canvas| {
                fill(canvas, frame.moved(pose.offset), ground);
                drawer.draw(canvas, popover, origin);
            };
            if pose == PanelPose::REST {
                draw(&mut canvas);
            } else {
                let style = LayerStyle {
                    opacity: pose.opacity,
                    scale: pose.scale,
                    pivot: frame.moved(origin).center(),
                    ..LayerStyle::default()
                };
                canvas.layer(&style, draw);
            }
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
        let mut over = Vec::new();
        let popovers = self.tree.popovers().into_iter();
        for popover in popovers.chain(self.tree.leaving.iter().copied()) {
            let node = self.tree.node(popover);
            let NodeKind::Popover(PopoverNode { form, .. }) = &node.kind else {
                continue;
            };
            let (margin, title) = match form {
                Form::Popover { .. } => (PANEL_MARGIN, None),
                Form::Dialog { title, .. } => (0.0, title.as_ref()),
            };
            let frame = Rect::new(
                node.frame.x - margin,
                node.frame.y - margin,
                node.frame.width + 2.0 * margin,
                node.frame.height + 2.0 * margin,
            );
            let pose = self.tree.panel_pose(popover);
            let (dialog, pose) = (pose.is_some(), pose.unwrap_or(PanelPose::REST));
            let gone = node.gone;
            let serial = self.tree.serial(popover);
            // A node made anew may have the index of one that is gone.
            let overlay = match before.remove(&popover) {
                Some(mut overlay) if overlay.serial == serial && overlay.dialog == dialog => {
                    if (overlay.frame, overlay.pose) != (frame, pose) {
                        // Before the system tells that it moved.
                        (overlay.frame, overlay.pose) = (frame, pose);
                        platform.place_panel(self.id, overlay.id, frame, pose);
                    }
                    if let Some(title) = title.filter(|title| overlay.title.as_ref() != Some(title))
                    {
                        platform.set_title(overlay.id, title);
                        overlay.title = Some(title.clone());
                    }
                    if gone && dialog && !overlay.retired {
                        platform.retire_panel(overlay.id);
                    }
                    overlay.retired = gone;
                    overlay
                }
                other => {
                    over.extend(other);
                    // It went before it ever showed.
                    if gone {
                        continue;
                    }
                    let panel = match form {
                        Form::Popover { .. } => {
                            let dialog = self.tree.dialog_around(popover);
                            let dialog = dialog.and_then(|dialog| self.overlay_of(dialog));
                            Panel::Popover {
                                over: dialog.map_or(self.id, |dialog| dialog.id),
                                takes_pointer: !self.tree.is_hint(popover),
                            }
                        }
                        Form::Dialog {
                            title: Some(title), ..
                        } => Panel::Dialog {
                            title: title.clone(),
                        },
                        Form::Dialog { title: None, .. } => Panel::Alert {
                            title: self.tree.app_name.to_string(),
                        },
                    };
                    Overlay {
                        id: platform.open_panel(self.id, frame, pose, panel),
                        frame,
                        pose,
                        serial,
                        dialog,
                        title: title.cloned(),
                        retired: false,
                        stale: true,
                        picture: Picture::new(),
                    }
                }
            };
            self.overlays.insert(popover, overlay);
        }
        over.extend(before.into_values());
        // Else the system would choose where the keyboard goes from those that close.
        self.sync_key(platform);
        for overlay in over {
            self.blocked.retain(|&blocked| blocked != overlay.id);
            platform.close_window(overlay.id);
        }
    }

    fn overlay_of(&self, popover: usize) -> Option<&Overlay> {
        let overlay = self.overlays.get(&popover)?;
        (overlay.serial == self.tree.serial(popover)).then_some(overlay)
    }

    /// Moves the keyboard to where the focus is, and has what lies under a dialog that blocks it
    /// take no input.
    fn sync_key(&mut self, platform: &dyn Platform) {
        let modal = self.tree.modal();
        if modal.is_none_or(|modal| self.overlay_of(modal).is_some()) {
            let dialogs = self.overlays.values().filter(|o| o.dialog && !o.retired);
            let surfaces = std::iter::once(self.id).chain(dialogs.map(|o| o.id));
            let blocked: Vec<_> = surfaces.filter(|&s| !self.takes_input(s)).collect();
            for &surface in self.blocked.iter().filter(|s| !blocked.contains(s)) {
                platform.set_blocked(surface, false);
            }
            for &surface in blocked.iter().filter(|s| !self.blocked.contains(s)) {
                platform.set_blocked(surface, true);
            }
            self.blocked = blocked;
        }
        let key = self.key_surface();
        if key != self.keyed && (platform.is_key(self.keyed) || self.has_key(platform)) {
            platform.set_key(key);
            if platform.is_key(key) {
                self.keyed = key;
            }
        }
    }

    pub(super) fn has_key(&self, platform: &dyn Platform) -> bool {
        platform.is_key(self.id) || self.overlays.values().any(|o| platform.is_key(o.id))
    }

    /// Follows the keyboard, which the system moved to `surface`. Returns false when a handler
    /// asked to close the window.
    fn became_key(&mut self, surface: WindowId, platform: &dyn Platform) -> bool {
        // It may have gone on since.
        if !platform.is_key(surface) {
            return true;
        }
        let key = self.key_surface();
        let by_user = self.keyed == key && surface != key;
        self.keyed = surface;
        if !by_user || !self.takes_input(surface) {
            return true;
        }
        let is_open = |dialog: usize, overlay: &Overlay| {
            self.tree.is_live(dialog) && self.tree.serial(dialog) == overlay.serial
        };
        let dialog = self
            .overlays
            .iter()
            .filter(|(_, overlay)| overlay.id == surface && overlay.dialog)
            .find(|&(&at, overlay)| is_open(at, overlay))
            .map(|(&at, _)| at);
        if dialog.is_none() && surface != self.id {
            return true;
        }
        self.turn_to(dialog)
    }

    /// Moves the keyboard to `dialog`, or without one to the window itself. Returns false when a
    /// handler asked to close the window.
    fn turn_to(&mut self, dialog: Option<usize>) -> bool {
        let menu = self.tree.top().is_some_and(|top| !self.tree.is_dialog(top));
        let open = !menu || self.dismiss_popovers();
        if dialog.is_none_or(|dialog| self.tree.is_live(dialog)) {
            self.tree.take_key(dialog);
        }
        open
    }

    /// Tells the system what the field with the focus holds, when that changed, for where the
    /// keyboard goes.
    pub(super) fn sync_text(&mut self, platform: &dyn Platform) {
        let surface = self.key_surface();
        let state = self.tree.text_state().map(|mut state| {
            let origin = self.in_window(surface, Point::default());
            let by = Point {
                x: -origin.x,
                y: -origin.y,
            };
            state.caret = state.caret.moved(by);
            if let Some(place) = &mut state.place {
                place.mapping = place.mapping.moved(by);
                place.shown = place.shown.moved(by);
            }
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

    /// Tells the system the shape of the pointer, when that changed.
    fn sync_cursor(&mut self, platform: &dyn Platform) {
        let press = self.pressed.as_ref();
        let press = press.filter(|p| !p.down.pointer.is_touch() && self.tree.is_live(p.node));
        let press = press.map(|press| press.node).or(self.gesture_pressed());
        let cursor = match (press, self.pointer) {
            _ if self.tree.carried.is_some() => match self.carried_effect() {
                DropEffect::Copy => Cursor::DragCopy,
                DropEffect::Link => Cursor::DragLink,
                DropEffect::Move | DropEffect::Refuse => Cursor::Arrow,
            },
            (Some(press), _) => {
                let over = self.over.filter(|&over| self.tree.is_live(over));
                let inside = over.map(|over| self.tree.path_to(over));
                let path = inside.filter(|path| path.contains(&press));
                let path = path.unwrap_or_else(|| self.tree.path_to(press));
                self.tree.cursor_on(&path)
            }
            (None, Some(at)) => self.tree.cursor_at(at),
            (None, None) => Cursor::Arrow,
        };
        let surface = if self.owns(self.pointed) {
            self.pointed
        } else {
            self.id
        };
        let next = (surface, cursor);
        if next != self.cursor {
            if self.cursor.0 != surface {
                platform.set_cursor(self.cursor.0, Cursor::Arrow);
            }
            platform.set_cursor(surface, cursor);
            self.cursor = next;
        }
    }

    /// `point` of `surface`, in the window's coordinates.
    pub(super) fn in_window(&self, surface: WindowId, point: Point) -> Point {
        let overlay = self.overlays.values().find(|overlay| overlay.id == surface);
        overlay.map_or(point, |overlay| Point {
            x: point.x / overlay.pose.scale + overlay.frame.x,
            y: point.y / overlay.pose.scale + overlay.frame.y,
        })
    }

    /// Whether `at` of the window is in it or in one of its overlays.
    pub(super) fn covers(&self, at: Point) -> bool {
        let lorius_gfx::Size { width, height } = self.tree.metrics.size;
        let mut overlays = self.overlays.values();
        Rect::new(0.0, 0.0, width, height).contains(at)
            || overlays.any(|overlay| !overlay.retired && overlay.frame.contains(at))
    }

    /// Node `index` as it shows, off screen, as [`picture`](Self::picture) has it.
    pub(super) fn picture_of(
        &self,
        index: usize,
        drawing: &mut Drawing,
    ) -> Result<(u32, u32, Vec<u8>)> {
        drawing.losses();
        let (gpu, text) = drawing.open()?;
        let finished = text.begin_frame();
        let scale = self.tree.metrics.scale;
        let frame = self.tree.node(index).frame;
        let pixels = |length: f32| (length * scale).round().max(1.0) as u32;
        let (wide, high) = (pixels(frame.width), pixels(frame.height));
        let format = lorius_gfx::TextureFormat::Target;
        let target = gpu.device.texture(wide, high, format)?;
        let mut canvas = Canvas::new(scale);
        let mut drawer = Drawer {
            tree: &self.tree,
            text,
            device: &gpu.device,
        };
        let origin = Point {
            x: -frame.x,
            y: -frame.y,
        };
        drawer.draw_part(&mut canvas, index, origin);
        let mut commands = gpu.device.commands()?;
        let clear = Some(Color::TRANSPARENT);
        gpu.renderer.draw(&mut commands, &target, clear, &canvas)?;
        commands.commit_and_wait()?;
        finished();
        Ok((wide, high, target.read()))
    }

    /// Which of the window and its overlays takes the pointer at `at` of the window, and where
    /// in it that is.
    #[cfg(feature = "automation")]
    pub(crate) fn surface_at(&self, at: Point) -> (WindowId, Point) {
        let taker = self.tree.pointer_root(at);
        match taker.and_then(|index| self.overlays.get(&index)) {
            Some(overlay) => {
                let at = Point {
                    x: (at.x - overlay.frame.x) * overlay.pose.scale,
                    y: (at.y - overlay.frame.y) * overlay.pose.scale,
                };
                (overlay.id, at)
            }
            None => (self.id, at),
        }
    }

    /// Where the keyboard goes: the dialog the focus is in, else the window itself.
    pub(crate) fn key_surface(&self) -> WindowId {
        let Some(dialog) = self.tree.key_dialog() else {
            return self.id;
        };
        match self.overlay_of(dialog) {
            Some(overlay) => overlay.id,
            // It has yet to show.
            None if self.owns(self.keyed) => self.keyed,
            None => self.id,
        }
    }

    /// Whether events from `surface` reach the tree: not those from under a dialog that blocks it.
    /// Those from a hint, or from what is only a picture any more, are for what is behind it.
    fn takes_input(&self, surface: WindowId) -> bool {
        if self.tree.modal().is_none() {
            return true;
        }
        let from = self.overlays.iter().find(|(_, o)| o.id == surface);
        from.is_some_and(|(&popover, overlay)| {
            overlay.retired
                || self.tree.active_popovers().contains(&popover)
                || (self.tree.is_live(popover) && self.tree.is_hint(popover))
        })
    }

    /// Whether a press at `point` of `surface`, which takes no input, still moves it.
    fn drags_blocked(&self, surface: WindowId, point: Point) -> bool {
        let root = if surface == self.id {
            self.tree.root
        } else {
            let overlay = self.overlays.iter().find(|(_, o)| o.id == surface);
            overlay.map(|(&popover, _)| popover)
        };
        let root = root.filter(|&root| self.tree.is_live(root));
        root.is_some_and(|root| self.tree.drags_from(root, self.in_window(surface, point)))
    }

    /// Takes where the user dragged a dialog to.
    fn overlay_moved(&mut self, surface: WindowId, platform: &dyn Platform) {
        let moved = self
            .overlays
            .iter_mut()
            .find(|(_, overlay)| overlay.id == surface && overlay.dialog)
            // It moves by itself for now.
            .filter(|(_, overlay)| overlay.pose == PanelPose::REST && !overlay.retired);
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
