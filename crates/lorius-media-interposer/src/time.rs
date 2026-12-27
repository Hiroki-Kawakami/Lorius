/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

use std::collections::BTreeMap;
use std::ops::Add;
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::{Error, Result, sys};

const NANOS_PER_SEC: u128 = 1_000_000_000;

/// How far TAI is ahead of UTC. Systems do not tell; it has not changed since 2017.
const TAI_AHEAD: Duration = Duration::from_secs(37);

/// Nanoseconds since the epoch of the clock that tells it. Times of different clocks do not
/// compare.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct MediaTime(u64);

impl MediaTime {
    pub const fn from_nanos(nanos: u64) -> Self {
        Self(nanos)
    }

    pub const fn as_nanos(self) -> u64 {
        self.0
    }

    /// The epoch where `duration` goes back beyond it.
    pub fn saturating_sub(self, duration: Duration) -> Self {
        Self(self.0.saturating_sub(nanos(duration)))
    }

    /// Zero where `earlier` is later.
    pub fn saturating_duration_since(self, earlier: Self) -> Duration {
        Duration::from_nanos(self.0.saturating_sub(earlier.0))
    }

    /// The time `count` samples later, to the nearest nanosecond.
    pub(crate) fn after_samples(self, count: u64, rate: u32) -> Self {
        let rate = u128::from(rate);
        let later = (u128::from(count) * NANOS_PER_SEC + rate / 2) / rate;
        Self(self.0.saturating_add(saturate(later)))
    }

    /// How many samples `self` is after `start`, to the nearest one.
    pub(crate) fn samples_since(self, start: Self, rate: u32) -> u64 {
        let nanos = u128::from(self.0.saturating_sub(start.0));
        saturate((nanos * u128::from(rate) + NANOS_PER_SEC / 2) / NANOS_PER_SEC)
    }
}

impl Add<Duration> for MediaTime {
    type Output = Self;

    fn add(self, duration: Duration) -> Self {
        Self(self.0.saturating_add(nanos(duration)))
    }
}

fn nanos(duration: Duration) -> u64 {
    saturate(duration.as_nanos())
}

fn saturate(value: u128) -> u64 {
    u64::try_from(value).unwrap_or(u64::MAX)
}

/// Which clock the times of a flow are of. Flows that name the same clock are taken to have the
/// same one.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(from = "String", into = "String")]
pub enum ClockId {
    /// [`HostClock`].
    Host,
    /// International atomic time since 1970. [`TaiClock`], unless
    /// [`Instance::with_clock`](crate::Instance::with_clock) gives a better one.
    Tai,
    /// One that applications know by this name.
    Named(String),
}

impl ClockId {
    pub fn as_str(&self) -> &str {
        match self {
            Self::Host => "host",
            Self::Tai => "tai",
            Self::Named(name) => name,
        }
    }
}

impl From<&str> for ClockId {
    fn from(name: &str) -> Self {
        match name {
            "host" => Self::Host,
            "tai" => Self::Tai,
            _ => Self::Named(name.to_owned()),
        }
    }
}

impl From<String> for ClockId {
    fn from(name: String) -> Self {
        Self::from(name.as_str())
    }
}

impl From<ClockId> for String {
    fn from(id: ClockId) -> Self {
        id.as_str().to_owned()
    }
}

/// Tells the time that grains and samples are stamped with.
pub trait Clock: Send + Sync {
    fn now(&self) -> Result<MediaTime>;

    /// The time of this clock, and that of [`HostClock`] at the same moment. Unless a clock has
    /// both from its source, this is an estimate, off by up to half of what [`now`](Self::now)
    /// takes.
    fn now_with_host(&self) -> Result<(MediaTime, MediaTime)> {
        let mut closest = None;
        for _ in 0..3 {
            let before = sys::host_nanos();
            let time = self.now()?;
            let took = sys::host_nanos().saturating_sub(before);
            if closest.is_none_or(|(least, _)| took < least) {
                closest = Some((took, (time, MediaTime(before + took / 2))));
            }
        }
        Ok(closest.expect("tried").1)
    }
}

