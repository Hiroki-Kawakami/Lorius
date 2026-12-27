/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

use std::f64::consts::PI;

/// Points of the filter between two samples. What lies between those is interpolated.
const PHASES: usize = 256;
/// Samples on each side of a point, at the lower of the two rates.
const HALF: f64 = 32.0;
const BETA: f64 = 9.0;
/// Where the filter is at half, as a part of the lower of the two bandwidths.
const CUTOFF: f64 = 0.91;
const MAX_TAPS: usize = 2 * HALF as usize * 16;

/// Tells what a signal is between its samples, without what the other rate cannot hold.
pub(crate) struct Filter {
    /// `taps` for each phase, and for one more.
    table: Vec<f32>,
    taps: usize,
}

impl Filter {
    pub(crate) fn new(from: u32, to: u32) -> Self {
        let scale = (f64::from(to) / f64::from(from)).clamp(1.0 / 16.0, 1.0);
        let half = (HALF / scale).ceil();
        let taps = 2 * half as usize;
        let cutoff = CUTOFF * scale;
        let mut table = Vec::with_capacity(taps * (PHASES + 1));
        for phase in 0..=PHASES {
            let point = half - 1.0 + phase as f64 / PHASES as f64;
            let row = (0..taps).map(|tap| {
                let x = tap as f64 - point;
                let edge = (1.0 - (x / half).powi(2)).max(0.0);
                sinc(cutoff * x) * bessel(BETA * edge.sqrt())
            });
            let row: Vec<f64> = row.collect();
            let sum: f64 = row.iter().sum();
            table.extend(row.iter().map(|value| (value / sum) as f32));
        }
        Self { table, taps }
    }

    pub(crate) fn taps(&self) -> usize {
        self.taps
    }

    /// Samples needed before the one a point follows.
    pub(crate) fn before(&self) -> usize {
        self.taps / 2 - 1
    }

    /// The signal `part` of a sample after sample `before()` of `samples`, which are interleaved.
    pub(crate) fn at(&self, samples: &[f32], part: f64, out: &mut [f32]) {
        let phase = part * PHASES as f64;
        let row = (phase as usize).min(PHASES - 1);
        let between = (phase - row as f64) as f32;
        let (low, high) = self.table[row * self.taps..].split_at(self.taps);
        let mut weights = [0.0; MAX_TAPS];
        let weights = &mut weights[..self.taps];
        for ((weight, low), high) in weights.iter_mut().zip(low).zip(high) {
            *weight = low + (high - low) * between;
        }
        out.fill(0.0);
        for (frame, weight) in samples.chunks_exact(out.len()).zip(weights) {
            for (out, sample) in out.iter_mut().zip(frame) {
                *out += sample * *weight;
            }
        }
    }
}

fn sinc(x: f64) -> f64 {
    if x == 0.0 {
        1.0
    } else {
        (PI * x).sin() / (PI * x)
    }
}

/// The modified Bessel function of order 0.
fn bessel(x: f64) -> f64 {
    let quarter = x * x / 4.0;
    let (mut sum, mut term) = (1.0, 1.0);
    for k in 1..64 {
        term *= quarter / f64::from(k * k);
        sum += term;
        if term < sum * 1e-15 {
            break;
        }
    }
    sum
}
