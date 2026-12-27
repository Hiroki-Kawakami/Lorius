/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

//! Uses the audio devices and reports once a second how regularly they run and whether the sound
//! is whole. Usage is in docs/audio.md.

use std::error::Error as StdError;
use std::f64::consts::TAU;
use std::process::exit;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::thread;
use std::time::Duration;

use lorius_audio::{
    Buffer, Device, DeviceId, Direction, Gain, Graph, HostTime, Inputs, Meter, Node, ProcessCx,
    Section, Shape, StreamConfig, bridge, devices, source,
};

type Result<T> = std::result::Result<T, Box<dyn StdError>>;

const USAGE: &str = "\
usage: audio-check devices
       audio-check play   [--device <id>] [--second <id>] [--delay <ms>] [--volume <0-1>]
                          [--rate <hz>] [--seconds <n>]
       audio-check record [--device <id>] [--rate <hz>] [--seconds <n>]
       audio-check flow   --flow <id> --domain <dir> [--delay <ms>] [--device <id>]
                          [--volume <0-1>] [--seconds <n>]";

const FREQUENCY: f64 = 440.0;

struct Options {
    device: Device,
    second: Option<Device>,
    delay: Option<Duration>,
    volume: f32,
    rate: u32,
    seconds: u64,
    #[cfg_attr(not(feature = "media-interposer"), allow(dead_code))]
    flow: Option<String>,
    #[cfg_attr(not(feature = "media-interposer"), allow(dead_code))]
    domain: Option<String>,
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mode = args.first().map(String::as_str).unwrap_or_default();
    let options = match parse(args.get(1..).unwrap_or_default()) {
        Ok(options) => options,
        Err(e) => {
            eprintln!("{e}\n{USAGE}");
            exit(2);
        }
    };
    let result = match mode {
        "devices" => list(),
        "play" => play(&options),
        "record" => record(&options),
        #[cfg(all(feature = "media-interposer", any(target_os = "macos", windows)))]
        "flow" => flow::play(&options),
        _ => {
            eprintln!("{USAGE}");
            exit(2);
        }
    };
    if let Err(e) = result {
        eprintln!("audio-check: {e}");
        exit(1);
    }
}

fn parse(args: &[String]) -> Result<Options> {
    let mut options = Options {
        device: Device::Default,
        second: None,
        delay: None,
        volume: 0.1,
        rate: 48_000,
        seconds: 5,
        flow: None,
        domain: None,
    };
    let device = |id: &String| Device::Id(DeviceId::from(id.clone()));
    let mut rest = args.iter();
    while let Some(flag) = rest.next() {
        let value = rest.next().ok_or_else(|| format!("{flag} needs a value"))?;
        match flag.as_str() {
            "--device" => options.device = device(value),
            "--second" => options.second = Some(device(value)),
            "--delay" => options.delay = Some(Duration::from_millis(value.parse()?)),
            "--volume" => options.volume = value.parse()?,
            "--rate" => options.rate = value.parse()?,
            "--seconds" => options.seconds = value.parse()?,
            "--flow" => options.flow = Some(value.clone()),
            "--domain" => options.domain = Some(value.clone()),
            _ => return Err(format!("unknown option {flag}").into()),
        }
    }
    Ok(options)
}

fn list() -> Result<()> {
    for (name, direction) in [("outputs", Direction::Output), ("inputs", Direction::Input)] {
        println!("{name}");
        for device in devices(direction)? {
            let mark = if device.is_default { '*' } else { ' ' };
            println!("{mark} {}  {}", device.id.as_str(), device.name);
        }
    }
    Ok(())
}

/// Passes a sine on and looks whether it is whole, and whether the times of blocks follow each
/// other.
struct Probe {
    seen: Arc<Seen>,
    next: Option<HostTime>,
    last: [f32; 2],
}

#[derive(Default)]
struct Seen {
    frames: AtomicU64,
    /// The most a block was away from where the one before ended, in ns.
    irregular: AtomicU64,
    breaks: AtomicU64,
    start: AtomicU64,
    end: AtomicU64,
}

