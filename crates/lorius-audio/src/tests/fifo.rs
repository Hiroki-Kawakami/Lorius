/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

use std::f64::consts::TAU;
use std::thread;
use std::time::{Duration, Instant};

use super::{Player, RATE, constant, find_sine, sine};
use crate::{Error, HostTime, fifo, fifo_sink, source};

const SECOND: Duration = Duration::from_secs(1);

/// Samples that are all different.
fn ramp(count: usize) -> Vec<f32> {
    (0..count).map(|i| (i + 1) as f32 * 1e-5).collect()
}

/// The part of `samples` that is not silent.
fn sounding(samples: &[f32]) -> &[f32] {
    let first = samples.iter().position(|&s| s != 0.0).unwrap_or(0);
    let end = samples.iter().rposition(|&s| s != 0.0).map_or(0, |i| i + 1);
    &samples[first..end]
}

#[test]
fn what_is_written_comes_out_as_it_is() {
    let mut player = Player::new(2);
    let (mut writer, reader) = fifo(2, RATE, SECOND).unwrap();
    player.play(reader);
    let written = ramp(20_000);
    assert_eq!(writer.write(&written), 10_000);
    assert_eq!(writer.room(), 38_000);
    drop(writer);
    let made = player.render(13_000);
    // It fades in where it starts.
    assert_eq!(made[480..20_000], written[480..]);
    assert_eq!(made[20_000..], vec![0.0; 6000]);
}

#[test]
fn a_gap_is_silent_and_loses_nothing() {
    let mut player = Player::new(1);
    let (mut writer, reader) = fifo(1, RATE, SECOND).unwrap();
    player.play(reader);
    let written = ramp(6000);
    writer.write(&written[..3000]);
    let first = player.render(4000);
    writer.write(&written[3000..]);
    let second = player.render(4000);
    assert_eq!(first[240..2700], written[240..2700]);
    // The end waits for what follows, and fades until that comes.
    let start = first.iter().rposition(|&s| s != 0.0).unwrap();
    assert!((2960..3000).contains(&start), "{start}");
    // The last one of the fade is silent.
    assert_eq!(second[300..2700], written[start + 302..start + 2702]);
}

#[test]
fn a_prefill_is_waited_for() {
    let mut player = Player::new(1);
    let (mut writer, reader) = fifo(1, RATE, SECOND).unwrap();
    player.play(reader.prefill(Duration::from_millis(100)));
    writer.write(&[0.5; 4799]);
    assert_eq!(player.render(1000), [0.0; 1000]);
    writer.write(&[0.5]);
    assert_eq!(player.render(1000)[999], 0.5);
}

#[test]
fn another_rate_is_converted() {
    for (from, frequency) in [
        (44_100, 997.0),
        (96_000, 5000.0),
        (8000, 440.0),
        (192_000, 60.0),
    ] {
        let mut player = Player::new(1);
        let (mut writer, reader) = fifo(1, from, SECOND).unwrap();
        player.play(reader);
        let wave = (0..from / 2).map(|i| {
            let time = f64::from(i) / f64::from(from);
            (TAU * frequency * time).sin() as f32 * 0.5
        });
        let wave: Vec<f32> = wave.collect();
        assert_eq!(writer.write(&wave), wave.len());
        let made = player.render(20_000);
        let (amplitude, phase, rest) = find_sine(&made[2000..], f64::from(RATE), frequency);
        assert!((amplitude - 0.5).abs() < 0.001, "{from}: {amplitude}");
        assert!(rest < 0.5e-4, "{from}: {rest}");
        let late = (2000.0 / f64::from(RATE) * frequency).fract();
        let off = (phase - late).rem_euclid(1.0);
        assert!(off.min(1.0 - off) < 0.001, "{from}: {off}");
    }
}

#[test]
fn what_the_other_rate_cannot_hold_is_left_out() {
    let mut player = Player::new(1);
    let (mut writer, reader) = fifo(1, 96_000, SECOND).unwrap();
    player.play(reader);
    let wave = (0..48_000).map(|i| (TAU * 30_000.0 * f64::from(i) / 96_000.0).sin() as f32);
    writer.write(&wave.collect::<Vec<f32>>());
    let made = player.render(20_000);
    let loudest = made[2000..].iter().fold(0f32, |m, s| m.max(s.abs()));
    assert!(loudest < 1e-3, "{loudest}");
}

#[test]
fn a_writer_waits_for_room() {
    let (mut writer, reader) = fifo(1, RATE, Duration::from_millis(100)).unwrap();
    let written = ramp(20_000);
    let timeout = writer.write_all(&written, Duration::from_millis(20));
    assert!(matches!(timeout, Err(Error::Timeout)));
    assert_eq!(writer.room(), 0);
    assert_eq!(writer.buffered(), Duration::from_millis(100));

    let mut player = Player::new(1);
    player.play(reader);
    let writing = thread::spawn(move || writer.write_all(&written[4800..], SECOND * 10));
    let mut made = Vec::new();
    let end = Instant::now() + SECOND * 10;
    while sounding(&made).len() < 19_999 && Instant::now() < end {
        made.extend(player.render(480));
        thread::sleep(Duration::from_millis(1));
    }
    writing.join().unwrap().unwrap();

    let (mut writer, reader) = fifo(1, RATE, Duration::from_millis(1)).unwrap();
    drop(reader);
    assert!(matches!(
        writer.write_all(&[0.0; 1000], SECOND),
        Err(Error::Closed)
    ));
}

