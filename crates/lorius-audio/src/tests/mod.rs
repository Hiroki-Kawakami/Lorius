/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

//! Tests that run sections without a device.

mod bridge;
mod fifo;
#[cfg(all(feature = "media-interposer", any(target_os = "macos", windows)))]
mod flow;
mod graph;
mod nodes;

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::f64::consts::TAU;
use std::sync::atomic::{AtomicUsize, Ordering};

use crate::{Device, Graph, HostTime, Node, Offline, Section, StreamConfig, source};

const RATE: u32 = 48_000;

/// Counts what is allocated or freed where the audio thread would be.
struct Counting;

thread_local! {
    static COUNTED: Cell<bool> = const { Cell::new(false) };
}

static COUNT: AtomicUsize = AtomicUsize::new(0);

fn count() {
    if COUNTED.get() {
        COUNT.fetch_add(1, Ordering::Relaxed);
    }
}

unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        count();
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        count();
        unsafe { System.dealloc(ptr, layout) }
    }
}

#[global_allocator]
static ALLOCATOR: Counting = Counting;

/// Renders, and fails if that allocates or frees.
fn render_at(offline: &mut Offline, output: &mut [f32], time: HostTime) {
    let before = COUNT.load(Ordering::Relaxed);
    COUNTED.set(true);
    offline.render(output, time);
    COUNTED.set(false);
    assert_eq!(COUNT.load(Ordering::Relaxed), before, "allocated or freed");
}

/// A section and what renders it on a clock that runs `ppm` too fast.
struct Player {
    graph: Graph,
    section: Section,
    offline: Offline,
    channels: usize,
    rate: f64,
    frames: u64,
}

const START: u64 = 5_000_000_000;

impl Player {
    fn new(channels: usize) -> Self {
        Self::at(channels, RATE, 0.0)
    }

    fn at(channels: usize, rate: u32, ppm: f64) -> Self {
        let graph = Graph::new().unwrap();
        let config = StreamConfig::new(Device::Default);
        let config = config.channels(channels).rate(rate);
        let (section, offline) = graph.offline(config).unwrap();
        Self {
            graph,
            section,
            offline,
            channels,
            rate: f64::from(rate) * (1.0 + ppm * 1e-6),
            frames: 0,
        }
    }

    fn time(&self) -> HostTime {
        HostTime::from_nanos(START + (self.frames as f64 / self.rate * 1e9) as u64)
    }

    fn render(&mut self, frames: usize) -> Vec<f32> {
        let mut output = vec![f32::NAN; frames * self.channels];
        let time = self.time();
        render_at(&mut self.offline, &mut output, time);
        self.frames += frames as u64;
        output
    }

    /// Plays `node` alone.
    fn play(&self, node: impl Node) -> crate::NodeId {
        self.section
            .edit(|g| {
                let (node, output) = (g.add(node), g.output());
                g.connect(node, output);
                node
            })
            .unwrap()
    }
}

/// Each channel holds a value of its own.
fn constant<const N: usize>(values: [f32; N]) -> impl Node {
    source(N, move |_, buffer| {
        for (channel, value) in values.iter().enumerate() {
            buffer.channel_mut(channel).fill(*value);
        }
    })
}

/// A sine that tells by its phase what time it is.
fn sine(frequency: f64) -> impl Node {
    source(1, move |cx, buffer| {
        let start = (cx.time().as_nanos() - START) as f64 * 1e-9;
        let rate = f64::from(cx.rate());
        for (frame, sample) in buffer.channel_mut(0).iter_mut().enumerate() {
            let time = start + frame as f64 / rate;
            *sample = (TAU * frequency * time).sin() as f32 * 0.5;
        }
    })
}

/// How a sine of `frequency` in Hz is in `samples`: its amplitude, its phase in turns, and the
/// RMS of all else.
fn find_sine(samples: &[f32], rate: f64, frequency: f64) -> (f64, f64, f64) {
    let (mut sin, mut cos) = (0.0, 0.0);
    let (mut ss, mut cc, mut sc) = (0.0, 0.0, 0.0);
    let turns = |i: usize| (TAU * frequency * i as f64 / rate).sin_cos();
    for (i, &sample) in samples.iter().enumerate() {
        let (s, c) = turns(i);
        sin += f64::from(sample) * s;
        cos += f64::from(sample) * c;
        ss += s * s;
        cc += c * c;
        sc += s * c;
    }
    let determinant = ss * cc - sc * sc;
    let a = (sin * cc - cos * sc) / determinant;
    let b = (cos * ss - sin * sc) / determinant;
    let rest = samples.iter().enumerate().map(|(i, &sample)| {
        let (s, c) = turns(i);
        (f64::from(sample) - a * s - b * c).powi(2)
    });
    let rest = (rest.sum::<f64>() / samples.len() as f64).sqrt();
    (a.hypot(b), b.atan2(a) / TAU, rest)
}