impl Probe {
    fn new() -> (Self, Arc<Seen>) {
        let seen = Arc::new(Seen::default());
        let probe = Self {
            seen: Arc::clone(&seen),
            next: None,
            last: [0.0; 2],
        };
        (probe, seen)
    }
}

impl Node for Probe {
    fn shape(&self) -> Shape {
        Shape::effect()
    }

    fn process(&mut self, cx: &ProcessCx, inputs: &Inputs, output: &mut Buffer) {
        let seen = &self.seen;
        let time = cx.time().as_nanos();
        if let Some(next) = self.next {
            let off = time.abs_diff(next.as_nanos());
            seen.irregular.fetch_max(off, Ordering::Relaxed);
        } else {
            seen.start.store(time, Ordering::Relaxed);
        }
        let length = output.frames() as u64 * 1_000_000_000 / u64::from(cx.rate());
        self.next = Some(cx.time() + Duration::from_nanos(length));
        seen.end.store(time + length, Ordering::Relaxed);
        seen.frames
            .fetch_add(output.frames() as u64, Ordering::Relaxed);
        let Some(input) = inputs.first() else {
            return;
        };
        // Each sample of a sine follows from the two before it.
        let factor = 2.0 * (TAU * FREQUENCY / f64::from(cx.rate())).cos() as f32;
        let mut breaks = 0;
        for &sample in input.channel(0) {
            let expected = factor * self.last[1] - self.last[0];
            if (sample - expected).abs() > 1e-3 {
                breaks += 1;
            }
            self.last = [self.last[1], sample];
        }
        seen.breaks.fetch_add(breaks, Ordering::Relaxed);
        for channel in 0..output.channels() {
            output
                .channel_mut(channel)
                .copy_from_slice(input.channel(channel));
        }
    }
}

fn report(name: &str, section: &Section, seen: &Seen, rest: &str) {
    let load = |value: &AtomicU64| value.load(Ordering::Relaxed);
    let frames = load(&seen.frames);
    let length = load(&seen.end).saturating_sub(load(&seen.start)) as f64 * 1e-9;
    let ppm = (frames as f64 / f64::from(section.rate()) / length - 1.0) * 1e6;
    println!(
        "{name}: {:?} latency {:.1} ms | {frames} frames, clock {ppm:+.0} ppm, \
         irregular by {:.2} ms, {rest}",
        section.state(),
        section.latency().unwrap_or_default().as_secs_f64() * 1e3,
        seen.irregular.swap(0, Ordering::Relaxed) as f64 * 1e-6,
    );
}

fn play(options: &Options) -> Result<()> {
    let graph = Graph::new()?;
    let config = |device: &Device| StreamConfig::new(device.clone()).rate(options.rate);
    let first = graph.output(config(&options.device))?;
    let (probe, seen) = Probe::new();
    let mut frame = 0u64;
    let sine = source(1, move |cx, buffer| {
        for sample in buffer.channel_mut(0) {
            let turns = frame as f64 * FREQUENCY / f64::from(cx.rate());
            *sample = (TAU * turns.fract()).sin() as f32 * 0.5;
            frame += 1;
        }
    });
    let (send, receive) = bridge(1);
    let (volume, _) = Gain::new(options.volume);
    first.edit(|g| {
        let sine = g.add(sine);
        let probe = g.add_after(sine, probe);
        let volume = g.add_after(probe, volume);
        let output = g.output();
        g.connect(volume, output);
        if options.second.is_some() {
            g.add_after(sine, send);
        }
    })?;
    let mut sections = vec![("first", first, seen)];
    if let Some(device) = &options.second {
        let second = graph.output(config(device))?;
        let (probe, seen) = Probe::new();
        let (volume, _) = Gain::new(options.volume);
        let receive = match options.delay {
            Some(delay) => receive.delay(delay),
            None => receive,
        };
        second.edit(|g| {
            let receive = g.add(receive);
            let probe = g.add_after(receive, probe);
            let volume = g.add_after(probe, volume);
            let output = g.output();
            g.connect(volume, output);
        })?;
        sections.push(("second", second, seen));
    }
    for _ in 0..options.seconds {
        thread::sleep(Duration::from_secs(1));
        for (name, section, seen) in &sections {
            let breaks = seen.breaks.swap(0, Ordering::Relaxed);
            report(name, section, seen, &format!("{breaks} breaks"));
        }
    }
    Ok(())
}

