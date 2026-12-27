/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

#![cfg(any(target_os = "macos", windows))]

mod common;

use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use lorius_media_interposer::{
    Clock, ClockId, Error, FlowDefinition, FlowWriter, HostClock, MediaTime, Rational, Result,
    SampleFormat, Samples, wait_for_times,
};

use common::*;

const PERIOD: Duration = Duration::from_millis(20);
const SHORT: Duration = Duration::from_millis(10);

fn at(millis: u64) -> MediaTime {
    MediaTime::from_nanos(millis * 1_000_000)
}

fn timed_flow(history: u32) -> FlowDefinition {
    FlowDefinition {
        history,
        clock: Some(ClockId::Host),
        ..data_flow(64, 2)
    }
}

fn write_at(writer: &FlowWriter, index: u64, time: MediaTime) {
    let mut grain = writer.open_grain(index).unwrap();
    grain.payload_mut().fill(index as u8);
    grain.set_time(time);
    grain.commit();
}

#[test]
fn grains_are_found_by_time() {
    let d = timed_flow(4);
    let (_domain, _instance, writer, reader) = open(&d);
    assert!(matches!(
        reader.get_grain_at_non_blocking(at(100)),
        Err(Error::TimeNotReady(_))
    ));
    for index in 0..10 {
        write_at(&writer, index, at(100 + index * 20));
    }
    // The ring holds two that may be held, one to write and four before.
    for index in 3..10 {
        for into in [0, 19] {
            let time = at(100 + index * 20 + into);
            let grain = reader.get_grain_at_non_blocking(time).unwrap();
            assert_eq!(grain.index(), index);
            assert_eq!(grain.time(), Some(at(100 + index * 20)));
            assert!(intact(grain.payload().unwrap(), index));
        }
    }
    assert!(matches!(
        reader.get_grain_at_non_blocking(at(159)),
        Err(Error::TimeUnavailable(_))
    ));
    assert!(matches!(
        reader.get_grain_at(at(159), SHORT),
        Err(Error::TimeUnavailable(_))
    ));
    assert_eq!(reader.get_grain_at(at(279), SHORT).unwrap().index(), 8);
    // Another grain may be nearer to it.
    assert!(matches!(
        reader.get_grain_at(at(281), SHORT),
        Err(Error::Timeout)
    ));
    let latest = reader.get_grain_at_non_blocking(at(5000)).unwrap();
    assert_eq!(latest.index(), 9);
}

#[test]
fn the_rate_tells_how_long_a_grain_shows() {
    let d = FlowDefinition {
        grain_rate: Some(Rational {
            numerator: 50,
            denominator: 1,
        }),
        ..timed_flow(0)
    };
    let (_domain, _instance, writer, reader) = open(&d);
    write_at(&writer, 0, at(100));
    assert_eq!(reader.get_grain_at(at(119), SHORT).unwrap().index(), 0);
    assert!(matches!(
        reader.get_grain_at(at(120), SHORT),
        Err(Error::Timeout)
    ));
}

#[test]
fn history_is_there_while_readers_hold_grains() {
    let d = timed_flow(6);
    let (_domain, _instance, writer, reader) = open(&d);
    for index in 0..8 {
        write_at(&writer, index, at(index * 20));
    }
    // A reader that stays 6 grains behind holds two of them all along.
    let mut held = std::collections::VecDeque::new();
    for index in 8..200 {
        write_at(&writer, index, at(index * 20));
        held.push_back(
            reader
                .get_grain_at_non_blocking(at((index - 6) * 20))
                .unwrap(),
        );
        assert_eq!(held.back().unwrap().index(), index - 6);
        if held.len() > 2 {
            held.pop_front();
        }
        for grain in &held {
            assert!(intact(grain.payload().unwrap(), grain.index()));
        }
    }
    assert!(!reader.is_detached());
}

