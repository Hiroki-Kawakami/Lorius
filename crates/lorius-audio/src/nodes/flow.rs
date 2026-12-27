/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

//! Plays and writes audio flows of `lorius-media-interposer`.

use std::ops::Range;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::time::{Duration, Instant};

use lorius_media_interposer::{
    AudioFlow, AudioReader, AudioWriter, Clock, ClockId, Error as FlowError, FlowId, FlowKind,
    HostClock, Instance, MediaTime, SampleFormat, Samples, SamplesMut, TaiClock,
};

use super::fifo::GONE;
use crate::device::check_channels;
use crate::follow::{Follower, Line, Place, Supply};
use crate::render::MAX_FRAMES;
use crate::sample::converted::Converted;
use crate::shared::{Handoff, Together};
use crate::{Buffer, Error, HostTime, Inputs, Node, ProcessCx, Result, Shape, Upkeep};

/// Between attempts to open a flow.
const CHECK_INTERVAL: Duration = Duration::from_millis(250);
/// How much later than usual samples of a flow may come without a gap where no delay is given,
/// in seconds.
const LATENCY: f64 = 0.005;
/// How long it is watched when samples come before they play without a delay, in seconds.
const WATCHED: f64 = 0.2;
/// Over which that is averaged from then on, in seconds.
const ARRIVALS: f64 = 5.0;
/// Samples that come this much sooner or later than expected are watched anew, in seconds.
const STARTED_AGAIN: f64 = 0.1;

/// A clock as the audio thread knows it, which must not call it: a time of it, and that of the
/// system at the same moment.
struct ClockTimes {
    clock: Arc<dyn Clock>,
    times: Together<2>,
}

impl ClockTimes {
    fn new(clock: Arc<dyn Clock>) -> Self {
        Self {
            clock,
            times: Together::new(),
        }
    }

    fn update(&self) -> std::result::Result<(), FlowError> {
        let (time, host) = self.clock.now_with_host()?;
        self.times.write([time.as_nanos(), host.as_nanos()]);
        Ok(())
    }

    fn at(&self, host: HostTime) -> Option<MediaTime> {
        let [time, at] = self.times.read()?;
        let since = i128::from(host.as_nanos()) - i128::from(at);
        let time = u64::try_from(i128::from(time) + since).unwrap_or(0);
        Some(MediaTime::from_nanos(time))
    }
}

/// Plays the sound of a flow, as soon as it can or as [`delay`](Self::delay) tells. It is silent
/// while the flow has no writer, and goes on with the next one.
pub struct FlowAudio {
    domain: PathBuf,
    flow: FlowId,
    channels: usize,
    delay: Option<Duration>,
    clocks: Vec<(ClockId, Arc<dyn Clock>)>,
    shared: Arc<Shared>,
    rate: u32,
    open: Option<Box<Open>>,
}

struct Shared {
    open: Handoff<Open>,
    /// Whether samples without a time were played where there is a delay.
    untimed: AtomicBool,
}

pub fn flow_audio(domain: impl Into<PathBuf>, flow: FlowId) -> FlowAudio {
    FlowAudio {
        domain: domain.into(),
        flow,
        channels: 2,
        delay: None,
        clocks: Vec::new(),
        shared: Arc::new(Shared {
            open: Handoff::new(),
            untimed: AtomicBool::new(false),
        }),
        rate: 0,
        open: None,
    }
}

impl FlowAudio {
    /// Has each sample heard `delay` after its time, by the clock of the flow. Flows of the same
    /// clock that are given the same delay are heard together, and video can be shown along with
    /// them.
    ///
    /// It has to be longer than samples take to come and the device takes to play them, and the
    /// flow's `history` has to cover it. Where samples have no time, as without the clock, they
    /// play as soon as they can and why is logged.
    pub fn delay(self, delay: Duration) -> Self {
        let delay = Some(delay);
        Self { delay, ..self }
    }

    /// Gives the clock that flows name `id`. [`delay`](Self::delay) needs it unless the flow is
    /// on a clock of the system.
    pub fn clock(mut self, id: impl Into<ClockId>, clock: Arc<dyn Clock>) -> Self {
        self.clocks.push((id.into(), clock));
        self
    }

    /// How many channels come out, whatever the flow has. It is 2 unless told otherwise.
    pub fn channels(self, channels: usize) -> Self {
        Self { channels, ..self }
    }
}

/// A flow with a writer.
struct Open {
    source: Source,
    follower: Follower,
    clock: Option<Arc<ClockTimes>>,
    /// The sound of the flow with its own channels.
    made: Buffer,
    end: Option<u64>,
    arrivals: Option<Arrivals>,
}

