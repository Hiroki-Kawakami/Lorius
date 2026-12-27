/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

//! Samples of sound, in the memory of applications and in that shared between processes.

use std::sync::atomic::{AtomicU16, AtomicU32, Ordering};

use serde::{Deserialize, Serialize};

use crate::{Error, Result};

/// How each sample is stored, in the byte order of the machine.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SampleFormat {
    /// `i16`.
    S16,
    /// `i32`, of which the upper 24 bits count and the others are 0.
    S24,
    /// `i32`.
    S32,
    /// `f32`, with -1 to 1 for full scale. Samples may go beyond.
    Float32,
}

impl SampleFormat {
    pub fn bytes(self) -> usize {
        match self {
            Self::S16 => 2,
            Self::S24 | Self::S32 | Self::Float32 => 4,
        }
    }
}

/// What a channel is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Channel {
    Mono,
    Left,
    Right,
    Center,
    LowFrequency,
    SideLeft,
    SideRight,
    BackLeft,
    BackRight,
    Other,
}

/// Samples to write, as many for each channel.
#[derive(Clone, Copy)]
pub enum Samples<'a, T> {
    /// One of each channel in turn.
    Interleaved(&'a [T]),
    /// A slice for each channel.
    Planar(&'a [&'a [T]]),
}

/// Where to read samples to, as many for each channel.
pub enum SamplesMut<'a, 'b, T> {
    /// One of each channel in turn.
    Interleaved(&'a mut [T]),
    /// A slice for each channel.
    Planar(&'a mut [&'b mut [T]]),
}

const UNEVEN: Error = Error::InvalidSamples("not as many samples for each channel of the flow");

impl<T> Samples<'_, T> {
    /// Samples in each channel.
    pub(crate) fn count(&self, channels: usize) -> Result<usize> {
        match self {
            Self::Interleaved(all) => count_interleaved(all.len(), channels),
            Self::Planar(all) => count_planar(all.iter().map(|one| one.len()), channels),
        }
    }
}

impl<T> SamplesMut<'_, '_, T> {
    /// Samples in each channel.
    pub(crate) fn count(&self, channels: usize) -> Result<usize> {
        match self {
            Self::Interleaved(all) => count_interleaved(all.len(), channels),
            Self::Planar(all) => count_planar(all.iter().map(|one| one.len()), channels),
        }
    }
}

fn count_interleaved(len: usize, channels: usize) -> Result<usize> {
    if len.is_multiple_of(channels) {
        Ok(len / channels)
    } else {
        Err(UNEVEN)
    }
}

fn count_planar(mut lens: impl ExactSizeIterator<Item = usize>, channels: usize) -> Result<usize> {
    if lens.len() != channels {
        return Err(UNEVEN);
    }
    let count = lens.next().unwrap_or(0);
    if lens.all(|len| len == count) {
        Ok(count)
    } else {
        Err(UNEVEN)
    }
}

/// A type samples are written and read as: `i16`, `i32` or `f32`.
pub trait Sample: Copy + stored::Stored {}

impl Sample for i16 {}
impl Sample for i32 {}
impl Sample for f32 {}

pub(crate) mod stored {
    use super::SampleFormat;

    /// A sample as the bits that are shared.
    pub trait Stored {
        /// Whether `format` stores samples of this type as they are.
        fn is_stored_as(format: SampleFormat) -> bool;

        /// Whether samples stored as `format` can be read as this type.
        fn reads(format: SampleFormat) -> bool {
            Self::is_stored_as(format)
        }

        fn to_bits(self, format: SampleFormat) -> u32;

        fn from_bits(bits: u32, format: SampleFormat) -> Self;
    }

    impl Stored for i16 {
        fn is_stored_as(format: SampleFormat) -> bool {
            format == SampleFormat::S16
        }

        fn to_bits(self, _: SampleFormat) -> u32 {
            u32::from(self as u16)
        }

        fn from_bits(bits: u32, _: SampleFormat) -> Self {
            bits as u16 as i16
        }
    }

    impl Stored for i32 {
        fn is_stored_as(format: SampleFormat) -> bool {
            matches!(format, SampleFormat::S24 | SampleFormat::S32)
        }

        fn to_bits(self, format: SampleFormat) -> u32 {
            match format {
                SampleFormat::S24 => self as u32 & !0xff,
                _ => self as u32,
            }
        }

        fn from_bits(bits: u32, _: SampleFormat) -> Self {
            bits as i32
        }
    }

