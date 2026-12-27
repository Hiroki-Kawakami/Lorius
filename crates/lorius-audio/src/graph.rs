/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

use std::sync::{Arc, Condvar, Mutex, PoisonError, Weak};
use std::thread;
use std::time::Duration;

use crate::section::{End, Shared};
use crate::{Direction, Error, Offline, Result, Section, StreamConfig, sys};

/// Between calls of the upkeep of nodes.
const TEND: Duration = Duration::from_millis(100);
/// Calls of the upkeep between attempts to open a device that did not open.
const RETRY: u32 = 10;

/// Sections that go together. Dropping it ends them.
///
/// Each section runs on the clock of its device. A [`bridge`](crate::bridge()) takes sound from one
/// to another, which may be of another graph.
pub struct Graph {
    sections: Arc<Sections>,
    signal: Arc<Signal>,
}

type Sections = Mutex<Vec<Arc<Shared>>>;

/// Wakes the thread that looks after the sections.
#[derive(Default)]
pub(crate) struct Signal {
    calls: Mutex<Calls>,
    called: Condvar,
}

#[derive(Default)]
struct Calls {
    wake: bool,
    devices: bool,
    end: bool,
}

impl Signal {
    pub(crate) fn wake(&self) {
        self.call(|calls| calls.wake = true);
    }

    pub(crate) fn devices_changed(&self) {
        self.call(|calls| calls.devices = true);
    }

    fn call(&self, call: impl FnOnce(&mut Calls)) {
        call(&mut self.calls.lock().unwrap_or_else(PoisonError::into_inner));
        self.called.notify_one();
    }

    /// Waits for a call, for up to `timeout` if there is one.
    fn wait(&self, timeout: Option<Duration>) -> Calls {
        let calls = self.calls.lock().unwrap_or_else(PoisonError::into_inner);
        let idle = |calls: &mut Calls| !(calls.wake || calls.devices || calls.end);
        let mut calls = match timeout {
            Some(timeout) => {
                let waited = self.called.wait_timeout_while(calls, timeout, idle);
                waited.unwrap_or_else(PoisonError::into_inner).0
            }
            None => {
                let waited = self.called.wait_while(calls, idle);
                waited.unwrap_or_else(PoisonError::into_inner)
            }
        };
        std::mem::take(&mut calls)
    }
}

impl Graph {
    pub fn new() -> Result<Self> {
        let sections = Arc::new(Sections::default());
        let signal = Arc::new(Signal::default());
        let (tended, calls) = (Arc::downgrade(&sections), Arc::clone(&signal));
        thread::Builder::new()
            .name("lorius-audio".into())
            .spawn(move || tend(&tended, &calls))
            .map_err(|e| Error::System {
                context: "start a thread".into(),
                message: e.to_string(),
            })?;
        Ok(Self { sections, signal })
    }

    /// A section that an output plays. Without the device, it runs until that comes.
    pub fn output(&self, config: impl Into<StreamConfig>) -> Result<Section> {
        self.open(Direction::Output, config.into())
    }

    /// A section that starts from what an input records. The system may ask the user whether the
    /// app may do that, and there is silence until they agree.
    pub fn input(&self, config: impl Into<StreamConfig>) -> Result<Section> {
        self.open(Direction::Input, config.into())
    }

    /// A section with an output that is only made when asked for. The device is not used.
    pub fn offline(&self, config: impl Into<StreamConfig>) -> Result<(Section, Offline)> {
        let section = self.add(End::Offline, config.into())?;
        Ok((section.clone(), Offline(section)))
    }

    /// Ends a section of this graph.
    pub fn remove(&self, section: &Section) {
        let mut sections = self.sections.lock().unwrap_or_else(PoisonError::into_inner);
        let at = sections
            .iter()
            .position(|other| Arc::ptr_eq(other, &section.0));
        let removed = at.map(|at| sections.swap_remove(at));
        drop(sections);
        if let Some(removed) = removed {
            removed.close();
        }
    }

    fn open(&self, direction: Direction, config: StreamConfig) -> Result<Section> {
        let section = self.add(End::Device(direction, config.device.clone()), config)?;
        if let Err(e) = section.start() {
            self.remove(&section);
            return Err(e);
        }
        Ok(section)
    }

    fn add(&self, end: End, config: StreamConfig) -> Result<Section> {
        let section = Arc::new(Shared::new(end, config, Arc::clone(&self.signal))?);
        let mut sections = self.sections.lock().unwrap_or_else(PoisonError::into_inner);
        sections.push(Arc::clone(&section));
        Ok(Section(section))
    }
}

fn tend(sections: &Weak<Sections>, signal: &Arc<Signal>) {
    let changed = Arc::clone(signal);
    let _watch = sys::Watch::new(move || changed.devices_changed());
    let mut timeout = None;
    let mut retry = None;
    loop {
        let calls = signal.wait(timeout);
        if calls.end {
            return;
        }
        let Some(sections) = sections.upgrade() else {
            return;
        };
        let current = sections
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        drop(sections);
        if calls.devices || retry == Some(0) {
            let failed = current.iter().filter(|section| section.check_device());
            retry = (failed.count() > 0).then_some(RETRY);
        }
        retry = retry.map(|left| left - 1);
        let busy = current.iter().filter(|section| section.tend()).count() > 0;
        timeout = (busy || retry.is_some()).then_some(TEND);
    }
}

impl Drop for Graph {
    fn drop(&mut self) {
        self.signal.call(|calls| calls.end = true);
        let mut sections = self.sections.lock().unwrap_or_else(PoisonError::into_inner);
        let ended = std::mem::take(&mut *sections);
        drop(sections);
        for section in ended {
            section.close();
        }
    }
}
