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
use crate::platform::{Button, Modifiers};

/// How much larger things get, as a power of e, for each point a wheel turns.
const ZOOM_PER_POINT: f32 = 0.0025;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Pan {
    /// How far things should move.
    pub delta: Point,
    pub modifiers: Modifiers,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Zoom {
    /// How many times as large things should be as before.
    pub scale: f32,
    /// What should stay where it is, in the element.
    pub position: Point,
    pub size: Size,
    /// On what a surface shows, in pixels of that.
    pub picture: Option<Point>,
    pub modifiers: Modifiers,
}

/// What a wheel is for, and two fingers that move on a touchpad.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum WheelUse {
    /// It pans, and zooms with Control or Command held.
    #[default]
    Pan,
    Zoom,
    /// It scrolls what is around the element, and zooms with Control or Command held.
    Scroll,
}

type PanHandler = Box<dyn Fn(&Pan, &mut EventCx)>;
type ZoomHandler = Box<dyn Fn(&Zoom, &mut EventCx)>;

/// Made by [`pan_zoom`].
pub struct PanZoomGesture {
    button: Option<Button>,
    wheel: WheelUse,
    one_finger: bool,
    on_pan: Option<PanHandler>,
    on_zoom: Option<ZoomHandler>,
}

/// Moving around in what the element shows and changing how large that is: with the wheel,
/// pinches, two fingers, and the middle button held.
pub fn pan_zoom() -> PanZoomGesture {
    PanZoomGesture {
        button: Some(Button::Middle),
        wheel: WheelUse::default(),
        one_finger: false,
        on_pan: None,
        on_zoom: None,
    }
}

impl PanZoomGesture {
    /// Which button pans while it is held.
    pub fn button(mut self, button: Option<Button>) -> Self {
        self.button = button;
        self
    }

    pub fn wheel(mut self, wheel: WheelUse) -> Self {
        self.wheel = wheel;
        self
    }

    /// Whether one finger pans as well, rather than scroll what is around the element.
    pub fn one_finger(mut self, pans: bool) -> Self {
        self.one_finger = pans;
        self
    }

    pub fn on_pan(mut self, handler: impl Fn(&Pan, &mut EventCx) + 'static) -> Self {
        self.on_pan = Some(Box::new(handler));
        self
    }

    pub fn on_zoom(mut self, handler: impl Fn(&Zoom, &mut EventCx) + 'static) -> Self {
        self.on_zoom = Some(Box::new(handler));
        self
    }

    fn pan(&self, delta: Point, modifiers: Modifiers, cx: &mut GestureCx) -> Response {
        let Some(on_pan) = &self.on_pan else {
            return Response::Ignore;
        };
        if delta != Point::default() {
            on_pan(&Pan { delta, modifiers }, cx);
        }
        Response::Claim
    }

    fn zoom(&self, zoom: Zoom, cx: &mut GestureCx) -> Response {
        let Some(on_zoom) = &self.on_zoom else {
            return Response::Ignore;
        };
        if zoom.scale != 1.0 && zoom.scale.is_finite() && zoom.scale > 0.0 {
            on_zoom(&zoom, cx);
        }
        Response::Claim
    }

    fn pressed(
        &self,
        state: &mut PanZoomState,
        pointer: &PointerInput,
        cx: &mut GestureCx,
    ) -> Response {
        let known = state.down.iter().position(|down| down.id == pointer.id);
        match (pointer.phase, known) {
            (PointerPhase::Down, None) => {
                if state.down.is_empty() {
                    state.moves = false;
                }
                state.down.push(*pointer);
                state.moves |= state.down.len() > 1;
            }
            (PointerPhase::Move, Some(at)) => {
                let before = state.down[at];
                if !state.moves && distance(before.position, pointer.position) < MOVES_FROM {
                    return Response::Watch;
                }
                state.moves = true;
                let (from, spread) = state.middle();
                state.down[at] = *pointer;
                let (to, wider) = state.middle();
                self.pan(between(from, to), pointer.modifiers, cx);
                if spread > 0.0 && wider > 0.0 {
                    let zoom = Zoom {
                        scale: wider / spread,
                        position: to,
                        size: pointer.size,
                        picture: state.middle_picture(),
                        modifiers: pointer.modifiers,
                    };
                    self.zoom(zoom, cx);
                }
            }
            (PointerPhase::Up, Some(at)) => {
                state.down.remove(at);
            }
            _ => return Response::Ignore,
        }
        if state.moves {
            Response::Claim
        } else {
            Response::Watch
        }
    }
}

#[derive(Default)]
pub struct PanZoomState {
    /// Each where it was last.
    down: Vec<PointerInput>,
    /// It went far enough.
    moves: bool,
}

impl PanZoomState {
    /// The middle of what is down, and how far apart that is.
    fn middle(&self) -> (Point, f32) {
        match self.down[..] {
            [one] => (one.position, 0.0),
            [a, b, ..] => {
                let middle = Point {
                    x: (a.position.x + b.position.x) / 2.0,
                    y: (a.position.y + b.position.y) / 2.0,
                };
                (middle, distance(a.position, b.position))
            }
            [] => (Point::default(), 0.0),
        }
    }

    fn middle_picture(&self) -> Option<Point> {
        let [a, b, ..] = self.down[..] else {
            return None;
        };
        let (a, b) = (a.picture?, b.picture?);
        Some(Point {
            x: (a.x + b.x) / 2.0,
            y: (a.y + b.y) / 2.0,
        })
    }
}

impl GestureRecognizer for PanZoomGesture {
    type State = PanZoomState;

    fn wants(&self) -> Wants {
        let least = if self.one_finger { 1 } else { 2 };
        let wants = Wants::none().fingers(least..=2).wheel().pinch();
        match self.button {
            Some(button) => wants.button(button),
            None => wants,
        }
    }

    fn input(&self, state: &mut PanZoomState, input: &Input, cx: &mut GestureCx) -> Response {
        match input {
            Input::Pointer(pointer) => self.pressed(state, pointer, cx),
            Input::Wheel(wheel) => {
                let held = wheel.modifiers.control || wheel.modifiers.meta;
                if !held && self.wheel != WheelUse::Zoom {
                    return match self.wheel {
                        WheelUse::Pan => self.pan(wheel.delta, wheel.modifiers, cx),
                        _ => Response::Ignore,
                    };
                }
                let turned = if wheel.delta.y == 0.0 {
                    wheel.delta.x
                } else {
                    wheel.delta.y
                };
                // What was a pan would go on as a zoom once a modifier goes down.
                let turned = if wheel.momentum { 0.0 } else { turned };
                let zoom = Zoom {
                    scale: (turned * ZOOM_PER_POINT).exp(),
                    position: wheel.position,
                    size: wheel.size,
                    picture: wheel.picture,
                    modifiers: wheel.modifiers,
                };
                self.zoom(zoom, cx)
            }
            Input::Pinch(pinch) => {
                let ends = matches!(pinch.phase, DragPhase::End | DragPhase::Cancel);
                let zoom = Zoom {
                    scale: if ends { 1.0 } else { pinch.scale },
                    position: pinch.position,
                    size: pinch.size,
                    picture: pinch.picture,
                    modifiers: pinch.modifiers,
                };
                self.zoom(zoom, cx)
            }
            Input::Cancel => {
                *state = PanZoomState::default();
                Response::Ignore
            }
            _ => Response::Ignore,
        }
    }
}
