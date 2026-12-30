/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

use std::path::PathBuf;

use lorius_gfx::Point;
use serde::{Deserialize, Serialize};

use crate::core::app::Runtime;
use crate::core::cursor::Cursor;
use crate::core::events::DragPhase;
use crate::core::geometry::RectExt;
use crate::core::keymap::Keystroke;
use crate::core::semantics::{Item, Query};
use crate::core::window::Window;
use crate::image::png;
use crate::platform::{
    Button, Event, KeyEvent, Modifiers, Platform, Pointer, PointerButton, PointerKind, TextEvent,
    WindowEvent, WindowId,
};
use crate::text::cluster;

/// Something to do to an app. Targets are queries: `role 'name' state…`, each optional, inside
/// others with ` > `, such as `dialog 'Rename' > button 'OK'`. A target must mean one element.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "do", rename_all = "snake_case")]
pub enum Operation {
    /// Lists what every window shows.
    Outline,
    /// Tells of one element.
    Find { target: String },
    /// Tells how many elements there are.
    Count { target: String },
    /// Tells what text is selected in the window that got input last.
    Selected,
    /// Tells the shape of the mouse pointer in the window that got input last.
    Cursor,
    Click {
        target: String,
        #[serde(default)]
        secondary: bool,
        /// 2 for a double click.
        #[serde(default = "one")]
        count: u32,
        /// Modifiers held meanwhile, such as `mod` or `mod-shift`.
        #[serde(default)]
        held: String,
    },
    /// Holds a button while the pointer moves by `x` and `y`.
    Drag {
        target: String,
        /// Where it starts, from the middle of the element.
        #[serde(default)]
        from_x: f32,
        #[serde(default)]
        from_y: f32,
        x: f32,
        y: f32,
        #[serde(default = "primary")]
        button: Button,
        /// Modifiers held meanwhile.
        #[serde(default)]
        held: String,
    },
    /// Touches the element with a finger and lifts it, `x` and `y` from its middle.
    Tap {
        target: String,
        #[serde(default)]
        x: f32,
        #[serde(default)]
        y: f32,
    },
    /// Touches the middle of the element for as long as a long press takes.
    LongPress { target: String },
    /// Moves a finger by `x` and `y`, and has it rest there before it is lifted.
    Swipe {
        target: String,
        /// Where it starts, from the middle of the element.
        #[serde(default)]
        from_x: f32,
        #[serde(default)]
        from_y: f32,
        x: f32,
        y: f32,
        /// Has the system take the finger away at the end instead of lifting it.
        #[serde(default)]
        cancel: bool,
    },
    /// Moves a finger from the middle of the element by `x` and `y` within a tenth of a second,
    /// and lifts it while it moves.
    Flick { target: String, x: f32, y: f32 },
    /// Moves the pointer over the element.
    Hover { target: String },
    /// Turns the wheel over the element, to show what is `x` further right and `y` further
    /// down.
    Scroll {
        target: String,
        x: f32,
        y: f32,
        /// Modifiers held meanwhile.
        #[serde(default)]
        held: String,
    },
    /// Pinches on a touchpad with the pointer over the element, for things to be `scale` times
    /// as large.
    Pinch { target: String, scale: f32 },
    /// Touches the element with two fingers beside its middle, which move by `x` and `y` and end
    /// `scale` times as far apart.
    TwoFingers {
        target: String,
        x: f32,
        y: f32,
        scale: f32,
    },
    /// Presses a key, such as `mod-shift-s` or `enter`, or `alt` alone.
    Key { key: String },
    /// Has a key, or modifiers such as `shift`, go down and stay so.
    HoldKey { key: String },
    /// Lets go of what [`HoldKey`](Self::HoldKey) held.
    ReleaseKey { key: String },
    /// Types into the field with the focus, in place of what is composed there.
    Type { text: String },
    /// Has an input method compose `text` in the field with the focus.
    Compose { text: String },
    /// Picks `paths` in the file picker that opened last. The system's does not show while an
    /// app is driven.
    ChooseFiles { paths: Vec<PathBuf> },
    /// Closes it without picking.
    CancelFiles,
    /// Writes a picture of a window as PNG. Asked from outside the app, it waits for motions that
    /// have an end.
    Snapshot {
        path: PathBuf,
        /// A window. Without it, the one that got input last.
        #[serde(default)]
        target: Option<String>,
    },
}

