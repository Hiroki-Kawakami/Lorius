/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

use std::ops::Add;
use std::time::Duration;

use crate::sys;

/// A time of the system's clock that never goes back, in nanoseconds. It is the clock that audio
/// and display times of the system are of.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Default)]
pub struct HostTime(u64);

impl HostTime {
    pub fn now() -> Self {
        Self(sys::host_nanos())
    }

    pub const fn from_nanos(nanos: u64) -> Self {
        Self(nanos)
    }

    pub const fn as_nanos(self) -> u64 {
        self.0
    }

    /// Seconds from `earlier` to this, below 0 if that is later.
    pub(crate) fn seconds_since(self, earlier: Self) -> f64 {
        (i128::from(self.0) - i128::from(earlier.0)) as f64 * 1e-9
    }

    pub(crate) fn after_frames(self, frames: usize, rate: u32) -> Self {
        Self(self.0 + frames as u64 * 1_000_000_000 / u64::from(rate))
    }
}

impl Add<Duration> for HostTime {
    type Output = Self;

    fn add(self, duration: Duration) -> Self {
        let nanos = u64::try_from(duration.as_nanos()).unwrap_or(u64::MAX);
        Self(self.0.saturating_add(nanos))
    }
}
