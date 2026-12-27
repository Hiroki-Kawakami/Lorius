/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

use std::collections::BTreeMap;
use std::sync::Arc;

use super::{Ramp, ramp_frames};
use crate::buffer::share;
use crate::shared::Settings;
use crate::{Buffer, Inputs, MAX_CHANNELS, Node, NodeId, Output, ProcessCx, Shape};

/// Inputs whose changes of gain are smooth from the first one on.
const REMEMBERED: usize = 256;

/// Adds up what is connected to it. Unless told otherwise, the channels of an input go to their
/// like; a single one goes to all, and all go to a single one in equal parts.
pub struct Mixer {
    channels: usize,
    settings: Arc<Settings<Settled>>,
    strips: Vec<Strip>,
    /// The inputs of the last block.
    heard: Vec<NodeId>,
}

/// Controls a [`Mixer`] from any thread. Inputs may be set up before they are connected.
#[derive(Clone)]
pub struct MixerControl(Arc<Settings<Settled>>);

struct Settled {
    channels: usize,
    inputs: BTreeMap<NodeId, Input>,
    /// For the mixer to take over, or those it had before.
    strips: Vec<Strip>,
}

#[derive(Clone)]
struct Input {
    gain: f32,
    matrix: Option<Vec<f32>>,
}

/// How an input goes to the output.
struct Strip {
    node: NodeId,
    gain: f32,
    matrix: Option<Vec<f32>>,
    /// The share of each channel of the input in each one of the output.
    shares: Vec<Ramp>,
    /// Whether `shares` are those of an input that was heard.
    started: bool,
}

impl Mixer {
    pub fn new(channels: usize) -> (Self, MixerControl) {
        let mixer = Self::sum(channels);
        let control = MixerControl(Arc::clone(&mixer.settings));
        (mixer, control)
    }

    /// One that cannot be controlled.
    pub(crate) fn sum(channels: usize) -> Self {
        Self {
            channels,
            settings: Arc::new(Settings::new(Settled {
                channels,
                inputs: BTreeMap::new(),
                strips: Vec::new(),
            })),
            strips: Vec::new(),
            heard: Vec::with_capacity(REMEMBERED),
        }
    }
}

impl MixerControl {
    /// `gain` multiplies the samples of `input`.
    pub fn set_gain(&self, input: NodeId, gain: f32) {
        self.change(input, |input| input.gain = gain);
    }

    /// Tells how much of each channel of `input` goes to each one of the mixer: for the first of
    /// the mixer's, a number for each channel of the input, and so on for the others. `None` is
    /// how it is unless told otherwise.
    pub fn set_matrix(&self, input: NodeId, matrix: Option<&[f32]>) {
        self.change(input, |input| input.matrix = matrix.map(<[f32]>::to_vec));
    }

    /// Forgets what was set for an input that is gone.
    pub fn forget(&self, input: NodeId) {
        self.0.change(|settled| {
            settled.inputs.remove(&input);
            settled.lay_out();
        });
    }

    fn change(&self, input: NodeId, change: impl FnOnce(&mut Input)) {
        self.0.change(|settled| {
            let input = settled.inputs.entry(input).or_insert(Input {
                gain: 1.0,
                matrix: None,
            });
            change(input);
            settled.lay_out();
        });
    }
}

impl Settled {
    fn lay_out(&mut self) {
        let strips = self.inputs.iter().map(|(&node, input)| Strip {
            node,
            gain: input.gain,
            matrix: input.matrix.clone(),
            shares: vec![Ramp::at(0.0); self.channels * MAX_CHANNELS],
            started: false,
        });
        self.strips = strips.collect();
    }
}

impl Strip {
    fn target(&self, (inputs, outputs): (usize, usize), channel: usize, to: usize) -> f32 {
        let share = match &self.matrix {
            Some(matrix) => matrix.get(to * inputs + channel).copied().unwrap_or(0.0),
            None => share(inputs, outputs, channel, to),
        };
        share * self.gain
    }
}

impl Mixer {
    fn adopt(&mut self) {
        self.settings.adopt(|settled| {
            std::mem::swap(&mut self.strips, &mut settled.strips);
            for strip in &mut self.strips {
                let old = settled.strips.iter_mut().find(|old| old.node == strip.node);
                if let Some(old) = old.filter(|old| old.started) {
                    std::mem::swap(&mut strip.shares, &mut old.shares);
                    strip.started = true;
                }
            }
        });
    }
}

impl Node for Mixer {
    fn shape(&self) -> Shape {
        Shape {
            inputs: usize::MAX,
            output: Output::Channels(self.channels),
        }
    }

    fn process(&mut self, cx: &ProcessCx, inputs: &Inputs, output: &mut Buffer) {
        self.adopt();
        for (node, input) in inputs.iter() {
            let Some(strip) = self.strips.iter_mut().find(|strip| strip.node == node) else {
                output.add(input);
                continue;
            };
            let counts = (input.channels(), output.channels());
            for to in 0..counts.1 {
                for channel in 0..counts.0 {
                    let target = strip.target(counts, channel, to);
                    let share = &mut strip.shares[to * MAX_CHANNELS + channel];
                    if !strip.started {
                        let before = if self.heard.contains(&node) {
                            crate::buffer::share(counts.0, counts.1, channel, to)
                        } else {
                            target
                        };
                        *share = Ramp::at(before);
                    }
                    if share.target != target {
                        share.go_to(target, ramp_frames(cx.rate()));
                    }
                    if share.left == 0 && target == 0.0 {
                        continue;
                    }
                    let samples = output.channel_mut(to).iter_mut();
                    for (sample, &from) in samples.zip(input.channel(channel)) {
                        *sample += from * share.next();
                    }
                }
            }
            strip.started = true;
        }
        self.heard.clear();
        self.heard
            .extend(inputs.iter().map(|(node, _)| node).take(REMEMBERED));
    }
}
