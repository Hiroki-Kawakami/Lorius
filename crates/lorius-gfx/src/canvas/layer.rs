/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use super::instance::{PREMULTIPLIED, SpriteInstance, UNFILTERED};
use super::pixels::{around_turned, intersection, is_empty};
use super::{BatchKind, Canvas, LayerStyle};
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
        let mut shown = layer.shown();
        let Some(rect) = self.seen_of(layer.canvas(), style, by) else {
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
        let turn = style.rotation.to_radians();
        let pivot = [style.pivot.x * self.scale, style.pivot.y * self.scale];
        let (sin, cos) = turn.sin_cos();
        let middle = [
            (left + by[0] as f32 + width / 2.0 - pivot[0]) * style.scale,
            (top + by[1] as f32 + height / 2.0 - pivot[1]) * style.scale,
        ];
        let middle = [
            pivot[0] + middle[0] * cos - middle[1] * sin,
            pivot[1] + middle[0] * sin + middle[1] * cos,
        ];
        let (wide, high) = (width * style.scale, height * style.scale);
        let rect = [middle[0] - wide / 2.0, middle[1] - high / 2.0, wide, high];
        let instance = SpriteInstance {
            rect,
            uv: [0.0, 0.0, 1.0, 1.0],
            color: [style.opacity; 4],
            radii: [0.0; 4],
            clip: self.clip.index,
            kind: PREMULTIPLIED,
            level: if turn == 0.0 && style.scale == 1.0 {
                UNFILTERED
            } else {
                0.0
            },
            turn,
        };
        self.push(
            BatchKind::Layer(layer.clone()),
            around_turned(rect, turn),
            instance,
        );
    }

    /// What can show of `inner`, in whole pixels of that.
    fn seen_of(&self, inner: &Canvas, style: &LayerStyle, by: [i32; 2]) -> Option<[f32; 4]> {
        let reach = inner.reach?;
        let by = by.map(|by| by as f32);
        let pivot = [style.pivot.x * self.scale, style.pivot.y * self.scale];
        let seen = match self.clip.bounds {
            Some([x, y, width, height]) if style.rotation == 0.0 && style.scale > 0.0 => {
                let before = |at: f32, pivot: f32| pivot + (at - pivot) / style.scale;
                let (x, y) = (before(x, pivot[0]) - by[0], before(y, pivot[1]) - by[1]);
                let seen = [x, y, width / style.scale, height / style.scale];
                intersection(reach, seen)
            }
            _ => reach,
        };
        if is_empty(seen) || style.scale <= 0.0 || style.opacity <= 0.0 {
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
