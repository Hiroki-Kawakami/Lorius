/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

use std::sync::{Arc, OnceLock};
use std::thread;
use std::time::{Duration, Instant};

use crate::device::check_channels;
use crate::follow::{Follower, Place, Supply};
use crate::ring::Ring;
use crate::{Buffer, Error, HostTime, Inputs, Node, ProcessCx, Result, Sample, Shape};

/// Room beyond the capacity, for silence after the end of the sound: a source makes each frame
/// from some that follow it.
const TAIL: usize = 2048;
/// The longest a waiting writer or reader sleeps at once.
const POLL: Duration = Duration::from_millis(5);
/// After this long without a write, a source that keeps up with its writer waits for it anew.
pub(crate) const GONE: f64 = 0.5;

/// Makes a source of what another thread writes, `rate` frames a second. It plays at that speed
/// as soon as there is something, and is silent while there is nothing.
pub fn fifo(channels: usize, rate: u32, capacity: Duration) -> Result<(FifoWriter, FifoSource)> {
    check_channels(channels)?;
    if rate == 0 {
        return Err(Error::InvalidConfig("the rate of a fifo is above 0"));
    }
    let frames = frames_in(capacity, rate).max(1);
    let ring = Arc::new(Ring::new(channels, frames + TAIL));
    let writer = FifoWriter {
        ring: Arc::clone(&ring),
        rate,
        frames,
    };
    let source = FifoSource {
        ring,
        rate,
        pace: Pace::Own { prefill: 0 },
        follower: None,
        playing: false,
    };
    Ok((writer, source))
}

fn frames_in(duration: Duration, rate: u32) -> usize {
    (duration.as_secs_f64() * f64::from(rate)).ceil() as usize
}

/// Dropping this ends the sound once all is played.
pub struct FifoWriter {
    ring: Arc<Ring>,
    rate: u32,
    frames: usize,
}

impl FifoWriter {
    /// Adds as many of the interleaved frames as there is room for, and tells how many.
    pub fn write<T: Sample>(&mut self, samples: &[T]) -> usize {
        let channels = self.ring.channels();
        let count = (samples.len() / channels).min(self.room());
        if count > 0 {
            let now = HostTime::now();
            self.ring.write(&samples[..count * channels], now, now);
        }
        count
    }

    /// Adds all of the frames, waiting while there is no room. Fails with [`Error::Timeout`]
    /// after `timeout`, having written some, and with [`Error::Closed`] without the source.
    pub fn write_all<T: Sample>(&mut self, mut samples: &[T], timeout: Duration) -> Result<()> {
        let end = Instant::now() + timeout;
        loop {
            samples = &samples[self.write(samples) * self.ring.channels()..];
            if samples.is_empty() {
                return Ok(());
            }
            if Arc::strong_count(&self.ring) == 1 {
                return Err(Error::Closed);
            }
            let left = end.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Err(Error::Timeout);
            }
            thread::sleep(POLL.min(left));
        }
    }

    /// Frames that can be written now.
    pub fn room(&self) -> usize {
        self.frames.saturating_sub(self.waiting())
    }

    /// How long what is written and not played yet lasts.
    pub fn buffered(&self) -> Duration {
        Duration::from_secs_f64(self.waiting() as f64 / f64::from(self.rate))
    }

    #[cfg(test)]
    pub(crate) fn ring_for_tests(&self) -> &Ring {
        &self.ring
    }

    fn waiting(&self) -> usize {
        (self.ring.latest() - self.ring.read_up_to()) as usize
    }
}

impl Drop for FifoWriter {
    fn drop(&mut self) {
        let now = HostTime::now();
        let tail = vec![0.0f32; TAIL * self.ring.channels()];
        self.ring.write(&tail, now, now);
        self.ring.end();
    }
}

/// See [`fifo`].
pub struct FifoSource {
    ring: Arc<Ring>,
    rate: u32,
    pace: Pace,
    follower: Option<Follower>,
    playing: bool,
}

enum Pace {
    Own { prefill: usize },
    Writer { latency: f64 },
}

impl FifoSource {
    /// Waits for this much before it plays, at first and after it ran out.
    pub fn prefill(self, duration: Duration) -> Self {
        let most = self.ring.capacity() as usize - TAIL;
        let prefill = frames_in(duration, self.rate).min(most);
        let pace = Pace::Own { prefill };
        Self { pace, ..self }
    }

    /// Keeps up with a writer that writes as the sound comes to it, by a clock of its own. The
    /// speed changes so little that it is not heard. `latency` is how much later than usual
    /// a write may come without a gap.
    pub fn live(self, latency: Duration) -> Self {
        let latency = latency.as_secs_f64();
        let pace = Pace::Writer { latency };
        Self { pace, ..self }
    }
}

impl Node for FifoSource {
    fn shape(&self) -> Shape {
        Shape::source(self.ring.channels())
    }

    fn prepare(&mut self, rate: u32, _: usize) -> Result<()> {
        self.follower = Some(Follower::new(self.ring.channels(), self.rate, rate));
        Ok(())
    }

