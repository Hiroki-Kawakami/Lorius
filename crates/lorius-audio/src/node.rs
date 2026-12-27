/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

use std::sync::atomic::{AtomicU64, Ordering};

use crate::{Buffer, HostTime, Result};

/// A part of a graph. It is made on any thread, and then runs on that of the audio device.
pub trait Node: Send + 'static {
    fn shape(&self) -> Shape;

    /// Called once before the node runs, where it may still allocate. No call of
    /// [`process`](Self::process) has more than `max_frames`.
    fn prepare(&mut self, _rate: u32, _max_frames: usize) -> Result<()> {
        Ok(())
    }

    /// Makes the next frames. `output` is silent at first. This must not wait, lock or allocate,
    /// as the device plays on meanwhile.
    fn process(&mut self, cx: &ProcessCx, inputs: &Inputs, output: &mut Buffer);

    /// What to call about ten times a second on another thread, as long as the node is there. It
    /// is asked for once, after [`prepare`](Self::prepare).
    fn upkeep(&mut self) -> Option<Upkeep> {
        None
    }
}

pub type Upkeep = Box<dyn FnMut() + Send>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Shape {
    /// How many nodes may be connected to this one.
    pub inputs: usize,
    pub output: Output,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Output {
    /// The sound ends here.
    None,
    Channels(usize),
    /// As many channels as the first input has.
    LikeInput,
}

impl Shape {
    pub const fn source(channels: usize) -> Self {
        Self {
            inputs: 0,
            output: Output::Channels(channels),
        }
    }

    /// One input and as many channels as that.
    pub const fn effect() -> Self {
        Self {
            inputs: 1,
            output: Output::LikeInput,
        }
    }

    pub const fn sink() -> Self {
        Self {
            inputs: 1,
            output: Output::None,
        }
    }
}

/// What a node is called for.
#[derive(Debug, Clone, Copy)]
pub struct ProcessCx {
    pub(crate) rate: u32,
    pub(crate) time: HostTime,
    /// When this runs, as if each of several calls in a row came in its turn.
    pub(crate) now: HostTime,
    /// Frames made in a row.
    pub(crate) burst: usize,
}

impl ProcessCx {
    /// Frames a second.
    pub fn rate(&self) -> u32 {
        self.rate
    }

    /// When the first frame is heard, or in a section of an input, when it was recorded.
    pub fn time(&self) -> HostTime {
        self.time
    }
}

/// What is connected to a node, in the order it was.
pub struct Inputs<'a> {
    pub(crate) buffers: &'a [Buffer],
    /// Where each input is among `buffers`.
    pub(crate) places: &'a [usize],
    pub(crate) nodes: &'a [NodeId],
}

impl<'a> Inputs<'a> {
    pub fn len(&self) -> usize {
        self.places.len()
    }

    pub fn is_empty(&self) -> bool {
        self.places.is_empty()
    }

    pub fn first(&self) -> Option<&'a Buffer> {
        self.places.first().map(|&place| &self.buffers[place])
    }

    pub fn iter(&self) -> impl Iterator<Item = (NodeId, &'a Buffer)> {
        let buffers = self.buffers;
        let nodes = self.nodes.iter().copied();
        nodes.zip(self.places.iter().map(move |&place| &buffers[place]))
    }
}

/// Stands for a node in the section it was added to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct NodeId(u64);

impl NodeId {
    pub(crate) fn next() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        Self(NEXT.fetch_add(1, Ordering::Relaxed))
    }
}

/// A source that `fill` makes the sound of.
pub fn source(
    channels: usize,
    fill: impl FnMut(&ProcessCx, &mut Buffer) + Send + 'static,
) -> impl Node {
    Source { channels, fill }
}

struct Source<F> {
    channels: usize,
    fill: F,
}

impl<F: FnMut(&ProcessCx, &mut Buffer) + Send + 'static> Node for Source<F> {
    fn shape(&self) -> Shape {
        Shape::source(self.channels)
    }

    fn process(&mut self, cx: &ProcessCx, _: &Inputs, output: &mut Buffer) {
        (self.fill)(cx, output);
    }
}
