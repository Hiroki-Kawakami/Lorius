/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

use std::rc::Rc;

use crate::core::action::{Decrease, Increase, ToMaximum, ToMinimum};
use crate::core::component::{EventCx, Held};
use crate::core::element::{Interact, InteractExt, Unshare};
use crate::core::events::{Drag, DragPhase};
use crate::core::focus::Focusable;
use crate::core::style::Direction;
use crate::platform::PointerKind;

/// How near the middle of the thumb a finger takes hold of it, in points.
const TOUCH_GRAB: f32 = 20.0;

/// What a slider is set to, and what it can be set to.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Slide {
    pub value: f32,
    pub min: f32,
    pub max: f32,
    /// How far apart the values from `min` on are. With 0, any value will do.
    pub step: f32,
    /// How long the thumb is, in points. Its middle shows the value, and it stays inside the
    /// element.
    pub thumb: f32,
}

impl Slide {
    /// Where the value is on the way from `min`, at 0, to `max`, at 1.
    pub fn fraction(&self) -> f32 {
        let range = self.max - self.min;
        if range > 0.0 {
            ((self.value - self.min) / range).clamp(0.0, 1.0)
        } else {
            0.0
        }
    }

    /// The value that can be set nearest to `value`.
    fn nearest(&self, value: f32) -> f32 {
        let stepped = if self.step > 0.0 {
            self.min + ((value - self.min) / self.step).round() * self.step
        } else {
            value
        };
        stepped.min(self.max).max(self.min)
    }

    /// `count` steps on, or hundredths of the way where there are none.
    fn stepped(&self, count: f32) -> f32 {
        let step = if self.step > 0.0 {
            self.step
        } else {
            (self.max - self.min) / 100.0
        };
        self.nearest(self.value + count * step)
    }

    /// What `drag` sets the value to, if that is new.
    fn follow(&self, drag: &Drag, held: &mut Option<Held>) -> Option<f32> {
        let travel = drag.size.width - self.thumb;
        let from_start = drag.position.x - self.thumb / 2.0;
        if drag.phase == DragPhase::Start {
            let off = from_start - self.fraction() * travel;
            let grab = match drag.pointer {
                PointerKind::Touch => TOUCH_GRAB.max(self.thumb / 2.0),
                _ => self.thumb / 2.0,
            };
            let grabbed = off.abs() <= grab;
            *held = Some(Held {
                from: self.value,
                last: self.value,
                off: if grabbed { off } else { 0.0 },
                moved: false,
            });
            if grabbed {
                return None;
            }
        }
        let held = held.as_mut()?;
        let value = match drag.phase {
            DragPhase::Cancel => held.from,
            DragPhase::End => return None,
            _ if travel <= 0.0 => return None,
            _ => {
                let along = (from_start - held.off) / travel;
                self.nearest(self.min + along * (self.max - self.min))
            }
        };
        (std::mem::replace(&mut held.last, value) != value).then_some(value)
    }
}

/// The behavior of a slider.
pub trait SlideExt: Sized {
    /// Runs with the new value when the user moves the thumb along the element or presses beside
    /// it, or uses the arrow keys, Home or End while it has the focus, which it takes from Tab.
    /// Its role is `slider` unless given, and its context in the keymap `Slider`.
    fn on_slide(self, slide: Slide, handler: impl Fn(f32, &mut EventCx) + 'static) -> Self;
}

impl<T: Interact + Unshare + ?Sized> SlideExt for Rc<T> {
    fn on_slide(mut self, slide: Slide, handler: impl Fn(f32, &mut EventCx) + 'static) -> Self {
        let common = T::unshare(&mut self).common_mut();
        common.role.get_or_insert_with(|| "slider".into());
        common
            .value
            .get_or_insert_with(|| slide.value.to_string().into());
        let handler = Rc::new(handler);
        let dragged = Rc::clone(&handler);
        let set = move |value: f32, cx: &mut EventCx| {
            if value != slide.value {
                handler(value, cx);
            }
        };
        let (up, down, least) = (set.clone(), set.clone(), set.clone());
        self.focusable(Focusable::Tab)
            .key_context("Slider")
            .on_action(move |_: &Increase, cx| up(slide.stepped(1.0), cx))
            .on_action(move |_: &Decrease, cx| down(slide.stepped(-1.0), cx))
            .on_action(move |_: &ToMinimum, cx| least(slide.min, cx))
            .on_action(move |_: &ToMaximum, cx| set(slide.max, cx))
            .drag_along(Direction::Row)
            .on_drag(move |drag, cx| {
                let mut held = cx.held;
                if let Some(value) = slide.follow(drag, &mut held) {
                    dragged(value, cx);
                }
                cx.held = held;
            })
    }
}
