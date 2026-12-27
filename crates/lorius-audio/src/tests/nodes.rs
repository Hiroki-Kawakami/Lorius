/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

use std::time::Duration;

use super::{Player, RATE, constant, find_sine, sine};
use crate::{Band, BandKind, Equalizer, Gain, Meter, Mixer, Node, NodeId};

/// The largest step from one sample to the next.
fn largest_step(samples: &[f32]) -> f32 {
    let steps = samples.windows(2).map(|pair| (pair[1] - pair[0]).abs());
    steps.fold(0.0, f32::max)
}

fn play_through(player: &Player, from: impl Node, effect: impl Node) -> NodeId {
    let edited = player.section.edit(|g| {
        let from = g.add(from);
        let effect = g.add_after(from, effect);
        let output = g.output();
        g.connect(effect, output);
        from
    });
    edited.unwrap()
}

#[test]
fn a_gain_changes_without_a_click() {
    let mut player = Player::new(1);
    let (gain, control) = Gain::new(0.5);
    play_through(&player, constant([1.0]), gain);
    assert_eq!(player.render(100), [0.5; 100]);
    control.set(1.0);
    let changing = player.render(1000);
    assert!(largest_step(&changing) < 0.0011);
    assert_eq!(changing[999], 1.0);

    control.fade_to(0.0, Duration::from_millis(100));
    assert_eq!(control.target(), 0.0);
    let fading = player.render(4800);
    assert!((fading[2399] - 0.5).abs() < 0.001, "{}", fading[2399]);
    assert!(fading[4799].abs() < 1e-6);
    // A change on the way starts from where it is.
    control.fade_to(1.0, Duration::from_millis(10));
    player.render(240);
    control.fade_to(0.0, Duration::from_millis(10));
    let back = player.render(480);
    assert!((back[0] - 0.5).abs() < 0.01, "{}", back[0]);
}

#[test]
fn channels_go_to_their_like() {
    let mut player = Player::new(2);
    player.play(constant([0.1, 0.2, 0.4]));
    assert_eq!(player.render(1), [0.1, 0.2]);
    let mut player = Player::new(1);
    player.play(constant([0.25, 0.75]));
    assert_eq!(player.render(1), [0.5]);
    let mut player = Player::new(3);
    player.play(constant([0.5]));
    assert_eq!(player.render(1), [0.5; 3]);
}

#[test]
fn a_mixer_has_a_gain_and_a_matrix_for_each_input() {
    let mut player = Player::new(2);
    let (mixer, control) = Mixer::new(2);
    let edited = player.section.edit(|g| {
        let left = g.add(constant([1.0, 0.0]));
        let both = g.add(constant([0.25, 0.25]));
        control.set_gain(both, 2.0);
        let mixer = g.add(mixer);
        let output = g.output();
        g.connect(left, mixer);
        g.connect(both, mixer);
        g.connect(mixer, output);
        left
    });
    let left = edited.unwrap();
    // What was set before it is heard is there from the start.
    assert_eq!(player.render(600), [1.5, 0.5].repeat(600));

    // The first change of an input is as smooth as others.
    control.set_matrix(left, Some(&[0.0, 0.0, 1.0, 0.0]));
    let changing = player.render(1000);
    let one: Vec<f32> = changing.iter().step_by(2).copied().collect();
    assert!(largest_step(&one) < 0.003);
    assert_eq!(changing[1998..], [0.5, 1.5]);
    control.set_gain(left, 0.5);
    assert_eq!(player.render(1000)[1998..], [0.5, 1.0]);
    control.set_matrix(left, None);
    assert_eq!(player.render(1000)[1998..], [1.0, 0.5]);
}

