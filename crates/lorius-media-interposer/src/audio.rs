/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

use std::ops::Range;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{Ordering, fence};
use std::time::Duration;

use crate::lock::Lock;
use crate::published::Published;
use crate::ring::{MARK_SPACING, Ring};
use crate::seat::Seat;
use crate::sync::reads::Timed;
use crate::{
    AudioFlow, Clock, Error, FlowDefinition, FlowKind, MediaTime, Result, Sample, Samples,
    SamplesMut,
};

/// Owns an audio flow for writing. Dropping it closes the flow, which stays in the domain,
/// inactive, until garbage is collected.
pub struct AudioWriter {
    definition: FlowDefinition,
    audio: AudioFlow,
    published: Published,
    /// The index of the last mark.
    marked: Option<u64>,
}

/// Reads the samples of an audio flow, by copying them.
pub struct AudioReader {
    definition: FlowDefinition,
    audio: AudioFlow,
    seat: Seat,
    clock: Option<Arc<dyn Clock>>,
}

pub(crate) fn audio_of(definition: &FlowDefinition) -> Result<AudioFlow> {
    match &definition.kind {
        FlowKind::Audio(audio) => Ok(audio.clone()),
        _ => Err(Error::Unsupported("reading or writing grains as audio")),
    }
}

impl AudioWriter {
    pub(crate) fn start(definition: FlowDefinition, flow_dir: PathBuf, lock: Lock) -> Result<Self> {
        let audio = audio_of(&definition)?;
        let (published, ()) = Published::start(&definition, flow_dir, lock, |_, _| Ok(()))?;
        Ok(Self {
            definition,
            audio,
            published,
            marked: None,
        })
    }

    pub fn definition(&self) -> &FlowDefinition {
        &self.definition
    }

    /// One past the last sample written, which is the least index to write to next. 0 at first.
    pub fn next_index(&self) -> u64 {
        self.published.ring.header().latest.load(Ordering::Relaxed)
    }

    /// Writes samples of the flow's own format to `index` and on, for readers to see at once.
    /// Indexes may skip; what is skipped cannot be read. `time` is when the first sample was
    /// captured or made, by the clock of the flow: `None` if that has none, and only then.
    ///
    /// Never waits, locks or allocates, so an audio callback can call it.
    pub fn write<T: Sample>(
        &mut self,
        index: u64,
        time: Option<MediaTime>,
        samples: Samples<T>,
    ) -> Result<()> {
        let audio = &self.audio;
        if !T::is_stored_as(audio.format) {
            return Err(Error::InvalidSamples("samples of another format"));
        }
        if time.is_some() != self.definition.clock.is_some() {
            return Err(match time {
                Some(_) => Error::NoClock,
                None => Error::InvalidSamples("samples without a time in a flow with a clock"),
            });
        }
        let channels = audio.channels as usize;
        let count = samples.count(channels)?;
        if count > audio.max_write as usize {
            return Err(Error::InvalidSamples("more samples at once than max_write"));
        }
        let written = self.next_index();
        let end = index.checked_add(count as u64);
        let Some(end) = end.filter(|_| index >= written) else {
            return Err(Error::IndexNotIncreasing(index));
        };
        if count == 0 {
            return Ok(());
        }

        let ring = &self.published.ring;
        let header = ring.header();
        // Readers look at this after they copied samples, so it has to show before any of those
        // is overwritten.
        header.writing.store(end, Ordering::Relaxed);
        fence(Ordering::Release);
        let follows = self.marked.is_some_and(|marked| {
            index == written && (time.is_none() || index - marked < MARK_SPACING)
        });
        if !follows {
            let skipped_from = self.marked.map_or(index, |_| written);
            mark(ring, index, skipped_from, time);
            self.marked = Some(index);
        }
        for channel in 0..channels {
            let track = ring.track(audio, channel);
            match samples {
                Samples::Interleaved(all) => {
                    track.store(index, all[channel..].iter().step_by(channels).copied());
                }
                Samples::Planar(all) => track.store(index, all[channel].iter().copied()),
            }
        }
        header.latest.store(end, Ordering::Release);
        ring.notify_waiting(&self.published.bell);
        Ok(())
    }
}

fn mark(ring: &Ring, index: u64, skipped_from: u64, time: Option<MediaTime>) {
    let time = time.map_or(0, MediaTime::as_nanos);
    let header = ring.header();
    let number = header.marks.load(Ordering::Relaxed);
    header.marks_begun.store(number + 1, Ordering::Relaxed);
    fence(Ordering::Release);
    let mark = ring.mark(number);
    mark.index.store(index, Ordering::Relaxed);
    mark.skipped_from.store(skipped_from, Ordering::Relaxed);
    mark.time.store(time, Ordering::Relaxed);
    header.marks.store(number + 1, Ordering::Release);
}

