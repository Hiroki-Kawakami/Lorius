/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

use std::error::Error as StdError;
use std::path::PathBuf;
use std::process::exit;
use std::thread;
use std::time::{Duration, Instant};

use lorius_media_interposer::{
    Alpha, AudioFlow, AudioReader, AudioWriter, Clock, ClockId, ColorSpace, Error, FlowDefinition,
    FlowId, FlowKind, FlowReader, Grain, HostClock, IndexMode, Instance, MediaTime, PixelFormat,
    Rational, SampleFormat, Samples, SamplesMut, Storage, VideoFormat, wait_for_times,
};

use super::platform;

pub type Result<T> = std::result::Result<T, Box<dyn StdError>>;

/// Each grain starts with its index and the time just before its commit.
pub const STAMP_LEN: usize = 16;

const USAGE: &str = "\
usage: flow-check write [--domain <dir>] [--flow <id>] [--size <w>x<h>] [--rate <fps>]
                        [--storage host|gpu] [--max-hold <grains>] [--audio-flow <id>]
                        [--seconds <n>]
       flow-check read  [--domain <dir>] --flow <id> [--as bytes|surface] [--stamps on|off]
                        [--audio-flow <id>] [--seconds <n>]";

const SAMPLE_RATE: u32 = 48_000;

struct Options {
    domain: PathBuf,
    flow: Option<FlowId>,
    audio_flow: Option<FlowId>,
    width: u32,
    height: u32,
    rate: u32,
    storage: Storage,
    max_hold: u32,
    seconds: Option<u64>,
    as_surface: bool,
    stamps: bool,
}

pub fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (mode, options) = match parse(&args) {
        Ok(parsed) => parsed,
        Err(e) => {
            eprintln!("{e}\n{USAGE}");
            exit(2);
        }
    };
    let result = match mode.as_str() {
        "write" => write(&options),
        _ => read(&options),
    };
    if let Err(e) = result {
        eprintln!("flow-check: {e}");
        exit(1);
    }
}

fn parse(args: &[String]) -> Result<(String, Options)> {
    let mode = args.first().cloned().unwrap_or_default();
    if mode != "write" && mode != "read" {
        return Err("expected write or read".into());
    }
    let mut options = Options {
        domain: std::env::temp_dir().join("media-interposer-check"),
        flow: None,
        audio_flow: None,
        width: 1920,
        height: 1080,
        rate: 60,
        storage: Storage::Gpu,
        max_hold: 2,
        seconds: None,
        as_surface: false,
        stamps: true,
    };
    let mut rest = args[1..].iter();
    while let Some(flag) = rest.next() {
        let value = rest.next().ok_or_else(|| format!("{flag} needs a value"))?;
        match flag.as_str() {
            "--domain" => options.domain = value.into(),
            "--flow" => options.flow = Some(value.parse()?),
            "--audio-flow" => options.audio_flow = Some(value.parse()?),
            "--size" => {
                let (w, h) = value.split_once('x').ok_or("size is <w>x<h>")?;
                options.width = w.parse()?;
                options.height = h.parse()?;
            }
            "--rate" => options.rate = value.parse()?,
            "--storage" => {
                options.storage = match value.as_str() {
                    "host" => Storage::Host,
                    "gpu" => Storage::Gpu,
                    _ => return Err("storage is host or gpu".into()),
                }
            }
            "--max-hold" => options.max_hold = value.parse()?,
            "--seconds" => options.seconds = Some(value.parse()?),
            "--as" => {
                options.as_surface = match value.as_str() {
                    "bytes" => false,
                    "surface" => true,
                    _ => return Err("--as is bytes or surface".into()),
                }
            }
            "--stamps" => {
                options.stamps = match value.as_str() {
                    "on" => true,
                    "off" => false,
                    _ => return Err("--stamps is on or off".into()),
                }
            }
            _ => return Err(format!("unknown option {flag}").into()),
        }
    }
    if options.rate == 0 {
        return Err("rate must be non-zero".into());
    }
    if mode == "read" && options.flow.is_none() {
        return Err("read needs --flow".into());
    }
    Ok((mode, options))
}

