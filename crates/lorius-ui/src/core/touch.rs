/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

//! What a finger does besides pressing: it scrolls, which goes on for a while as it lifts, it is
//! held for the secondary click, and it moves the ends of selected text.

use std::collections::VecDeque;
use std::time::Duration;

use lorius_gfx::Point;

use crate::core::style::{Condition, Direction};
use crate::core::window::Window;
use crate::platform::{Button, Platform, Pointer, PointerButton, WindowId};

/// How far a finger moves, in points, before it is no longer a tap.
pub(super) const TAP_REACH: f32 = 10.0;
const HOLD: Duration = Duration::from_millis(500);

/// The part of a movement that tells how fast it is.
const RECENT: Duration = Duration::from_millis(100);
/// A finger that stays this long before it lifts has stopped.
const RESTED: Duration = Duration::from_millis(50);
/// How long it takes, in seconds, for scrolling to slow down to 1/e of its speed.
const GLIDE_TIME: f32 = 0.5;
/// In points per second: from which speed scrolling goes on, where it ends, and the most.
const GLIDE_FROM: f32 = 50.0;
const GLIDE_TO: f32 = 10.0;
const GLIDE_MOST: f32 = 8000.0;

/// Where a finger was lately.
#[derive(Default)]
struct Track(VecDeque<(Duration, Point)>);

impl Track {
    fn add(&mut self, now: Duration, at: Point) {
        while self
            .0
            .front()
            .is_some_and(|(then, _)| now.saturating_sub(*then) > RECENT)
        {
            self.0.pop_front();
        }
        self.0.push_back((now, at));
    }

    /// In points per second.
    fn speed(&self, now: Duration) -> Point {
        let (Some(&(from, a)), Some(&(to, b))) = (self.0.front(), self.0.back()) else {
            return Point::default();
        };
        let time = to.saturating_sub(from).as_secs_f32();
        if time <= 0.0 || now.saturating_sub(to) > RESTED {
            return Point::default();
        }
        Point {
            x: (b.x - a.x) / time,
            y: (b.y - a.y) / time,
        }
    }
}

enum Doing {
    /// It may still become a tap, a drag, scrolling or a long press.
    Undecided {
        /// When it has been held for a long press; `None` once that did nothing.
        due: Option<Duration>,
    },
    Scrolling {
        scroller: usize,
        last: Point,
    },
    /// Moves an end of the selected text of `field`, which is `by` from the finger.
    Selecting {
        field: usize,
        by: Point,
    },
    /// Only what it pressed follows it.
    Pressing,
    /// It did what it was for, and nothing more happens until it lifts.
    Done,
}

/// The finger that is down.
pub(super) struct Finger {
    /// As it went down.
    down: PointerButton,
    surface: WindowId,
    doing: Doing,
    track: Track,
}

/// Scrolling that goes on without a finger.
pub(super) struct Glide {
    scroller: usize,
    speed: Point,
    at: Duration,
    /// Where it left the scroller, to notice when something else moves that.
    offset: Point,
}

impl Window {
    /// Takes a finger that goes down. Returns whether it does not press anything.
    pub(super) fn finger_down(&mut self, surface: WindowId, down: PointerButton) -> bool {
        let at = down.pointer.position;
        let caught = self.glide.take().map(|glide| glide.scroller);
        let caught = caught.filter(|&s| self.tree.is_live(s) && self.tree.path_at(at).contains(&s));
        let doing = if let Some(scroller) = caught {
            Doing::Scrolling { scroller, last: at }
        } else if let Some((field, by)) = self.tree.grab_handle(at) {
            Doing::Selecting { field, by }
        } else {
            Doing::Undecided {
                due: Some(self.tree.now + HOLD),
            }
        };
        let pressing = matches!(doing, Doing::Undecided { .. });
        let mut track = Track::default();
        track.add(self.tree.now, at);
        self.finger = Some(Finger {
            down,
            surface,
            doing,
            track,
        });
        !pressing
    }