/// When samples come. That is only seen once a block, so it takes many to tell.
struct Arrivals {
    line: Line,
    first: HostTime,
    last: HostTime,
    count: u32,
}

impl Arrivals {
    fn note(before: Option<Self>, seen: Line, rate: f64) -> Self {
        let went_on = before.and_then(|before| {
            let passed = seen.time.seconds_since(before.last);
            let share = (passed / ARRIVALS).max(1.0 / f64::from(before.count + 1));
            let ahead = before.line.at(seen.time, rate).since(Place::at(seen.index)) / rate;
            let left = (ahead * (1.0 - share.min(1.0)) * 1e9) as i64;
            let time = seen.time.as_nanos().saturating_add_signed(-left);
            (ahead.abs() < STARTED_AGAIN).then_some(Self {
                line: Line {
                    index: seen.index,
                    time: HostTime::from_nanos(time),
                },
                last: seen.time,
                count: before.count.saturating_add(1),
                ..before
            })
        });
        went_on.unwrap_or(Self {
            line: seen,
            first: seen.time,
            last: seen.time,
            count: 1,
        })
    }
}

struct Source {
    reader: Arc<AudioReader>,
    channels: usize,
    rate: u32,
}

impl Supply for Source {
    fn channels(&self) -> usize {
        self.channels
    }

    fn range(&self) -> Range<u64> {
        self.reader.available()
    }

    fn read(&self, index: u64, samples: &mut [f32]) -> bool {
        self.reader
            .read_non_blocking(index, SamplesMut::Interleaved(samples))
            .is_ok()
    }
}

impl Source {
    /// The place of the flow at `time`, which may be yet to come. `None` if it is gone.
    fn at(&self, time: MediaTime) -> std::result::Result<Option<Place>, FlowError> {
        let end = self.reader.available().end;
        let index = match self.reader.index_at(time) {
            Ok(index) => index,
            Err(FlowError::TimeNotReady(_)) if end > 0 => end - 1,
            Err(FlowError::TimeNotReady(_)) => return Ok(None),
            Err(FlowError::TimeUnavailable(_) | FlowError::SamplesUnavailable(_)) => {
                return Ok(None);
            }
            Err(e) => return Err(e),
        };
        let from = match self.reader.time_of(index) {
            Ok(from) => from,
            Err(FlowError::NoClock) => return Err(FlowError::NoClock),
            Err(_) => return Ok(None),
        };
        let nanos = i128::from(time.as_nanos()) - i128::from(from.as_nanos());
        let samples = nanos as f64 * 1e-9 * f64::from(self.rate);
        // Between two samples, unless it is after all of them.
        let samples = if index + 1 < end {
            samples.clamp(-1.0, 1.0)
        } else {
            samples
        };
        Ok(Some(Place::at(index).after(samples)))
    }
}

impl Open {
    fn process(
        &mut self,
        cx: &ProcessCx,
        delay: Option<Duration>,
        untimed: &AtomicBool,
        output: &mut Buffer,
    ) {
        self.note_arrival(cx.now);
        self.made.silence(output.frames());
        let due = delay.and_then(|delay| {
            let heard = self.clock.as_ref()?.at(cx.time())?;
            self.source.at(heard.saturating_sub(delay)).ok()
        });
        let wanted = match due {
            Some(due) => due,
            None => {
                if delay.is_some() {
                    untimed.store(true, Ordering::Relaxed);
                }
                let arrivals = self.arrivals.as_ref();
                let watched = |a: &&Arrivals| cx.now.seconds_since(a.first) >= WATCHED;
                arrivals.filter(watched).map(|arrivals| {
                    let lag = self.follower.lag(2 * cx.burst, LATENCY);
                    let now = arrivals.line.at(cx.now, self.follower.rate());
                    now.after(-lag)
                })
            }
        };
        match wanted {
            Some(wanted) => {
                self.follower.follow(&self.source, wanted, &mut self.made);
            }
            None => self.follower.rest(),
        }
        output.add(&self.made);
    }

    fn note_arrival(&mut self, now: HostTime) {
        let goes_on = |arrivals: &Arrivals| now.seconds_since(arrivals.last) < GONE;
        self.arrivals = self.arrivals.take().filter(goes_on);
        let end = self.source.reader.available().end;
        if let Some(before) = self.end.filter(|&before| before != end) {
            let seen = Line {
                index: before,
                time: now,
            };
            let rate = self.follower.rate();
            self.arrivals = Some(Arrivals::note(self.arrivals.take(), seen, rate));
        }
        self.end = Some(end);
    }
}

