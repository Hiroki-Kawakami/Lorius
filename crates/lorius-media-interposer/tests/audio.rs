/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

#![cfg(any(target_os = "macos", windows))]

mod common;

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use lorius_media_interposer::{
    AudioReader, AudioWriter, Error, MediaTime, SampleFormat, Samples, SamplesMut,
};

use common::*;

const START: MediaTime = MediaTime::from_nanos(1_000_000_000);

/// Samples that tell their index: that itself on the left, and its negative on the right.
fn told(index: u64, count: usize) -> Vec<i32> {
    let indexes = (index..).take(count);
    indexes
        .flat_map(|index| [index as i32, -(index as i32)])
        .collect()
}

/// `START` for sample 0, and as late as the rate says for others.
fn due(index: u64) -> MediaTime {
    START + Duration::from_nanos(index * 1_000_000_000 / 48_000)
}

fn write_told(writer: &mut AudioWriter, index: u64, count: usize) {
    let samples = told(index, count);
    writer
        .write(index, Some(due(index)), Samples::Interleaved(&samples))
        .unwrap();
}

fn read_told(reader: &AudioReader, index: u64, count: usize) -> Result<Vec<i32>, Error> {
    let mut samples = vec![0; count * 2];
    reader.read_non_blocking(index, SamplesMut::Interleaved(&mut samples))?;
    Ok(samples)
}

#[test]
fn samples_are_read_from_anywhere() {
    let d = audio_flow(SampleFormat::S32, 4800);
    let (_domain, _instance, mut writer, reader) = open_audio(&d);
    assert_eq!(reader.available(), 0..0);
    assert!(matches!(
        read_told(&reader, 0, 1),
        Err(Error::SamplesNotReady(0))
    ));
    for block in 0..100 {
        write_told(&mut writer, block * 441, 441);
    }
    let end = 100 * 441;
    assert_eq!(writer.next_index(), end);
    assert_eq!(reader.available(), end - 4800..end);
    for start in [end - 4800, end - 1000, end - 512] {
        assert_eq!(read_told(&reader, start, 512).unwrap(), told(start, 512));
    }
    assert_eq!(
        read_told(&reader, end - 4800, 4800).unwrap(),
        told(end - 4800, 4800)
    );
    assert!(matches!(
        read_told(&reader, end - 511, 512),
        Err(Error::SamplesNotReady(_))
    ));
    assert!(matches!(
        read_told(&reader, 0, 512),
        Err(Error::SamplesUnavailable(0))
    ));
    assert!(matches!(
        read_told(&reader, end - 4801, 4801),
        Err(Error::InvalidSamples(_))
    ));
}

#[test]
fn channels_are_apart_or_in_turn() {
    let d = audio_flow(SampleFormat::S16, 480);
    let (_domain, _instance, mut writer, reader) = open_audio(&d);
    let (left, right) = ([1i16, 2, 3], [-1i16, -2, -3]);
    let time = Some(START);
    let planar = Samples::Planar(&[&left, &right]);
    writer.write(0, time, planar).unwrap();
    let in_turn = Samples::Interleaved(&[4i16, -4, 5, -5]);
    writer.write(3, time, in_turn).unwrap();

    let mut all = [0i16; 10];
    reader
        .read_non_blocking(0, SamplesMut::Interleaved(&mut all))
        .unwrap();
    assert_eq!(all, [1, -1, 2, -2, 3, -3, 4, -4, 5, -5]);
    let (mut left, mut right) = ([0i16; 4], [0i16; 4]);
    reader
        .read_non_blocking(1, SamplesMut::Planar(&mut [&mut left, &mut right]))
        .unwrap();
    assert_eq!((left, right), ([2, 3, 4, 5], [-2, -3, -4, -5]));
}

