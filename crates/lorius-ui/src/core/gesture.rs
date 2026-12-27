/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

//! Finds what a finger turns out to do, where the system does not tell.

use std::collections::VecDeque;
use std::time::Duration;

use lorius_gfx::Point;

use crate::platform::Gesture;

/// How far a finger moves, in points, before it is no longer a tap.
pub(super) const TAP_REACH: f32 = 10.0;
const HOLD: Duration = Duration::from_millis(500);

/// The part of a movement that tells how fast it is.
const RECENT: Duration = Duration::from_millis(100);
/// A finger that stays this long before it lifts has stopped.
const RESTED: Duration = Duration::from_millis(50);

/// Where a finger was lately.
#[derive(Default)]
struct Track(VecDeque<(Duration, Point)>);

impl Track {
    fn add(&mut self, now: Duration, at: Point) {
        while self
            .0
            .front()
            .is_some_and(|(then, _)| now.saturating_sub(*then) > RECENT)
        {
            self.0.pop_front();
        }
        self.0.push_back((now, at));
    }

    /// In points per second.
    fn speed(&self, now: Duration) -> Point {
        let (Some(&(from, a)), Some(&(to, b))) = (self.0.front(), self.0.back()) else {
            return Point::default();
        };
        let time = to.saturating_sub(from).as_secs_f32();
        if time <= 0.0 || now.saturating_sub(to) > RESTED {
            return Point::default();
        }
        Point {
            x: (b.x - a.x) / time,
            y: (b.y - a.y) / time,
        }
    }
}

enum Stage {
    Resting {
        from: Point,
        /// When it has been held; `None` once it was, or when nothing is to come of it.
        due: Option<Duration>,
    },
    Sliding {
        last: Point,
    },
}

/// Follows one finger from when it goes down.
pub(super) struct Recognizer {
    stage: Stage,
    track: Track,
}

impl Recognizer {
    /// With `holds`, a long press means something where the finger is.
    pub(super) fn new(at: Point, now: Duration, holds: bool) -> Self {
        let due = holds.then_some(now + HOLD);
        Self::at(Stage::Resting { from: at, due }, at, now)
    }

    /// For a finger that slides however little it moves.
    pub(super) fn sliding(at: Point, now: Duration) -> Self {
        Self::at(Stage::Sliding { last: at }, at, now)
    }

    fn at(stage: Stage, at: Point, now: Duration) -> Self {
        let mut track = Track::default();
        track.add(now, at);
        Self { stage, track }
    }

    pub(super) fn moved(&mut self, at: Point, now: Duration) -> Option<Gesture> {
        self.track.add(now, at);
        match &mut self.stage {
            Stage::Resting { from, .. } => {
                if (at.x - from.x).hypot(at.y - from.y) < TAP_REACH {
                    return None;
                }
                // From here on, so that the content does not jump.
                self.stage = Stage::Sliding { last: at };
                Some(Gesture::SlideStart)
            }
            Stage::Sliding { last } => {
                let last = std::mem::replace(last, at);
                Some(Gesture::Slide(Point {
                    x: at.x - last.x,
                    y: at.y - last.y,
                }))
            }
        }
    }

    pub(super) fn lifted(&self, now: Duration) -> Option<Gesture> {
        match self.stage {
            Stage::Sliding { .. } => Some(Gesture::SlideEnd(Some(self.track.speed(now)))),
            Stage::Resting { .. } => None,
        }
    }

    /// Whether the finger has been held by now, which it tells once.
    pub(super) fn is_held(&mut self, now: Duration) -> bool {
        match &mut self.stage {
            Stage::Resting { due, .. } => due.take_if(|due| *due <= now).is_some(),
            Stage::Sliding { .. } => false,
        }
    }

    /// Has the finger have been held as long as a long press takes.
    #[cfg(feature = "automation")]
    pub(super) fn hold(&mut self, now: Duration) {
        if let Stage::Resting { due: Some(due), .. } = &mut self.stage {
            *due = now;
        }
    }

    /// Has the finger move at `speed`, in points per second.
    #[cfg(feature = "automation")]
    pub(super) fn set_speed(&mut self, now: Duration, speed: Point) {
        let second = Duration::from_secs(1);
        self.track.0 = [(now, Point::default()), (now + second, speed)].into();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn speed_is_that_of_the_last_moments() {
        let mut track = Track::default();
        let ms = Duration::from_millis;
        let at = |y| Point { x: 0.0, y };
        assert_eq!(track.speed(ms(0)), at(0.0));
        track.add(ms(0), at(0.0));
        assert_eq!(track.speed(ms(0)), at(0.0));
        for (time, y) in [(200, 100.0), (220, 100.0), (240, 110.0), (260, 120.0)] {
            track.add(ms(time), at(y));
        }
        assert!((track.speed(ms(270)).y - 20.0 / 0.06).abs() < 0.1);
        assert_eq!(track.speed(ms(400)), at(0.0));
    }

    #[test]
    fn a_finger_slides_or_is_held() {
        let ms = Duration::from_millis;
        let at = |y| Point { x: 0.0, y };
        let mut finger = Recognizer::new(at(0.0), ms(0), true);
        assert_eq!(finger.moved(at(5.0), ms(10)), None);
        assert!(!finger.is_held(ms(499)));
        assert!(finger.is_held(ms(500)) && !finger.is_held(ms(600)));
        assert_eq!(finger.moved(at(12.0), ms(610)), Some(Gesture::SlideStart));
        let slid = Some(Gesture::Slide(at(3.0)));
        assert_eq!(finger.moved(at(15.0), ms(620)), slid);
        assert!(matches!(finger.lifted(ms(620)), Some(Gesture::SlideEnd(_))));
        assert!(!Recognizer::new(at(0.0), ms(0), false).is_held(ms(900)));
    }
}
