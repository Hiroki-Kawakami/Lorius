/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

use std::error::Error as StdError;
use std::path::PathBuf;
use std::process::exit;
use std::thread;
use std::time::{Duration, Instant};

use lorius_media_interposer::os::macos::SurfaceExt;
use lorius_media_interposer::{
    Alpha, ColorSpace, Error, FlowDefinition, FlowId, FlowKind, Grain, IndexMode, Instance,
    PixelFormat, Rational, Storage, Surface, VideoFormat,
};
use objc2_io_surface::IOSurfaceLockOptions;

type Result<T> = std::result::Result<T, Box<dyn StdError>>;

/// `Instant` cannot be compared between processes; this clock can.
const CLOCK_UPTIME_RAW: u32 = 8;

unsafe extern "C" {
    fn clock_gettime_nsec_np(clock_id: u32) -> u64;
}

fn now_ns() -> u64 {
    unsafe { clock_gettime_nsec_np(CLOCK_UPTIME_RAW) }
}

/// Each grain starts with its index and the time just before its commit.
const STAMP_LEN: usize = 16;

const USAGE: &str = "\
usage: flow-check write [--domain <dir>] [--flow <id>] [--size <w>x<h>] [--rate <fps>]
                        [--storage host|gpu] [--max-hold <grains>] [--seconds <n>]
       flow-check read  [--domain <dir>] --flow <id> [--as bytes|surface] [--stamps on|off]
                        [--seconds <n>]";

struct Options {
    domain: PathBuf,
    flow: Option<FlowId>,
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
        index: IndexMode::Sequential,
        grain_rate: Some(Rational {
            numerator: options.rate,
            denominator: 1,
        }),
    };
    let instance = Instance::new(&options.domain)?;
    instance.garbage_collect_flows()?;
    let (writer, _) = instance.create_flow_writer(&definition)?;
    println!(
        "writing flow {} in {}",
        definition.id,
        options.domain.display()
    );

    let period = Duration::from_secs(1) / options.rate;
    let started = Instant::now();
    for index in 0u64.. {
        let due = started + period * index as u32;
        if options
            .seconds
            .is_some_and(|s| due >= started + Duration::from_secs(s))
        {
            break;
        }
        thread::sleep(due.saturating_duration_since(Instant::now()));
        let mut grain = writer.open_grain(index)?;
        let mut stamp = [0u8; STAMP_LEN];
        stamp[..8].copy_from_slice(&index.to_le_bytes());
        stamp[8..].copy_from_slice(&now_ns().to_le_bytes());
        match options.storage {
            Storage::Host => grain.payload_mut()[..STAMP_LEN].copy_from_slice(&stamp),
            Storage::Gpu => with_surface(grain.surface(), false, |bytes| {
                bytes.copy_from_slice(&stamp)
            })?,
        }
        grain.commit();
    }
    Ok(())
}

fn read(options: &Options) -> Result<()> {
    let id = options.flow.clone().unwrap();
    let instance = Instance::new(&options.domain)?;
    let mut reader = instance.create_flow_reader(&id)?;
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
                    window.latencies.push(now_ns().saturating_sub(time));
                    if u64::from_le_bytes(stamp[..8].try_into()?) != next {
                        window.mismatched += 1;
                    }
                }
                window.first_pixel = stamp[..4].try_into()?;
                window.read += 1;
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
    let mut stamp = [0u8; STAMP_LEN];
    if as_surface {
        with_surface(grain.surface()?, true, |bytes| stamp.copy_from_slice(bytes))?;
    } else {
        stamp.copy_from_slice(&grain.payload()?[..STAMP_LEN]);
    }
    Ok(stamp)
}

/// Runs `f` on the stamp bytes at the start of the surface, through the CPU.
fn with_surface(surface: &Surface, read_only: bool, f: impl FnOnce(&mut [u8])) -> Result<()> {
    let io = surface.io_surface();
    let options = if read_only {
        IOSurfaceLockOptions::ReadOnly
    } else {
        IOSurfaceLockOptions::empty()
    };
    let locked = unsafe { io.lock(options, std::ptr::null_mut()) };
    if locked != 0 {
        return Err(format!("IOSurfaceLock returned {locked}").into());
    }
    f(unsafe { std::slice::from_raw_parts_mut(io.base_address().as_ptr().cast(), STAMP_LEN) });
    unsafe { io.unlock(options, std::ptr::null_mut()) };
    Ok(())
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
        }
    }

    fn report(&mut self) {
        let counts = format!(
            "read {} missed {} detached {}",
            self.read, self.missed, self.detached
        );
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