#[test]
fn bands_change_what_they_are_for() {
    let gain_at = |bands: &[Band], frequency| {
        let mut player = Player::new(1);
        let (equalizer, _) = Equalizer::new(bands).unwrap();
        play_through(&player, sine(frequency), equalizer);
        player.render(4800);
        let made = player.render(4800);
        let (amplitude, ..) = find_sine(&made, f64::from(RATE), frequency);
        20.0 * (amplitude / 0.5).log10()
    };
    let band = |kind, frequency, q| Band { kind, frequency, q };
    let near = |found: f64, expected: f64| {
        assert!((found - expected).abs() < 0.1, "{found} dB");
    };
    near(gain_at(&[], 1000.0), 0.0);
    let peak = [band(BandKind::Peak(6.0), 1000.0, 1.0)];
    near(gain_at(&peak, 1000.0), 6.0);
    near(gain_at(&peak, 50.0), 0.0);
    let low = [band(BandKind::LowShelf(-9.0), 1000.0, 0.707)];
    near(gain_at(&low, 50.0), -9.0);
    near(gain_at(&low, 15_000.0), 0.0);
    let high = [band(BandKind::HighShelf(4.0), 1000.0, 0.707)];
    near(gain_at(&high, 50.0), 0.0);
    near(gain_at(&high, 18_000.0), 4.0);
    let pass = [band(BandKind::LowPass, 1000.0, 0.707)];
    near(gain_at(&pass, 1000.0), -3.0);
    assert!(gain_at(&pass, 10_000.0) < -39.0);
    let pass = [band(BandKind::HighPass, 1000.0, 0.707)];
    near(gain_at(&pass, 1000.0), -3.0);
    assert!(gain_at(&pass, 100.0) < -39.0);
    let both = [
        band(BandKind::Peak(6.0), 1000.0, 1.0),
        band(BandKind::Peak(-2.0), 1000.0, 1.0),
    ];
    near(gain_at(&both, 1000.0), 4.0);
    assert!(Equalizer::new(&[peak[0]; 33]).is_err());
}

#[test]
fn a_band_changes_without_a_click() {
    let mut player = Player::new(1);
    let (equalizer, control) = Equalizer::new(&[]).unwrap();
    play_through(&player, sine(200.0), equalizer);
    let before = largest_step(&player.render(4800));
    let band = |gain| {
        Some(Band {
            kind: BandKind::LowShelf(gain),
            frequency: 1000.0,
            q: 0.707,
        })
    };
    for gain in [-12.0, 0.0, -24.0, -3.0] {
        control.set_band(3, band(gain)).unwrap();
        let step = largest_step(&player.render(4800));
        assert!(step < before * 1.5, "{step} after {before}");
    }
    control.set_band(3, None).unwrap();
    player.render(4800);
    let (amplitude, _, rest) = find_sine(&player.render(4800), f64::from(RATE), 200.0);
    assert!((amplitude - 0.5).abs() < 1e-4 && rest < 1e-4);
    assert!(control.set_band(32, None).is_err());
}

#[test]
fn a_meter_tells_peaks_and_levels() {
    let mut player = Player::new(2);
    let (meter, reader) = Meter::new();
    let (gain, control) = Gain::new(1.0);
    let edited = player.section.edit(|g| {
        let from = g.add(sine(1000.0));
        let gain = g.add_after(from, gain);
        let meter = g.add_after(gain, meter);
        let output = g.output();
        g.connect(meter, output);
    });
    edited.unwrap();
    assert_eq!(reader.channels(), 0);
    let made = player.render(96_000);
    assert!(made.iter().any(|&sample| sample > 0.49));
    assert_eq!(reader.channels(), 1);
    let level = reader.level(0);
    assert!((level.peak - 0.5).abs() < 0.001);
    assert!((level.rms - 0.5 / 2f32.sqrt()).abs() < 0.005);
    assert_eq!(reader.level(0).peak, 0.0);
    assert_eq!(reader.level(1).rms, 0.0);
    control.set(0.0);
    player.render(480);
    reader.level(0);
    player.render(480_000);
    assert_eq!(reader.level(0), crate::Level::default());
}
