/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

//! The nodes that come with this crate.

pub(crate) mod bridge;
pub(crate) mod equalizer;
pub(crate) mod fifo;
#[cfg(all(feature = "media-interposer", any(target_os = "macos", windows)))]
pub(crate) mod flow;
pub(crate) mod gain;
pub(crate) mod meter;
pub(crate) mod mixer;

/// How long a change of a setting takes to come about, in seconds, so that it does not click.
const RAMP: f32 = 0.010;

fn ramp_frames(rate: u32) -> usize {
    (RAMP * rate as f32) as usize
}

/// A value on its way to another, in even steps.
#[derive(Debug, Clone, Copy)]
struct Ramp {
    value: f32,
    target: f32,
    left: usize,
}

impl Ramp {
    const fn at(value: f32) -> Self {
        Self {
            value,
            target: value,
            left: 0,
        }
    }

    fn go_to(&mut self, target: f32, frames: usize) {
        self.target = target;
        self.left = frames;
        if frames == 0 {
            self.value = target;
        }
    }

    fn next(&mut self) -> f32 {
        if self.left > 0 {
            self.value += (self.target - self.value) / self.left as f32;
            self.left -= 1;
        }
        self.value
    }
}