/// The clock of the system that never goes back, which all processes share and which the
/// system's audio and display time refer to. It has no meaning beyond this machine and this
/// start of it.
#[derive(Debug, Clone, Copy, Default)]
pub struct HostClock;

impl Clock for HostClock {
    fn now(&self) -> Result<MediaTime> {
        Ok(MediaTime(sys::host_nanos()))
    }

    fn now_with_host(&self) -> Result<(MediaTime, MediaTime)> {
        let now = self.now()?;
        Ok((now, now))
    }
}

/// TAI from the system's time of day. It jumps where that is set.
#[derive(Debug, Clone, Copy, Default)]
pub struct TaiClock;

impl Clock for TaiClock {
    fn now(&self) -> Result<MediaTime> {
        let utc = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_err(|e| Error::Clock(e.to_string()))?;
        Ok(MediaTime(nanos(utc + TAI_AHEAD)))
    }
}

/// The clocks an instance knows.
#[derive(Clone)]
pub(crate) struct Clocks(BTreeMap<ClockId, Arc<dyn Clock>>);

impl Default for Clocks {
    fn default() -> Self {
        let host: Arc<dyn Clock> = Arc::new(HostClock);
        Self(BTreeMap::from([
            (ClockId::Host, host),
            (ClockId::Tai, Arc::new(TaiClock)),
        ]))
    }
}

impl Clocks {
    pub(crate) fn set(&mut self, id: ClockId, clock: Arc<dyn Clock>) {
        assert_ne!(id, ClockId::Host, "the host clock is that of the system");
        self.0.insert(id, clock);
    }

    pub(crate) fn get(&self, id: Option<&ClockId>) -> Option<Arc<dyn Clock>> {
        self.0.get(id?).cloned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn samples_and_times_go_back_and_forth() {
        for rate in [44_100, 48_000, 96_000, 192_000] {
            let start = MediaTime::from_nanos(1_234_567_891);
            for count in (0..10_000_000).step_by(9_973) {
                let time = start.after_samples(count, rate);
                assert_eq!(time.samples_since(start, rate), count, "{count} at {rate}");
            }
        }
        let start = MediaTime::from_nanos(5);
        assert_eq!(
            start.after_samples(48_000, 48_000).as_nanos(),
            1_000_000_005
        );
    }

    #[test]
    fn clocks_are_named() {
        for name in ["host", "tai", "studio"] {
            assert_eq!(ClockId::from(name).as_str(), name);
        }
        assert_eq!(ClockId::from("tai"), ClockId::Tai);
    }

    /// Runs behind the host clock, and is slow to tell.
    struct Behind;

    const BEHIND: Duration = Duration::from_millis(5);

    impl Clock for Behind {
        fn now(&self) -> Result<MediaTime> {
            std::thread::sleep(Duration::from_millis(1));
            let now = HostClock.now()?.saturating_sub(BEHIND);
            std::thread::sleep(Duration::from_millis(1));
            Ok(now)
        }
    }

    #[test]
    fn the_host_time_is_estimated_from_both_sides() {
        let (time, host) = Behind.now_with_host().unwrap();
        let error = (time + BEHIND).as_nanos().abs_diff(host.as_nanos());
        assert!(error < 20_000_000, "{error} ns");
        assert!(HostClock.now().unwrap() >= host);
        let (time, host) = HostClock.now_with_host().unwrap();
        assert_eq!(time, host);
    }

    #[test]
    fn tai_is_ahead_of_the_time_of_day() {
        let utc = SystemTime::now().duration_since(UNIX_EPOCH).unwrap();
        let tai = TaiClock.now().unwrap().as_nanos();
        let ahead = tai - utc.as_nanos() as u64;
        assert!((37_000_000_000..38_000_000_000).contains(&ahead), "{ahead}");
    }
}
