/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

//! What of a section runs on the thread of its device.

use std::ptr;
use std::sync::Arc;

use crate::shared::{Linked, Stack};
use crate::{Buffer, HostTime, Inputs, Node, NodeId, ProcessCx};

/// The most frames nodes are called for at once.
pub(crate) const MAX_FRAMES: usize = 512;

/// The nodes of a section in the order they run.
pub(crate) struct Plan {
    pub(crate) steps: Vec<Step>,
    /// What each step made.
    pub(crate) buffers: Vec<Buffer>,
    /// Which step of the plan before each node comes from, and which it goes to.
    pub(crate) moves: Vec<(usize, usize)>,
    pub(crate) input: Option<usize>,
    pub(crate) output: Option<usize>,
    next: *mut Plan,
}

unsafe impl Send for Plan {}

pub(crate) struct Step {
    /// `None` for the input of the section, and until the node is moved here.
    pub(crate) node: Option<Box<dyn Node>>,
    pub(crate) places: Vec<usize>,
    pub(crate) nodes: Vec<NodeId>,
}

impl Linked for Plan {
    fn next(&mut self) -> &mut *mut Self {
        &mut self.next
    }
}

impl Plan {
    pub(crate) fn new(
        steps: Vec<Step>,
        buffers: Vec<Buffer>,
        moves: Vec<(usize, usize)>,
        (input, output): (Option<usize>, Option<usize>),
    ) -> Self {
        Self {
            steps,
            buffers,
            moves,
            input,
            output,
            next: ptr::null_mut(),
        }
    }
}

/// Between a section and its renderer.
pub(crate) struct Link {
    pub(crate) plans: Stack<Plan>,
    /// Plans that were replaced, with the nodes that were removed.
    pub(crate) retired: Stack<Plan>,
}

/// Interleaved samples of a device.
pub(crate) struct Samples<T> {
    pub(crate) samples: T,
    pub(crate) channels: usize,
}

pub(crate) struct Renderer {
    plan: Box<Plan>,
    link: Arc<Link>,
    rate: u32,
}

impl Renderer {
    pub(crate) fn new(link: Arc<Link>, rate: u32) -> Self {
        let nothing = Plan::new(Vec::new(), Vec::new(), Vec::new(), (None, None));
        Self {
            plan: Box::new(nothing),
            link,
            rate,
        }
    }

    /// Runs the section for `frames`, the first of which has `time`.
    pub(crate) fn render(
        &mut self,
        input: Option<Samples<&[f32]>>,
        mut output: Option<Samples<&mut [f32]>>,
        frames: usize,
        (time, now): (HostTime, HostTime),
    ) {
        self.link.plans.take_all(|mut plan| {
            for &(from, to) in &plan.moves {
                plan.steps[to].node = self.plan.steps[from].node.take();
            }
            let old = std::mem::replace(&mut self.plan, plan);
            self.link.retired.push(old);
        });
        let mut done = 0;
        while done < frames {
            let count = (frames - done).min(MAX_FRAMES);
            let cx = ProcessCx {
                rate: self.rate,
                time: time.after_frames(done, self.rate),
                now: now.after_frames(done, self.rate),
                burst: frames,
            };
            let plan = &mut *self.plan;
            for (at, step) in plan.steps.iter_mut().enumerate() {
                let (before, rest) = plan.buffers.split_at_mut(at);
                let buffer = &mut rest[0];
                buffer.silence(count);
                if plan.input == Some(at) {
                    if let Some(Samples { samples, channels }) = input {
                        let part = &samples[done * channels..(done + count) * channels];
                        buffer.read_interleaved(part, channels);
                    }
                } else if let Some(node) = &mut step.node {
                    let inputs = Inputs {
                        buffers: before,
                        places: &step.places,
                        nodes: &step.nodes,
                    };
                    node.process(&cx, &inputs, buffer);
                }
            }
            if let Some(Samples { samples, channels }) = &mut output {
                let part = &mut samples[done * *channels..(done + count) * *channels];
                match plan.output {
                    Some(at) => plan.buffers[at].write_interleaved(part, *channels),
                    None => part.fill(0.0),
                }
            }
            done += count;
        }
    }
}

impl Clone for Samples<&[f32]> {
    fn clone(&self) -> Self {
        *self
    }
}

impl Copy for Samples<&[f32]> {}