fn write(options: &Options) -> Result<()> {
    let definition = FlowDefinition {
        id: options.flow.clone().unwrap_or_else(FlowId::random),
        kind: FlowKind::Video(VideoFormat {
            width: options.width,
            height: options.height,
            pixel_format: PixelFormat::Rgba8,
            alpha: Alpha::Opaque,
            color: ColorSpace::SRGB,
            yuv: None,
        }),
        storage: options.storage,
        max_hold: options.max_hold,
        history: 0,
        index: IndexMode::Sequential,
        clock: Some(ClockId::Host),
        grain_rate: Some(Rational {
            numerator: options.rate,
            denominator: 1,
        }),
    };
    let instance = Instance::new(&options.domain)?;
    instance.garbage_collect_flows()?;
    let (writer, _) = instance.create_flow_writer(&definition)?;
    let mut sound = match &options.audio_flow {
        Some(id) => Some(Sound::new(&instance, id, options.rate)?),
        None => None,
    };
    println!(
        "writing flow {} in {}",
        definition.id,
        options.domain.display()
    );

    let started = HostClock.now()?;
    for index in 0u64.. {
        let since = nth(index, options.rate);
        if options
            .seconds
            .is_some_and(|s| since >= Duration::from_secs(s))
        {
            break;
        }
        let due = started + since;
        thread::sleep(due.saturating_duration_since(HostClock.now()?));
        if let Some(sound) = &mut sound {
            sound.write_until(index, started)?;
        }
        let mut grain = writer.open_grain(index)?;
        grain.set_time(due);
        let mut stamp = [0u8; STAMP_LEN];
        stamp[..8].copy_from_slice(&index.to_le_bytes());
        stamp[8..].copy_from_slice(&HostClock.now()?.as_nanos().to_le_bytes());
        match options.storage {
            Storage::Host => grain.payload_mut()[..STAMP_LEN].copy_from_slice(&stamp),
            Storage::Gpu => platform::write_stamp(grain.surface(), &stamp)?,
        }
        grain.commit();
    }
    Ok(())
}

/// When the grain or sample `index` is, from the first one, at `rate` a second.
fn nth(index: u64, rate: u32) -> Duration {
    Duration::from_nanos(index * 1_000_000_000 / u64::from(rate))
}

/// The first sample at or after grain `index`.
fn first_sample(index: u64, rate: u32) -> u64 {
    (index * u64::from(SAMPLE_RATE)).div_ceil(u64::from(rate))
}

/// An audio flow whose samples are their own indexes.
struct Sound {
    writer: AudioWriter,
    rate: u32,
}

impl Sound {
    fn new(instance: &Instance, id: &FlowId, rate: u32) -> Result<Self> {
        let definition = FlowDefinition {
            id: id.clone(),
            kind: FlowKind::Audio(AudioFlow {
                sample_rate: SAMPLE_RATE,
                channels: 1,
                layout: None,
                format: SampleFormat::S32,
                history: SAMPLE_RATE,
                max_write: SAMPLE_RATE.div_ceil(rate),
            }),
            storage: Storage::Host,
            max_hold: 0,
            history: 0,
            index: IndexMode::Sequential,
            clock: Some(ClockId::Host),
            grain_rate: None,
        };
        let (writer, _) = instance.create_audio_writer(&definition)?;
        Ok(Self { writer, rate })
    }

    /// Writes what sounds before grain `index`.
    fn write_until(&mut self, index: u64, started: MediaTime) -> Result<()> {
        let from = self.writer.next_index();
        let samples: Vec<i32> = (from..first_sample(index, self.rate))
            .map(|sample| sample as i32)
            .collect();
        let time = started + nth(from, SAMPLE_RATE);
        let samples = Samples::Interleaved(&samples);
        Ok(self.writer.write(from, Some(time), samples)?)
    }
}

/// Reads what sounds while grain `index` shows, from its time on. Returns how many samples it is
/// away from what was written for that grain.
fn check_sound(
    (video, sound): (&FlowReader, &AudioReader),
    index: u64,
    time: MediaTime,
) -> Result<u64> {
    let rate = video.definition().grain_rate.ok_or("no grain rate")?;
    let count = SAMPLE_RATE / rate.numerator;
    let until = time + nth(count.into(), SAMPLE_RATE);
    wait_for_times(&[(video, time), (sound, until)], Duration::from_secs(1))?;
    let mut samples = vec![0i32; count as usize];
    let into = SamplesMut::Interleaved(&mut samples);
    let first = sound.read_at(time, into, Duration::from_secs(1))?;
    let whole = (first as i32..)
        .zip(&samples)
        .all(|(i, &sample)| sample == i);
    if !whole {
        return Err(format!("samples from {first} on are not what was written").into());
    }
    Ok(first.abs_diff(first_sample(index, rate.numerator)))
}

