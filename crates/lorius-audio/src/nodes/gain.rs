/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

use std::sync::Arc;
use std::time::Duration;

use super::{Ramp, ramp_frames};
use crate::shared::Settings;
use crate::{Buffer, Inputs, Node, ProcessCx, Shape};

/// Makes its input louder or quieter.
pub struct Gain {
    ramp: Ramp,
    settings: Arc<Settings<Change>>,
}

/// Controls a [`Gain`] from any thread.
#[derive(Clone)]
pub struct GainControl(Arc<Settings<Change>>);

#[derive(Clone, Copy)]
struct Change {
    gain: f32,
    /// `None` for the shortest that does not click.
    over: Option<Duration>,
}

impl Gain {
    /// `gain` multiplies the samples: 1 leaves them, 0 is silence.
    pub fn new(gain: f32) -> (Self, GainControl) {
        let change = Change {
            gain,
            over: Some(Duration::ZERO),
        };
        let settings = Arc::new(Settings::new(change));
        let node = Self {
            ramp: Ramp::at(gain),
            settings: Arc::clone(&settings),
        };
        (node, GainControl(settings))
    }
}

impl GainControl {
    pub fn set(&self, gain: f32) {
        self.0
            .change(|change| *change = Change { gain, over: None });
    }

    /// Goes to `gain` evenly within `duration`, from where it is then.
    pub fn fade_to(&self, gain: f32, duration: Duration) {
        let over = Some(duration);
        self.0.change(|change| *change = Change { gain, over });
    }

    /// The gain that was set last, which a fade may still be on the way to.
    pub fn target(&self) -> f32 {
        self.0.look(|change| change.gain)
    }
}

impl Node for Gain {
    fn shape(&self) -> Shape {
        Shape::effect()
    }

    fn process(&mut self, cx: &ProcessCx, inputs: &Inputs, output: &mut Buffer) {
        self.settings.adopt(|change| {
            let frames = match change.over {
                Some(over) => (over.as_secs_f64() * f64::from(cx.rate())) as usize,
                None => ramp_frames(cx.rate()),
            };
            self.ramp.go_to(change.gain, frames);
        });
        let Some(input) = inputs.first() else {
            return;
        };
        let start = self.ramp;
        for channel in 0..output.channels() {
            self.ramp = start;
            let samples = output.channel_mut(channel).iter_mut();
            for (sample, &from) in samples.zip(input.channel(channel)) {
                *sample = from * self.ramp.next();
            }
        }
    }
}
