/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use crate::render::Renderer;
use crate::{Error, HostTime, Result};

const PERIOD: Duration = Duration::from_millis(10);
/// Further behind than this, as after the computer slept, the time between is left out.
const LATE: f64 = 0.5;

/// Runs a section that has no device.
pub(crate) struct Timer {
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl Timer {
    pub(crate) fn start(renderer: Arc<Mutex<Renderer>>, rate: u32) -> Result<Self> {
        let stop = Arc::new(AtomicBool::new(false));
        let stopped = Arc::clone(&stop);
        let thread = thread::Builder::new()
            .name("lorius-audio-timer".into())
            .spawn(move || run(&renderer, rate, &stopped))
            .map_err(|e| Error::System {
                context: "start a thread".into(),
                message: e.to_string(),
            })?;
        Ok(Self {
            stop,
            thread: Some(thread),
        })
    }
}

fn run(renderer: &Mutex<Renderer>, rate: u32, stop: &AtomicBool) {
    let frames = (PERIOD.as_secs_f64() * f64::from(rate)) as usize;
    let mut due = HostTime::now();
    while !stop.load(Ordering::Relaxed) {
        let behind = HostTime::now().seconds_since(due);
        if behind < 0.0 {
            thread::sleep(Duration::from_secs_f64(-behind));
            continue;
        }
        if behind > LATE {
            due = HostTime::now();
        }
        if let Ok(mut renderer) = renderer.try_lock() {
            renderer.render(None, None, frames, (due, due));
        }
        due = due.after_frames(frames, rate);
    }
}

impl Drop for Timer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}
