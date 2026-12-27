/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

use std::sync::{Arc, Mutex, OnceLock, PoisonError};
use std::time::Duration;

use super::fifo::keep_up;
use crate::device::check_channels;
use crate::follow::Follower;
use crate::ring::Ring;
use crate::shared::Handoff;
use crate::{Buffer, Inputs, Node, ProcessCx, Result, Shape};

/// How much later than usual a block may come without a gap, unless told otherwise.
const LATENCY: Duration = Duration::from_millis(3);
/// What is kept beyond the delay, in seconds.
const KEPT: f64 = 0.5;

/// Takes sound from one section to another, of the same graph or not: what goes to the first
/// node comes out of the second. Their devices run on clocks of their own, so the speed changes
/// for the two to keep together, by so little that it is not heard.
///
/// It is silent while the section it comes from does not run.
pub fn bridge(channels: usize) -> (BridgeSend, BridgeReceive) {
    let shared = Arc::new(Shared {
        ring: OnceLock::new(),
        follower: Handoff::new(),
        ends: Mutex::default(),
    });
    let send = BridgeSend {
        shared: Arc::clone(&shared),
        channels,
        samples: Vec::new(),
    };
    let receive = BridgeReceive {
        shared,
        channels,
        timing: Timing::Soonest(LATENCY),
        follower: None,
    };
    (send, receive)
}

struct Shared {
    ring: OnceLock<Ring>,
    follower: Handoff<Follower>,
    ends: Mutex<Ends>,
}

/// What each side knows once it is in a section.
#[derive(Default)]
struct Ends {
    from: Option<u32>,
    to: Option<(u32, Duration)>,
}

impl Shared {
    fn join(&self, channels: usize, set: impl FnOnce(&mut Ends)) -> Result<()> {
        check_channels(channels)?;
        let mut ends = self.ends.lock().unwrap_or_else(PoisonError::into_inner);
        set(&mut ends);
        if let Ends {
            from: Some(from),
            to: Some((to, delay)),
        } = *ends
        {
            let kept = (delay.as_secs_f64() + KEPT) * f64::from(from);
            let _ = self.ring.set(Ring::new(channels, kept as usize));
            self.follower.give(Follower::new(channels, from, to));
        }
        Ok(())
    }
}

/// See [`bridge`].
pub struct BridgeSend {
    shared: Arc<Shared>,
    channels: usize,
    samples: Vec<f32>,
}

impl Node for BridgeSend {
    fn shape(&self) -> Shape {
        Shape::sink()
    }

    fn prepare(&mut self, rate: u32, max_frames: usize) -> Result<()> {
        self.samples = vec![0.0; self.channels * max_frames];
        self.shared
            .join(self.channels, |ends| ends.from = Some(rate))
    }

    fn process(&mut self, cx: &ProcessCx, inputs: &Inputs, output: &mut Buffer) {
        let Some(ring) = self.shared.ring.get() else {
            return;
        };
        let samples = &mut self.samples[..output.frames() * self.channels];
        match inputs.first() {
            Some(input) => input.write_interleaved(samples, self.channels),
            None => samples.fill(0.0),
        }
        ring.write(samples, cx.now, cx.time());
    }
}

/// See [`bridge`].
pub struct BridgeReceive {
    shared: Arc<Shared>,
    channels: usize,
    timing: Timing,
    follower: Option<Box<Follower>>,
}

#[derive(Clone, Copy)]
enum Timing {
    Soonest(Duration),
    Delayed(Duration),
}

impl BridgeReceive {
    /// Plays the sound as soon as it can, but for this much. More of it bridges larger
    /// irregularities of the two devices. It is 3 ms unless told otherwise.
    pub fn latency(self, latency: Duration) -> Self {
        let timing = Timing::Soonest(latency);
        Self { timing, ..self }
    }

    /// Has each sound heard `delay` after its time in the section it comes from, as told by
    /// [`ProcessCx::time`]. Bridges from one section with the same delay are heard at the same
    /// time, whatever latency their devices have. One of them may lead back to the section
    /// itself.
    ///
    /// Where the delay is too short for the devices, there is silence.
    pub fn delay(self, delay: Duration) -> Self {
        let timing = Timing::Delayed(delay);
        Self { timing, ..self }
    }
}

impl Node for BridgeReceive {
    fn shape(&self) -> Shape {
        Shape::source(self.channels)
    }

    fn prepare(&mut self, rate: u32, _: usize) -> Result<()> {
        let (Timing::Soonest(kept) | Timing::Delayed(kept)) = self.timing;
        self.shared
            .join(self.channels, |ends| ends.to = Some((rate, kept)))
    }

    fn process(&mut self, cx: &ProcessCx, _: &Inputs, output: &mut Buffer) {
        self.shared.follower.take(&mut self.follower);
        let (Some(follower), Some(ring)) = (&mut self.follower, self.shared.ring.get()) else {
            return;
        };
        match self.timing {
            Timing::Soonest(latency) => {
                keep_up(follower, ring, latency.as_secs_f64(), cx, output);
            }
            Timing::Delayed(delay) => {
                let Some(block) = ring.block() else {
                    return;
                };
                let at = block.heard().at(cx.time(), follower.rate());
                let wanted = at.after(-delay.as_secs_f64() * follower.rate());
                follower.follow(ring, wanted, output);
            }
        }
    }
}
