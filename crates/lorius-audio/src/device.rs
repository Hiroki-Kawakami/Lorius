/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

use crate::{Error, Result, sys};

/// The most channels a section or a node has.
pub const MAX_CHANNELS: usize = 64;

/// What the system knows a device by. It stays the same when the device comes back.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct DeviceId(pub(crate) String);

impl DeviceId {
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl From<String> for DeviceId {
    fn from(id: String) -> Self {
        Self(id)
    }
}

pub(crate) fn check_channels(channels: usize) -> Result<()> {
    if (1..=MAX_CHANNELS).contains(&channels) {
        Ok(())
    } else {
        Err(Error::InvalidConfig("sound has 1 to 64 channels"))
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Device {
    /// The one the user chose in the settings of the system, also when they choose another.
    Default,
    /// This one alone, whenever it is there.
    Id(DeviceId),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Direction {
    Output,
    Input,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeviceInfo {
    pub id: DeviceId,
    /// For the user.
    pub name: String,
    pub is_default: bool,
}

impl Device {
    pub fn id(id: impl Into<DeviceId>) -> Self {
        Self::Id(id.into())
    }
}

/// The devices there are now.
pub fn devices(direction: Direction) -> Result<Vec<DeviceInfo>> {
    sys::devices(direction)
}

/// Which device a section is for, and what sound it has. Where the device has other sound, the
/// system converts the rate, and channels go to their like.
#[derive(Debug, Clone)]
pub struct StreamConfig {
    pub(crate) device: Device,
    pub(crate) channels: usize,
    pub(crate) rate: u32,
}

impl StreamConfig {
    /// Stereo at 48 kHz.
    pub fn new(device: Device) -> Self {
        Self {
            device,
            channels: 2,
            rate: 48_000,
        }
    }

    pub fn channels(self, channels: usize) -> Self {
        Self { channels, ..self }
    }

    /// Frames a second.
    pub fn rate(self, rate: u32) -> Self {
        Self { rate, ..self }
    }

    pub(crate) fn validate(&self) -> Result<()> {
        check_channels(self.channels)?;
        if !(8_000..=384_000).contains(&self.rate) {
            return Err(Error::InvalidConfig(
                "the rate of a section is 8 to 384 kHz",
            ));
        }
        Ok(())
    }
}

impl From<Device> for StreamConfig {
    fn from(device: Device) -> Self {
        Self::new(device)
    }
}
