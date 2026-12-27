/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use crate::device::check_channels;
use crate::graph::Signal;
use crate::nodes::mixer::Mixer;
use crate::render::{Link, MAX_FRAMES, Plan, Renderer, Samples, Step};
use crate::shared::{Stack, mutex};
use crate::sys;
use crate::timer::Timer;
use crate::{
    Buffer, Device, DeviceId, Direction, Error, HostTime, Node, NodeId, Output, Result, Shape,
    StreamConfig, Upkeep,
};

/// Nodes that run on the clock of one device, in one block after another. Clones are the same
/// section. It runs until its [`Graph`](crate::Graph) is dropped or
/// [removes](crate::Graph::remove) it.
#[derive(Clone)]
pub struct Section(pub(crate) Arc<Shared>);

/// What a section does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum State {
    /// By [`Section::stop`], or where the system does not let it start by itself.
    Stopped,
    Running,
    /// There is no such device now. The nodes go on by a timer, without being heard.
    NoDevice,
    /// The system gave the device to something else for now.
    Interrupted,
}

pub(crate) enum End {
    Device(Direction, Device),
    Offline,
}

pub(crate) struct Shared {
    pub(crate) end: End,
    config: StreamConfig,
    link: Arc<Link>,
    renderer: Arc<Mutex<Renderer>>,
    control: Mutex<Control>,
    driver: Mutex<Driver>,
    signal: Arc<Signal>,
}

struct Control {
    nodes: BTreeMap<NodeId, Placed>,
    /// The nodes of the last plan, in its order.
    order: Vec<NodeId>,
    upkeeps: Vec<(NodeId, Upkeep)>,
    /// Plans sent whose predecessors did not come back yet.
    outstanding: usize,
    input: Option<NodeId>,
    output: Option<NodeId>,
    closed: bool,
}

#[derive(Clone)]
struct Placed {
    shape: Shape,
    inputs: Vec<NodeId>,
}

struct Driver {
    running: Running,
    /// Why the device could not be opened, so that it is told once.
    failed: Option<String>,
}