#[test]
fn grains_without_a_time_are_not_found_by_one() {
    let d = timed_flow(2);
    let (domain, instance, writer, reader) = open(&d);
    write(&writer, 0);
    assert_eq!(reader.get_latest(SECOND).unwrap().time(), None);
    assert!(matches!(
        reader.get_grain_at_non_blocking(at(1)),
        Err(Error::TimeNotReady(_))
    ));
    write_at(&writer, 1, at(100));
    write(&writer, 2);
    let grain = reader.get_grain_at(at(100), SHORT).unwrap();
    assert_eq!(grain.index(), 1);

    let without = data_flow(64, 2);
    let (writer, _) = instance.create_flow_writer(&without).unwrap();
    let reader = instance.create_flow_reader(&without.id).unwrap();
    write(&writer, 0);
    assert!(matches!(
        reader.get_grain_at_non_blocking(at(1)),
        Err(Error::NoClock)
    ));
    let reader = domain.instance().create_flow_reader(&without.id).unwrap();
    let refused = wait_for_times(&[(&reader, at(1))], SHORT);
    assert!(matches!(refused, Err(Error::NoClock)));
}

/// Always tells the same.
struct Stopped(MediaTime);

impl Clock for Stopped {
    fn now(&self) -> Result<MediaTime> {
        Ok(self.0)
    }
}

#[test]
fn readers_know_the_clocks_their_instance_was_given() {
    let d = FlowDefinition {
        clock: Some("studio".into()),
        ..data_flow(64, 2)
    };
    let (domain, _instance, writer, reader) = open(&d);
    assert!(matches!(reader.clock(), Err(Error::NoClock)));
    write_at(&writer, 0, at(100));
    // Times need no clock.
    let grain = reader.get_grain_at_non_blocking(at(100)).unwrap();
    assert_eq!(grain.time(), Some(at(100)));

    let instance = domain
        .instance()
        .with_clock("studio", Arc::new(Stopped(at(7))));
    let reader = instance.create_flow_reader(&d.id).unwrap();
    let clock = reader.clock().unwrap();
    assert_eq!(clock.now().unwrap(), at(7));
    let before = HostClock.now().unwrap();
    let (time, host) = clock.now_with_host().unwrap();
    assert_eq!(time, at(7));
    assert!(before <= host && host <= HostClock.now().unwrap());
}

#[test]
fn flows_are_waited_for_together() {
    let video = FlowDefinition {
        grain_rate: Some(Rational {
            numerator: 50,
            denominator: 1,
        }),
        ..timed_flow(4)
    };
    let sound = audio_flow(SampleFormat::Float32, 48_000);
    let domain = TempDomain::new();
    let instance = domain.instance();
    let (video_writer, _) = instance.create_flow_writer(&video).unwrap();
    let (mut sound_writer, _) = instance.create_audio_writer(&sound).unwrap();
    let video_reader = instance.create_flow_reader(&video.id).unwrap();
    let sound_reader = instance.create_audio_reader(&sound.id).unwrap();
    let wait = |video, sound, timeout| {
        wait_for_times(&[(&video_reader, video), (&sound_reader, sound)], timeout)
    };

    write_at(&video_writer, 0, at(100));
    assert!(matches!(
        wait(at(100), at(100) + PERIOD, SHORT),
        Err(Error::Timeout)
    ));
    let block = [0f32; 960];
    let mut write_sound = |index: u64| {
        let time = at(100) + Duration::from_millis(index / 48);
        let samples = Samples::Interleaved(&block);
        sound_writer.write(index, Some(time), samples).unwrap();
    };
    write_sound(0);
    assert!(matches!(
        wait(at(100), at(100) + PERIOD, SHORT),
        Err(Error::Timeout)
    ));
    write_sound(480);
    wait(at(100), at(100) + PERIOD, Duration::ZERO).unwrap();
    assert!(matches!(
        wait(at(120), at(100) + PERIOD, SHORT),
        Err(Error::Timeout)
    ));

    let started = Instant::now();
    thread::scope(|scope| {
        scope.spawn(|| {
            thread::sleep(SHORT);
            write_at(&video_writer, 1, at(120));
            write_sound(960);
            write_sound(1440);
        });
        wait(at(120), at(120) + PERIOD, SECOND).unwrap();
    });
    assert!(started.elapsed() < SECOND);

    let other = FlowDefinition {
        clock: Some(ClockId::Tai),
        ..timed_flow(0)
    };
    let (_writer, _) = instance.create_flow_writer(&other).unwrap();
    let other_reader = instance.create_flow_reader(&other.id).unwrap();
    let mixed = wait_for_times(&[(&video_reader, at(1)), (&other_reader, at(1))], SHORT);
    assert!(matches!(mixed, Err(Error::ClocksDiffer)));
    drop(video_writer);
    assert!(matches!(
        wait(at(900), at(100), SECOND),
        Err(Error::FlowInactive(_))
    ));
}
