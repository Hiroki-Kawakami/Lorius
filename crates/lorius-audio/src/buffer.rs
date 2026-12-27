/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

/// Some frames of sound, the samples of each channel together. Full scale is -1 to 1, and
/// samples may go beyond.
pub struct Buffer {
    samples: Vec<f32>,
    channels: usize,
    frames: usize,
    capacity: usize,
}

impl Buffer {
    /// Room for `capacity` frames, of which none are there yet.
    pub(crate) fn new(channels: usize, capacity: usize) -> Self {
        Self {
            samples: vec![0.0; channels * capacity],
            channels,
            frames: 0,
            capacity,
        }
    }

    pub fn channels(&self) -> usize {
        self.channels
    }

    pub fn frames(&self) -> usize {
        self.frames
    }

    pub fn channel(&self, channel: usize) -> &[f32] {
        let start = channel * self.capacity;
        &self.samples[start..start + self.frames]
    }

    pub fn channel_mut(&mut self, channel: usize) -> &mut [f32] {
        let start = channel * self.capacity;
        &mut self.samples[start..start + self.frames]
    }

    /// Makes this `frames` of silence.
    pub(crate) fn silence(&mut self, frames: usize) {
        self.frames = frames;
        for channel in 0..self.channels {
            self.channel_mut(channel).fill(0.0);
        }
    }

    /// Copies what has as many channels.
    pub(crate) fn copy_from(&mut self, from: &Buffer) {
        for channel in 0..self.channels.min(from.channels) {
            self.channel_mut(channel)
                .copy_from_slice(from.channel(channel));
        }
    }

    /// Adds `from`, whose channels go where [`share`] tells.
    pub(crate) fn add(&mut self, from: &Buffer) {
        for to in 0..self.channels {
            for channel in 0..from.channels {
                let share = share(from.channels, self.channels, channel, to);
                if share != 0.0 {
                    let samples = self.channel_mut(to).iter_mut();
                    for (sample, &other) in samples.zip(from.channel(channel)) {
                        *sample += other * share;
                    }
                }
            }
        }
    }

    /// Fills this from interleaved samples with `channels` of their own.
    pub(crate) fn read_interleaved(&mut self, from: &[f32], channels: usize) {
        for to in 0..self.channels {
            for channel in 0..channels {
                let share = share(channels, self.channels, channel, to);
                if share != 0.0 {
                    let samples = from[channel..].iter().step_by(channels);
                    for (sample, &other) in self.channel_mut(to).iter_mut().zip(samples) {
                        *sample += other * share;
                    }
                }
            }
        }
    }

    /// Fills interleaved samples with `channels` of their own.
    pub(crate) fn write_interleaved(&self, to: &mut [f32], channels: usize) {
        to.fill(0.0);
        for channel in 0..self.channels {
            for other in 0..channels {
                let share = share(self.channels, channels, channel, other);
                if share != 0.0 {
                    let samples = to[other..].iter_mut().step_by(channels);
                    for (sample, &own) in samples.zip(self.channel(channel)) {
                        *sample += own * share;
                    }
                }
            }
        }
    }
}

/// How much of channel `channel` goes to channel `to` where nothing else is said: one channel
/// goes to all, all go to a single one in equal parts, and else each to its like.
pub(crate) fn share(channels: usize, outputs: usize, channel: usize, to: usize) -> f32 {
    if channels == 1 {
        1.0
    } else if outputs == 1 {
        1.0 / channels as f32
    } else if channel == to {
        1.0
    } else {
        0.0
    }
}
