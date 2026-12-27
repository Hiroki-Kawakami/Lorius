/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

use std::fs;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use crate::files;
use crate::lock::Lock;
use crate::ring::{
    NO_CURSOR, READER_ACTIVE, READER_DETACHED, Ring, SLOT_COMMITTED, SLOT_EMPTY, SLOT_WRITING,
};
use crate::sys::{Bell, Gpu, SharedMemory};
use crate::{Error, FlowDefinition, FlowKind, Result, Storage, Surface};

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
    committed: bool,
}

struct Shared {
    definition: FlowDefinition,
    ring: Ring,
    bell: Bell,
    /// The surface of each slot in a gpu flow.
    surfaces: Vec<Surface>,
    shm_name: String,
    flow_dir: PathBuf,
    readers_dir: PathBuf,
    /// The smallest index the next grain may have.
    next_index: AtomicU64,
    open: AtomicBool,
    _lock: Lock,
}

impl FlowWriter {
    /// Starts a new ring for the flow in `flow_dir`, whose writer lock is `lock`. Readers of an
    /// earlier writer keep their mappings of its ring, which is closed if that writer ended
    /// without closing it.
    pub(crate) fn start(
        definition: FlowDefinition,
        flow_dir: PathBuf,
        lock: Lock,
        gpu: &Gpu,
    ) -> Result<Self> {
        if let Some(old) = files::read_shm_name(&flow_dir)? {
            Ring::close_abandoned(&old);
            SharedMemory::unlink(&old).map_err(Error::io(format!("remove shared memory {old}")))?;
            let _ = fs::remove_dir_all(files::readers_dir(&flow_dir, &old));
        }
        let shm_name = files::new_shm_name();
        let ring = Ring::create(&shm_name, &definition)?;
        let bell = Bell::create(&shm_name, ring.reader_count()).map_err(Error::io(format!(
            "create what wakes readers of {shm_name}"
        )));
        let surfaces = create_surfaces(&definition, &ring, &shm_name, gpu);
        let (bell, surfaces) = match bell.and_then(|bell| Ok((bell, surfaces?))) {
            Ok(made) => made,
            Err(e) => {
                let _ = SharedMemory::unlink(&shm_name);
                return Err(e);
            }
        };
        let readers_dir = files::readers_dir(&flow_dir, &shm_name);
        let shared = Arc::new(Shared {
            definition,
            ring,
            bell,
            surfaces,
            shm_name,
            flow_dir,
            readers_dir,
            next_index: AtomicU64::new(0),
            open: AtomicBool::new(false),
            _lock: lock,
        });
        fs::create_dir_all(&shared.readers_dir).map_err(Error::io(format!(
            "create {}",
            shared.readers_dir.display()
        )))?;
        files::write_shm_name(&shared.flow_dir, &shared.shm_name)?;
        Ok(Self { shared })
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
        shared.ring.slot(slot).index.store(index, Ordering::SeqCst);
        Ok(GrainWriteAccess {
            shared: Arc::clone(shared),
            slot,
            index,
            committed: false,
        })
    }
}

impl GrainWriteAccess {
    pub fn index(&self) -> u64 {
        self.index
    }

    /// The grain of a host flow. Panics on a gpu flow, whose grains are written through
    /// [`surface`](Self::surface).
    pub fn payload_mut(&mut self) -> &mut [u8] {
        assert_eq!(
            self.shared.definition.storage,
            Storage::Host,
            "a gpu flow is written through surface()"
        );
        let ring = &self.shared.ring;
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
        let ring = &self.shared.ring;
        let slot = ring.slot(self.slot);
        slot.timestamp.store(0, Ordering::SeqCst);
        slot.clock.store(0, Ordering::SeqCst);
        slot.state.store(SLOT_COMMITTED, Ordering::SeqCst);
        let latest = &ring.header().latest;
        latest.store(self.index + 1, Ordering::SeqCst);
        ring.notify(&self.shared.bell);
        self.committed = true;
    }
}

impl Drop for GrainWriteAccess {
    fn drop(&mut self) {
        if !self.committed {
            let slot = self.shared.ring.slot(self.slot);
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
        let ring = &self.ring;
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
        for i in 0..self.ring.reader_count() {
            let entry = self.ring.reader(i);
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
    let (Storage::Gpu, FlowKind::Video(format)) = (definition.storage, definition.kind) else {
        return Ok(Vec::new());
    };
    let adapter = gpu.adapter().map_err(Error::io("use the GPU"))?;
    ring.header().adapter.store(adapter, Ordering::SeqCst);
    (0..ring.slot_count())
        .map(|i| {
            let (surface, id) = Surface::share(gpu, format, shm_name, i)?;
            ring.slot(i).surface.store(id, Ordering::SeqCst);
            Ok(surface)
        })
        .collect()
}

impl Drop for Shared {
    fn drop(&mut self) {
        self.ring.close(&self.bell);
        let _ = SharedMemory::unlink(&self.shm_name);
        if files::read_shm_name(&self.flow_dir)
            .ok()
            .flatten()
            .as_deref()
            == Some(&self.shm_name)
        {
            files::remove_shm_name(&self.flow_dir);
        }
        let _ = fs::remove_dir_all(&self.readers_dir);
    }
}