    fn process(&mut self, cx: &ProcessCx, _: &Inputs, output: &mut Buffer) {
        let Some(follower) = &mut self.follower else {
            return;
        };
        match self.pace {
            Pace::Own { prefill } => {
                if !self.playing {
                    let start = self.ring.read_up_to();
                    let there = (self.ring.latest() - start) as usize;
                    if there == 0 || there < prefill && !self.ring.has_ended() {
                        return;
                    }
                    if follower.needs().is_none() {
                        follower.seek(Place::at(start));
                    }
                    self.playing = true;
                }
                self.playing = follower.go_on(&*self.ring, output);
            }
            Pace::Writer { latency } => keep_up(follower, &self.ring, latency, cx, output),
        }
        if let Some(needs) = follower.needs() {
            self.ring.set_read(needs.min(self.ring.latest()));
        }
    }
}

/// Plays a ring as its writer writes it, `latency` seconds later than it could be at best.
pub(crate) fn keep_up(
    follower: &mut Follower,
    ring: &Ring,
    latency: f64,
    cx: &ProcessCx,
    output: &mut Buffer,
) {
    let block = ring.block().map(|block| block.written());
    let Some(block) = block.filter(|block| cx.now.seconds_since(block.time) < GONE) else {
        return follower.rest();
    };
    let written = block.at(cx.now, follower.rate());
    let wanted = written.after(-follower.lag(cx.burst, latency));
    follower.follow(ring, wanted, output);
}

/// Makes a sink that another thread reads the sound of.
pub fn fifo_sink(channels: usize, capacity: Duration) -> Result<(FifoSink, FifoReader)> {
    check_channels(channels)?;
    let shared = Arc::new(OnceLock::new());
    let sink = FifoSink {
        shared: Arc::clone(&shared),
        channels,
        capacity,
        samples: Vec::new(),
    };
    let reader = FifoReader {
        shared,
        channels,
        next: 0,
        lost: 0,
    };
    Ok((sink, reader))
}

/// The ring and its rate, once the sink is in a section.
type Drain = OnceLock<(Ring, u32)>;

/// See [`fifo_sink`]. It never waits for its reader, which loses what it leaves for too long.
pub struct FifoSink {
    shared: Arc<Drain>,
    channels: usize,
    capacity: Duration,
    samples: Vec<f32>,
}

impl Node for FifoSink {
    fn shape(&self) -> Shape {
        Shape::sink()
    }

    fn prepare(&mut self, rate: u32, max_frames: usize) -> Result<()> {
        // What is being written cannot be read.
        let frames = frames_in(self.capacity, rate) + max_frames;
        let _ = self.shared.set((Ring::new(self.channels, frames), rate));
        self.samples = vec![0.0; self.channels * max_frames];
        Ok(())
    }

    fn process(&mut self, cx: &ProcessCx, inputs: &Inputs, output: &mut Buffer) {
        let samples = &mut self.samples[..output.frames() * self.channels];
        match inputs.first() {
            Some(input) => input.write_interleaved(samples, self.channels),
            None => samples.fill(0.0),
        }
        if let Some((ring, _)) = self.shared.get() {
            ring.write(samples, cx.now, cx.time());
        }
    }
}

impl Drop for FifoSink {
    fn drop(&mut self) {
        if let Some((ring, _)) = self.shared.get() {
            ring.end();
        }
    }
}

/// Reads what goes to a [`FifoSink`].
pub struct FifoReader {
    shared: Arc<Drain>,
    channels: usize,
    next: u64,
    lost: u64,
}

impl FifoReader {
    /// Frames a second, which is that of the section. `None` before the sink is in one.
    pub fn rate(&self) -> Option<u32> {
        self.shared.get().map(|&(_, rate)| rate)
    }

    /// Fills interleaved frames with the next ones there are, and tells how many.
    pub fn read<T: Sample>(&mut self, samples: &mut [T]) -> usize {
        let Some((ring, _)) = self.shared.get() else {
            return 0;
        };
        loop {
            let range = ring.range();
            if self.next < range.start {
                self.lost += range.start - self.next;
                self.next = range.start;
            }
            let count = (samples.len() / self.channels).min((range.end - self.next) as usize);
            if ring.read_as(self.next, &mut samples[..count * self.channels]) {
                self.next += count as u64;
                return count;
            }
        }
    }

    /// Fills all of `samples`, waiting for them. Fails with [`Error::Timeout`] after `timeout`,
    /// having read some, and with [`Error::Closed`] once the sink is gone and all is read.
    pub fn read_all<T: Sample>(&mut self, mut samples: &mut [T], timeout: Duration) -> Result<()> {
        let end = Instant::now() + timeout;
        loop {
            let ended = match self.shared.get() {
                Some((ring, _)) => ring.has_ended(),
                None => Arc::strong_count(&self.shared) == 1,
            };
            let count = self.read(samples);
            samples = &mut samples[count * self.channels..];
            if samples.is_empty() {
                return Ok(());
            }
            if ended && count == 0 {
                return Err(Error::Closed);
            }
            let left = end.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Err(Error::Timeout);
            }
            thread::sleep(POLL.min(left));
        }
    }

    /// The time of the next frame to read: when it is heard, or was recorded. `None` before
    /// there was any.
    pub fn time(&self) -> Option<HostTime> {
        let (ring, rate) = self.shared.get()?;
        Some(ring.block()?.heard().time_of(self.next, *rate))
    }

    /// How many frames were overwritten before they were read.
    pub fn lost(&self) -> u64 {
        self.lost
    }
}
