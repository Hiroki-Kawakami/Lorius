/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

#![allow(dead_code)]

use std::io::{BufRead, BufReader, Lines};
use std::path::PathBuf;
use std::process::{Child, ChildStdout, Command, Stdio};
use std::time::Duration;

use lorius_media_interposer::{
    AudioFlow, AudioReader, AudioWriter, ClockId, FlowDefinition, FlowId, FlowKind, FlowReader,
    FlowWriter, IndexMode, Instance, SampleFormat, Storage,
};

pub const SECOND: Duration = Duration::from_secs(1);

pub struct TempDomain(pub PathBuf);

impl TempDomain {
    pub fn new() -> Self {
        Self(std::env::temp_dir().join(format!("media-interposer-test-{}", FlowId::random())))
    }

    pub fn instance(&self) -> Instance {
        Instance::new(&self.0).unwrap()
    }
}

impl Drop for TempDomain {
    /// Collects garbage first, so that the shared memory of writers that were killed is
    /// removed too.
    fn drop(&mut self) {
        if let Ok(instance) = Instance::new(&self.0) {
            let _ = instance.garbage_collect_flows();
        }
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

pub fn data_flow(grain_size: u32, max_hold: u32) -> FlowDefinition {
    FlowDefinition {
        id: FlowId::random(),
        kind: FlowKind::Data { grain_size },
        storage: Storage::Host,
        max_hold,
        history: 0,
        index: IndexMode::Sequential,
        clock: None,
        grain_rate: None,
    }
}

/// Stereo at 48 kHz, with 480 samples written at once at most.
pub fn audio_flow(format: SampleFormat, history: u32) -> FlowDefinition {
    FlowDefinition {
        id: FlowId::random(),
        kind: FlowKind::Audio(AudioFlow {
            sample_rate: 48_000,
            channels: 2,
            layout: None,
            format,
            history,
            max_write: 480,
        }),
        storage: Storage::Host,
        max_hold: 0,
        history: 0,
        index: IndexMode::Sequential,
        clock: Some(ClockId::Host),
        grain_rate: None,
    }
}

pub fn open_audio(definition: &FlowDefinition) -> (TempDomain, Instance, AudioWriter, AudioReader) {
    let domain = TempDomain::new();
    let instance = domain.instance();
    let (writer, _) = instance.create_audio_writer(definition).unwrap();
    let reader = instance.create_audio_reader(&definition.id).unwrap();
    (domain, instance, writer, reader)
}

pub fn write(writer: &FlowWriter, index: u64) {
    let mut grain = writer.open_grain(index).unwrap();
    grain.payload_mut().fill(index as u8);
    grain.commit();
}

/// Whether every byte carries the mark `write` gives grain `index`.
pub fn intact(payload: &[u8], index: u64) -> bool {
    payload.iter().all(|&b| b == index as u8)
}

pub fn open(definition: &FlowDefinition) -> (TempDomain, Instance, FlowWriter, FlowReader) {
    let domain = TempDomain::new();
    let instance = domain.instance();
    let (writer, _) = instance.create_flow_writer(definition).unwrap();
    let reader = instance.create_flow_reader(&definition.id).unwrap();
    (domain, instance, writer, reader)
}

pub const CHILD_DOMAIN: &str = "MEDIA_INTERPOSER_TEST_DOMAIN";
pub const CHILD_FLOW: &str = "MEDIA_INTERPOSER_TEST_FLOW";

pub struct ChildProcess {
    pub child: Child,
    pub lines: Lines<BufReader<ChildStdout>>,
}

impl ChildProcess {
    /// Runs the ignored test `test` of this test binary in a child process, which finds the
    /// flow through [`CHILD_DOMAIN`] and [`CHILD_FLOW`].
    pub fn spawn(test: &str, domain: &TempDomain, flow: &FlowId) -> Self {
        let mut child = Command::new(std::env::current_exe().unwrap())
            .args(["--exact", test, "--ignored", "--nocapture"])
            .env(CHILD_DOMAIN, &domain.0)
            .env(CHILD_FLOW, flow.as_str())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let lines = BufReader::new(child.stdout.take().unwrap()).lines();
        Self { child, lines }
    }

    pub fn wait_for(&mut self, line: &str) {
        assert!(
            self.lines.any(|l| l.unwrap() == line),
            "child ended before printing {line}"
        );
    }

    pub fn kill(self) {}
}

impl Drop for ChildProcess {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// The domain and flow a child process started by [`ChildProcess::spawn`] works on, or `None`
/// when the test runs on its own.
pub fn child_flow() -> Option<(Instance, FlowId)> {
    let domain = std::env::var(CHILD_DOMAIN).ok()?;
    let id = std::env::var(CHILD_FLOW).unwrap().parse().unwrap();
    Some((Instance::new(domain).unwrap(), id))
}
