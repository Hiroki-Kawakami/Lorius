/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

//! Audio graphs over the audio devices of the system.
//!
//! A [`Graph`] has a [`Section`] for each device it uses, and that has nodes, which can be
//! changed while they run. See `docs/audio.md`.

mod buffer;
mod device;
mod error;
mod filter;
mod follow;
mod graph;
mod node;
mod nodes;
mod render;
mod ring;
mod sample;
mod section;
mod shared;
mod sys;
#[cfg(test)]
mod tests;
mod time;
mod timer;

pub use buffer::Buffer;
pub use device::{Device, DeviceId, DeviceInfo, Direction, MAX_CHANNELS, StreamConfig, devices};
pub use error::{Error, Result};
pub use graph::Graph;
pub use node::{Inputs, Node, NodeId, Output, ProcessCx, Shape, Upkeep, source};
pub use nodes::bridge::{BridgeReceive, BridgeSend, bridge};
pub use nodes::equalizer::{Band, BandKind, Equalizer, EqualizerControl};
pub use nodes::fifo::{FifoReader, FifoSink, FifoSource, FifoWriter, fifo, fifo_sink};
#[cfg(all(feature = "media-interposer", any(target_os = "macos", windows)))]
pub use nodes::flow::{FlowAudio, FlowSink, flow_audio, flow_sink};
pub use nodes::gain::{Gain, GainControl};
pub use nodes::meter::{Level, Meter, MeterReader};
pub use nodes::mixer::{Mixer, MixerControl};
pub use sample::Sample;
pub use section::{Edit, Offline, Section, State};
pub use time::HostTime;
