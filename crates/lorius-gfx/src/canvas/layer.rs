/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use super::instance::{PREMULTIPLIED, SpriteInstance, UNFILTERED};
use super::pixels::{around_turned, intersection, is_empty};
use super::{BatchKind, Canvas, LayerPlace, LayerStyle};
use crate::Texture;

/// The longest side of a texture any GPU can draw into.
const LAYER_MAX: f32 = 16384.0;

/// What is drawn as one picture. Clones are the same one, and as long as any is kept, so is the
/// texture the picture is in.
#[derive(Clone)]
pub struct Layer(Arc<Inner>);

struct Inner {
    canvas: Canvas,
    shown: Mutex<Shown>,
}

/// The part of the picture that is drawn.
#[derive(Default)]
pub(super) struct Shown {
    /// Of the canvas, in whole pixels.
    pub(super) rect: [f32; 4],
    pub(super) texture: Option<Texture>,
}

fn holds(outer: [f32; 4], inner: [f32; 4]) -> bool {
    outer[0] <= inner[0]
        && outer[1] <= inner[1]
        && inner[0] + inner[2] <= outer[0] + outer[2]
        && inner[1] + inner[3] <= outer[1] + outer[3]
}

impl Layer {
    /// Of what is on `canvas`, at the pixels it is at without a style.
    pub fn new(canvas: Canvas) -> Self {
        Self(Arc::new(Inner {
            canvas,
            shown: Mutex::default(),
        }))
    }

    pub fn is_same(&self, other: &Layer) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }

    /// Whether both look the same, but for what textures hold.
    pub fn is_like(&self, other: &Layer) -> bool {
        self.is_same(other) || self.0.canvas.is_like(&other.0.canvas)
    }

    pub(super) fn canvas(&self) -> &Canvas {
        &self.0.canvas
    }

    pub(super) fn shown(&self) -> MutexGuard<'_, Shown> {
        self.0.shown.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

#[derive(Clone, Copy)]
struct Turn {
    radians: f32,
    sin: f32,
    cos: f32,
}

impl Turn {
    fn new(degrees: f32) -> Self {
        let radians = degrees.to_radians();
        // The sine and the cosine of a rounded quarter are not quite whole.
        let (sin, cos) = match degrees.rem_euclid(360.0) {
            0.0 => (0.0, 1.0),
            90.0 => (1.0, 0.0),
            180.0 => (0.0, -1.0),
            270.0 => (-1.0, 0.0),
            _ => radians.sin_cos(),
        };
        Self { radians, sin, cos }
    }

    fn is_whole(&self) -> bool {
        self.sin == 0.0 || self.cos == 0.0
    }
}

/// How the pixels of a layer go onto a canvas: scaled by `ratio`, then turned, with `from` at
/// `to`.
struct Put {
    from: [f32; 2],
    to: [f32; 2],
    ratio: [f32; 2],
    turn: Turn,
    opacity: f32,
    /// Each pixel goes onto one.
    is_copy: bool,
    /// Only what shows in the clip is to be drawn.
    is_cut: bool,
}

impl Put {
    fn apply(&self, at: [f32; 2]) -> [f32; 2] {
        let Turn { sin, cos, .. } = self.turn;
        let x = (at[0] - self.from[0]) * self.ratio[0];
        let y = (at[1] - self.from[1]) * self.ratio[1];
        [
            self.to[0] + x * cos - y * sin,
            self.to[1] + x * sin + y * cos,
        ]
    }

    /// The box around what goes into `rect`.
    fn before(&self, [x, y, width, height]: [f32; 4]) -> [f32; 4] {
        let Turn { sin, cos, .. } = self.turn;
        let corners = [
            [x, y],
            [x + width, y],
            [x, y + height],
            [x + width, y + height],
        ];
        let corners = corners.map(|[x, y]| {
            let (x, y) = (x - self.to[0], y - self.to[1]);
            [
                self.from[0] + (x * cos + y * sin) / self.ratio[0],
                self.from[1] + (y * cos - x * sin) / self.ratio[1],
            ]
        });
        let least = |side: usize| {
            corners
                .iter()
                .map(|c| c[side])
                .fold(f32::INFINITY, f32::min)
        };
        let most = |side: usize| {
            let sides = corners.iter().map(|c| c[side]);
            sides.fold(f32::NEG_INFINITY, f32::max)
        };
        let (left, top) = (least(0), least(1));
        [left, top, most(0) - left, most(1) - top]
    }
}

