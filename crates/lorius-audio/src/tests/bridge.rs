/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

use std::time::Duration;

use super::{Player, START, find_sine, sine};
use crate::{BridgeReceive, bridge};

/// Renders both as their devices would, for `seconds`, and returns the last second of `to` and
/// when it starts.
fn run(
    from: &mut Player,
    to: &mut Player,
    (first, second): (usize, usize),
    seconds: f64,
) -> (Vec<f32>, f64) {
    let end = START + (seconds * 1e9) as u64;
    let mut made: Vec<f32> = Vec::new();
    while to.time().as_nanos() < end {
        if from.time() <= to.time() {
            from.render(first);
        } else {
            made.extend(to.render(second));
        }
        let most = to.rate as usize * 2;
        if made.len() > most {
            made.drain(..made.len() - most / 2);
        }
    }
    made.drain(..made.len().saturating_sub(to.rate as usize));
    let start = to.frames as f64 - made.len() as f64;
    (made, start / to.rate)
}

fn connect(from: &Player, to: &Player, set: impl FnOnce(BridgeReceive) -> BridgeReceive) {
    let (send, receive) = bridge(1);
    let edited = from.section.edit(|g| {
        let sine = g.add(sine(440.0));
        g.add_after(sine, send);
    });
    edited.unwrap();
    to.play(set(receive));
}

/// How late the sine of 440 Hz is, in seconds, and what else there is.
fn lateness(made: &[f32], start: f64, rate: f64) -> (f64, f64) {
    let (amplitude, phase, rest) = find_sine(made, rate, 440.0);
    assert!((amplitude - 0.5).abs() < 0.001, "{amplitude}");
    let late = (start * 440.0 - phase).rem_euclid(1.0) / 440.0;
    (late, rest)
}

fn bridge_soon(from_rate: u32, to_rate: u32, ppm: f64, blocks: (usize, usize)) {
    let mut from = Player::at(1, from_rate, ppm);
    let mut to = Player::at(1, to_rate, 0.0);
    connect(&from, &to, |receive| receive);
    let (made, start) = run(&mut from, &mut to, blocks, 60.0);
    let (_, rest) = lateness(&made, start, to.rate);
    assert!(rest < 2e-3, "{rest}");
}

#[test]
fn a_faster_clock_is_followed() {
    bridge_soon(48_000, 48_000, 100.0, (512, 512));
}

#[test]
fn a_slower_clock_is_followed() {
    bridge_soon(48_000, 48_000, -300.0, (480, 256));
}

#[test]
fn a_lower_rate_is_bridged() {
    bridge_soon(44_100, 48_000, 50.0, (441, 1024));
}

#[test]
fn a_higher_rate_is_bridged() {
    bridge_soon(48_000, 44_100, 0.0, (128, 441));
}

fn bridge_delayed(ppm: f64) {
    let mut from = Player::at(1, 48_000, ppm);
    let mut to = Player::at(1, 48_000, 0.0);
    let delay = Duration::from_micros(41_234);
    connect(&from, &to, |receive| receive.delay(delay));
    let (made, start) = run(&mut from, &mut to, (512, 480), 60.0);
    let (late, rest) = lateness(&made, start, to.rate);
    let expected = delay.as_secs_f64() % (1.0 / 440.0);
    let off = (late - expected) * 1e6;
    // It still comes closer after a minute, if the clocks are that far apart.
    assert!(off.abs() < 30.0, "{off} us");
    assert!(rest < 2e-3, "{rest}");
}

#[test]
fn a_delay_is_kept_to_the_sample() {
    bridge_delayed(0.0);
}

#[test]
fn a_delay_is_kept_from_a_faster_clock() {
    bridge_delayed(80.0);
}

#[test]
fn a_delay_is_kept_from_a_slower_clock() {
    bridge_delayed(-200.0);
}

#[test]
fn a_bridge_may_lead_back_to_its_section() {
    let mut player = Player::new(1);
    let delay = Duration::from_millis(30);
    let (send, receive) = bridge(1);
    player.play(receive.delay(delay));
    let edited = player.section.edit(|g| {
        let sine = g.add(sine(440.0));
        g.add_after(sine, send);
    });
    edited.unwrap();
    player.render(9600);
    let made = player.render(48_000);
    let (late, rest) = lateness(&made, 0.2, 48_000.0);
    let off = late - 0.030 % (1.0 / 440.0);
    assert!(off.abs() < 1e-6, "{off}");
    assert!(rest < 1e-3, "{rest}");
}

#[test]
fn a_bridge_is_silent_while_nothing_comes_and_goes_on_after() {
    let mut from = Player::new(1);
    let mut to = Player::new(1);
    connect(&from, &to, |receive| receive);
    run(&mut from, &mut to, (480, 480), 1.0);
    let silent = to.render(48_000);
    assert_eq!(silent[4800..], [0.0; 43_200]);
    from.frames = to.frames;
    let end = to.frames as f64 / 48_000.0 + 1.5;
    let (made, start) = run(&mut from, &mut to, (480, 480), end);
    let (_, rest) = lateness(&made, start, to.rate);
    assert!(rest < 1e-3, "{rest}");
}