enum Running {
    Stopped,
    Device(DeviceId, sys::Stream),
    Timer(#[allow(dead_code)] Timer),
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Shared {
    pub(crate) fn new(end: End, config: StreamConfig, signal: Arc<Signal>) -> Result<Self> {
        config.validate()?;
        let link = Arc::new(Link {
            plans: Stack::new(),
            retired: Stack::new(),
        });
        let renderer = Renderer::new(Arc::clone(&link), config.rate);
        let shared = Self {
            link,
            renderer: Arc::new(mutex(renderer)),
            control: Mutex::new(Control {
                nodes: BTreeMap::new(),
                order: Vec::new(),
                upkeeps: Vec::new(),
                outstanding: 0,
                input: None,
                output: None,
                closed: false,
            }),
            driver: Mutex::new(Driver {
                running: Running::Stopped,
                failed: None,
            }),
            end,
            config,
            signal,
        };
        shared.edit(|edit| match shared.end {
            End::Device(Direction::Input, _) => {
                let id = NodeId::next();
                let shape = Shape::source(shared.config.channels);
                edit.control.input = Some(id);
                let inputs = Vec::new();
                edit.control.nodes.insert(id, Placed { shape, inputs });
            }
            _ => edit.control.output = Some(edit.add(Mixer::sum(shared.config.channels))),
        })?;
        Ok(shared)
    }

    pub(crate) fn edit<R>(&self, change: impl FnOnce(&mut Edit) -> R) -> Result<R> {
        let mut control = lock(&self.control);
        if control.closed {
            return Err(Error::Closed);
        }
        let mut edit = Edit {
            control: Control {
                nodes: control.nodes.clone(),
                order: Vec::new(),
                upkeeps: Vec::new(),
                ..*control
            },
            added: BTreeMap::new(),
            channels: self.config.channels,
            error: RefCell::default(),
        };
        let result = change(&mut edit);
        if let Some(e) = edit.error.take() {
            return Err(e);
        }
        let Edit {
            control: new,
            mut added,
            ..
        } = edit;
        added.retain(|id, _| new.nodes.contains_key(id));
        let (order, channels) = new.arrange()?;

        let mut upkeeps = Vec::new();
        for (&id, node) in &mut added {
            node.prepare(self.config.rate, MAX_FRAMES)?;
            upkeeps.extend(node.upkeep().map(|upkeep| (id, upkeep)));
        }
        let place = |id: &NodeId| order.iter().position(|other| other == id);
        let step = |id: &NodeId| Step {
            node: added.remove(id),
            places: new.nodes[id].inputs.iter().filter_map(place).collect(),
            nodes: new.nodes[id].inputs.clone(),
        };
        let steps = order.iter().map(step).collect();
        let buffers = channels.iter().map(|&n| Buffer::new(n, MAX_FRAMES));
        let kept = control.order.iter().enumerate();
        let moves = kept.filter_map(|(from, id)| Some((from, place(id)?)));
        let ends = (
            new.input.as_ref().and_then(place),
            new.output.as_ref().and_then(place),
        );
        let plan = Plan::new(steps, buffers.collect(), moves.collect(), ends);
        self.link.plans.push(Box::new(plan));

        control.upkeeps.retain(|(id, _)| new.nodes.contains_key(id));
        control.upkeeps.extend(upkeeps);
        control.nodes = new.nodes;
        (control.input, control.output) = (new.input, new.output);
        control.order = order;
        control.outstanding += 1;
        drop(control);
        self.signal.wake();
        Ok(result)
    }

    /// Drops what the audio thread is done with and has nodes do their upkeep. Returns whether
    /// there is more to come.
    pub(crate) fn tend(&self) -> bool {
        let mut returned = 0;
        self.link.retired.take_all(|_| returned += 1);
        let mut upkeeps = {
            let mut control = lock(&self.control);
            control.outstanding -= returned;
            std::mem::take(&mut control.upkeeps)
        };
        // Without the lock, as this may take its time.
        for (_, upkeep) in &mut upkeeps {
            upkeep();
        }
        let mut control = lock(&self.control);
        upkeeps.append(&mut control.upkeeps);
        upkeeps.retain(|(id, _)| control.nodes.contains_key(id));
        control.upkeeps = upkeeps;
        !control.upkeeps.is_empty() || control.outstanding > 0
    }

    /// Has the section run on the device it should, if it is not stopped. Returns whether a
    /// device that is there cannot be used, which may change.
    pub(crate) fn check_device(&self) -> bool {
        let mut driver = lock(&self.driver);
        match driver.running {
            Running::Stopped => false,
            _ => self.drive(&mut driver).is_err(),
        }
    }

    pub(crate) fn start(&self) -> Result<()> {
        let mut driver = lock(&self.driver);
        if lock(&self.control).closed {
            return Err(Error::Closed);
        }
        self.drive(&mut driver)
    }

    fn drive(&self, driver: &mut Driver) -> Result<()> {
        let End::Device(direction, device) = &self.end else {
            return Ok(());
        };
        let wanted = sys::resolve(*direction, device);
        if let Running::Device(id, stream) = &driver.running
            && Some(id) == wanted.as_ref()
            && !stream.is_lost()
        {
            return Ok(());
        }
        let opened = wanted.map(|id| -> Result<_> {
            // Two devices must not run the nodes at once.
            driver.running = Running::Stopped;
            let signal = Arc::clone(&self.signal);
            let lost = move || signal.devices_changed();
            let renderer = Arc::clone(&self.renderer);
            let stream = sys::Stream::open(*direction, &id, &self.config, renderer, lost)?;
            Ok((id, stream))
        });
        match opened {
            Some(Ok((id, stream))) => {
                driver.running = Running::Device(id, stream);
                driver.failed = None;
                Ok(())
            }
            other => {
                if !matches!(driver.running, Running::Timer(_)) {
                    driver.running = Running::Stopped;
                    let timer = Timer::start(Arc::clone(&self.renderer), self.config.rate)?;
                    driver.running = Running::Timer(timer);
                }
                let Some(Err(e)) = other else {
                    return Ok(());
                };
                let message = e.to_string();
                if driver.failed.as_ref() != Some(&message) {
                    eprintln!("[audio] {message}");
                    driver.failed = Some(message);
                }
                Err(e)
            }
        }
    }

    fn stop(&self) {
        lock(&self.driver).running = Running::Stopped;
    }

    pub(crate) fn close(&self) {
        lock(&self.control).closed = true;
        self.stop();
    }

    pub(crate) fn render_offline(&self, output: &mut [f32], time: HostTime) {
        let channels = self.config.channels;
        let frames = output.len() / channels;
        let output = Samples {
            samples: output,
            channels,
        };
        lock(&self.renderer).render(None, Some(output), frames, (time, time));
    }
}

impl Section {
    /// Changes the nodes and how they are connected, all at once, while the section runs. If
    /// anything is wrong, the first error is returned and nothing changes.
    ///
    /// What is connected or removed starts and ends at once; use a [`Gain`](crate::Gain) to fade
    /// it.
    pub fn edit<R>(&self, change: impl FnOnce(&mut Edit) -> R) -> Result<R> {
        self.0.edit(change)
    }

    pub fn state(&self) -> State {
        match lock(&self.0.driver).running {
            Running::Stopped if matches!(self.0.end, End::Offline) => State::Running,
            Running::Stopped => State::Stopped,
            Running::Device(..) => State::Running,
            Running::Timer(_) => State::NoDevice,
        }
    }

    /// The device in use.
    pub fn device(&self) -> Option<DeviceId> {
        match &lock(&self.0.driver).running {
            Running::Device(id, _) => Some(id.clone()),
            _ => None,
        }
    }

    /// What the device takes until sound that is made now is heard, or from sound to its being
    /// here for an input.
    pub fn latency(&self) -> Option<Duration> {
        match &lock(&self.0.driver).running {
            Running::Device(_, stream) => Some(stream.latency()),
            _ => None,
        }
    }

    /// Runs the section again after [`stop`](Self::stop).
    pub fn start(&self) -> Result<()> {
        self.0.start()
    }

    /// Lets go of the device. Nodes keep what they have, and sections that get sound from here
    /// are silent.
    pub fn stop(&self) {
        self.0.stop();
    }

    /// Frames a second.
    pub fn rate(&self) -> u32 {
        self.0.config.rate
    }
}

/// Changes a section, in [`Section::edit`].
pub struct Edit {
    control: Control,
    added: BTreeMap<NodeId, Box<dyn Node>>,
    channels: usize,
    error: RefCell<Option<Error>>,
}

impl Edit {
    pub fn add(&mut self, node: impl Node) -> NodeId {
        let id = NodeId::next();
        let (shape, inputs) = (node.shape(), Vec::new());
        self.control.nodes.insert(id, Placed { shape, inputs });
        self.added.insert(id, Box::new(node));
        id
    }

    /// Adds a node and connects `from` to it.
    pub fn add_after(&mut self, from: NodeId, node: impl Node) -> NodeId {
        let id = self.add(node);
        self.connect(from, id);
        id
    }

    /// Adds the sum of `from`, with the channels of the section. Use [`Mixer::new`] for one that
    /// can be controlled.
    pub fn add_mixer(&mut self, from: &[NodeId]) -> NodeId {
        let id = self.add(Mixer::sum(self.channels));
        for &from in from {
            self.connect(from, id);
        }
        id
    }

    /// What is connected to this is heard. Any number of nodes may be.
    pub fn output(&self) -> NodeId {
        self.end(self.control.output, "output")
    }

    /// What the device of the section records.
    pub fn input(&self) -> NodeId {
        self.end(self.control.input, "input")
    }

    pub fn connect(&mut self, from: NodeId, to: NodeId) {
        if !self.control.nodes.contains_key(&from) {
            return self.fail(Error::NotInSection(from));
        }
        let Some(node) = self.control.nodes.get_mut(&to) else {
            return self.fail(Error::NotInSection(to));
        };
        if node.inputs.contains(&from) {
            return;
        }
        node.inputs.push(from);
        if node.inputs.len() > node.shape.inputs {
            self.fail(Error::TooManyInputs(to));
        }
    }

    pub fn disconnect(&mut self, from: NodeId, to: NodeId) {
        if let Some(node) = self.control.nodes.get_mut(&to) {
            node.inputs.retain(|&input| input != from);
        }
    }

    /// Takes a node out, and what connects it. It is dropped on another thread than that of the
    /// device.
    pub fn remove(&mut self, node: NodeId) {
        if [self.control.input, self.control.output].contains(&Some(node)) {
            return self.fail(Error::InvalidConfig("the ends of a section stay"));
        }
        self.control.nodes.remove(&node);
        for other in self.control.nodes.values_mut() {
            other.inputs.retain(|&input| input != node);
        }
    }

    fn end(&self, end: Option<NodeId>, name: &'static str) -> NodeId {
        end.unwrap_or_else(|| {
            self.fail(Error::NoSuchEnd(name));
            NodeId::next()
        })
    }

    fn fail(&self, e: Error) {
        self.error.borrow_mut().get_or_insert(e);
    }
}

impl Control {
    /// The nodes in an order that has each after its inputs, and how many channels each makes.
    fn arrange(&self) -> Result<(Vec<NodeId>, Vec<usize>)> {
        let mut order = Vec::with_capacity(self.nodes.len());
        let mut channels = BTreeMap::new();
        while order.len() < self.nodes.len() {
            let before = order.len();
            for (&id, node) in &self.nodes {
                if channels.contains_key(&id)
                    || !node.inputs.iter().all(|input| channels.contains_key(input))
                {
                    continue;
                }
                let made = match node.shape.output {
                    Output::None => 0,
                    Output::Channels(count) => {
                        check_channels(count)?;
                        count
                    }
                    Output::LikeInput => node.inputs.first().map_or(1, |input| channels[input]),
                };
                channels.insert(id, made);
                order.push(id);
            }
            if order.len() == before {
                return Err(Error::Cycle);
            }
        }
        let made = order.iter().map(|id| channels[id]).collect();
        Ok((order, made))
    }
}

/// Runs a section without a device, as fast as it is called: for tests, or to make a file.
pub struct Offline(pub(crate) Section);

impl Offline {
    /// Makes the next frames of the output, interleaved, the first of which has `time`.
    pub fn render(&mut self, output: &mut [f32], time: HostTime) {
        self.0.0.render_offline(output, time);
    }
}