fn one() -> u32 {
    1
}

fn primary() -> Button {
    Button::Primary
}

/// What `held` names, such as `mod-shift`.
fn modifiers_in(held: &str) -> Result<Modifiers, String> {
    let with = Keystroke::parse(&format!("{held}-enter"));
    let with = with.map_err(|e| format!("held keys {e}"))?;
    Ok(with.0.modifiers)
}

/// The modifiers of `key`, and the key itself unless it is modifiers alone.
fn held_key(key: &str) -> Result<(Modifiers, Option<KeyEvent>), String> {
    if let Ok(modifiers) = modifiers_in(key) {
        return Ok((modifiers, None));
    }
    let key = Keystroke::parse(key).map_err(|e| format!("key {e}"))?.0;
    Ok((key.modifiers, Some(key)))
}

/// What an [`Operation`] came to.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Reply {
    Done,
    Outline(String),
    Found(Found),
    Count(usize),
    Selected(String),
    Cursor(Cursor),
    Failed(String),
}

/// An element an app shows.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Found {
    pub role: String,
    pub name: String,
    pub value: Option<String>,
    pub states: Vec<String>,
    /// Left, top, width and height in its window.
    pub frame: [f32; 4],
}

fn mouse(at: Point) -> Pointer {
    Pointer::mouse(at)
}

fn finger(at: Point) -> Pointer {
    Pointer {
        kind: PointerKind::Touch,
        id: 1,
        position: at,
    }
}

/// Does operations to the windows of `runtime`.
pub(super) struct Operator<'a> {
    pub(super) runtime: &'a mut Runtime,
    pub(super) platform: &'a dyn Platform,
}

