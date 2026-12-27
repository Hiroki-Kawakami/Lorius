/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

use std::f64::consts::PI;
use std::sync::Arc;

use super::ramp_frames;
use crate::shared::Settings;
use crate::{Buffer, Error, Inputs, MAX_CHANNELS, Node, ProcessCx, Result, Shape};

const MAX_BANDS: usize = 32;
/// Frames between steps of a filter that changes.
const STEP: usize = 16;

/// Filters its input through bands in a row.
pub struct Equalizer {
    settings: Arc<Settings<Bands>>,
    filters: Vec<Filter>,
    started: bool,
}

/// Controls an [`Equalizer`] from any thread.
#[derive(Clone)]
pub struct EqualizerControl(Arc<Settings<Bands>>);

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Band {
    pub kind: BandKind,
    /// The middle of a peak, or where a shelf or a pass begins, in Hz.
    pub frequency: f32,
    /// How narrow the band is. 0.707 is without a bump for a shelf or a pass.
    pub q: f32,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum BandKind {
    /// Changes what is around the frequency by this many dB.
    Peak(f32),
    /// Changes what is below by this many dB.
    LowShelf(f32),
    /// Changes what is above by this many dB.
    HighShelf(f32),
    /// Leaves what is below.
    LowPass,
    /// Leaves what is above.
    HighPass,
}

type Bands = [Option<Band>; MAX_BANDS];

impl Equalizer {
    /// Fails for more than 32 bands.
    pub fn new(bands: &[Band]) -> Result<(Self, EqualizerControl)> {
        let settings = Arc::new(Settings::new([None; MAX_BANDS]));
        let control = EqualizerControl(Arc::clone(&settings));
        control.set_bands(bands)?;
        let node = Self {
            settings,
            filters: Vec::new(),
            started: false,
        };
        Ok((node, control))
    }
}

impl EqualizerControl {
    /// Replaces all bands. Fails for more than 32.
    pub fn set_bands(&self, bands: &[Band]) -> Result<()> {
        if bands.len() > MAX_BANDS {
            return Err(Error::InvalidConfig("an equalizer has up to 32 bands"));
        }
        self.0.change(|all| {
            all.fill(None);
            for (to, &band) in all.iter_mut().zip(bands) {
                *to = Some(band);
            }
        });
        Ok(())
    }

    /// Changes one band, or with `None` lets everything through it. Fails from band 32 on.
    pub fn set_band(&self, at: usize, band: Option<Band>) -> Result<()> {
        self.0.change(|all| match all.get_mut(at) {
            Some(to) => {
                *to = band;
                Ok(())
            }
            None => Err(Error::InvalidConfig("an equalizer has up to 32 bands")),
        })
    }
}

/// `b0`, `b1`, `b2`, `a1` and `a2`, where `a0` is 1.
type Coefficients = [f64; 5];

const PASS: Coefficients = [1.0, 0.0, 0.0, 0.0, 0.0];

#[derive(Clone)]
struct Filter {
    now: Coefficients,
    target: Coefficients,
    /// Steps until `target`.
    left: usize,
    state: [[f64; 2]; MAX_CHANNELS],
}

impl Band {
    /// After the cookbook of Robert Bristow-Johnson.
    fn coefficients(&self, rate: u32) -> Coefficients {
        let rate = f64::from(rate);
        let frequency = f64::from(self.frequency).clamp(1.0, rate * 0.49);
        let (sin, cos) = (2.0 * PI * frequency / rate).sin_cos();
        let alpha = sin / (2.0 * f64::from(self.q).max(0.01));
        let shelf = |gain: f32, side: f64| {
            let a = 10f64.powf(f64::from(gain) / 40.0);
            let root = 2.0 * a.sqrt() * alpha;
            let (up, down) = (a + 1.0, a - 1.0);
            let b = [
                a * (up - side * down * cos + root),
                side * 2.0 * a * (down - side * up * cos),
                a * (up - side * down * cos - root),
            ];
            let a = [
                up + side * down * cos + root,
                side * -2.0 * (down + side * up * cos),
                up + side * down * cos - root,
            ];
            (b, a)
        };
        let pass = [1.0 + alpha, -2.0 * cos, 1.0 - alpha];
        let (b, a) = match self.kind {
            BandKind::Peak(gain) => {
                let a = 10f64.powf(f64::from(gain) / 40.0);
                (
                    [1.0 + alpha * a, -2.0 * cos, 1.0 - alpha * a],
                    [1.0 + alpha / a, -2.0 * cos, 1.0 - alpha / a],
                )
            }
            BandKind::LowShelf(gain) => shelf(gain, 1.0),
            BandKind::HighShelf(gain) => shelf(gain, -1.0),
            BandKind::LowPass => {
                let half = (1.0 - cos) / 2.0;
                ([half, 1.0 - cos, half], pass)
            }
            BandKind::HighPass => {
                let half = (1.0 + cos) / 2.0;
                ([half, -1.0 - cos, half], pass)
            }
        };
        [b[0], b[1], b[2], a[1], a[2]].map(|value| value / a[0])
    }
}

impl Filter {
    fn is_pass(&self) -> bool {
        self.now == PASS && self.left == 0
    }

    fn run(&mut self, output: &mut Buffer) {
        let frames = output.frames();
        for start in (0..frames).step_by(STEP) {
            if self.left > 0 {
                // Filters between two stable ones are stable.
                for (now, target) in self.now.iter_mut().zip(self.target) {
                    *now += (target - *now) / self.left as f64;
                }
                self.left -= 1;
                if self.left == 0 {
                    self.now = self.target;
                }
            }
            let [b0, b1, b2, a1, a2] = self.now;
            let end = (start + STEP).min(frames);
            for (channel, [first, second]) in
                self.state.iter_mut().enumerate().take(output.channels())
            {
                for sample in &mut output.channel_mut(channel)[start..end] {
                    let from = f64::from(*sample);
                    let made = b0 * from + *first;
                    *first = b1 * from - a1 * made + *second;
                    *second = b2 * from - a2 * made;
                    *sample = made as f32;
                }
            }
        }
        // Numbers that small take processors much longer.
        for value in self.state.iter_mut().flatten() {
            if value.abs() < 1e-30 {
                *value = 0.0;
            }
        }
    }
}

impl Node for Equalizer {
    fn shape(&self) -> Shape {
        Shape::effect()
    }

    fn prepare(&mut self, _: u32, _: usize) -> Result<()> {
        let filter = Filter {
            now: PASS,
            target: PASS,
            left: 0,
            state: [[0.0; 2]; MAX_CHANNELS],
        };
        self.filters = vec![filter; MAX_BANDS];
        Ok(())
    }

    fn process(&mut self, cx: &ProcessCx, inputs: &Inputs, output: &mut Buffer) {
        self.settings.adopt(|bands| {
            for (filter, band) in self.filters.iter_mut().zip(bands) {
                let target = band.map_or(PASS, |band| band.coefficients(cx.rate()));
                if !self.started {
                    filter.now = target;
                }
                if filter.target != target {
                    filter.target = target;
                    filter.left = if self.started {
                        ramp_frames(cx.rate()).div_ceil(STEP)
                    } else {
                        0
                    };
                }
            }
            self.started = true;
        });
        if let Some(input) = inputs.first() {
            output.copy_from(input);
        }
        for filter in self.filters.iter_mut().filter(|f| !f.is_pass()) {
            filter.run(output);
        }
    }
}