fn record(options: &Options) -> Result<()> {
    let graph = Graph::new()?;
    let config = StreamConfig::new(options.device.clone()).rate(options.rate);
    let section = graph.input(config)?;
    let (probe, seen) = Probe::new();
    let (meter, reader) = Meter::new();
    section.edit(|g| {
        let input = g.input();
        let probe = g.add_after(input, probe);
        g.add_after(probe, meter);
    })?;
    for _ in 0..options.seconds {
        thread::sleep(Duration::from_secs(1));
        let level = reader.level(0);
        let level = format!("peak {:.4} rms {:.4}", level.peak, level.rms);
        report("input", &section, &seen, &level);
    }
    Ok(())
}

#[cfg(all(feature = "media-interposer", any(target_os = "macos", windows)))]
mod flow {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::thread;
    use std::time::Duration;

    use lorius_audio::{Buffer, Gain, Graph, Inputs, Node, ProcessCx, Shape, flow_audio};
    use lorius_media_interposer::{FlowId, Instance, MediaTime};

    use super::{Options, Result};

    /// Passes on sound whose samples are their own indexes, and tells the latest with the time
    /// it is heard at.
    struct Index(Arc<[AtomicU64; 2]>);

    impl Node for Index {
        fn shape(&self) -> Shape {
            Shape::effect()
        }

        fn process(&mut self, cx: &ProcessCx, inputs: &Inputs, output: &mut Buffer) {
            let Some(input) = inputs.first() else {
                return;
            };
            let index = f64::from(input.channel(0)[0]) * 2_147_483_648.0;
            self.0[0].store(index.to_bits(), Ordering::Relaxed);
            self.0[1].store(cx.time().as_nanos(), Ordering::Relaxed);
            for channel in 0..output.channels() {
                output
                    .channel_mut(channel)
                    .copy_from_slice(input.channel(channel));
            }
        }
    }

    pub fn play(options: &Options) -> Result<()> {
        let id: FlowId = options.flow.as_ref().ok_or("--flow is needed")?.parse()?;
        let domain = options.domain.as_ref().ok_or("--domain is needed")?;
        let delay = options.delay.unwrap_or(Duration::from_millis(100));
        let graph = Graph::new()?;
        let section = graph.output(options.device.clone())?;
        let heard = Arc::new([AtomicU64::new(0), AtomicU64::new(0)]);
        let (volume, _) = Gain::new(options.volume);
        section.edit(|g| {
            let flow = g.add(flow_audio(domain, id.clone()).delay(delay));
            let index = g.add_after(flow, Index(Arc::clone(&heard)));
            let volume = g.add_after(index, volume);
            let output = g.output();
            g.connect(volume, output);
        })?;
        let reader = Instance::new(domain)?.create_audio_reader(&id)?;
        for _ in 0..options.seconds {
            thread::sleep(Duration::from_secs(1));
            let mut offs = Vec::new();
            for _ in 0..20 {
                thread::sleep(Duration::from_millis(5));
                let index = f64::from_bits(heard[0].load(Ordering::Relaxed));
                let time = heard[1].load(Ordering::Relaxed);
                let Ok(written) = reader.time_of(index as u64) else {
                    continue;
                };
                let rate = 48_000.0;
                let written = written.as_nanos() as f64 + index.fract() / rate * 1e9;
                let due = MediaTime::from_nanos(time).saturating_sub(delay);
                offs.push((due.as_nanos() as f64 - written) * 1e-3);
            }
            offs.sort_by(f64::total_cmp);
            match (offs.first(), offs.last()) {
                (Some(least), Some(most)) => println!(
                    "{:?} latency {:.1} ms | heard {least:+.0} to {most:+.0} us off its time",
                    section.state(),
                    section.latency().unwrap_or_default().as_secs_f64() * 1e3,
                ),
                _ => println!("{:?} | nothing is heard", section.state()),
            }
        }
        Ok(())
    }
}