impl Node for FlowAudio {
    fn shape(&self) -> Shape {
        Shape::source(self.channels)
    }

    fn prepare(&mut self, rate: u32, _: usize) -> Result<()> {
        self.rate = rate;
        Ok(())
    }

    fn process(&mut self, cx: &ProcessCx, _: &Inputs, output: &mut Buffer) {
        self.shared.open.take(&mut self.open);
        if let Some(open) = &mut self.open {
            open.process(cx, self.delay, &self.shared.untimed, output);
        }
    }

    fn upkeep(&mut self) -> Option<Upkeep> {
        let mut opener = Opener {
            domain: self.domain.clone(),
            flow: self.flow.clone(),
            clocks: self.clocks.clone(),
            delay: self.delay,
            rate: self.rate,
            shared: Arc::clone(&self.shared),
            reader: None,
            clock: None,
            tried: None,
            warned: None,
        };
        Some(Box::new(move || opener.tend()))
    }
}

/// Keeps a flow open, off the audio thread.
struct Opener {
    domain: PathBuf,
    flow: FlowId,
    clocks: Vec<(ClockId, Arc<dyn Clock>)>,
    delay: Option<Duration>,
    rate: u32,
    shared: Arc<Shared>,
    reader: Option<Arc<AudioReader>>,
    clock: Option<Arc<ClockTimes>>,
    tried: Option<Instant>,
    warned: Option<String>,
}

impl Opener {
    fn tend(&mut self) {
        self.shared.open.collect();
        if self.reader.as_ref().is_some_and(|r| !r.is_active()) {
            self.reader = None;
        }
        let due = |tried: Instant| tried.elapsed() >= CHECK_INTERVAL;
        if self.reader.is_none() && self.tried.is_none_or(due) {
            self.tried = Some(Instant::now());
            match self.open() {
                Ok(())
                | Err(Error::Flow(FlowError::FlowNotFound(_) | FlowError::FlowInactive(_))) => {}
                Err(e) => self.warn(e.to_string()),
            }
        }
        if let Some(Err(e)) = self.clock.as_ref().map(|clock| clock.update()) {
            self.warn(e.to_string());
        }
        // Without the clock, that was told as why.
        if self.shared.untimed.swap(false, Ordering::Relaxed) && self.clock.is_some() {
            self.warn("played without a delay: its samples have no times".into());
        }
    }

    fn open(&mut self) -> Result<()> {
        let mut instance = Instance::new(&self.domain)?;
        for (id, clock) in &self.clocks {
            instance = instance.with_clock(id.clone(), Arc::clone(clock));
        }
        let reader = Arc::new(instance.create_audio_reader(&self.flow)?);
        let audio = audio_of(&reader.definition().kind)?;
        let channels = audio.channels as usize;
        check_channels(channels)?;
        let follower = Follower::new(channels, audio.sample_rate, self.rate);
        let delay = self.delay.unwrap_or_default().as_secs_f64();
        let needed = (delay * f64::from(audio.sample_rate)).max(follower.lag(MAX_FRAMES, 0.0));
        if f64::from(audio.history) < needed {
            self.warn(format!(
                "has gaps, as its history is {} samples and {needed:.0} are needed",
                audio.history
            ));
        }
        self.clock = None;
        if self.delay.is_some() {
            match reader.clock() {
                Ok(clock) => {
                    let clock = Arc::new(ClockTimes::new(Arc::clone(clock)));
                    clock.update()?;
                    self.clock = Some(clock);
                }
                Err(e) => self.warn(format!("played without a delay: {e}")),
            }
        }
        self.shared.open.give(Open {
            follower,
            made: Buffer::new(channels, MAX_FRAMES),
            source: Source {
                reader: Arc::clone(&reader),
                channels,
                rate: audio.sample_rate,
            },
            clock: self.clock.clone(),
            end: None,
            arrivals: None,
        });
        self.reader = Some(reader);
        Ok(())
    }

    fn warn(&mut self, message: String) {
        if self.warned.as_ref() != Some(&message) {
            eprintln!("[audio] flow {}: {message}", self.flow);
            self.warned = Some(message);
        }
    }
}

fn audio_of(kind: &FlowKind) -> Result<AudioFlow> {
    match kind {
        FlowKind::Audio(audio) => Ok(audio.clone()),
        _ => Err(FlowError::Unsupported("reading or writing grains as audio").into()),
    }
}