/// A [`Mark`](crate::ring::Mark) as it was read.
#[derive(Clone, Copy)]
struct Marked {
    index: u64,
    skipped_from: u64,
    time: MediaTime,
}

impl AudioReader {
    pub(crate) fn open(
        definition: FlowDefinition,
        seat: Seat,
        clock: Option<Arc<dyn Clock>>,
    ) -> Result<Self> {
        Ok(Self {
            audio: audio_of(&definition)?,
            definition,
            seat,
            clock,
        })
    }

    pub fn definition(&self) -> &FlowDefinition {
        &self.definition
    }

    /// The clock of the times that samples have. Fails with [`Error::NoClock`] if the flow has
    /// none, or one the instance was not given.
    pub fn clock(&self) -> Result<&Arc<dyn Clock>> {
        self.clock.as_ref().ok_or(Error::NoClock)
    }

    /// False once the writer has closed the ring or ended without closing it. No sample comes
    /// after that; a new writer of the flow starts a ring that needs a new reader.
    pub fn is_active(&self) -> bool {
        self.seat.is_active()
    }

    /// The samples that can be read, but for those the writer skipped. Starts `history` samples
    /// before the end at most, though some before that may be there a little longer.
    pub fn available(&self) -> Range<u64> {
        let end = self.end();
        let mut first = end;
        for mark in self.marks() {
            first = mark.index.min(end);
        }
        let start = end.saturating_sub(u64::from(self.audio.history));
        start.max(first)..end
    }

    /// Fills `samples` with those from `index` on, waiting up to `timeout` until all of them are
    /// committed. They are read as the type the flow stores, or any format as `f32`. Fails with
    /// [`Error::SamplesUnavailable`] if some were skipped or already overwritten; `samples` hold
    /// anything then.
    pub fn read<T: Sample>(
        &self,
        index: u64,
        mut samples: SamplesMut<T>,
        timeout: Duration,
    ) -> Result<()> {
        self.seat.wait(timeout, || {
            not_ready_is_none(self.read_non_blocking(index, reborrow(&mut samples)))
        })
    }

    /// Fails with [`Error::SamplesNotReady`] instead of waiting. Never locks or allocates, so an
    /// audio callback can call it.
    pub fn read_non_blocking<T: Sample>(&self, index: u64, samples: SamplesMut<T>) -> Result<()> {
        let audio = &self.audio;
        if !T::reads(audio.format) {
            return Err(Error::InvalidSamples("samples of another format"));
        }
        let channels = audio.channels as usize;
        let count = samples.count(channels)?;
        if count > audio.history as usize {
            return Err(Error::InvalidSamples("more samples at once than history"));
        }
        let end = index.saturating_add(count as u64);
        if end > self.end() {
            return Err(Error::SamplesNotReady(index));
        }
        if count == 0 {
            return Ok(());
        }
        self.check_whole(index, end)?;
        let ring = &self.seat.ring;
        match samples {
            SamplesMut::Interleaved(all) => {
                for channel in 0..channels {
                    let track = ring.track(audio, channel);
                    track.load(index, all[channel..].iter_mut().step_by(channels));
                }
            }
            SamplesMut::Planar(all) => {
                for (channel, one) in all.iter_mut().enumerate() {
                    ring.track(audio, channel).load(index, one.iter_mut());
                }
            }
        }
        fence(Ordering::Acquire);
        let writing = ring.header().writing.load(Ordering::Relaxed);
        if index.saturating_add(self.capacity()) < writing {
            return Err(Error::SamplesUnavailable(index));
        }
        Ok(())
    }

    /// As [`read`](Self::read), from the sample at `time` on. Returns its index.
    pub fn read_at<T: Sample>(
        &self,
        time: MediaTime,
        mut samples: SamplesMut<T>,
        timeout: Duration,
    ) -> Result<u64> {
        self.seat.wait(timeout, || {
            not_ready_is_none(self.read_at_non_blocking(time, reborrow(&mut samples)))
        })
    }

    /// Fails with [`Error::TimeNotReady`] or [`Error::SamplesNotReady`] instead of waiting.
    pub fn read_at_non_blocking<T: Sample>(
        &self,
        time: MediaTime,
        samples: SamplesMut<T>,
    ) -> Result<u64> {
        let index = self.index_at(time)?;
        self.read_non_blocking(index, samples)?;
        Ok(index)
    }

