/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

use std::path::PathBuf;

use lorius_gfx::{Point, Rect};
use serde::{Deserialize, Serialize};

use super::png;
use crate::core::app::Runtime;
use crate::core::geometry::RectExt;
use crate::core::keymap::Keystroke;
use crate::core::semantics::{Item, Query};
use crate::core::window::Window;
use crate::platform::{
    Button, Event, Modifiers, Platform, PointerButton, TextEvent, WindowEvent, WindowId,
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
    Click {
        target: String,
        #[serde(default)]
        secondary: bool,
        /// 2 for a double click.
        #[serde(default = "one")]
        count: u32,
    },
    /// Holds the primary button from the middle of the element on, moving by `x` and `y`.
    Drag { target: String, x: f32, y: f32 },
    /// Moves the pointer over the element.
    Hover { target: String },
    /// Turns the wheel over the element, to show what is `x` further right and `y` further
    /// down.
    Scroll { target: String, x: f32, y: f32 },
    /// Presses a key, such as `mod-shift-s` or `enter`.
    Key { key: String },
    /// Types into the field with the focus, in place of what is composed there.
    Type { text: String },
    /// Has an input method compose `text` in the field with the focus.
    Compose { text: String },
    /// Writes a picture of a window as PNG.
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

/// What an [`Operation`] came to.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Reply {
    Done,
    Outline(String),
    Found(Found),
    Count(usize),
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

    fn try_run(&mut self, operation: &Operation) -> Result<Reply, String> {
        match operation {
            Operation::Outline => return Ok(Reply::Outline(self.outline())),
            Operation::Count { target } => {
                let query = Query::parse(target)?;
                let count = |(_, item): &(WindowId, Item)| query.find(item).len();
                return Ok(Reply::Count(self.describe().iter().map(count).sum()));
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
            } => {
                let (window, at) = self.point_at(target, true)?;
                let button = if *secondary {
                    Button::Secondary
                } else {
                    Button::Primary
                };
                for count in 1..=(*count).max(1) {
                    self.press(window, at, button, count);
                    self.release(window, at, button, count);
                }
            }
            Operation::Hover { target } => {
                let (window, at) = self.point_at(target, false)?;
                self.point(window, at, WindowEvent::PointerMoved);
            }
            Operation::Drag { target, x, y } => {
                const STEPS: u8 = 8;
                let (window, from) = self.point_at(target, true)?;
                let along = |part: f32| Point {
                    x: from.x + x * part,
                    y: from.y + y * part,
                };
                self.press(window, from, Button::Primary, 1);
                for step in 1..=STEPS {
                    let at = along(f32::from(step) / f32::from(STEPS));
                    self.point(window, at, WindowEvent::PointerMoved);
                    self.settle();
                }
                self.release(window, along(1.0), Button::Primary, 1);
            }
            Operation::Scroll { target, x, y } => {
                let (window, at) = self.point_at(target, false)?;
                let delta = Point { x: -x, y: -y };
                self.point(window, at, |position| WindowEvent::Scroll {
                    position,
                    delta,
                });
            }
            Operation::Key { key } => {
                let key = Keystroke::parse(key).map_err(|e| format!("key {e}"))?.0;
                self.type_event(WindowEvent::KeyDown(key))?;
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

    /// The middle of the part of `target` that shows, scrolled into view, where the pointer
    /// reaches it.
    fn point_at(&mut self, target: &str, enabled: bool) -> Result<(WindowId, Point), String> {
        let (id, item) = self.find(target)?;
        if enabled && item.states.contains(&"disabled") {
            return Err(format!("{} is disabled", item.line()));
        }
        let window = self.window(id)?;
        let Some(node) = item.node else {
            return Ok((id, item.frame.center()));
        };
        window.tree.reveal = Some(node);
        window.tree.layout_dirty = true;
        self.settle();
        let tree = &self.window(id)?.tree;
        if !tree.is_live(node) {
            return Err(format!("{} went away as it was scrolled to", item.line()));
        }
        let shown = tree.shown_part(node);
        if shown.is_empty() {
            return Err(format!("{} does not show", item.line()));
        }
        let at = shown.center();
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
        let surface = self.window(front)?.key_surface();
        self.send(surface, event);
        Ok(())
    }

    /// Sends what `event` makes of `at`, which is in the window, to what is there.
    fn point(&mut self, window: WindowId, at: Point, event: impl FnOnce(Point) -> WindowEvent) {
        if let Some(open) = self.runtime.windows.get(&window) {
            let (surface, at) = open.surface_at(at);
            self.send(surface, event(at));
        }
    }

    fn press(&mut self, window: WindowId, at: Point, button: Button, count: u32) {
        self.point(window, at, WindowEvent::PointerMoved);
        self.point(window, at, |position| {
            WindowEvent::PointerDown(PointerButton {
                position,
                button,
                modifiers: Modifiers::default(),
                count,
            })
        });
        self.settle();
    }

    fn release(&mut self, window: WindowId, at: Point, button: Button, count: u32) {
        self.point(window, at, |position| {
            WindowEvent::PointerUp(PointerButton {
                position,
                button,
                modifiers: Modifiers::default(),
                count,
            })
        });
        self.settle();
    }
}

impl crate::core::tree::Tree {
    /// The part of node `index` not clipped away by those around it.
    fn shown_part(&self, index: usize) -> Rect {
        let mut shown = self.node(index).frame;
        let mut around = self.node(index).parent;
        let mut over_window = self.is_popover(index);
        while let Some(at) = around.filter(|_| !over_window) {
            let node = self.node(at);
            if let Some((clip, _)) = node.clip_shape(&node.look.at(node.condition)) {
                shown = shown.intersection(clip);
            }
            over_window = self.is_popover(at);
            around = node.parent;
        }
        if !over_window {
            let size = self.metrics.size;
            shown = shown.intersection(Rect::new(0.0, 0.0, size.width, size.height));
        }
        shown
    }
}
