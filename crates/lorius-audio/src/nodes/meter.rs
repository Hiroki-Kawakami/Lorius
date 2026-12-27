/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

use std::sync::Arc;
use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering};

use crate::{Buffer, Inputs, MAX_CHANNELS, Node, ProcessCx, Shape};

/// Over which the level is averaged, in seconds.
const SMOOTHING: f32 = 0.3;

/// Measures how loud its input is, and passes it on.
pub struct Meter(Arc<Levels>);

/// Reads a [`Meter`] from any thread. Clones share the peaks.
#[derive(Clone)]
pub struct MeterReader(Arc<Levels>);

/// How loud a channel is, where 1 is full scale.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Level {
    /// The highest sample since this was last read.
    pub peak: f32,
    /// The root of the mean square of the last 300 ms or so.
    pub rms: f32,
}

struct Levels {
    channels: AtomicUsize,
    peaks: [AtomicU32; MAX_CHANNELS],
    squares: [AtomicU32; MAX_CHANNELS],
}

impl Meter {
    pub fn new() -> (Self, MeterReader) {
        let levels = Arc::new(Levels {
            channels: AtomicUsize::new(0),
            peaks: [const { AtomicU32::new(0) }; MAX_CHANNELS],
            squares: [const { AtomicU32::new(0) }; MAX_CHANNELS],
        });
        (Self(Arc::clone(&levels)), MeterReader(levels))
    }
}

impl MeterReader {
    /// How many channels were measured last.
    pub fn channels(&self) -> usize {
        self.0.channels.load(Ordering::Relaxed)
    }

    /// Silence for channels there are not.
    pub fn level(&self, channel: usize) -> Level {
        if channel >= self.channels() {
            return Level::default();
        }
        let square = self.0.squares[channel].load(Ordering::Relaxed);
        Level {
            peak: f32::from_bits(self.0.peaks[channel].swap(0, Ordering::Relaxed)),
            rms: f32::from_bits(square).sqrt(),
        }
    }
}

impl Node for Meter {
    fn shape(&self) -> Shape {
        Shape::effect()
    }

    fn process(&mut self, cx: &ProcessCx, inputs: &Inputs, output: &mut Buffer) {
        if let Some(input) = inputs.first() {
            output.copy_from(input);
        }
        let levels = &self.0;
        levels.channels.store(output.channels(), Ordering::Relaxed);
        let frames = output.frames() as f32;
        let part = 1.0 - (-frames / (SMOOTHING * cx.rate() as f32)).exp();
        for channel in 0..output.channels() {
            let samples = output.channel(channel);
            let peak = samples.iter().fold(0.0f32, |peak, s| peak.max(s.abs()));
            // Bits of numbers from 0 up are in the order of the numbers.
            levels.peaks[channel].fetch_max(peak.to_bits(), Ordering::Relaxed);
            let mean = samples.iter().map(|s| s * s).sum::<f32>() / frames.max(1.0);
            let square = &levels.squares[channel];
            let old = f32::from_bits(square.load(Ordering::Relaxed));
            let new = old + (mean - old) * part;
            let new = if new < 1e-12 { 0.0 } else { new };
            square.store(new.to_bits(), Ordering::Relaxed);
        }
    }
}