    /// The time of sample `index`, counted from the time given for a sample shortly before it.
    pub fn time_of(&self, index: u64) -> Result<MediaTime> {
        self.check_clock()?;
        if index >= self.end() {
            return Err(Error::SamplesNotReady(index));
        }
        self.check_whole(index, index + 1)?;
        let mark = self.marks().find(|mark| mark.index <= index);
        let mark = mark.ok_or(Error::SamplesUnavailable(index))?;
        let rate = self.audio.sample_rate;
        Ok(mark.time.after_samples(index - mark.index, rate))
    }

    /// The sample at `time`. Fails with [`Error::TimeNotReady`] if it is not committed yet.
    pub fn index_at(&self, time: MediaTime) -> Result<u64> {
        self.check_clock()?;
        let end = self.end();
        let mut next: Option<Marked> = None;
        for mark in self.marks().filter(|mark| mark.index < end) {
            if mark.time > time {
                next = Some(mark);
                continue;
            }
            let after = time.samples_since(mark.time, self.audio.sample_rate);
            let index = mark.index.saturating_add(after);
            return match next {
                None if index >= end => Err(Error::TimeNotReady(time)),
                // Samples came slower than their rate, so none is as late as this.
                Some(next) if index >= next.index && next.skipped_from == next.index => {
                    Ok(next.index - 1)
                }
                Some(next) if index >= next.skipped_from => Err(Error::SamplesUnavailable(index)),
                _ => Ok(index),
            };
        }
        Err(match next {
            Some(_) => Error::TimeUnavailable(time),
            None => Error::TimeNotReady(time),
        })
    }

    fn check_clock(&self) -> Result<()> {
        match self.definition.clock {
            Some(_) => Ok(()),
            None => Err(Error::NoClock),
        }
    }

    fn end(&self) -> u64 {
        self.seat.ring.header().latest.load(Ordering::Acquire)
    }

    /// Samples the ring holds of each channel.
    fn capacity(&self) -> u64 {
        u64::from(self.audio.history) + u64::from(self.audio.max_write)
    }

    /// The marks that are there, latest first.
    fn marks(&self) -> impl Iterator<Item = Marked> {
        let ring = &self.seat.ring;
        let header = ring.header();
        let count = ring.slot_count() as u64;
        let end = header.marks.load(Ordering::Acquire);
        let numbers = (end.saturating_sub(count)..end).rev();
        numbers.map_while(move |number| {
            let mark = ring.mark(number);
            let marked = Marked {
                index: mark.index.load(Ordering::Relaxed),
                skipped_from: mark.skipped_from.load(Ordering::Relaxed),
                time: MediaTime::from_nanos(mark.time.load(Ordering::Relaxed)),
            };
            fence(Ordering::Acquire);
            let begun = header.marks_begun.load(Ordering::Relaxed);
            (begun <= number + count).then_some(marked)
        })
    }

    /// Whether all samples from `start` to `end` were written.
    fn check_whole(&self, start: u64, end: u64) -> Result<()> {
        for mark in self.marks() {
            if mark.index <= start {
                return Ok(());
            }
            if mark.skipped_from < end && mark.skipped_from < mark.index {
                break;
            }
        }
        Err(Error::SamplesUnavailable(start))
    }
}

impl Timed for AudioReader {
    fn definition(&self) -> &FlowDefinition {
        self.definition()
    }

    fn wait_for(&self, time: MediaTime, timeout: Duration) -> Result<()> {
        self.seat.wait(timeout, || {
            let end = self.end();
            let Some(last) = self.marks().find(|mark| mark.index < end) else {
                return Ok(None);
            };
            let until = time.samples_since(last.time, self.audio.sample_rate);
            Ok((last.index.saturating_add(until) <= end).then_some(()))
        })
    }
}

fn reborrow<'s, 'b, T>(samples: &'s mut SamplesMut<'_, 'b, T>) -> SamplesMut<'s, 'b, T> {
    match samples {
        SamplesMut::Interleaved(all) => SamplesMut::Interleaved(all),
        SamplesMut::Planar(all) => SamplesMut::Planar(all),
    }
}

fn not_ready_is_none<T>(read: Result<T>) -> Result<Option<T>> {
    match read {
        Ok(value) => Ok(Some(value)),
        Err(Error::SamplesNotReady(_) | Error::TimeNotReady(_)) => Ok(None),
        Err(e) => Err(e),
    }
}
