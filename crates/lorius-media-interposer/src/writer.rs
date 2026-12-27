/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use crate::lock::Lock;
use crate::published::Published;
use crate::ring::{
    NO_CURSOR, READER_ACTIVE, READER_DETACHED, Ring, SLOT_COMMITTED, SLOT_EMPTY, SLOT_WRITING,
};
use crate::sys::Gpu;
use crate::{Error, FlowDefinition, FlowKind, MediaTime, Result, Storage, Surface};

/// Owns a flow for writing. Dropping it, and every [`GrainWriteAccess`] it opened, closes the
/// flow: readers keep the grains they hold but get no new ones. The flow stays in the domain,
/// inactive, until garbage is collected.
pub struct FlowWriter {
    shared: Arc<Shared>,
}

/// A grain being written. Dropping it without [`commit`](Self::commit) discards it.
pub struct GrainWriteAccess {
    shared: Arc<Shared>,
    slot: usize,
    index: u64,
    time: Option<MediaTime>,
    committed: bool,
}

struct Shared {
    definition: FlowDefinition,
    published: Published,
    /// The surface of each slot in a gpu flow.
    surfaces: Vec<Surface>,
    /// The smallest index the next grain may have.
    next_index: AtomicU64,
    open: AtomicBool,
}

impl FlowWriter {
    pub(crate) fn start(
        definition: FlowDefinition,
        flow_dir: PathBuf,
        lock: Lock,
        gpu: &Gpu,
    ) -> Result<Self> {
        let (published, surfaces) =
            Published::start(&definition, flow_dir, lock, |ring, shm_name| {
                create_surfaces(&definition, ring, shm_name, gpu)
            })?;
        Ok(Self {
            shared: Arc::new(Shared {
                definition,
                published,
                surfaces,
                next_index: AtomicU64::new(0),
                open: AtomicBool::new(false),
            }),
        })
    }

    pub fn definition(&self) -> &FlowDefinition {
        &self.shared.definition
    }

    /// Indexes must increase from grain to grain and may skip. One grain can be open at a
    /// time. Never waits for readers: a reader holding a grain past the flow's `max_hold` is
    /// detached instead.
    pub fn open_grain(&self, index: u64) -> Result<GrainWriteAccess> {
        let shared = &self.shared;
        if shared.open.swap(true, Ordering::SeqCst) {
            return Err(Error::GrainAlreadyOpen);
        }
        if index < shared.next_index.load(Ordering::SeqCst) || index == u64::MAX {
            shared.open.store(false, Ordering::SeqCst);
            return Err(Error::IndexNotIncreasing(index));
        }
        let slot = shared.claim_slot();
        shared.next_index.store(index + 1, Ordering::SeqCst);
        let ring = &shared.published.ring;
        ring.slot(slot).index.store(index, Ordering::SeqCst);
        Ok(GrainWriteAccess {
            shared: Arc::clone(shared),
            slot,
            index,
            time: None,
            committed: false,
        })
    }
}

impl GrainWriteAccess {
    pub fn index(&self) -> u64 {
        self.index
    }

    /// Tells when what the grain holds was captured or made, by the clock of the flow. Without
    /// this, the grain has no time and is not found by one. What only passes a grain on, or
    /// works on it, keeps the time it had. Panics on a flow without a clock.
    pub fn set_time(&mut self, time: MediaTime) {
        assert!(
            self.shared.definition.clock.is_some(),
            "a flow without a clock has no times"
        );
        self.time = Some(time);
    }

    /// The grain of a host flow. Panics on a gpu flow, whose grains are written through
    /// [`surface`](Self::surface).
    pub fn payload_mut(&mut self) -> &mut [u8] {
        assert_eq!(
            self.shared.definition.storage,
            Storage::Host,
            "a gpu flow is written through surface()"
        );
        let ring = &self.shared.published.ring;
        unsafe { std::slice::from_raw_parts_mut(ring.payload(self.slot), ring.grain_size()) }
    }