/// Writes what goes to it to a flow, for other processes. The flow has the rate of the section,
/// and any format and channels. If it has a clock, each sample has the time at which it is
/// heard, or in a section of an input, at which it was recorded.
pub struct FlowSink {
    writer: AudioWriter,
    audio: AudioFlow,
    clock: Option<Arc<ClockTimes>>,
    samples: Vec<f32>,
    /// `samples` as the flow has them.
    short: Vec<i16>,
    long: Vec<i32>,
    failed: Arc<AtomicU32>,
}

pub fn flow_sink(writer: AudioWriter) -> Result<FlowSink> {
    let audio = audio_of(&writer.definition().kind)?;
    check_channels(audio.channels as usize)?;
    let clock: Option<Arc<dyn Clock>> = match writer.definition().clock {
        Some(ClockId::Host) => Some(Arc::new(HostClock)),
        Some(ClockId::Tai) => Some(Arc::new(TaiClock)),
        _ => None,
    };
    Ok(FlowSink {
        writer,
        audio,
        clock: clock.map(|clock| Arc::new(ClockTimes::new(clock))),
        samples: Vec::new(),
        short: Vec::new(),
        long: Vec::new(),
        failed: Arc::new(AtomicU32::new(0)),
    })
}

impl FlowSink {
    /// Gives the clock of the flow, which is needed unless that is one of the system.
    pub fn clock(self, clock: Arc<dyn Clock>) -> Self {
        let clock = Some(Arc::new(ClockTimes::new(clock)));
        Self { clock, ..self }
    }

    fn write(&mut self, cx: &ProcessCx, frames: usize) -> std::result::Result<(), FlowError> {
        let channels = self.audio.channels as usize;
        let most = self.audio.max_write as usize;
        let mut done = 0;
        while done < frames {
            let count = most.min(frames - done);
            let time = cx.time().after_frames(done, cx.rate());
            let time = self.clock.as_ref().and_then(|clock| clock.at(time));
            let part = done * channels..(done + count) * channels;
            let index = self.writer.next_index();
            let samples = &self.samples[part.clone()];
            match self.audio.format {
                SampleFormat::Float32 => {
                    self.writer
                        .write(index, time, Samples::Interleaved(samples))?;
                }
                SampleFormat::S16 => {
                    let short = &mut self.short[part];
                    for (to, &sample) in short.iter_mut().zip(samples) {
                        *to = i16::from_float(sample);
                    }
                    self.writer
                        .write(index, time, Samples::Interleaved(short))?;
                }
                SampleFormat::S24 | SampleFormat::S32 => {
                    let long = &mut self.long[part];
                    for (to, &sample) in long.iter_mut().zip(samples) {
                        *to = i32::from_float(sample);
                    }
                    self.writer.write(index, time, Samples::Interleaved(long))?;
                }
            }
            done += count;
        }
        Ok(())
    }
}

impl Node for FlowSink {
    fn shape(&self) -> Shape {
        Shape::sink()
    }

    fn prepare(&mut self, rate: u32, max_frames: usize) -> Result<()> {
        if self.audio.sample_rate != rate {
            return Err(Error::InvalidConfig(
                "a flow that is written has the rate of the section",
            ));
        }
        if self.writer.definition().clock.is_none() {
            self.clock = None;
        } else {
            self.clock.as_ref().ok_or(FlowError::NoClock)?.update()?;
        }
        let count = self.audio.channels as usize * max_frames;
        self.samples = vec![0.0; count];
        match self.audio.format {
            SampleFormat::Float32 => {}
            SampleFormat::S16 => self.short = vec![0; count],
            SampleFormat::S24 | SampleFormat::S32 => self.long = vec![0; count],
        }
        Ok(())
    }

    fn process(&mut self, cx: &ProcessCx, inputs: &Inputs, output: &mut Buffer) {
        let channels = self.audio.channels as usize;
        let samples = &mut self.samples[..output.frames() * channels];
        match inputs.first() {
            Some(input) => input.write_interleaved(samples, channels),
            None => samples.fill(0.0),
        }
        if self.write(cx, output.frames()).is_err() {
            self.failed.fetch_add(1, Ordering::Relaxed);
        }
    }

    fn upkeep(&mut self) -> Option<Upkeep> {
        let (clock, failed) = (self.clock.clone(), Arc::clone(&self.failed));
        let flow = self.writer.definition().id.clone();
        Some(Box::new(move || {
            if let Some(Err(e)) = clock.as_ref().map(|clock| clock.update()) {
                eprintln!("[audio] flow {flow}: {e}");
            }
            let failed = failed.swap(0, Ordering::Relaxed);
            if failed > 0 {
                eprintln!("[audio] flow {flow}: {failed} blocks were not written");
            }
        }))
    }
}
