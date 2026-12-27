/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

use lorius_gfx::{Point, Size};

use super::{GestureCx, GestureRecognizer, Input, PointerPhase, Response, Wants};
use crate::core::component::EventCx;
use crate::platform::{Modifiers, PointerKind};

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HoverMove {
    pub pointer: PointerKind,
    /// In the element.
    pub position: Point,
    pub size: Size,
    /// On what a surface shows, in pixels of that.
    pub picture: Option<Point>,
    pub modifiers: Modifiers,
}

type MoveHandler = Box<dyn Fn(&HoverMove, &mut EventCx)>;
type LeaveHandler = Box<dyn Fn(&mut EventCx)>;

/// Made by [`hover`].
pub struct HoverGesture {
    on_move: Option<MoveHandler>,
    on_leave: Option<LeaveHandler>,
}

/// The mouse or a pen over the element while nothing is pressed. While something is, it neither
/// moves nor leaves.
pub fn hover() -> HoverGesture {
    HoverGesture {
        on_move: None,
        on_leave: None,
    }
}

impl HoverGesture {
    /// Runs as it comes on the element, and as it moves there.
    pub fn on_move(mut self, handler: impl Fn(&HoverMove, &mut EventCx) + 'static) -> Self {
        self.on_move = Some(Box::new(handler));
        self
    }

    pub fn on_leave(mut self, handler: impl Fn(&mut EventCx) + 'static) -> Self {
        self.on_leave = Some(Box::new(handler));
        self
    }
}

impl GestureRecognizer for HoverGesture {
    type State = ();

    fn wants(&self) -> Wants {
        Wants::none().hover()
    }

    fn input(&self, _: &mut (), input: &Input, cx: &mut GestureCx) -> Response {
        let Input::Pointer(pointer) = input else {
            return Response::Ignore;
        };
        match pointer.phase {
            PointerPhase::Leave => {
                if let Some(on_leave) = &self.on_leave {
                    on_leave(cx);
                }
            }
            _ => {
                if let Some(on_move) = &self.on_move {
                    let moved = HoverMove {
                        pointer: pointer.pointer,
                        position: pointer.position,
                        size: pointer.size,
                        picture: pointer.picture,
                        modifiers: pointer.modifiers,
                    };
                    on_move(&moved, cx);
                }
            }
        }
        Response::Ignore
    }
}
