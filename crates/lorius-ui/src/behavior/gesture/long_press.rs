/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

use std::time::Duration;

use lorius_gfx::{Point, Size};

use super::{
    GestureCx, GestureRecognizer, Input, PointerInput, PointerPhase, Response, STAYS_WITHIN, Wants,
    distance,
};
use crate::core::component::EventCx;
use crate::platform::{Button, Modifiers, PointerKind};

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LongPress {
    pub pointer: PointerKind,
    /// In the element, where it went down.
    pub position: Point,
    pub size: Size,
    /// On what a surface shows, in pixels of that.
    pub picture: Option<Point>,
    pub modifiers: Modifiers,
}

type Handler = Box<dyn Fn(&LongPress, &mut EventCx)>;

/// Made by [`long_press`].
pub struct LongPressGesture {
    after: Duration,
    within: f32,
    on_long_press: Option<Handler>,
}

/// The primary button or a finger held in one place.
pub fn long_press() -> LongPressGesture {
    LongPressGesture {
        after: Duration::from_millis(500),
        within: STAYS_WITHIN,
        on_long_press: None,
    }
}

impl LongPressGesture {
    pub fn after(mut self, time: Duration) -> Self {
        self.after = time;
        self
    }

    /// How far it may move meanwhile, in points.
    pub fn within(mut self, distance: f32) -> Self {
        self.within = distance;
        self
    }

    /// Runs once it was held long enough, before it is let go.
    pub fn on_long_press(mut self, handler: impl Fn(&LongPress, &mut EventCx) + 'static) -> Self {
        self.on_long_press = Some(Box::new(handler));
        self
    }
}

impl GestureRecognizer for LongPressGesture {
    /// As it went down.
    type State = Option<PointerInput>;

    fn wants(&self) -> Wants {
        Wants::none().button(Button::Primary).fingers(1..=1)
    }

    fn input(
        &self,
        down: &mut Option<PointerInput>,
        input: &Input,
        cx: &mut GestureCx,
    ) -> Response {
        match (input, &*down) {
            (Input::Pointer(pointer), _) if pointer.phase == PointerPhase::Down => {
                *down = Some(*pointer);
                let due = cx.now() + self.after;
                cx.wake_at(Some(due));
                return Response::Watch;
            }
            (Input::Pointer(pointer), Some(from))
                if pointer.phase == PointerPhase::Move
                    && distance(from.position, pointer.position) <= self.within =>
            {
                return Response::Watch;
            }
            (Input::Time(state), Some(from)) => {
                let press = LongPress {
                    pointer: from.pointer,
                    position: from.position,
                    size: from.size,
                    picture: from.picture,
                    modifiers: state.modifiers,
                };
                if let Some(on_long_press) = &self.on_long_press {
                    on_long_press(&press, cx);
                }
                *down = None;
                return Response::Claim;
            }
            _ => {}
        }
        *down = None;
        cx.wake_at(None);
        Response::Ignore
    }
}
