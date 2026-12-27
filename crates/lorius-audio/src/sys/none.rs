/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

//! A system whose devices cannot be used. Sections run by a timer there.

use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use crate::render::Renderer;
use crate::{Device, DeviceId, DeviceInfo, Direction, Error, Result, StreamConfig};

pub(crate) fn host_nanos() -> u64 {
    static START: OnceLock<Instant> = OnceLock::new();
    START.get_or_init(Instant::now).elapsed().as_nanos() as u64
}

pub(crate) fn devices(_: Direction) -> Result<Vec<DeviceInfo>> {
    Ok(Vec::new())
}

pub(crate) fn resolve(_: Direction, _: &Device) -> Option<DeviceId> {
    None
}

pub(crate) struct Watch;

impl Watch {
    pub(crate) fn new(_: impl Fn() + Send + Sync + 'static) -> Self {
        Self
    }
}

pub(crate) enum Stream {}

impl Stream {
    pub(crate) fn open(
        _: Direction,
        _: &DeviceId,
        _: &StreamConfig,
        _: Arc<Mutex<Renderer>>,
        _: impl Fn() + Send + Sync + 'static,
    ) -> Result<Self> {
        Err(Error::InvalidConfig("this system has no audio devices"))
    }

    pub(crate) fn is_lost(&self) -> bool {
        match *self {}
    }

    pub(crate) fn latency(&self) -> Duration {
        match *self {}
    }
}