#[test]
fn formats_are_read_as_they_are_or_as_floats() {
    let half = |reader: &AudioReader| {
        let mut read = [0f32; 2];
        reader
            .read_non_blocking(0, SamplesMut::Interleaved(&mut read))
            .unwrap();
        assert_eq!(read, [0.5, -0.5]);
    };
    let time = Some(START);

    let d = audio_flow(SampleFormat::S16, 480);
    let (_domain, _instance, mut writer, reader) = open_audio(&d);
    let samples = Samples::Interleaved(&[0x4000i16, -0x4000]);
    writer.write(0, time, samples).unwrap();
    half(&reader);
    let wrong = Samples::Interleaved(&[0i32; 2]);
    assert!(matches!(
        writer.write(1, time, wrong),
        Err(Error::InvalidSamples(_))
    ));
    let mut wrong = [0i32; 2];
    assert!(matches!(
        reader.read_non_blocking(0, SamplesMut::Interleaved(&mut wrong)),
        Err(Error::InvalidSamples(_))
    ));

    for format in [SampleFormat::S24, SampleFormat::S32] {
        let d = audio_flow(format, 480);
        let (_domain, _instance, mut writer, reader) = open_audio(&d);
        let samples = Samples::Interleaved(&[0x4000_0000i32, -0x4000_0000]);
        writer.write(0, time, samples).unwrap();
        half(&reader);
        assert_eq!(
            read_told(&reader, 0, 1).unwrap(),
            [0x4000_0000, -0x4000_0000]
        );
    }

    let d = audio_flow(SampleFormat::Float32, 480);
    let (_domain, _instance, mut writer, reader) = open_audio(&d);
    let samples = Samples::Interleaved(&[0.5f32, -0.5]);
    writer.write(0, time, samples).unwrap();
    half(&reader);
}

#[test]
fn what_cannot_be_written_is_refused() {
    let mut d = audio_flow(SampleFormat::S32, 480);
    let (_domain, instance, mut writer, _reader) = open_audio(&d);
    let time = Some(START);
    let samples = told(0, 481);
    let invalid = |written| assert!(matches!(written, Err(Error::InvalidSamples(_))));
    invalid(writer.write(0, time, Samples::Interleaved(&samples)));
    invalid(writer.write(0, time, Samples::Interleaved(&samples[..3])));
    invalid(writer.write(0, None, Samples::Interleaved(&samples[..2])));
    write_told(&mut writer, 10, 10);
    let two = Samples::Interleaved(&samples[..2]);
    assert!(matches!(
        writer.write(19, time, two),
        Err(Error::IndexNotIncreasing(19))
    ));
    assert!(matches!(
        writer.write(u64::MAX, time, two),
        Err(Error::IndexNotIncreasing(_))
    ));
    assert!(matches!(
        instance.create_flow_reader(&d.id),
        Err(Error::Unsupported(_))
    ));
    drop(writer);
    assert!(matches!(
        instance.create_flow_writer(&d),
        Err(Error::Unsupported(_))
    ));
    let grains = data_flow(64, 2);
    assert!(matches!(
        instance.create_audio_writer(&grains),
        Err(Error::Unsupported(_))
    ));

    d.clock = None;
    let (mut writer, _) = instance.create_audio_writer(&d).unwrap();
    assert!(matches!(writer.write(0, time, two), Err(Error::NoClock)));
    writer.write(0, None, two).unwrap();
    let reader = instance.create_audio_reader(&d.id).unwrap();
    assert_eq!(read_told(&reader, 0, 1).unwrap(), told(0, 1));
    assert!(matches!(reader.time_of(0), Err(Error::NoClock)));
    assert!(matches!(reader.clock(), Err(Error::NoClock)));
}

