/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

use std::collections::BTreeSet;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use crate::ring::NO_CURSOR;
use crate::seat::Seat;
use crate::sync::reads::Timed;
use crate::sys::{Gpu, HostView};
use crate::{Clock, Error, FlowDefinition, FlowId, FlowKind, MediaTime, Result, Storage, Surface};

/// Reads the grains of one flow. Grains it hands out stay protected from the writer until they
/// are dropped, as long as each is dropped before the writer commits `max_hold` indexes later;
/// a reader that holds one longer is detached and fails with [`Error::Detached`] from then on.
pub struct FlowReader {
    shared: Arc<Shared>,
    clock: Option<Arc<dyn Clock>>,
}

/// A committed grain, held until dropped. Can be sent to another thread, for example to be
/// dropped when GPU work reading it completes.
pub struct Grain {
    shared: Arc<Shared>,
    slot: usize,
    index: u64,
    time: Option<MediaTime>,
    host: OnceLock<HostView>,
    surface: OnceLock<Surface>,
}

struct Shared {
    definition: FlowDefinition,
    seat: Seat,
    /// The surface of each slot in a gpu flow.
    surfaces: Vec<Surface>,
    gpu: Gpu,
    /// Whether `surfaces` are on `gpu`, and not only readable through host memory.
    in_place: bool,
    /// Surfaces that grains not usable in place are copied into, per slot, made on first use.
    local_surfaces: Mutex<Vec<Option<Surface>>>,
    /// Indexes of the grains handed out and not yet dropped.
    held: Mutex<Vec<u64>>,
}

impl FlowReader {
    pub(crate) fn open(
        definition: FlowDefinition,
        seat: Seat,
        shm_name: &str,
        gpu: &Gpu,
        clock: Option<Arc<dyn Clock>>,
    ) -> Result<Self> {
        let ring = &seat.ring;
        let mut surfaces = Vec::new();
        let mut in_place = false;
        if let (Storage::Gpu, FlowKind::Video(format)) = (definition.storage, &definition.kind) {
            let adapter = ring.header().adapter.load(Ordering::SeqCst);
            let theirs = gpu
                .on(adapter)
                .map_err(Error::io("use the GPU of the writer"))?;
            in_place = theirs.is_same(gpu);
            if !in_place {
                tell_of_copies(&definition.id);
            }
            for i in 0..ring.slot_count() {
                let id = ring.slot(i).surface.load(Ordering::SeqCst);
                match Surface::open(&theirs, *format, shm_name, i, id) {
                    Ok(Some(surface)) => surfaces.push(surface),
                    _ if !seat.is_active() => return Err(seat.inactive()),
                    Ok(None) => {
                        return Err(Error::InvalidLayout(format!(
                            "shared memory {shm_name}: surface {id} of slot {i} not found"
                        )));
                    }
                    Err(e) => return Err(e),
                }
            }
            if !seat.is_active() {
                return Err(seat.inactive());
            }
        }
        let local_surfaces = Mutex::new(vec![None; ring.slot_count()]);
        Ok(Self {
            shared: Arc::new(Shared {
                definition,
                seat,
                surfaces,
                gpu: gpu.clone(),
                in_place,
                local_surfaces,
                held: Mutex::new(Vec::new()),
            }),
            clock,
        })
    }

    pub fn definition(&self) -> &FlowDefinition {
        &self.shared.definition
    }

    /// The clock of the times that grains have. Fails with [`Error::NoClock`] if the flow has
    /// none, or one the instance was not given.
    pub fn clock(&self) -> Result<&Arc<dyn Clock>> {
        self.clock.as_ref().ok_or(Error::NoClock)
    }

    /// The latest committed index.
    pub fn current_index(&self) -> Option<u64> {
        self.shared.seat.ring.latest()
    }

    pub fn is_detached(&self) -> bool {
        self.shared.seat.is_detached()
    }

    /// False once the writer has closed the ring or ended without closing it. No grain comes
    /// after that; a new writer of the flow starts a ring that needs a new reader.
    pub fn is_active(&self) -> bool {
        self.shared.seat.is_active()
    }