#[test]
fn a_live_writer_is_followed() {
    // The writer is 200 ppm fast, and gives 10 ms at a time.
    let mut player = Player::new(1);
    let (writer, reader) = fifo(1, RATE, SECOND).unwrap();
    player.play(reader.live(Duration::from_millis(5)));
    let ring = writer.ring_for_tests();
    let mut written = 0u32;
    let mut made = Vec::new();
    for _ in 0..9000 {
        let due = |written: u32| f64::from(written) / (f64::from(RATE) * 1.0002);
        let now = (player.time().as_nanos() - super::START) as f64 * 1e-9;
        while due(written + 480) <= now {
            let block = (written..written + 480)
                .map(|i| (TAU * 440.0 * f64::from(i) / f64::from(RATE)).sin() as f32 * 0.5);
            let at = super::START + (due(written + 480) * 1e9) as u64;
            let at = HostTime::from_nanos(at);
            ring.write(&block.collect::<Vec<f32>>(), at, at);
            written += 480;
        }
        made = [made, player.render(256)].concat();
        if made.len() > RATE as usize {
            made.drain(..made.len() - RATE as usize);
        }
    }
    let (amplitude, _, rest) = find_sine(&made, f64::from(RATE), 440.0 * 1.0002);
    assert!((amplitude - 0.5).abs() < 0.001, "{amplitude}");
    assert!(rest < 0.002, "{rest}");
}

#[test]
fn a_sink_is_read_by_another_thread() {
    let mut player = Player::new(1);
    let (sink, mut reader) = fifo_sink(2, Duration::from_millis(100)).unwrap();
    let edited = player.section.edit(|g| {
        let from = g.add(sine(1000.0));
        g.add_after(from, sink)
    });
    let sink = edited.unwrap();
    assert_eq!(reader.rate(), Some(RATE));
    assert_eq!(reader.time(), None);
    player.render(1000);
    let mut samples = vec![0.0; 1200];
    assert_eq!(reader.read(&mut samples), 600);
    assert_eq!(samples[2], (TAU / 48.0).sin() as f32 * 0.5);
    let time = reader.time().unwrap().as_nanos() - super::START;
    assert!(time.abs_diff(12_500_000) <= 1, "{time}");
    assert_eq!(reader.read(&mut samples), 400);

    player.render(9000);
    assert_eq!(reader.read(&mut samples), 600);
    // It holds 100 ms and a block.
    assert_eq!(reader.lost(), 9000 - 4800 - 512);

    player.section.edit(|g| g.remove(sink)).unwrap();
    player.render(1);
    let mut rest = vec![0.0; 20_000];
    let ended = reader.read_all(&mut rest, SECOND * 5);
    assert!(matches!(ended, Err(Error::Closed)));
}

#[test]
fn integers_are_written_as_parts_of_full_scale() {
    let mut player = Player::new(1);
    let (mut writer, reader) = fifo(1, RATE, SECOND).unwrap();
    player.play(reader);
    let short = [i16::MIN, -1, 0, 16_384, i16::MAX].repeat(200);
    let long = [i32::MIN, -256, 0, 1 << 30, i32::MAX - 255].repeat(200);
    assert_eq!(writer.write(&short), 1000);
    writer.write_all(&long, SECOND).unwrap();
    drop(writer);
    let made = player.render(2000);
    let step = 1.0 / 32_768.0;
    assert_eq!(made[500..505], [-1.0, -step, 0.0, 0.5, 1.0 - step]);
    let step = 1.0 / 8_388_608.0;
    assert_eq!(made[1500..1505], [-1.0, -step, 0.0, 0.5, 1.0 - step]);
}

#[test]
fn integers_that_are_read_stay_within_full_scale() {
    let mut player = Player::new(1);
    let (sink, mut reader) = fifo_sink(5, SECOND).unwrap();
    let edited = player.section.edit(|g| {
        let from = g.add(constant([-2.0, -1.0, 0.7 / 32_768.0, 0.5, 2.0]));
        g.add_after(from, sink);
    });
    edited.unwrap();
    player.render(100);
    let mut short = [0i16; 5];
    assert_eq!(reader.read(&mut short), 1);
    assert_eq!(short, [i16::MIN, i16::MIN, 1, 16_384, i16::MAX]);
    let mut long = [0i32; 5];
    reader.read_all(&mut long, SECOND).unwrap();
    assert_eq!(long, [i32::MIN, i32::MIN, 45_875, 1 << 30, i32::MAX]);
}

#[test]
fn nothing_is_allocated_for_many_nodes() {
    let mut player = Player::new(2);
    for _ in 0..40 {
        player.play(constant([0.01]));
        player.play(source(2, |_, _| {}));
    }
    assert_eq!(player.render(600).len(), 1200);
}
