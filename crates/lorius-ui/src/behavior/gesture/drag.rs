/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

use lorius_gfx::{Point, Size};

use super::{
    GestureCx, GestureRecognizer, Input, MOVES_FROM, PointerInput, PointerPhase, Response, Wants,
    between, distance,
};
use crate::core::component::EventCx;
use crate::core::events::DragPhase;
use crate::core::style::Direction;
use crate::platform::{Button, Modifiers, PointerKind};

/// Positions are in the element.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DragMove {
    pub phase: DragPhase,
    pub pointer: PointerKind,
    /// Where it went down.
    pub start: Point,
    pub position: Point,
    /// How far it moved since the last one.
    pub delta: Point,
    pub size: Size,
    /// On what a surface shows, in pixels of that.
    pub picture: Option<Point>,
    /// Those held now. When they change, there is another [`Move`](DragPhase::Move).
    pub modifiers: Modifiers,
}

type Handler = Box<dyn Fn(&DragMove, &mut EventCx)>;

/// Made by [`drag`].
pub struct DragGesture {
    button: Button,
    threshold: f32,
    along: Option<Direction>,
    on_drag: Option<Handler>,
}

/// The pointer moving with a button held, or a finger, for what goes on inside the element. It
/// carries nothing to other elements.
pub fn drag() -> DragGesture {
    DragGesture {
        button: Button::Primary,
        threshold: 0.0,
        along: None,
        on_drag: None,
    }
}

impl DragGesture {
    /// The primary one unless set, which fingers stand for as well.
    pub fn button(mut self, button: Button) -> Self {
        self.button = button;
        self
    }

    /// How far it moves, in points, before it drags. Without this, it drags as the button goes
    /// down, and leaves nothing to others. A finger always moves a little first.
    pub fn threshold(mut self, distance: f32) -> Self {
        self.threshold = distance;
        self
    }

    /// Leaves a finger that starts out across `direction` to what scrolls around the element.
    pub fn along(mut self, direction: Direction) -> Self {
        self.along = Some(direction);
        self
    }

    /// [`EventCx::end_drag`] ends it early.
    pub fn on_drag(mut self, handler: impl Fn(&DragMove, &mut EventCx) + 'static) -> Self {
        self.on_drag = Some(Box::new(handler));
        self
    }

    fn tell(
        &self,
        state: &mut DragState,
        phase: DragPhase,
        now: &PointerInput,
        cx: &mut GestureCx,
    ) {
        let told = DragMove {
            phase,
            pointer: now.pointer,
            start: state.start,
            position: now.position,
            delta: state.last.map_or(Point::default(), |last| {
                between(last.position, now.position)
            }),
            size: now.size,
            picture: now.picture,
            modifiers: now.modifiers,
        };
        state.last = Some(*now);
        if let Some(on_drag) = &self.on_drag {
            on_drag(&told, cx);
        }
        if cx.take_end_drag() || matches!(phase, DragPhase::End | DragPhase::Cancel) {
            state.last = None;
        }
    }

    fn threshold_of(&self, pointer: PointerKind) -> f32 {
        if pointer == PointerKind::Touch {
            self.threshold.max(MOVES_FROM)
        } else {
            self.threshold
        }
    }
}

#[derive(Default)]
pub struct DragState {
    start: Point,
    down: Option<PointerInput>,
    /// While it drags.
    last: Option<PointerInput>,
}

impl GestureRecognizer for DragGesture {
    type State = DragState;

    fn wants(&self) -> Wants {
        let wants = Wants::none().button(self.button).modifiers();
        if self.button == Button::Primary {
            wants.fingers(1..=1)
        } else {
            wants
        }
    }

    fn input(&self, state: &mut DragState, input: &Input, cx: &mut GestureCx) -> Response {
        let pointer = match (input, state.last) {
            (Input::Pointer(pointer), _) => pointer,
            (Input::Modifiers(held), Some(last)) => {
                let now = PointerInput {
                    modifiers: held.modifiers,
                    ..last
                };
                self.tell(state, DragPhase::Move, &now, cx);
                return Response::Claim;
            }
            (Input::Cancel, last) => {
                state.down = None;
                if let Some(last) = last {
                    self.tell(state, DragPhase::Cancel, &last, cx);
                }
                return Response::Ignore;
            }
            _ => return Response::Ignore,
        };
        match pointer.phase {
            PointerPhase::Down => {
                *state = DragState {
                    start: pointer.position,
                    ..DragState::default()
                };
                if self.threshold_of(pointer.pointer) > 0.0 {
                    state.down = Some(*pointer);
                    return Response::Watch;
                }
                self.tell(state, DragPhase::Start, pointer, cx);
                Response::Claim
            }
            PointerPhase::Move => {
                if let Some(down) = state.down {
                    if distance(down.position, pointer.position) < self.threshold_of(down.pointer) {
                        return Response::Watch;
                    }
                    state.down = None;
                    let by = between(down.position, pointer.position);
                    let toward = if by.x.abs() >= by.y.abs() {
                        Direction::Row
                    } else {
                        Direction::Column
                    };
                    let touch = pointer.pointer == PointerKind::Touch;
                    if touch && self.along.is_some_and(|along| along != toward) {
                        return Response::Ignore;
                    }
                    self.tell(state, DragPhase::Start, &down, cx);
                }
                if state.last.is_some() {
                    self.tell(state, DragPhase::Move, pointer, cx);
                }
                Response::Claim
            }
            PointerPhase::Up => {
                if state.down.take().is_some() {
                    return Response::Ignore;
                }
                if state.last.is_some() {
                    self.tell(state, DragPhase::End, pointer, cx);
                }
                Response::Claim
            }
            PointerPhase::Enter | PointerPhase::Leave => Response::Ignore,
        }
    }
}
