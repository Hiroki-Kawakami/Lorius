/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

use std::rc::Rc;

use lorius_gfx::Rect;

use crate::core::action::Activate;
use crate::core::component::{EventCx, Held};
use crate::core::element::{Interact, InteractExt, Unshare};
use crate::core::events::{Drag, DragPhase};
use crate::core::focus::Focusable;
use crate::core::geometry::RectExt;
use crate::core::style::Direction;
use crate::core::tree::touch_area;
use crate::platform::{Button, PointerKind};

/// How far the pointer goes, in points, before it slides the thumb and no longer clicks.
const SLACK: f32 = 3.0;

/// Whether something is on, and how the user can slide it.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Toggle {
    pub on: bool,
    /// How much of the element's width the thumb takes, in points, with the room beside it.
    /// With 0, there is none to slide.
    pub thumb: f32,
}

impl Toggle {
    /// What `drag` turns it to, if that is new.
    fn follow(&self, drag: &Drag, held: &mut Option<Held>) -> Option<bool> {
        let value = |on: bool| if on { 1.0 } else { 0.0 };
        if drag.phase == DragPhase::Start {
            *held = Some(Held {
                from: value(self.on),
                last: value(self.on),
                off: drag.position.x,
                moved: false,
            });
            return None;
        }
        let held = held.as_mut()?;
        let was_on = held.from > 0.0;
        let on = match drag.phase {
            DragPhase::Cancel => was_on,
            DragPhase::End if held.moved || !released_on(drag) => return None,
            DragPhase::End => !was_on,
            _ => {
                let by = drag.position.x - held.off;
                held.moved |= by.abs() >= SLACK;
                let travel = drag.size.width - self.thumb;
                if !held.moved || travel <= 0.0 {
                    return None;
                }
                held.from * travel + by > travel / 2.0
            }
        };
        (std::mem::replace(&mut held.last, value(on)) != value(on)).then_some(on)
    }
}

fn released_on(drag: &Drag) -> bool {
    let frame = Rect::new(0.0, 0.0, drag.size.width, drag.size.height);
    let area = match drag.pointer {
        PointerKind::Touch => touch_area(frame),
        _ => frame,
    };
    area.contains(drag.position)
}

/// The behavior of a checkbox or a switch.
pub trait ToggleExt: Sized {
    /// Runs with what to turn to when the element is clicked with the primary button, or with
    /// Space while it has the focus, which it takes from Tab. Where there is a thumb, sliding it
    /// past the middle does the same. While on, the element is
    /// [`SELECTED`](crate::Condition::SELECTED). Its role is `checkbox` unless given, and its
    /// context in the keymap `Toggle`.
    fn on_toggle(self, toggle: Toggle, handler: impl Fn(bool, &mut EventCx) + 'static) -> Self;
}

impl<T: Interact + Unshare + ?Sized> ToggleExt for Rc<T> {
    fn on_toggle(mut self, toggle: Toggle, handler: impl Fn(bool, &mut EventCx) + 'static) -> Self {
        T::unshare(&mut self)
            .common_mut()
            .role
            .get_or_insert_with(|| "checkbox".into());
        let handler = Rc::new(handler);
        let pointed = Rc::clone(&handler);
        let element = self
            .selected(toggle.on)
            .focusable(Focusable::Tab)
            .key_context("Toggle")
            .on_action(move |_: &Activate, cx| handler(!toggle.on, cx));
        if toggle.thumb <= 0.0 {
            return element.on_click(move |click, cx| {
                if click.button == Button::Primary {
                    pointed(!toggle.on, cx);
                }
            });
        }
        element.drag_along(Direction::Row).on_drag(move |drag, cx| {
            let mut held = cx.held;
            if let Some(on) = toggle.follow(drag, &mut held) {
                pointed(on, cx);
            }
            cx.held = held;
        })
    }
}