    /// Leaves the finger to what it pressed.
    pub(super) fn finger_presses(&mut self) {
        if let Some(finger) = &mut self.finger {
            finger.doing = Doing::Pressing;
        }
    }

    /// Returns whether the movement is not for what the finger pressed.
    pub(super) fn finger_moved(&mut self, pointer: Pointer) -> bool {
        let now = self.tree.now;
        let Some(finger) = self.finger.as_mut().filter(|f| f.down.pointer.is(&pointer)) else {
            return false;
        };
        let at = pointer.position;
        finger.track.add(now, at);
        match &mut finger.doing {
            Doing::Pressing => false,
            Doing::Done => true,
            Doing::Scrolling { scroller, last } => {
                let scroller = *scroller;
                let last = std::mem::replace(last, at);
                if self.tree.is_live(scroller) {
                    let delta = Point {
                        x: at.x - last.x,
                        y: at.y - last.y,
                    };
                    self.tree.scroll_node(scroller, delta);
                }
                true
            }
            Doing::Selecting { field, by } => {
                let (field, by) = (*field, *by);
                if self.tree.is_field(field) {
                    let to = Point {
                        x: at.x + by.x,
                        y: at.y + by.y,
                    };
                    self.tree.select_to(field, to);
                }
                true
            }
            Doing::Undecided { .. } => {
                let from = finger.down.pointer.position;
                self.decide(from, at)
            }
        }
    }

    /// Finds what a finger that moves from `from` to `at` is to do.
    fn decide(&mut self, from: Point, at: Point) -> bool {
        let (x, y) = (at.x - from.x, at.y - from.y);
        if x.hypot(y) < TAP_REACH {
            return false;
        }
        let toward = if x.abs() >= y.abs() {
            Direction::Row
        } else {
            Direction::Column
        };
        let pressed = self.pressed.as_ref().map(|press| press.node);
        let pressed = pressed.filter(|&node| self.tree.is_live(node));
        let drags = pressed.is_some_and(|node| {
            let on = &self.tree.node(node).on;
            on.on_drag.is_some() && on.drag_along == Some(toward)
        });
        let start = pressed.or_else(|| self.tree.path_at(from).last().copied());
        let scroller = start
            .filter(|_| !drags)
            .and_then(|start| self.tree.scroller_along(start, toward, Point { x, y }));
        let doing = match scroller {
            // From here on, so that the content does not jump.
            Some(scroller) => Doing::Scrolling { scroller, last: at },
            None => Doing::Pressing,
        };
        if let Some(finger) = &mut self.finger {
            finger.doing = doing;
        }
        if scroller.is_some() {
            self.unpress();
        }
        scroller.is_some()
    }

    /// Has what is pressed be as if it had not been.
    fn unpress(&mut self) {
        if let Some(press) = self.pressed.take() {
            self.tree
                .set_condition(press.node, Condition::PRESSED, false);
        }
    }

    /// Returns whether the finger did not press anything as it lifts.
    pub(super) fn finger_up(&mut self, pointer: Pointer) -> bool {
        let Some(finger) = self.finger.take_if(|f| f.down.pointer.is(&pointer)) else {
            return false;
        };
        match finger.doing {
            Doing::Undecided { .. } | Doing::Pressing => false,
            Doing::Selecting { .. } | Doing::Done => true,
            Doing::Scrolling { scroller, .. } => {
                let speed = finger.track.speed(self.tree.now);
                let total = speed.x.hypot(speed.y);
                if total >= GLIDE_FROM && self.tree.is_live(scroller) {
                    let slower = (GLIDE_MOST / total).min(1.0);
                    self.glide = Some(Glide {
                        scroller,
                        speed: Point {
                            x: speed.x * slower,
                            y: speed.y * slower,
                        },
                        at: self.tree.now,
                        offset: self.tree.node(scroller).scroll.offset,
                    });
                }
                true
            }
        }
    }

