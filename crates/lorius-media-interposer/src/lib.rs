/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

//! Low-latency exchange of uncompressed media between processes: a writer publishes grains into
//! a flow, and readers in other processes use them in place. Sound goes as samples, which are
//! copied. The crate is empty on systems it is not implemented for.

#![cfg(any(target_os = "macos", windows))]

mod audio;
mod definition;
mod error;
mod files;
mod format;
mod instance;
mod lock;
pub mod os;
mod published;
mod reader;
mod ring;
mod samples;
mod seat;
mod surface;
mod sync;
mod sys;
mod time;
mod writer;

pub use audio::{AudioReader, AudioWriter};
pub use definition::{AudioFlow, FlowDefinition, FlowId, FlowKind, IndexMode, Rational, Storage};
pub use error::{Error, Result};
pub use format::{
    Alpha, ChromaSiting, ColorSpace, PixelFormat, Plane, Primaries, Transfer, VideoFormat, Yuv,
    YuvMatrix, YuvRange,
};
pub use instance::Instance;
pub use reader::{FlowReader, Grain};
pub use samples::{Channel, Sample, SampleFormat, Samples, SamplesMut};
pub use surface::Surface;
pub use sync::{TimedReader, wait_for_times};
pub use time::{Clock, ClockId, HostClock, MediaTime, TaiClock};
pub use writer::{FlowWriter, GrainWriteAccess};