#[test]
fn skipped_samples_are_not_read() {
    let d = audio_flow(SampleFormat::S32, 4800);
    let (_domain, _instance, mut writer, reader) = open_audio(&d);
    write_told(&mut writer, 1000, 100);
    write_told(&mut writer, 1100, 100);
    write_told(&mut writer, 1300, 100);
    assert_eq!(reader.available(), 1000..1400);
    let unavailable = |start, count| {
        let read = read_told(&reader, start, count);
        assert!(matches!(read, Err(Error::SamplesUnavailable(_))), "{start}");
    };
    assert_eq!(read_told(&reader, 1000, 200).unwrap(), told(1000, 200));
    assert_eq!(read_told(&reader, 1300, 100).unwrap(), told(1300, 100));
    unavailable(999, 2);
    unavailable(1199, 2);
    unavailable(1250, 10);
    unavailable(1299, 2);
    unavailable(1000, 400);
    assert!(matches!(
        reader.time_of(1250),
        Err(Error::SamplesUnavailable(1250))
    ));
    assert!(matches!(
        reader.index_at(due(1250)),
        Err(Error::SamplesUnavailable(1250))
    ));

    // Far beyond what the ring holds.
    write_told(&mut writer, 1_000_000, 10);
    assert_eq!(reader.available(), 1_000_000 - 4790..1_000_010);
    assert_eq!(
        read_told(&reader, 1_000_000, 10).unwrap(),
        told(1_000_000, 10)
    );
    unavailable(1300, 100);
    unavailable(999_990, 20);
}

#[test]
fn samples_have_the_time_given_for_those_before() {
    let d = audio_flow(SampleFormat::S32, 48_000);
    let (_domain, _instance, mut writer, reader) = open_audio(&d);
    // The clock is 100 ppm faster than the samples.
    let time_of = |index: u64| START + Duration::from_nanos(index * 1_000_100_000 / 48_000);
    for block in 0..200 {
        let index = block * 480;
        let samples = told(index, 480);
        let samples = Samples::Interleaved(&samples);
        writer.write(index, Some(time_of(index)), samples).unwrap();
    }
    for index in (48_000..96_000).step_by(97) {
        let time = reader.time_of(index).unwrap();
        let error = time.as_nanos().abs_diff(time_of(index).as_nanos());
        assert!(error < 1_100, "{index}: {error} ns");
        assert_eq!(reader.index_at(time).unwrap(), index);
    }
    assert!(matches!(
        reader.index_at(START),
        Err(Error::TimeUnavailable(_)) | Ok(0)
    ));
    assert!(matches!(
        reader.index_at(time_of(96_010)),
        Err(Error::TimeNotReady(_))
    ));
    assert!(matches!(
        reader.time_of(96_000),
        Err(Error::SamplesNotReady(_))
    ));
}

#[test]
fn small_writes_keep_the_whole_history() {
    let d = audio_flow(SampleFormat::S32, 4800);
    let (_domain, _instance, mut writer, reader) = open_audio(&d);
    for index in 0..20_000 {
        write_told(&mut writer, index, 1);
    }
    let start = 20_000 - 4800;
    assert_eq!(read_told(&reader, start, 4800).unwrap(), told(start, 4800));
    assert_eq!(reader.available(), start..20_000);
    for index in start..20_000 {
        let time = reader.time_of(index).unwrap();
        assert!(time.as_nanos().abs_diff(due(index).as_nanos()) <= 1);
    }
}

#[test]
fn readers_wait_for_samples() {
    let d = audio_flow(SampleFormat::S32, 4800);
    let (_domain, _instance, mut writer, reader) = open_audio(&d);
    let mut samples = vec![0; 200];
    let wait = |samples: &mut [i32], timeout| {
        reader.read_at(due(50), SamplesMut::Interleaved(samples), timeout)
    };
    assert!(matches!(
        wait(&mut samples, Duration::from_millis(10)),
        Err(Error::Timeout)
    ));
    let mut waits = Vec::new();
    thread::scope(|scope| {
        scope.spawn(|| {
            for block in 0..40 {
                thread::sleep(Duration::from_millis(5));
                write_told(&mut writer, block * 100, 100);
            }
            drop(writer);
        });
        assert_eq!(wait(&mut samples, SECOND).unwrap(), 50);
        assert_eq!(samples, told(50, 100));
        for block in 2..40 {
            let started = Instant::now();
            let into = SamplesMut::Interleaved(&mut samples);
            reader.read(block * 100, into, SECOND).unwrap();
            waits.push(started.elapsed());
            assert_eq!(samples, told(block * 100, 100));
        }
        let into = SamplesMut::Interleaved(&mut samples);
        assert!(matches!(
            reader.read(4000, into, SECOND),
            Err(Error::FlowInactive(_))
        ));
    });
    // Without being woken, a reader looks again after 100 ms.
    waits.sort();
    let median = waits[waits.len() / 2];
    assert!(median < Duration::from_millis(50), "{median:?}");
}