impl Operator<'_> {
    pub(super) fn run(&mut self, operation: &Operation) -> Reply {
        // What was changed before shows only after a frame.
        self.settle();
        let reply = self.try_run(operation).unwrap_or_else(Reply::Failed);
        self.settle();
        reply
    }

    /// Whether a window shows a motion that has an end.
    pub(super) fn is_moving(&mut self) -> bool {
        self.settle();
        let mut windows = self.runtime.windows.values();
        windows.any(|window| window.tree.moving)
    }

    /// Whether a file is still read or written, or an image drawn.
    pub(super) fn is_loading(&self) -> bool {
        self.runtime.drawing.images.is_loading() || self.runtime.files.is_busy()
    }

    fn try_run(&mut self, operation: &Operation) -> Result<Reply, String> {
        match operation {
            Operation::Outline => return Ok(Reply::Outline(self.outline())),
            Operation::Count { target } => {
                let query = Query::parse(target)?;
                let count = |(_, item): &(WindowId, Item)| query.find(item).len();
                return Ok(Reply::Count(self.describe().iter().map(count).sum()));
            }
            Operation::Selected => {
                let front = self.front()?;
                let selected = self.window(front)?.tree.selected_text();
                return Ok(Reply::Selected(selected));
            }
            Operation::Cursor => {
                let front = self.front()?;
                return Ok(Reply::Cursor(self.window(front)?.cursor.1));
            }
            Operation::Find { target } => {
                let (_, item) = self.find(target)?;
                return Ok(Reply::Found(Found {
                    role: item.role,
                    name: item.name,
                    value: item.value,
                    states: item.states.into_iter().map(str::to_owned).collect(),
                    frame: [
                        item.frame.x,
                        item.frame.y,
                        item.frame.width,
                        item.frame.height,
                    ],
                }));
            }
            Operation::Click {
                target,
                secondary,
                count,
                held,
            } => {
                let modifiers = modifiers_in(held)?;
                if self.choose_in_menu_bar(target)? {
                    return Ok(Reply::Done);
                }
                let (window, at) = self.point_at(target, true)?;
                let button = if *secondary {
                    Button::Secondary
                } else {
                    Button::Primary
                };
                self.hold_modifiers(window, modifiers);
                for count in 1..=(*count).max(1) {
                    self.press_holding(window, mouse(at), button, count, modifiers);
                    self.release_holding(window, mouse(at), button, count, modifiers);
                }
                self.release_modifiers(window, modifiers);
            }
            Operation::Tap { target, x, y } => {
                let (window, middle) = self.point_at(target, true)?;
                let at = finger(Point {
                    x: middle.x + x,
                    y: middle.y + y,
                });
                self.press(window, at, Button::Primary, 1);
                self.release(window, at, Button::Primary, 1);
            }
            Operation::Hover { target } => {
                let (window, at) = self.point_at(target, false)?;
                self.point(window, mouse(at), WindowEvent::PointerMoved);
            }
            Operation::Drag {
                target,
                from_x,
                from_y,
                x,
                y,
                button,
                held,
            } => {
                let modifiers = modifiers_in(held)?;
                let (window, middle) = self.point_at(target, true)?;
                let from = mouse(Point {
                    x: middle.x + from_x,
                    y: middle.y + from_y,
                });
                self.hold_modifiers(window, modifiers);
                self.press_holding(window, from, *button, 1, modifiers);
                let end = self.slide(window, from, *x, *y);
                self.release_holding(window, end, *button, 1, modifiers);
                self.release_modifiers(window, modifiers);
            }
            Operation::LongPress { target } => {
                let (window, at) = self.point_at(target, true)?;
                self.press(window, finger(at), Button::Primary, 1);
                self.window(window)?.hold_finger();
                self.settle();
                self.release(window, finger(at), Button::Primary, 1);
            }
            Operation::Swipe {
                target,
                from_x,
                from_y,
                x,
                y,
                cancel,
            } => {
                let (window, middle) = self.point_at(target, true)?;
                let from = finger(Point {
                    x: middle.x + from_x,
                    y: middle.y + from_y,
                });
                let end = self.hold(window, from, *x, *y);
                if *cancel {
                    self.point(window, end, WindowEvent::PointerCancelled);
                } else {
                    if let Ok(window) = self.window(window) {
                        window.set_finger_speed(Point::default());
                    }
                    self.release(window, end, Button::Primary, 1);
                }
            }
            Operation::Flick { target, x, y } => {
                const TIME: f32 = 0.1;
                let (window, from) = self.point_at(target, true)?;
                let end = self.hold(window, finger(from), *x, *y);
                if let Ok(window) = self.window(window) {
                    window.set_finger_speed(Point {
                        x: x / TIME,
                        y: y / TIME,
                    });
                }
                self.release(window, end, Button::Primary, 1);
            }
            Operation::Scroll { target, x, y, held } => {
                let modifiers = modifiers_in(held)?;
                let (window, at) = self.point_at(target, false)?;
                let delta = Point { x: -x, y: -y };
                self.hold_modifiers(window, modifiers);
                self.point(window, mouse(at), |pointer| WindowEvent::Scroll {
                    position: pointer.position,
                    delta,
                    precise: false,
                    momentum: false,
                });
                self.release_modifiers(window, modifiers);
            }
            Operation::Pinch { target, scale } => {
                let (window, at) = self.point_at(target, false)?;
                let steps = [
                    (DragPhase::Start, 1.0),
                    (DragPhase::Move, *scale),
                    (DragPhase::End, 1.0),
                ];
                for (phase, scale) in steps {
                    self.point(window, mouse(at), |pointer| WindowEvent::Pinch {
                        position: pointer.position,
                        phase,
                        scale,
                    });
                }
            }
            Operation::TwoFingers {
                target,
                x,
                y,
                scale,
            } => {
                /// How far each is from their middle.
                const APART: f32 = 20.0;
                let (window, middle) = self.point_at(target, true)?;
                let at = |id: u64, side: f32| Pointer {
                    id,
                    ..finger(Point {
                        x: middle.x + side,
                        y: middle.y,
                    })
                };
                let fingers = [at(1, -APART), at(2, APART)];
                for finger in fingers {
                    self.press(window, finger, Button::Primary, 1);
                }
                let wider = APART * (scale - 1.0);
                let ends = [(x - wider, *y), (x + wider, *y)];
                let ends = self.slide_all(window, fingers, ends);
                for end in ends {
                    self.release(window, end, Button::Primary, 1);
                }
            }
            Operation::Key { key } => {
                if key == "alt" {
                    self.type_event(WindowEvent::AltHeld(true))?;
                    self.type_event(WindowEvent::AltHeld(false))?;
                    self.type_event(WindowEvent::AltTapped)?;
                } else {
                    let key = Keystroke::parse(key).map_err(|e| format!("key {e}"))?.0;
                    let modifiers = key.modifiers;
                    let held = modifiers != Modifiers::default();
                    if held {
                        self.type_event(WindowEvent::ModifiersChanged(modifiers))?;
                    }
                    self.type_event(WindowEvent::KeyDown(key.clone()))?;
                    // It may have closed the window, or opened a picker.
                    let _ = self.type_event(WindowEvent::KeyUp(key));
                    if held {
                        let none = Modifiers::default();
                        let _ = self.type_event(WindowEvent::ModifiersChanged(none));
                    }
                }
            }
            Operation::HoldKey { key } => {
                let (modifiers, key) = held_key(key)?;
                self.type_event(WindowEvent::ModifiersChanged(modifiers))?;
                if let Some(key) = key {
                    self.type_event(WindowEvent::KeyDown(key))?;
                }
            }
            Operation::ReleaseKey { key } => {
                let (_, key) = held_key(key)?;
                if let Some(key) = key {
                    self.type_event(WindowEvent::KeyUp(key))?;
                }
                self.type_event(WindowEvent::ModifiersChanged(Modifiers::default()))?;
            }
            Operation::Type { text } => {
                self.check_field()?;
                let ends = cluster::boundaries(text);
                for part in ends.windows(2) {
                    let typed = TextEvent::Insert(text[part[0]..part[1]].into());
                    self.type_event(WindowEvent::Text(typed))?;
                }
            }
            Operation::Compose { text } => {
                self.check_field()?;
                self.type_event(WindowEvent::Text(TextEvent::SetMarked {
                    text: text.clone(),
                    selected: text.len()..text.len(),
                }))?;
            }
            Operation::ChooseFiles { paths } => self.answer_picker(Some(paths))?,
            Operation::CancelFiles => self.answer_picker(None)?,
            Operation::Snapshot { path, target } => {
                let window = match target {
                    Some(target) => self.find(target)?.0,
                    None => self.front()?,
                };
                let runtime = &mut *self.runtime;
                let window = runtime.windows.get(&window).ok_or("the window closed")?;
                let picture = window.picture(&mut runtime.drawing);
                let (width, height, pixels) = picture.map_err(|e| format!("snapshot: {e}"))?;
                std::fs::write(path, png::encode(width, height, &pixels))
                    .map_err(|e| format!("{}: {e}", path.display()))?;
            }
        }
        Ok(Reply::Done)
    }

    /// Has every window show what changed.
    fn settle(&mut self) {
        // A second frame for what the first one asks, such as moving the focus.
        for _ in 0..2 {
            let windows: Vec<WindowId> = self.runtime.windows.keys().copied().collect();
            for window in windows {
                self.send(window, WindowEvent::Frame);
            }
        }
    }

    fn send(&mut self, window: WindowId, event: WindowEvent) {
        self.runtime
            .handle(self.platform, Event::Window { window, event });
    }

    fn describe(&self) -> Vec<(WindowId, Item)> {
        let windows = self.runtime.windows.iter();
        windows
            .map(|(&id, window)| (id, window.tree.describe(&window.title)))
            .collect()
    }

    fn outline(&self) -> String {
        let windows = self.describe();
        windows.iter().map(|(_, item)| item.to_string()).collect()
    }

    /// The one element `target` means.
    fn find(&self, target: &str) -> Result<(WindowId, Item), String> {
        let query = Query::parse(target)?;
        let windows = self.describe();
        let found: Vec<(WindowId, &Item)> = windows
            .iter()
            .flat_map(|(id, item)| query.find(item).into_iter().map(|found| (*id, found)))
            .collect();
        match found[..] {
            [(window, item)] => Ok((window, item.clone())),
            [] => Err(format!("nothing is {target}\n{}", self.outline())),
            _ => {
                let lines = found.iter().map(|(_, item)| format!("  {}\n", item.line()));
                let lines: String = lines.collect();
                Err(format!("{} elements are {target}\n{lines}", found.len()))
            }
        }
    }

    /// Chooses `target` if it is an item of a menu bar that no element shows. Returns whether it
    /// is.
    fn choose_in_menu_bar(&mut self, target: &str) -> Result<bool, String> {
        let (id, item) = self.find(target)?;
        let (false, Some(node)) = (item.in_menus.is_empty(), item.node) else {
            return Ok(false);
        };
        if item.states.contains(&"disabled") {
            return Err(format!("{} is disabled", item.line()));
        }
        self.runtime.front = Some(id);
        let at = item.in_menus;
        self.send(id, WindowEvent::MenuPicked { bar: node, at });
        Ok(true)
    }

    fn answer_picker(&mut self, paths: Option<&Vec<PathBuf>>) -> Result<(), String> {
        let windows = self.runtime.windows.iter();
        let open =
            windows.flat_map(|(&id, window)| window.tree.pickers.iter().map(move |p| (id, p)));
        let Some((window, picker)) = open.max_by_key(|(_, picker)| picker.id) else {
            return Err(format!("no file picker is open\n{}", self.outline()));
        };
        if let Some(paths) = paths {
            picker.spec.options.check(paths)?;
        }
        let picker = picker.id;
        self.runtime.front = Some(window);
        self.platform.close_picker(picker);
        let chosen = paths.cloned();
        self.runtime
            .handle(self.platform, Event::Picked { picker, chosen });
        Ok(())
    }

    /// Fails where a file picker keeps input from `dialog` of `window`, or from that itself.
    fn check_picker(&mut self, window: WindowId, dialog: Option<usize>) -> Result<(), String> {
        if self.window(window)?.tree.waits_for_picker(dialog) {
            return Err(format!(
                "a file picker is to be answered first\n{}",
                self.outline()
            ));
        }
        Ok(())
    }

    /// The middle of the part of `target` that shows, scrolled into view, where the pointer
    /// reaches it.
    pub(super) fn point_at(
        &mut self,
        target: &str,
        enabled: bool,
    ) -> Result<(WindowId, Point), String> {
        let (id, item) = self.find(target)?;
        if enabled && item.states.contains(&"disabled") {
            return Err(format!("{} is disabled", item.line()));
        }
        if !item.in_menus.is_empty() {
            return Err(format!(
                "{} can only be clicked, in a closed menu",
                item.line()
            ));
        }
        if item.is_picker {
            return Err(format!("{} takes only files", item.line()));
        }
        let tree = &self.window(id)?.tree;
        let dialog = item.node.and_then(|node| tree.dialog_around(node));
        self.check_picker(id, dialog)?;
        let window = self.window(id)?;
        let Some(node) = item.node else {
            return Ok((id, item.frame.center()));
        };
        if window.tree.is_hidden(node) {
            return Err(format!(
                "{} shows only while the menu bar is used",
                item.line()
            ));
        }
        // One with the focus would scroll back to its caret.
        if window.tree.shown_part(node) != window.tree.node(node).frame {
            window.tree.reveal = Some(node);
            window.tree.layout_dirty = true;
            self.settle();
        }
        let tree = &self.window(id)?.tree;
        if !tree.is_live(node) {
            return Err(format!("{} went away as it was scrolled to", item.line()));
        }
        let shown = tree.shown_part(node);
        if shown.is_empty() {
            return Err(format!("{} does not show", item.line()));
        }
        let at = tree.mapping_of(node).point(shown.center());
        let path = tree.path_at(at);
        if !path.contains(&node) {
            let over = path.iter().rev().find_map(|&i| {
                let node = tree.node(i);
                node.label.as_deref().or(node.role.as_deref())
            });
            return Err(format!(
                "{} is covered by {}",
                item.line(),
                over.unwrap_or("something else")
            ));
        }
        self.runtime.front = Some(id);
        Ok((id, at))
    }

    fn window(&mut self, id: WindowId) -> Result<&mut Window, String> {
        let window = self.runtime.windows.get_mut(&id);
        window.ok_or_else(|| "the window closed".into())
    }

    fn front(&self) -> Result<WindowId, String> {
        let windows = &self.runtime.windows;
        let front = self.runtime.front.filter(|id| windows.contains_key(id));
        front
            .or_else(|| windows.keys().next_back().copied())
            .ok_or_else(|| "no window is open".into())
    }

    fn check_field(&mut self) -> Result<(), String> {
        let front = self.front()?;
        match self.window(front)?.tree.focused_field() {
            Some(_) => Ok(()),
            None => Err(format!("no field has the focus\n{}", self.outline())),
        }
    }

    fn type_event(&mut self, event: WindowEvent) -> Result<(), String> {
        let front = self.front()?;
        let dialog = self.window(front)?.tree.key_dialog();
        self.check_picker(front, dialog)?;
        let surface = self.window(front)?.key_surface();
        self.send(surface, event);
        Ok(())
    }

    /// Sends what `event` makes of `at`, which is in the window, to what is there.
    fn point(&mut self, window: WindowId, at: Pointer, event: impl FnOnce(Pointer) -> WindowEvent) {
        if let Some(open) = self.runtime.windows.get(&window) {
            let (surface, position) = open.surface_at(at.position);
            self.send(surface, event(Pointer { position, ..at }));
        }
    }

    /// Presses at `from` and moves by `x` and `y`. Returns where that is.
    fn hold(&mut self, window: WindowId, from: Pointer, x: f32, y: f32) -> Pointer {
        self.press(window, from, Button::Primary, 1);
        self.slide(window, from, x, y)
    }

    /// Moves what is pressed at `from` by `x` and `y`. Returns where that is.
    fn slide(&mut self, window: WindowId, from: Pointer, x: f32, y: f32) -> Pointer {
        let [end] = self.slide_all(window, [from], [(x, y)]);
        end
    }

    /// Moves what is pressed at each of `from` by what `by` has for it. Returns where that is.
    fn slide_all<const N: usize>(
        &mut self,
        window: WindowId,
        from: [Pointer; N],
        by: [(f32, f32); N],
    ) -> [Pointer; N] {
        const STEPS: u8 = 8;
        let mut at = from;
        for step in 1..=STEPS {
            let part = f32::from(step) / f32::from(STEPS);
            for ((at, from), (x, y)) in at.iter_mut().zip(from).zip(by) {
                at.position = Point {
                    x: from.position.x + x * part,
                    y: from.position.y + y * part,
                };
                self.point(window, *at, WindowEvent::PointerMoved);
            }
            self.settle();
        }
        at
    }

    fn hold_modifiers(&mut self, window: WindowId, modifiers: Modifiers) {
        // Without any, those of an earlier operation stay.
        if modifiers != Modifiers::default() {
            self.send(window, WindowEvent::ModifiersChanged(modifiers));
        }
    }

    fn release_modifiers(&mut self, window: WindowId, modifiers: Modifiers) {
        if modifiers != Modifiers::default() {
            self.send(window, WindowEvent::ModifiersChanged(Modifiers::default()));
        }
    }

    fn press(&mut self, window: WindowId, at: Pointer, button: Button, count: u32) {
        self.press_holding(window, at, button, count, Modifiers::default());
    }

    fn release(&mut self, window: WindowId, at: Pointer, button: Button, count: u32) {
        self.release_holding(window, at, button, count, Modifiers::default());
    }

    fn press_holding(
        &mut self,
        window: WindowId,
        at: Pointer,
        button: Button,
        count: u32,
        modifiers: Modifiers,
    ) {
        if !at.is_touch() {
            self.point(window, at, WindowEvent::PointerMoved);
        }
        self.point(window, at, |pointer| {
            WindowEvent::PointerDown(PointerButton {
                pointer,
                button,
                modifiers,
                count,
            })
        });
        self.settle();
    }

    fn release_holding(
        &mut self,
        window: WindowId,
        at: Pointer,
        button: Button,
        count: u32,
        modifiers: Modifiers,
    ) {
        self.point(window, at, |pointer| {
            WindowEvent::PointerUp(PointerButton {
                pointer,
                button,
                modifiers,
                count,
            })
        });
        self.settle();
    }
}