    /// Waits up to `timeout` for grain `index` to be committed. Fails with
    /// [`Error::GrainUnavailable`] if a later grain is committed and `index` is not in the
    /// ring, because it was skipped or already overwritten.
    pub fn get_grain(&self, index: u64, timeout: Duration) -> Result<Grain> {
        self.shared.seat.wait(timeout, || self.lookup(index))
    }

    /// Fails with [`Error::GrainNotReady`] instead of waiting.
    pub fn get_grain_non_blocking(&self, index: u64) -> Result<Grain> {
        self.lookup(index)?.ok_or(Error::GrainNotReady(index))
    }

    /// The latest committed grain, waiting up to `timeout` for the first one.
    pub fn get_latest(&self, timeout: Duration) -> Result<Grain> {
        let shared = &self.shared;
        shared
            .seat
            .wait(timeout, || match shared.seat.ring.latest() {
                Some(latest) => shared.acquire(latest),
                None => Ok(None),
            })
    }

    /// The grain to show at `time`: the last one whose time is not after it. Waits up to
    /// `timeout` until it is known, which is when the grain after it is committed, or before that
    /// where the flow's `grain_rate` tells. Fails with [`Error::TimeUnavailable`] if all grains
    /// in the ring are later.
    pub fn get_grain_at(&self, time: MediaTime, timeout: Duration) -> Result<Grain> {
        self.check_clock()?;
        self.shared.seat.wait(timeout, || {
            if !self.is_settled(time)? {
                return Ok(None);
            }
            self.shared.acquire_at(time)
        })
    }

    /// As [`get_grain_at`](Self::get_grain_at), of the grains committed so far: a grain that is
    /// still to come may turn out to be the one. Fails with [`Error::TimeNotReady`] if there are
    /// none yet.
    pub fn get_grain_at_non_blocking(&self, time: MediaTime) -> Result<Grain> {
        self.check_clock()?;
        self.shared
            .acquire_at(time)?
            .ok_or(Error::TimeNotReady(time))
    }

    fn check_clock(&self) -> Result<()> {
        match self.shared.definition.clock {
            Some(_) => Ok(()),
            None => Err(Error::NoClock),
        }
    }

    /// Whether no grain is to come that is the one to show at `time`.
    fn is_settled(&self, time: MediaTime) -> Result<bool> {
        let ring = &self.shared.seat.ring;
        // Read first, so that a grain committed meanwhile does not count as one after `time`.
        let latest = ring.latest();
        let Some((index, at)) = ring.last_by(time) else {
            return match ring.last_by(MediaTime::from_nanos(u64::MAX)) {
                Some(_) => Err(Error::TimeUnavailable(time)),
                None => Ok(false),
            };
        };
        let lasts = self.shared.definition.grain_rate.is_some_and(|rate| {
            let nanos = u64::from(rate.denominator) * 1_000_000_000 / u64::from(rate.numerator);
            at + Duration::from_nanos(nanos) > time
        });
        Ok(lasts || latest.is_some_and(|latest| latest > index))
    }

    /// `None` while `index` is not committed yet.
    fn lookup(&self, index: u64) -> Result<Option<Grain>> {
        let latest = self.shared.seat.ring.latest();
        if let Some(grain) = self.shared.acquire(index)? {
            return Ok(Some(grain));
        }
        if latest.is_some_and(|latest| latest >= index) {
            return Err(Error::GrainUnavailable(index));
        }
        Ok(None)
    }
}

impl Timed for FlowReader {
    fn definition(&self) -> &FlowDefinition {
        self.definition()
    }

    fn wait_for(&self, time: MediaTime, timeout: Duration) -> Result<()> {
        self.shared
            .seat
            .wait(timeout, || match self.is_settled(time) {
                Ok(true) | Err(Error::TimeUnavailable(_)) => Ok(Some(())),
                Ok(false) => Ok(None),
                Err(e) => Err(e),
            })
    }
}

impl Grain {
    pub fn index(&self) -> u64 {
        self.index
    }

    /// When what the grain holds was captured or made, by the clock of the flow. `None` where
    /// the flow has no clock or the writer gave no time.
    pub fn time(&self) -> Option<MediaTime> {
        self.time
    }