    impl Stored for f32 {
        fn is_stored_as(format: SampleFormat) -> bool {
            format == SampleFormat::Float32
        }

        fn reads(_: SampleFormat) -> bool {
            true
        }

        fn to_bits(self, _: SampleFormat) -> u32 {
            f32::to_bits(self)
        }

        fn from_bits(bits: u32, format: SampleFormat) -> Self {
            match format {
                SampleFormat::S16 => f32::from(bits as u16 as i16) / 32_768.0,
                SampleFormat::S24 | SampleFormat::S32 => bits as i32 as f32 / 2_147_483_648.0,
                SampleFormat::Float32 => f32::from_bits(bits),
            }
        }
    }
}

/// The samples of one channel in shared memory, a ring of `len`. Another process may write any
/// of them while they are read, so each is atomic.
#[derive(Clone, Copy)]
pub(crate) struct Track {
    pub(crate) start: *mut u8,
    pub(crate) len: usize,
    pub(crate) format: SampleFormat,
}

impl Track {
    fn place(&self, index: u64) -> usize {
        (index % self.len as u64) as usize
    }

    /// Stores the samples from `index` on.
    pub(crate) fn store<T: Sample>(&self, index: u64, samples: impl Iterator<Item = T>) {
        let mut place = self.place(index);
        for sample in samples {
            let bits = sample.to_bits(self.format);
            unsafe {
                match self.format {
                    SampleFormat::S16 => (*self.start.cast::<AtomicU16>().add(place))
                        .store(bits as u16, Ordering::Relaxed),
                    _ => {
                        (*self.start.cast::<AtomicU32>().add(place)).store(bits, Ordering::Relaxed)
                    }
                }
            }
            place += 1;
            if place == self.len {
                place = 0;
            }
        }
    }

    /// Loads the samples from `index` on.
    pub(crate) fn load<'a, T: Sample + 'a>(
        &self,
        index: u64,
        samples: impl Iterator<Item = &'a mut T>,
    ) {
        let mut place = self.place(index);
        for sample in samples {
            let bits = unsafe {
                match self.format {
                    SampleFormat::S16 => u32::from(
                        (*self.start.cast::<AtomicU16>().add(place)).load(Ordering::Relaxed),
                    ),
                    _ => (*self.start.cast::<AtomicU32>().add(place)).load(Ordering::Relaxed),
                }
            };
            *sample = T::from_bits(bits, self.format);
            place += 1;
            if place == self.len {
                place = 0;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::stored::Stored;
    use super::*;

    #[test]
    fn integers_read_as_floats_of_full_scale() {
        let of_16 = |v: i16| f32::from_bits(v.to_bits(SampleFormat::S16));
        let read = |bits, format| <f32 as Stored>::from_bits(bits, format);
        assert_eq!(of_16(0), 0.0);
        let bits = i16::MIN.to_bits(SampleFormat::S16);
        assert_eq!(read(bits, SampleFormat::S16), -1.0);
        let bits = 0x4000i16.to_bits(SampleFormat::S16);
        assert_eq!(read(bits, SampleFormat::S16), 0.5);
        for format in [SampleFormat::S24, SampleFormat::S32] {
            let bits = i32::MIN.to_bits(format);
            assert_eq!(read(bits, format), -1.0);
            let bits = 0x2000_0000i32.to_bits(format);
            assert_eq!(read(bits, format), 0.25);
        }
    }

    #[test]
    fn the_low_bits_of_s24_are_cleared() {
        let bits = 0x1234_5678i32.to_bits(SampleFormat::S24);
        assert_eq!(i32::from_bits(bits, SampleFormat::S24), 0x1234_5600);
        let bits = (-1i32).to_bits(SampleFormat::S24);
        assert_eq!(i32::from_bits(bits, SampleFormat::S24), -256);
        let bits = 0x1234_5678i32.to_bits(SampleFormat::S32);
        assert_eq!(i32::from_bits(bits, SampleFormat::S32), 0x1234_5678);
    }

    #[test]
    fn every_channel_has_as_many_samples() {
        let four = [0i16; 4];
        assert_eq!(Samples::Interleaved(&four).count(2).unwrap(), 2);
        assert!(Samples::Interleaved(&four).count(3).is_err());
        assert_eq!(Samples::Planar(&[&four, &four]).count(2).unwrap(), 4);
        assert!(Samples::Planar(&[&four]).count(2).is_err());
        assert!(Samples::Planar(&[&four, &four[1..]]).count(2).is_err());
    }
}