    /// Does what time brings about. Returns false when a handler asked to close the window.
    pub(super) fn finger_time(&mut self, platform: &dyn Platform) -> bool {
        // The panel it was on may be gone, and then nothing tells that it lifted.
        self.finger.take_if(|f| {
            f.surface != self.id && !self.overlays.values().any(|o| o.id == f.surface)
        });
        self.go_on_gliding();
        let now = self.tree.now;
        let Some(finger) = &mut self.finger else {
            return true;
        };
        let Doing::Undecided { due } = &mut finger.doing else {
            return true;
        };
        if due.take_if(|due| *due <= now).is_none() {
            return true;
        }
        let down = finger.down;
        self.held(down, platform)
    }

    fn held(&mut self, down: PointerButton, platform: &dyn Platform) -> bool {
        let at = down.pointer.position;
        let field = self.pressed.as_ref().map(|press| press.node);
        let field = field.filter(|&node| self.tree.is_field(node));
        let secondary = if field.is_none() {
            self.tree.secondary_at(at)
        } else {
            None
        };
        if field.is_none() && secondary.is_none() {
            return true;
        }
        self.unpress();
        if let Some(finger) = &mut self.finger {
            finger.doing = Doing::Done;
        }
        if let Some(field) = field {
            self.tree.focus_pressed(field);
            self.tree.field_press(field, at, 2, false);
            self.sync_text(platform);
            platform.show_keyboard(self.key_surface());
        }
        let handler = secondary.and_then(|node| self.tree.node(node).on.on_secondary_click.clone());
        handler.is_none_or(|handler| {
            let by = PointerButton {
                button: Button::Secondary,
                count: 1,
                ..down
            };
            self.click(&*handler, &by)
        })
    }

    fn go_on_gliding(&mut self) {
        let now = self.tree.now;
        self.glide.take_if(|glide| {
            let scroller = glide.scroller;
            if !self.tree.is_live(scroller)
                || self.tree.node(scroller).scroll.offset != glide.offset
            {
                return true;
            }
            let time = now.saturating_sub(glide.at).as_secs_f32();
            if time <= 0.0 {
                return false;
            }
            let left = (-time / GLIDE_TIME).exp();
            let far = GLIDE_TIME * (1.0 - left);
            let by = Point {
                x: glide.speed.x * far,
                y: glide.speed.y * far,
            };
            glide.speed.x *= left;
            glide.speed.y *= left;
            glide.at = now;
            let moved = self.tree.scroll_node(scroller, by);
            glide.offset = self.tree.node(scroller).scroll.offset;
            !moved || glide.speed.x.hypot(glide.speed.y) < GLIDE_TO
        });
    }

    /// Has the finger that is down have been held as long as a long press takes.
    #[cfg(feature = "automation")]
    pub(crate) fn hold_finger(&mut self) {
        if let Some(finger) = &mut self.finger
            && let Doing::Undecided { due } = &mut finger.doing
        {
            *due = Some(self.tree.now);
        }
    }

    /// Has the finger that is down move at `speed`, in points per second.
    #[cfg(feature = "automation")]
    pub(crate) fn set_finger_speed(&mut self, speed: Point) {
        if let Some(finger) = &mut self.finger {
            let now = self.tree.now;
            let second = Duration::from_secs(1);
            finger.track.0 = [(now, Point::default()), (now + second, speed)].into();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn speed_is_that_of_the_last_moments() {
        let mut track = Track::default();
        let ms = Duration::from_millis;
        let at = |y| Point { x: 0.0, y };
        assert_eq!(track.speed(ms(0)), at(0.0));
        track.add(ms(0), at(0.0));
        assert_eq!(track.speed(ms(0)), at(0.0));
        for (time, y) in [(200, 100.0), (220, 100.0), (240, 110.0), (260, 120.0)] {
            track.add(ms(time), at(y));
        }
        assert!((track.speed(ms(270)).y - 20.0 / 0.06).abs() < 0.1);
        assert_eq!(track.speed(ms(400)), at(0.0));
    }
}