    /// The grain as bytes, video as [`VideoFormat::planes`](crate::VideoFormat::planes) tells. A
    /// grain of a gpu flow is mapped, or copied where its rows are padded or its planes apart,
    /// on the first call. Contents are unspecified once the reader has been detached.
    pub fn payload(&self) -> Result<&[u8]> {
        let shared = &self.shared;
        if shared.definition.storage == Storage::Host {
            let ring = &shared.seat.ring;
            return Ok(unsafe {
                std::slice::from_raw_parts(ring.payload(self.slot), ring.grain_size())
            });
        }
        if self.host.get().is_none() {
            let _ = self.host.set(shared.surfaces[self.slot].read()?);
        }
        Ok(self.host.get().unwrap().bytes())
    }

    /// The grain as a surface the GPU can use in place. A grain of a host flow, or on another GPU
    /// than the reader's, is copied into a surface of this reader on the first call. Its contents
    /// are valid while the grain is held. Fails with [`Error::Unsupported`] on a data flow.
    pub fn surface(&self) -> Result<&Surface> {
        let shared = &self.shared;
        let FlowKind::Video(format) = shared.definition.kind else {
            return Err(Error::Unsupported("surfaces of data flows"));
        };
        if shared.in_place {
            return Ok(&shared.surfaces[self.slot]);
        }
        if self.surface.get().is_none() {
            let surface = {
                let mut local = shared.local_surfaces.lock().unwrap();
                match &local[self.slot] {
                    Some(surface) => surface.clone(),
                    None => {
                        let surface = Surface::new(&shared.gpu, format)?;
                        local[self.slot] = Some(surface.clone());
                        surface
                    }
                }
            };
            surface.write_from(self.payload()?)?;
            let _ = self.surface.set(surface);
        }
        Ok(self.surface.get().unwrap())
    }
}

impl Drop for Grain {
    fn drop(&mut self) {
        self.host.take();
        self.surface.take();
        self.shared.release(self.index);
    }
}

impl Shared {
    /// Publishes the cursor before checking the slot again, so that the writer either sees the
    /// cursor or has already marked the slot.
    fn acquire(self: &Arc<Self>, index: u64) -> Result<Option<Grain>> {
        if self.seat.is_detached() {
            return Err(Error::Detached);
        }
        let ring = &self.seat.ring;
        let Some(slot) = ring.find(index) else {
            return Ok(None);
        };
        self.hold(index);
        if ring.find(index) == Some(slot) && !self.seat.is_detached() {
            return Ok(Some(Grain {
                shared: Arc::clone(self),
                slot,
                index,
                time: ring.time(slot),
                host: OnceLock::new(),
                surface: OnceLock::new(),
            }));
        }
        self.release(index);
        if self.seat.is_detached() {
            return Err(Error::Detached);
        }
        Ok(None)
    }

    /// The last grain not after `time`, or `None` where none is committed yet.
    fn acquire_at(self: &Arc<Self>, time: MediaTime) -> Result<Option<Grain>> {
        let ring = &self.seat.ring;
        loop {
            let Some((index, at)) = ring.last_by(time) else {
                return match ring.last_by(MediaTime::from_nanos(u64::MAX)) {
                    Some(_) => Err(Error::TimeUnavailable(time)),
                    None => Ok(None),
                };
            };
            // The writer may have taken the slot while it was looked at.
            if let Some(grain) = self.acquire(index)?
                && grain.time == Some(at)
            {
                return Ok(Some(grain));
            }
        }
    }

    fn hold(&self, index: u64) {
        let mut held = self.held.lock().unwrap();
        held.push(index);
        self.publish_cursor(&held);
    }

    fn release(&self, index: u64) {
        let mut held = self.held.lock().unwrap();
        if let Some(i) = held.iter().position(|&h| h == index) {
            held.swap_remove(i);
        }
        self.publish_cursor(&held);
    }

    fn publish_cursor(&self, held: &[u64]) {
        let cursor = held.iter().copied().min().unwrap_or(NO_CURSOR);
        self.seat.entry().cursor.store(cursor, Ordering::SeqCst);
    }
}

/// Once for each flow, which may be opened again and again.
fn tell_of_copies(flow: &FlowId) {
    static TOLD: Mutex<BTreeSet<FlowId>> = Mutex::new(BTreeSet::new());
    if TOLD.lock().unwrap().insert(flow.clone()) {
        eprintln!("[media-interposer] flow {flow} is on another GPU; its grains are copied");
    }
}