    /// The grain of a gpu flow. Panics on a host flow, whose grains are written through
    /// [`payload_mut`](Self::payload_mut).
    pub fn surface(&self) -> &Surface {
        assert_eq!(
            self.shared.definition.storage,
            Storage::Gpu,
            "a host flow is written through payload_mut()"
        );
        &self.shared.surfaces[self.slot]
    }

    /// Publishes the grain. Contents written by a GPU must be complete before this is called.
    pub fn commit(mut self) {
        let Published { ring, bell, .. } = &self.shared.published;
        let slot = ring.slot(self.slot);
        let time = self.time.map_or(0, MediaTime::as_nanos);
        slot.timestamp.store(time, Ordering::SeqCst);
        slot.has_time
            .store(self.time.is_some().into(), Ordering::SeqCst);
        slot.state.store(SLOT_COMMITTED, Ordering::SeqCst);
        let latest = &ring.header().latest;
        latest.store(self.index + 1, Ordering::SeqCst);
        ring.notify(bell);
        self.committed = true;
    }
}

impl Drop for GrainWriteAccess {
    fn drop(&mut self) {
        if !self.committed {
            let slot = self.shared.published.ring.slot(self.slot);
            slot.state.store(SLOT_EMPTY, Ordering::SeqCst);
        }
        self.shared.open.store(false, Ordering::SeqCst);
    }
}

impl Shared {
    /// Takes an empty slot, or else the slot with the oldest grain no reader holds. The slot
    /// is marked writing before the cursors are read again, and readers publish their cursor
    /// before checking the slot, so one of the two always sees the other.
    fn claim_slot(&self) -> usize {
        let ring = &self.published.ring;
        loop {
            let min_cursor = ring.min_cursor();
            let mut empty = None;
            let mut oldest: Option<(u64, usize)> = None;
            for i in 0..ring.slot_count() {
                let slot = ring.slot(i);
                match slot.state.load(Ordering::SeqCst) {
                    SLOT_EMPTY => {
                        empty = Some(i);
                        break;
                    }
                    SLOT_COMMITTED => {
                        let index = slot.index.load(Ordering::SeqCst);
                        if index < min_cursor && oldest.is_none_or(|(o, _)| index < o) {
                            oldest = Some((index, i));
                        }
                    }
                    _ => {}
                }
            }
            if let Some(i) = empty {
                ring.slot(i).state.store(SLOT_WRITING, Ordering::SeqCst);
                return i;
            }
            if let Some((index, i)) = oldest {
                let slot = ring.slot(i);
                slot.state.store(SLOT_WRITING, Ordering::SeqCst);
                if ring.min_cursor() > index {
                    return i;
                }
                slot.state.store(SLOT_COMMITTED, Ordering::SeqCst);
                continue;
            }
            debug_assert_ne!(min_cursor, NO_CURSOR);
            // Readers that died holding a grain are not looked for separately: they are
            // detached like slow ones, and their entries are taken over through their locks.
            self.detach_readers_at(min_cursor);
        }
    }

    fn detach_readers_at(&self, cursor: u64) {
        let ring = &self.published.ring;
        for i in 0..ring.reader_count() {
            let entry = ring.reader(i);
            if entry.cursor.load(Ordering::SeqCst) == cursor {
                let _ = entry.state.compare_exchange(
                    READER_ACTIVE,
                    READER_DETACHED,
                    Ordering::SeqCst,
                    Ordering::SeqCst,
                );
            }
        }
    }
}

fn create_surfaces(
    definition: &FlowDefinition,
    ring: &Ring,
    shm_name: &str,
    gpu: &Gpu,
) -> Result<Vec<Surface>> {
    let (Storage::Gpu, FlowKind::Video(format)) = (definition.storage, &definition.kind) else {
        return Ok(Vec::new());
    };
    let adapter = gpu.adapter().map_err(Error::io("use the GPU"))?;
    ring.header().adapter.store(adapter, Ordering::SeqCst);
    (0..ring.slot_count())
        .map(|i| {
            let (surface, id) = Surface::share(gpu, *format, shm_name, i)?;
            ring.slot(i).surface.store(id, Ordering::SeqCst);
            Ok(surface)
        })
        .collect()
}
