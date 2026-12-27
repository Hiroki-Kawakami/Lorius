/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

use std::ops::Range;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering, fence};

use crate::follow::{Line, Supply};
use crate::shared::Together;
use crate::{HostTime, Sample};

/// The latest sound of one thread, for another to read by index.
pub(crate) struct Ring {
    samples: Box<[AtomicU32]>,
    channels: usize,
    capacity: u64,
    /// One past the last frame that may be overwritten by now.
    writing: AtomicU64,
    latest: AtomicU64,
    /// The first frame the reader still needs, for writers that wait for it.
    read: AtomicU64,
    /// The first frame of the last block, when it was written, and the time of its sound.
    block: Together<3>,
    ended: AtomicBool,
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct Block {
    index: u64,
    written: HostTime,
    time: HostTime,
}

impl Block {
    pub(crate) fn written(self) -> Line {
        Line {
            index: self.index,
            time: self.written,
        }
    }

    pub(crate) fn heard(self) -> Line {
        Line {
            index: self.index,
            time: self.time,
        }
    }
}

impl Ring {
    pub(crate) fn new(channels: usize, frames: usize) -> Self {
        let samples = (0..channels * frames).map(|_| AtomicU32::new(0));
        Self {
            samples: samples.collect(),
            channels,
            capacity: frames as u64,
            writing: AtomicU64::new(0),
            latest: AtomicU64::new(0),
            read: AtomicU64::new(0),
            block: Together::new(),
            ended: AtomicBool::new(false),
        }
    }

    pub(crate) fn capacity(&self) -> u64 {
        self.capacity
    }

    /// Adds interleaved frames, over those that were there longest. Only one thread may call it.
    pub(crate) fn write<T: Sample>(&self, samples: &[T], written: HostTime, time: HostTime) {
        let index = self.latest.load(Ordering::Relaxed);
        let end = index + (samples.len() / self.channels) as u64;
        // The reader looks at this after it copied, so it has to show before any sample does.
        self.writing.store(end, Ordering::Relaxed);
        fence(Ordering::Release);
        let (first, second) = self.places(index, samples.len());
        for (to, sample) in first.iter().chain(second).zip(samples) {
            to.store(sample.to_float().to_bits(), Ordering::Relaxed);
        }
        self.block
            .write([index, written.as_nanos(), time.as_nanos()]);
        self.latest.store(end, Ordering::Release);
    }

    /// Fills `samples`, interleaved, from frame `index` on. Returns false if some are gone.
    pub(crate) fn read_as<T: Sample>(&self, index: u64, samples: &mut [T]) -> bool {
        if samples.len() > self.samples.len() {
            return false;
        }
        let (first, second) = self.places(index, samples.len());
        for (sample, from) in samples.iter_mut().zip(first.iter().chain(second)) {
            *sample = T::from_float(f32::from_bits(from.load(Ordering::Relaxed)));
        }
        fence(Ordering::Acquire);
        self.writing.load(Ordering::Relaxed) <= index + self.capacity
    }

    pub(crate) fn block(&self) -> Option<Block> {
        let [index, written, time] = self.block.read()?;
        Some(Block {
            index,
            written: HostTime::from_nanos(written),
            time: HostTime::from_nanos(time),
        })
    }

    pub(crate) fn latest(&self) -> u64 {
        self.latest.load(Ordering::Acquire)
    }

    pub(crate) fn set_read(&self, index: u64) {
        self.read.store(index, Ordering::Release);
    }

    pub(crate) fn read_up_to(&self) -> u64 {
        self.read.load(Ordering::Acquire)
    }

    pub(crate) fn end(&self) {
        self.ended.store(true, Ordering::Release);
    }

    pub(crate) fn has_ended(&self) -> bool {
        self.ended.load(Ordering::Acquire)
    }

    /// Where `count` samples from frame `index` on are.
    fn places(&self, index: u64, count: usize) -> (&[AtomicU32], &[AtomicU32]) {
        let start = (index % self.capacity) as usize * self.channels;
        let first = count.min(self.samples.len() - start);
        let first_part = &self.samples[start..start + first];
        (first_part, &self.samples[..count - first])
    }
}

impl Supply for Ring {
    fn channels(&self) -> usize {
        self.channels
    }

    fn range(&self) -> Range<u64> {
        let end = self.latest();
        end.saturating_sub(self.capacity)..end
    }

    fn read(&self, index: u64, samples: &mut [f32]) -> bool {
        self.read_as(index, samples)
    }
}
