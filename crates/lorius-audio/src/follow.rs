/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

//! Reads sound that was made on another clock, at a speed that keeps it where it should be.

use std::ops::Range;

use crate::filter::Filter;
use crate::render::MAX_FRAMES;
use crate::{Buffer, HostTime, MAX_CHANNELS};

/// Parts per million of speed for each ms away from where the sound should be, and for each ms
/// and second of it.
const PROPORTIONAL: f64 = 200.0;
const INTEGRAL: f64 = 10.0;
const MAX_PPM: f64 = 1000.0;
/// Over which measured positions are averaged, in seconds.
const SMOOTHING: f64 = 0.5;
/// Further away than this on average, or that at once, the sound jumps to where it should be.
const JUMP: f64 = 0.010;
const JUMP_AT_ONCE: f64 = 0.100;
/// How long sound takes to fade in or out where it starts, breaks off or jumps, in seconds.
const FADE: f64 = 0.005;

/// Sound by index, as long as it is kept.
pub(crate) trait Supply {
    fn channels(&self) -> usize;

    fn range(&self) -> Range<u64>;

    /// Fills `samples`, interleaved, from `index` on. Returns false if some are gone.
    fn read(&self, index: u64, samples: &mut [f32]) -> bool;
}

/// A place between two samples.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Place {
    /// Below 0 before the first one.
    index: i64,
    /// 0 up to 1.
    part: f64,
}

impl Place {
    pub(crate) fn at(index: u64) -> Self {
        Self {
            index: index as i64,
            part: 0.0,
        }
    }

    pub(crate) fn after(self, samples: f64) -> Self {
        let total = self.part + samples;
        let whole = total.floor();
        Self {
            index: self.index.saturating_add(whole as i64),
            part: (total - whole).min(1.0 - f64::EPSILON),
        }
    }

    /// Samples from `other` to this.
    pub(crate) fn since(self, other: Self) -> f64 {
        self.index.saturating_sub(other.index) as f64 + (self.part - other.part)
    }
}

/// Where sound that comes at its own speed is at a time.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Line {
    pub(crate) index: u64,
    pub(crate) time: HostTime,
}

impl Line {
    pub(crate) fn at(self, time: HostTime, rate: f64) -> Place {
        Place::at(self.index).after(time.seconds_since(self.time) * rate)
    }

    pub(crate) fn time_of(self, index: u64, rate: u32) -> HostTime {
        let after = index as i64 - self.index as i64;
        let nanos = i128::from(after) * 1_000_000_000 / i128::from(rate);
        let time = i128::from(self.time.as_nanos()) + nanos;
        HostTime::from_nanos(u64::try_from(time).unwrap_or(0))
    }
}

/// One reading of the sound; there are two while it jumps.
#[derive(Clone, Copy)]
struct Voice {
    place: Place,
    /// 0 where it starts or broke off, up to 1.
    level: f32,
}

pub(crate) struct Follower {
    filter: Filter,
    /// Samples for each frame.
    ratio: f64,
    /// Of the sound that is read.
    rate: f64,
    fade: usize,
    samples: Vec<f32>,
    voice: Option<Voice>,
    /// The voice before a jump, and the frames left of its fade.
    leaving: Option<(Voice, usize)>,
    /// How far the voice is behind, in seconds.
    behind: f64,
    integral: f64,
}

impl Follower {
    pub(crate) fn new(channels: usize, from: u32, to: u32) -> Self {
        let filter = Filter::new(from, to);
        let ratio = f64::from(from) / f64::from(to);
        let most = (MAX_FRAMES as f64 * ratio * (1.0 + 2.0 * MAX_PPM * 1e-6)).ceil() as usize;
        Self {
            samples: vec![0.0; (most + filter.taps() + 2) * channels],
            filter,
            ratio,
            rate: f64::from(from),
            fade: (FADE * f64::from(to)) as usize,
            voice: None,
            leaving: None,
            behind: 0.0,
            integral: 0.0,
        }
    }

    /// Samples to stay behind the writer for `burst` frames to be there, `latency` seconds
    /// early.
    pub(crate) fn lag(&self, burst: usize, latency: f64) -> f64 {
        let ahead = self.filter.taps() / 2 + 1;
        burst as f64 * self.ratio + ahead as f64 + latency * self.rate
    }

    /// Samples a second.
    pub(crate) fn rate(&self) -> f64 {
        self.rate
    }

    /// The first sample that is still needed.
    pub(crate) fn needs(&self) -> Option<u64> {
        let place = self.voice?.place;
        Some((place.index - self.filter.before() as i64).max(0) as u64)
    }

    /// Goes on from `place` without a fade out.
    pub(crate) fn seek(&mut self, place: Place) {
        self.voice = Some(Voice { place, level: 0.0 });
        self.behind = 0.0;
    }

    /// The change of speed that is needed as it seems, in parts per million.
    pub(crate) fn ppm(&self) -> f64 {
        (PROPORTIONAL * self.behind * 1e3 + self.integral).clamp(-MAX_PPM, MAX_PPM)
    }

