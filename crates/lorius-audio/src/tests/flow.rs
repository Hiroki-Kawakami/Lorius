/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

use std::f64::consts::TAU;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::Duration;

use lorius_media_interposer::{
    AudioFlow, AudioWriter, Clock, FlowDefinition, FlowId, FlowKind, HostClock, IndexMode,
    Instance, MediaTime, Result as FlowResult, SampleFormat, Samples, SamplesMut, Storage,
};

use super::{RATE, constant, find_sine, render_at};
use crate::{Device, Error, FlowAudio, Graph, HostTime, StreamConfig, flow_audio, flow_sink};

/// 7 s behind the clock of the system.
struct Studio;

const BEHIND: Duration = Duration::from_secs(7);

impl Clock for Studio {
    fn now(&self) -> FlowResult<MediaTime> {
        Ok(HostClock.now()?.saturating_sub(BEHIND))
    }
}

struct Domain(PathBuf);

impl Domain {
    fn new(name: &str) -> Self {
        let name = format!("lorius-audio-{name}-{}", std::process::id());
        Self(std::env::temp_dir().join(name))
    }
}

impl Drop for Domain {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn definition(rate: u32, format: SampleFormat, clock: Option<&str>) -> FlowDefinition {
    FlowDefinition {
        id: FlowId::random(),
        kind: FlowKind::Audio(AudioFlow {
            sample_rate: rate,
            channels: 2,
            layout: None,
            format,
            history: rate / 2,
            max_write: 480,
        }),
        storage: Storage::Host,
        max_hold: 0,
        history: 0,
        index: IndexMode::default(),
        clock: clock.map(Into::into),
        grain_rate: None,
    }
}

/// A sine of 440 Hz that tells by its phase what time of [`Studio`] it is.
fn write_until(mut writer: AudioWriter, rate: u32, timed: bool, end: &AtomicBool) {
    let start = Studio.now().unwrap().as_nanos();
    let mut written = 0u64;
    while !end.load(Ordering::Relaxed) {
        let block = rate as usize / 100;
        let time = start + written * 1_000_000_000 / u64::from(rate);
        let mut samples = Vec::new();
        for i in 0..block {
            let time = time as f64 * 1e-9 + i as f64 / f64::from(rate);
            samples.extend([(TAU * 440.0 * time).sin() as f32 * 0.5; 2]);
        }
        while Studio.now().unwrap().as_nanos() < time + 10_000_000 {
            thread::sleep(Duration::from_millis(1));
        }
        let time = timed.then_some(MediaTime::from_nanos(time));
        writer
            .write(written, time, Samples::Interleaved(&samples))
            .unwrap();
        written += block as u64;
    }
}

/// Plays a flow in real time for `seconds`, and returns the last half second of the left
/// channel and when it starts.
fn play(node: FlowAudio, seconds: f64) -> (Vec<f32>, HostTime) {
    let graph = Graph::new().unwrap();
    let (section, mut offline) = graph.offline(Device::Default).unwrap();
    let edited = section.edit(|g| {
        let (node, output) = (g.add(node), g.output());
        g.connect(node, output);
    });
    edited.unwrap();
    let start = HostTime::now();
    let mut made = Vec::new();
    while (made.len() as f64) < seconds * f64::from(RATE) {
        let time = start.after_frames(made.len(), RATE);
        while HostTime::now() < time {
            thread::sleep(Duration::from_millis(1));
        }
        let mut output = [0.0; 960];
        render_at(&mut offline, &mut output, time);
        made.extend(output.iter().step_by(2));
    }
    let first = made.len() - RATE as usize / 2;
    (made.split_off(first), start.after_frames(first, RATE))
}

fn play_written(rate: u32, clock: Option<&str>, set: impl FnOnce(FlowAudio) -> FlowAudio) -> f64 {
    let domain = Domain::new(&format!("play-{rate}-{}", clock.is_some()));
    let definition = definition(rate, SampleFormat::Float32, clock);
    let instance = Instance::new(&domain.0).unwrap();
    let (writer, _) = instance.create_audio_writer(&definition).unwrap();
    let end = AtomicBool::new(false);
    let (made, start) = thread::scope(|scope| {
        scope.spawn(|| write_until(writer, rate, clock.is_some(), &end));
        let node = flow_audio(&domain.0, definition.id.clone());
        let made = play(set(node).clock("studio", Arc::new(Studio)), 2.5);
        end.store(true, Ordering::Relaxed);
        made
    });
    let (amplitude, phase, rest) = find_sine(&made, f64::from(RATE), 440.0);
    // Without times, how irregularly blocks come changes the pitch by a trifle.
    let most = if clock.is_some() { 0.01 } else { 0.1 };
    assert!((amplitude - 0.5).abs() < most, "{amplitude}");
    assert!(rest < most, "{rest}");
    let start = (start.as_nanos() - BEHIND.as_nanos() as u64) as f64 * 1e-9;
    (start * 440.0 - phase).rem_euclid(1.0) / 440.0
}

#[test]
fn a_flow_is_heard_a_delay_after_its_time() {
    let delay = Duration::from_micros(100_300);
    for rate in [48_000, 44_100] {
        let late = play_written(rate, Some("studio"), |node| node.delay(delay));
        let off = (late - delay.as_secs_f64() % (1.0 / 440.0)) * 1e6;
        assert!(off.abs() < 100.0, "{rate} Hz: {off} us");
    }
}

#[test]
fn a_flow_without_times_plays_as_it_comes() {
    play_written(48_000, None, |node| node);
}

#[test]
fn a_flow_that_starts_again_is_heard_again() {
    let domain = Domain::new("again");
    let definition = definition(RATE, SampleFormat::S16, Some("host"));
    let instance = Instance::new(&domain.0).unwrap();
    let graph = Graph::new().unwrap();
    let config = StreamConfig::new(Device::Default).channels(1);
    let (section, mut offline) = graph.offline(config).unwrap();
    let edited = section.edit(|g| {
        let node = flow_audio(&domain.0, definition.id.clone());
        let (node, output) = (g.add(node.delay(Duration::from_millis(50))), g.output());
        g.connect(node, output);
    });
    edited.unwrap();
    for _ in 0..2 {
        let (mut writer, _) = instance.create_audio_writer(&definition).unwrap();
        let mut heard = 0;
        for block in 0..150 {
            let now = HostTime::now();
            let time = Some(MediaTime::from_nanos(now.as_nanos()));
            let samples = [8192i16; 960];
            writer
                .write(block * 480, time, Samples::Interleaved(&samples))
                .unwrap();
            let mut output = [0.0; 480];
            render_at(&mut offline, &mut output, now);
            heard += output.iter().filter(|&&s| (s - 0.25).abs() < 0.01).count();
            thread::sleep(Duration::from_millis(10));
        }
        assert!(heard > 24_000, "{heard}");
        drop(writer);
        let mut output = [1.0; 48_000];
        render_at(&mut offline, &mut output, HostTime::now());
        assert_eq!(output[24_000..], [0.0; 24_000]);
    }
}

#[test]
fn a_section_writes_flows_of_every_format() {
    let domain = Domain::new("sink");
    let instance = Instance::new(&domain.0).unwrap();
    let formats = [
        SampleFormat::S16,
        SampleFormat::S24,
        SampleFormat::S32,
        SampleFormat::Float32,
    ];
    for format in formats {
        let definition = definition(RATE, format, Some("studio"));
        let (writer, _) = instance.create_audio_writer(&definition).unwrap();
        let reader = instance.create_audio_reader(&definition.id).unwrap();
        let graph = Graph::new().unwrap();
        let (section, mut offline) = graph.offline(Device::Default).unwrap();
        let edited = section.edit(|g| {
            let from = g.add(constant([0.5, -2.0]));
            g.add_after(from, flow_sink(writer).unwrap().clock(Arc::new(Studio)))
        });
        edited.unwrap();
        let time = HostTime::now();
        render_at(&mut offline, &mut [0.0; 2400], time);
        assert_eq!(reader.available(), 0..1200);
        let mut samples = [0.0f32; 2400];
        reader
            .read_non_blocking(0, SamplesMut::Interleaved(&mut samples))
            .unwrap();
        assert!((samples[2398] - 0.5).abs() < 1e-4, "{format:?}");
        let loudest = if format == SampleFormat::Float32 {
            -2.0
        } else {
            -1.0
        };
        assert!((samples[2399] - loudest).abs() < 1e-4, "{format:?}");
        let stamped = reader.time_of(0).unwrap() + BEHIND;
        assert!(stamped.as_nanos().abs_diff(time.as_nanos()) < 1_000_000);
    }
}

#[test]
fn a_flow_that_does_not_fit_the_section_is_refused() {
    let domain = Domain::new("refused");
    let instance = Instance::new(&domain.0).unwrap();
    let graph = Graph::new().unwrap();
    let (section, _offline) = graph.offline(Device::Default).unwrap();
    let other = definition(44_100, SampleFormat::S16, None);
    let (writer, _) = instance.create_audio_writer(&other).unwrap();
    let added = section.edit(|g| g.add(flow_sink(writer).unwrap()));
    assert!(matches!(added, Err(Error::InvalidConfig(_))));
    let unknown = definition(RATE, SampleFormat::S16, Some("studio"));
    let (writer, _) = instance.create_audio_writer(&unknown).unwrap();
    let added = section.edit(|g| g.add(flow_sink(writer).unwrap()));
    assert!(matches!(added, Err(Error::Flow(_))));
}