/// A writer that never waits, against readers that read as far back as they can.
#[test]
fn samples_that_were_overwritten_are_never_returned() {
    const CHECKS: u64 = 20_000;
    let d = audio_flow(SampleFormat::S32, 960);
    let (_domain, instance, mut writer, _reader) = open_audio(&d);
    let (whole, late) = (AtomicU64::new(0), AtomicU64::new(0));
    let done = AtomicBool::new(false);
    thread::scope(|scope| {
        for _ in 0..3 {
            let reader = instance.create_audio_reader(&d.id).unwrap();
            let (whole, late, done) = (&whole, &late, &done);
            scope.spawn(move || {
                let mut samples = vec![0; 512 * 2];
                while !done.load(Ordering::Relaxed) {
                    let start = reader.available().start;
                    let into = SamplesMut::Interleaved(&mut samples);
                    match reader.read_non_blocking(start, into) {
                        Ok(()) => {
                            for (i, pair) in samples.chunks(2).enumerate() {
                                let index = (start as i32).wrapping_add(i as i32);
                                assert_eq!(pair, [index, index.wrapping_neg()]);
                            }
                            whole.fetch_add(1, Ordering::Relaxed);
                        }
                        Err(Error::SamplesUnavailable(_)) => {
                            late.fetch_add(1, Ordering::Relaxed);
                        }
                        Err(Error::SamplesNotReady(_)) => {}
                        Err(e) => panic!("{e}"),
                    }
                }
            });
        }
        let started = Instant::now();
        let mut index = 0;
        while whole.load(Ordering::Relaxed) < CHECKS || late.load(Ordering::Relaxed) == 0 {
            if started.elapsed() > 20 * SECOND {
                break;
            }
            let count = 1 + (index as usize * 7) % 480;
            write_told(&mut writer, index, count);
            index += count as u64;
        }
        done.store(true, Ordering::Relaxed);
    });
    let (whole, late) = (whole.into_inner(), late.into_inner());
    assert!(whole >= CHECKS && late > 0, "{whole} whole, {late} late");
}

#[test]
fn samples_cross_processes() {
    let d = audio_flow(SampleFormat::S32, 48_000);
    let (domain, _instance, mut writer, _reader) = open_audio(&d);
    let mut child = ChildProcess::spawn("cross_process_listener", &domain, &d.id);
    child.wait_for("ready");
    for block in 0..100 {
        write_told(&mut writer, block * 480, 480);
        thread::sleep(Duration::from_millis(1));
    }
    child.wait_for("heard all");
    assert!(child.child.wait().unwrap().success());
}

/// Run by `samples_cross_processes` in a child process.
#[test]
#[ignore]
fn cross_process_listener() {
    let Some((instance, id)) = child_flow() else {
        return;
    };
    let reader = instance.create_audio_reader(&id).unwrap();
    println!("ready");
    let mut samples = vec![0; 512 * 2];
    for start in (0..48_000 - 512).step_by(512) {
        let into = SamplesMut::Interleaved(&mut samples);
        reader.read(start, into, 5 * SECOND).unwrap();
        assert_eq!(samples, told(start, 512));
        assert_eq!(
            reader.index_at(reader.time_of(start).unwrap()).unwrap(),
            start
        );
    }
    println!("heard all");
}