    /// Adds the next frames to `output`, of which the first should be that at `wanted`. What is
    /// not there is silent. Returns whether all was there.
    pub(crate) fn follow(
        &mut self,
        supply: &impl Supply,
        wanted: Place,
        output: &mut Buffer,
    ) -> bool {
        let frames = output.frames();
        let voice = self.voice.get_or_insert(Voice {
            place: wanted,
            level: 0.0,
        });
        if voice.level == 0.0 {
            voice.place = wanted;
            self.behind = 0.0;
        }
        let behind = wanted.since(voice.place) / self.rate;
        let elapsed = frames as f64 * self.ratio / self.rate;
        self.behind += (behind - self.behind) * elapsed / (SMOOTHING + elapsed);
        if (self.behind.abs() > JUMP || behind.abs() > JUMP_AT_ONCE) && self.leaving.is_none() {
            self.leaving = Some((*voice, self.fade));
            *voice = Voice {
                place: wanted,
                level: 0.0,
            };
            self.behind = 0.0;
        }
        self.integral += INTEGRAL * self.behind * 1e3 * elapsed;
        self.integral = self.integral.clamp(-MAX_PPM, MAX_PPM);
        let step = self.ratio * (1.0 + self.ppm() * 1e-6);
        let made = self.read(supply, step, output);
        if let Some(voice) = &mut self.voice {
            voice.place = voice.place.after(step * frames as f64);
        }
        made == frames
    }

    /// Adds the next frames at the speed of the sound itself, as far as they are there. Returns
    /// whether all were.
    pub(crate) fn go_on(&mut self, supply: &impl Supply, output: &mut Buffer) -> bool {
        let made = self.read(supply, self.ratio, output);
        if let Some(voice) = &mut self.voice {
            voice.place = voice.place.after(self.ratio * made as f64);
        }
        made == output.frames()
    }

    /// Forgets where it was, as there is no sound to follow now.
    pub(crate) fn rest(&mut self) {
        self.voice = None;
        self.leaving = None;
        self.behind = 0.0;
    }

    fn read(&mut self, supply: &impl Supply, step: f64, output: &mut Buffer) -> usize {
        let frames = output.frames();
        if let Some((mut voice, left)) = self.leaving.take() {
            let count = left.min(frames);
            let fall = voice.level / self.fade.max(1) as f32;
            let made = self.speak(supply, voice.place, step, count, output, |frame| {
                fall * (left - frame - 1) as f32
            });
            if made == count && left > count {
                voice.place = voice.place.after(step * count as f64);
                self.leaving = Some((voice, left - count));
            }
        }
        let Some(mut voice) = self.voice else {
            return 0;
        };
        let rise = 1.0 / self.fade.max(1) as f32;
        let there = self.there(supply, voice.place, step, frames);
        let fall = there - there.min(self.fade);
        let made = self.speak(supply, voice.place, step, there, output, |frame| {
            voice.level = if there == frames || frame < fall {
                (voice.level + rise).min(1.0)
            } else {
                voice.level * (there - frame - 1) as f32 / (there - frame) as f32
            };
            voice.level
        });
        if made < frames {
            voice.level = 0.0;
        }
        self.voice = Some(voice);
        made
    }

    /// How many of the frames from `place` on can be made.
    fn there(&self, supply: &impl Supply, place: Place, step: f64, frames: usize) -> usize {
        let range = supply.range();
        let last = range.end as i64 - (self.filter.taps() / 2) as i64;
        let room = last.saturating_sub(place.index) as f64 - place.part;
        if range.is_empty() || place.index < range.start as i64 || room <= 0.0 {
            return 0;
        }
        ((room / step).ceil() as usize).min(frames)
    }

    /// Adds `frames` from `place` on, at the level told for each. Returns how many it could.
    fn speak(
        &mut self,
        supply: &impl Supply,
        place: Place,
        step: f64,
        frames: usize,
        output: &mut Buffer,
        mut level: impl FnMut(usize) -> f32,
    ) -> usize {
        let frames = frames.min(self.there(supply, place, step, frames));
        if frames == 0 {
            return 0;
        }
        let channels = supply.channels();
        let last = place.after(step * (frames - 1) as f64);
        let count = (last.index - place.index) as usize + self.filter.taps();
        let samples = &mut self.samples[..count * channels];
        // What lies before the first sample there is counts as silence.
        let start = place.index - self.filter.before() as i64;
        let missing = (supply.range().start as i64 - start).max(0) as usize;
        let missing = missing.min(count);
        let (before, rest) = samples.split_at_mut(missing * channels);
        before.fill(0.0);
        if !supply.read((start + missing as i64) as u64, rest) {
            return 0;
        }
        let mut frame_of = [0.0; MAX_CHANNELS];
        let made = &mut frame_of[..channels];
        for frame in 0..frames {
            let at = place.after(step * frame as f64);
            let from = (at.index - place.index) as usize * channels;
            let around = &samples[from..from + self.filter.taps() * channels];
            if step == 1.0 && at.part == 0.0 {
                let from = self.filter.before() * channels;
                made.copy_from_slice(&around[from..from + channels]);
            } else {
                self.filter.at(around, at.part, made);
            }
            let level = level(frame);
            for (channel, sample) in made.iter().enumerate() {
                output.channel_mut(channel)[frame] += sample * level;
            }
        }
        frames
    }
}