fn read(options: &Options) -> Result<()> {
    let id = options.flow.clone().unwrap();
    let instance = Instance::new(&options.domain)?;
    let mut reader = instance.create_flow_reader(&id)?;
    let sound = match &options.audio_flow {
        Some(id) => Some(instance.create_audio_reader(id)?),
        None => None,
    };
    let mut next = reader.current_index().map_or(0, |latest| latest + 1);
    let started = Instant::now();
    let mut window = Window::new();
    loop {
        if options
            .seconds
            .is_some_and(|s| started.elapsed() >= Duration::from_secs(s))
        {
            break;
        }
        match reader.get_grain(next, Duration::from_secs(1)) {
            Ok(grain) => {
                let stamp = read_stamp(&grain, options.as_surface)?;
                if options.stamps {
                    let time = u64::from_le_bytes(stamp[8..].try_into()?);
                    let now = HostClock.now()?.as_nanos();
                    window.latencies.push(now.saturating_sub(time));
                    if u64::from_le_bytes(stamp[..8].try_into()?) != next {
                        window.mismatched += 1;
                    }
                }
                window.first_pixel = stamp[..4].try_into()?;
                window.read += 1;
                let time = grain.time();
                drop(grain);
                if let Some(sound) = &sound {
                    let time = time.ok_or("a grain without a time")?;
                    let off = check_sound((&reader, sound), next, time)?;
                    window.sound_off = window.sound_off.max(Some(off));
                }
                next += 1;
            }
            Err(Error::GrainUnavailable(_)) => {
                let latest = reader.current_index().unwrap_or(next);
                window.missed += latest.saturating_sub(next);
                next = latest;
            }
            Err(Error::Detached) => {
                window.detached += 1;
                reader = instance.create_flow_reader(&id)?;
                next = reader.current_index().map_or(0, |latest| latest + 1);
            }
            Err(Error::Timeout) => {}
            Err(e) => return Err(e.into()),
        }
        if window.started.elapsed() >= Duration::from_secs(1) {
            window.report();
            window = Window::new();
        }
    }
    Ok(())
}

fn read_stamp(grain: &Grain, as_surface: bool) -> Result<[u8; STAMP_LEN]> {
    if as_surface {
        return platform::read_stamp(grain.surface()?);
    }
    Ok(grain.payload()?[..STAMP_LEN].try_into()?)
}

struct Window {
    started: Instant,
    read: u64,
    /// Of the last grain read.
    first_pixel: [u8; 4],
    latencies: Vec<u64>,
    missed: u64,
    detached: u64,
    mismatched: u64,
    /// The most samples the sound was away from its grain.
    sound_off: Option<u64>,
}

impl Window {
    fn new() -> Self {
        Self {
            started: Instant::now(),
            read: 0,
            first_pixel: [0; 4],
            latencies: Vec::new(),
            missed: 0,
            detached: 0,
            mismatched: 0,
            sound_off: None,
        }
    }

    fn report(&mut self) {
        let mut counts = format!(
            "read {} missed {} detached {}",
            self.read, self.missed, self.detached
        );
        if let Some(off) = self.sound_off {
            counts += &format!(" sound off by {off}");
        }
        if self.latencies.is_empty() {
            return println!("{counts} | first pixel {:?}", self.first_pixel);
        }
        self.latencies.sort_unstable();
        let us = |q: f64| -> f64 {
            match self.latencies.len() {
                0 => f64::NAN,
                n => self.latencies[((n - 1) as f64 * q).round() as usize] as f64 / 1000.0,
            }
        };
        println!(
            "{counts} mismatched {} | commit to read us: min {:.0} median {:.0} p99 {:.0} max {:.0}",
            self.mismatched,
            us(0.0),
            us(0.5),
            us(0.99),
            us(1.0),
        );
    }
}