impl Canvas {
    /// Draws what `draw` adds as one picture, changed as a whole by `style`: where it overlaps
    /// itself it does not show through as it fades.
    pub fn layer<R>(&mut self, style: &LayerStyle, draw: impl FnOnce(&mut Self) -> R) -> R {
        let mut inner = Self::new(self.scale);
        let result = draw(&mut inner);
        self.put_layer(&Layer::new(inner), style, [0, 0]);
        result
    }

    /// Draws `layer`, moved by whole pixels and then changed by `style`. As long as no more of it
    /// shows than before, it is not drawn into its texture again.
    pub fn put_layer(&mut self, layer: &Layer, style: &LayerStyle, by: [i32; 2]) {
        let pivot = [style.pivot.x * self.scale, style.pivot.y * self.scale];
        let turn = Turn::new(style.rotation);
        self.put(
            layer,
            &Put {
                from: [pivot[0] - by[0] as f32, pivot[1] - by[1] as f32],
                to: pivot,
                ratio: [style.scale.max(0.0); 2],
                turn,
                opacity: style.opacity,
                is_copy: turn.radians == 0.0 && style.scale == 1.0,
                // As it turns, more and more of it would show.
                is_cut: turn.radians == 0.0,
            },
        );
    }

    /// Draws `layer`, whose scale may be another, at `place`. Where its pixels come out as large
    /// as those here and it is turned by quarters, they are copied as they are, moved to the
    /// nearest. As long as no more of it shows than before, it is not drawn into its texture
    /// again.
    pub fn place_layer(&mut self, layer: &Layer, place: &LayerPlace) {
        let own = layer.canvas().scale;
        let ratio = place.scale.map(|scale| scale * self.scale / own);
        let turn = Turn::new(place.rotation);
        let is_copy = turn.is_whole() && ratio.iter().all(|r| (r.abs() - 1.0).abs() < 1e-4);
        let mut put = Put {
            from: [place.from.x * own, place.from.y * own],
            to: [place.to.x * self.scale, place.to.y * self.scale],
            ratio: if is_copy {
                ratio.map(f32::signum)
            } else {
                ratio
            },
            turn,
            opacity: 1.0,
            is_copy,
            is_cut: true,
        };
        if is_copy {
            let start = put.apply([0.0; 2]);
            for (to, start) in put.to.iter_mut().zip(start) {
                *to += start.round() - start;
            }
        }
        self.put(layer, &put);
    }

    fn put(&mut self, layer: &Layer, put: &Put) {
        let mut shown = layer.shown();
        let Some(rect) = self.seen_of(layer.canvas(), put) else {
            *shown = Shown::default();
            return;
        };
        if shown.texture.is_none() || !holds(shown.rect, rect) {
            *shown = Shown {
                rect,
                texture: None,
            };
        }
        let [left, top, width, height] = shown.rect;
        drop(shown);
        let middle = put.apply([left + width / 2.0, top + height / 2.0]);
        let (wide, high) = (width * put.ratio[0].abs(), height * put.ratio[1].abs());
        let rect = [middle[0] - wide / 2.0, middle[1] - high / 2.0, wide, high];
        let along = |ratio: f32| if ratio < 0.0 { (1.0, -1.0) } else { (0.0, 1.0) };
        let ((u, across), (v, down)) = (along(put.ratio[0]), along(put.ratio[1]));
        let turn = put.turn.radians;
        let instance = SpriteInstance {
            rect,
            uv: [u, v, across, down],
            color: [put.opacity; 4],
            radii: [0.0; 4],
            clip: self.clip.index,
            kind: PREMULTIPLIED,
            level: if put.is_copy { UNFILTERED } else { 0.0 },
            turn,
        };
        self.push(
            BatchKind::Layer(layer.clone()),
            around_turned(rect, turn),
            instance,
        );
    }

    /// What can show of `inner`, in whole pixels of that.
    fn seen_of(&self, inner: &Canvas, put: &Put) -> Option<[f32; 4]> {
        let reach = inner.reach?;
        if put.ratio.contains(&0.0) || put.opacity <= 0.0 {
            return None;
        }
        let seen = match self.clip.bounds {
            Some(bounds) if put.is_cut => intersection(reach, put.before(bounds)),
            _ => reach,
        };
        if is_empty(seen) {
            return None;
        }
        // With a clear pixel around it, for its edges to be smooth wherever they land.
        let [left, top] = [seen[0].floor() - 1.0, seen[1].floor() - 1.0];
        let side = |start: f32, length: f32, from: f32| {
            ((start + length).ceil() + 1.0 - from).clamp(1.0, LAYER_MAX)
        };
        let width = side(seen[0], seen[2], left);
        Some([left, top, width, side(seen[1], seen[3], top)])
    }
}
