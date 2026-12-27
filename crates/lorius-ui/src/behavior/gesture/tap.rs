/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

use lorius_gfx::{Point, Size};

use super::{
    GestureCx, GestureRecognizer, Input, PointerInput, PointerPhase, Response, STAYS_WITHIN, Wants,
    distance,
};
use crate::core::component::EventCx;
use crate::platform::{Button, Modifiers, PointerKind};

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Tap {
    pub pointer: PointerKind,
    /// In the element.
    pub position: Point,
    pub size: Size,
    /// On what a surface shows, in pixels of that.
    pub picture: Option<Point>,
    pub button: Button,
    pub count: u32,
    pub modifiers: Modifiers,
}

type Handler = Box<dyn Fn(&Tap, &mut EventCx)>;

/// Made by [`tap`].
pub struct TapGesture {
    button: Button,
    count: u32,
    on_tap: Option<Handler>,
}

/// A button that goes down and up on the element, or a finger that does so in one place.
pub fn tap() -> TapGesture {
    TapGesture {
        button: Button::Primary,
        count: 1,
        on_tap: None,
    }
}

impl TapGesture {
    /// The primary one unless set, which fingers stand for as well.
    pub fn button(mut self, button: Button) -> Self {
        self.button = button;
        self
    }

    /// How many times in a row it takes, 2 for a double click. Those before are for others.
    pub fn count(mut self, count: u32) -> Self {
        self.count = count.max(1);
        self
    }

    pub fn on_tap(mut self, handler: impl Fn(&Tap, &mut EventCx) + 'static) -> Self {
        self.on_tap = Some(Box::new(handler));
        self
    }
}

fn is_inside(pointer: &PointerInput) -> bool {
    let (at, size) = (pointer.position, pointer.size);
    (0.0..size.width).contains(&at.x) && (0.0..size.height).contains(&at.y)
}

impl GestureRecognizer for TapGesture {
    /// Where it went down.
    type State = Point;

    fn wants(&self) -> Wants {
        let wants = Wants::none().button(self.button);
        if self.button == Button::Primary {
            wants.fingers(1..=1)
        } else {
            wants
        }
    }

    fn input(&self, from: &mut Point, input: &Input, cx: &mut GestureCx) -> Response {
        let Input::Pointer(pointer) = input else {
            return Response::Ignore;
        };
        let touch = pointer.pointer == PointerKind::Touch;
        match pointer.phase {
            PointerPhase::Down if pointer.count.is_multiple_of(self.count) => {
                *from = pointer.position;
                Response::Watch
            }
            PointerPhase::Move if !touch || distance(*from, pointer.position) <= STAYS_WITHIN => {
                Response::Watch
            }
            PointerPhase::Up if touch || is_inside(pointer) => {
                if let Some(on_tap) = &self.on_tap {
                    let tap = Tap {
                        pointer: pointer.pointer,
                        position: pointer.position,
                        size: pointer.size,
                        picture: pointer.picture,
                        button: self.button,
                        count: pointer.count,
                        modifiers: pointer.modifiers,
                    };
                    on_tap(&tap, cx);
                }
                Response::Claim
            }
            _ => Response::Ignore,
        }
    }
}
