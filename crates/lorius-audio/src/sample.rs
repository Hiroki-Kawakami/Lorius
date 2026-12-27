/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

/// A type that fifos take and give samples as: `i16`, `i32` or `f32`. All of `i32` is full
/// scale, so samples of 24 bits go into its upper ones.
pub trait Sample: Copy + converted::Converted {}

impl Sample for i16 {}
impl Sample for i32 {}
impl Sample for f32 {}

pub(crate) mod converted {
    pub trait Converted {
        fn to_float(self) -> f32;

        /// Beyond full scale, integers stay at their limits.
        fn from_float(sample: f32) -> Self;
    }

    impl Converted for i16 {
        fn to_float(self) -> f32 {
            f32::from(self) / 32768.0
        }

        fn from_float(sample: f32) -> Self {
            (sample * 32768.0).round() as i16
        }
    }

    impl Converted for i32 {
        fn to_float(self) -> f32 {
            self as f32 / 2_147_483_648.0
        }

        fn from_float(sample: f32) -> Self {
            (f64::from(sample) * 2_147_483_648.0).round() as i32
        }
    }

    impl Converted for f32 {
        fn to_float(self) -> f32 {
            self
        }

        fn from_float(sample: f32) -> Self {
            sample
        }
    }
}
