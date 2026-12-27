/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

//! Reading several flows for the same time.

use std::time::{Duration, Instant};

use crate::{AudioReader, Error, FlowReader, MediaTime, Result};

/// A reader of a flow whose grains or samples have times.
pub trait TimedReader: reads::Timed {}

impl TimedReader for FlowReader {}
impl TimedReader for AudioReader {}

pub(crate) mod reads {
    use std::time::Duration;

    use crate::{FlowDefinition, MediaTime, Result};

    pub trait Timed {
        fn definition(&self) -> &FlowDefinition;

        /// Waits until what is to be read for `time` is known, or gone.
        fn wait_for(&self, time: MediaTime, timeout: Duration) -> Result<()>;
    }
}

/// Waits up to `timeout` in all until each flow has come as far as the time beside its reader:
/// one of grains until the grain to show at that time is known, one of audio until every sample
/// before that time is committed. The flows must have the same clock, or this fails with
/// [`Error::ClocksDiffer`]. That something was there does not keep it from being overwritten.
pub fn wait_for_times(readers: &[(&dyn TimedReader, MediaTime)], timeout: Duration) -> Result<()> {
    let mut clocks = readers.iter().map(|(reader, _)| &reader.definition().clock);
    if let Some(first) = clocks.next() {
        if first.is_none() {
            return Err(Error::NoClock);
        }
        if clocks.any(|clock| clock != first) {
            return Err(Error::ClocksDiffer);
        }
    }
    let started = Instant::now();
    for (reader, time) in readers {
        reader.wait_for(*time, timeout.saturating_sub(started.elapsed()))?;
    }
    Ok(())
}
