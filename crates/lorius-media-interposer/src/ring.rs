/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

//! The shared memory of a flow: header, slot table, reader table and payload area. That of an
//! audio flow has marks for slots, and a ring of samples for each channel for payloads.

use std::mem::size_of;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};

use crate::samples::Track;
use crate::sys::{Bell, SharedMemory};
use crate::{AudioFlow, Error, FlowDefinition, FlowKind, MediaTime, Result, Storage};

/// Identifies the structure of the whole shared memory. Any incompatible change to it gets a
/// new signature.
const SIGNATURE: [u8; 8] = *b"MIGRAIN1";
const AUDIO_SIGNATURE: [u8; 8] = *b"MIAUDIO1";

/// Samples between two [`Mark`]s at least, unless some are skipped.
pub(crate) const MARK_SPACING: u64 = 64;

/// Readers a flow can have at once.
pub(crate) const READER_SLOTS: u32 = 64;

const ALIGN: u64 = 64;

pub(crate) const SLOT_EMPTY: u32 = 0;
pub(crate) const SLOT_WRITING: u32 = 1;
pub(crate) const SLOT_COMMITTED: u32 = 2;

pub(crate) const READER_FREE: u32 = 0;
pub(crate) const READER_ACTIVE: u32 = 1;
pub(crate) const READER_DETACHED: u32 = 2;

/// Cursor of a reader that holds no grain.
pub(crate) const NO_CURSOR: u64 = u64::MAX;

#[repr(C, align(64))]
pub(crate) struct Header {
    signature: [u8; 8],
    slot_count: u32,
    reader_count: u32,
    grain_size: u64,
    payload_stride: u64,
    slots_offset: u64,
    readers_offset: u64,
    payloads_offset: u64,
    size: u64,
    pub(crate) closed: AtomicU32,
    /// Advanced on every commit and on close; readers wait on it.
    pub(crate) notify: AtomicU32,
    /// Latest committed index plus one; 0 before the first commit.
    pub(crate) latest: AtomicU64,
    /// The GPU the surfaces of a gpu flow are on, set before the ring is published; 0 where
    /// they are on none.
    pub(crate) adapter: AtomicU64,
    /// Of an audio flow: one past the last sample that is, or was, being written.
    pub(crate) writing: AtomicU64,
    /// Of an audio flow: marks begun and marks complete, since the first.
    pub(crate) marks_begun: AtomicU64,
    pub(crate) marks: AtomicU64,
    /// Of an audio flow: threads waiting. Too many where one died, but never too few.
    pub(crate) waiting: AtomicU32,
}

const _: () = assert!(size_of::<Header>() == 128);

#[repr(C, align(64))]
pub(crate) struct Slot {
    pub(crate) state: AtomicU32,
    /// Whether `timestamp` is the time of the grain: 1, or 0 where it has none.
    pub(crate) has_time: AtomicU32,
    pub(crate) index: AtomicU64,
    pub(crate) timestamp: AtomicU64,
    /// Global ID of the slot's surface in a gpu flow, set before the ring is published; 0 where
    /// surfaces are found by name.
    pub(crate) surface: AtomicU32,
}

/// Tells of the samples of an audio flow from one on, up to the next mark.
#[repr(C, align(64))]
pub(crate) struct Mark {
    pub(crate) index: AtomicU64,
    /// Samples from here to `index` were skipped.
    pub(crate) skipped_from: AtomicU64,
    /// The time of sample `index`, 0 where the flow has no clock.
    pub(crate) time: AtomicU64,
}

const _: () = assert!(size_of::<Mark>() == size_of::<Slot>());

#[repr(C, align(64))]
pub(crate) struct ReaderEntry {
    pub(crate) state: AtomicU32,
    /// The oldest index the reader holds, or [`NO_CURSOR`].
    pub(crate) cursor: AtomicU64,
}

struct Layout {
    signature: [u8; 8],
    slot_count: u32,
    reader_count: u32,
    grain_size: u64,
    payload_stride: u64,
    slots_offset: u64,
    readers_offset: u64,
    payloads_offset: u64,
    size: u64,
}

impl Layout {
    fn of(definition: &FlowDefinition, reader_count: u32) -> Result<Self> {
        let too_large = || Error::InvalidDefinition("flow too large".into());
        let grains = definition.slots().ok_or_else(too_large)?;
        let (signature, slot_count, grain_size, payload_count) = match &definition.kind {
            FlowKind::Audio(audio) => {
                let samples = u64::from(audio.history) + u64::from(audio.max_write);
                let marks = u32::try_from(samples.div_ceil(MARK_SPACING) + 2);
                let marks = marks.map_err(|_| too_large())?;
                let size = samples * audio.format.bytes() as u64;
                (AUDIO_SIGNATURE, marks, size, audio.channels)
            }
            FlowKind::Video(format) if definition.storage == Storage::Host => {
                (SIGNATURE, grains, format.size() as u64, grains)
            }
            FlowKind::Data { grain_size } => (SIGNATURE, grains, u64::from(*grain_size), grains),
            FlowKind::Video(_) => (SIGNATURE, grains, 0, grains),
        };
        let payload_stride = align_up(grain_size).ok_or_else(too_large)?;
        let slots_offset = size_of::<Header>() as u64;
        let readers_offset = slots_offset + u64::from(slot_count) * size_of::<Slot>() as u64;
        let payloads_offset =
            align_up(readers_offset + u64::from(reader_count) * size_of::<ReaderEntry>() as u64)
                .ok_or_else(too_large)?;
        let size = payload_stride
            .checked_mul(u64::from(payload_count))
            .and_then(|payloads| payloads.checked_add(payloads_offset))
            .filter(|&size| usize::try_from(size).is_ok())
            .ok_or_else(too_large)?;
        Ok(Self {
            signature,
            slot_count,
            reader_count,
            grain_size,
            payload_stride,
            slots_offset,
            readers_offset,
            payloads_offset,
            size,
        })
    }
}

fn align_up(value: u64) -> Option<u64> {
    value.checked_add(ALIGN - 1).map(|v| v & !(ALIGN - 1))
}

pub(crate) struct Ring {
    memory: SharedMemory,
    slot_count: usize,
    reader_count: usize,
    grain_size: usize,
    payload_stride: usize,
    slots_offset: usize,
    readers_offset: usize,
    payloads_offset: usize,
}

impl Ring {
    pub(crate) fn create(name: &str, definition: &FlowDefinition) -> Result<Self> {
        let layout = Layout::of(definition, READER_SLOTS)?;
        let memory = SharedMemory::create(name, layout.size as usize)
            .map_err(Error::io(format!("create shared memory {name}")))?;
        let header = memory.as_ptr().cast::<Header>();
        unsafe {
            (*header).slot_count = layout.slot_count;
            (*header).reader_count = layout.reader_count;
            (*header).grain_size = layout.grain_size;
            (*header).payload_stride = layout.payload_stride;
            (*header).slots_offset = layout.slots_offset;
            (*header).readers_offset = layout.readers_offset;
            (*header).payloads_offset = layout.payloads_offset;
            (*header).size = layout.size;
            (*header).signature = layout.signature;
        }
        Ok(Self::from_layout(memory, &layout))
    }

    /// Checks that the memory holds the structure this library writes, laid out for
    /// `definition`. The reader count comes from the header, so writers built with a different
    /// [`READER_SLOTS`] are understood.
    pub(crate) fn open(name: &str, definition: &FlowDefinition) -> Result<Self> {
        let memory =
            SharedMemory::open(name).map_err(Error::io(format!("open shared memory {name}")))?;
        let invalid = |what: &str| {
            Err(Error::InvalidLayout(format!(
                "shared memory {name}: {what}"
            )))
        };
        if memory.len() < size_of::<Header>() {
            return invalid("too small");
        }
        let header = unsafe { &*memory.as_ptr().cast::<Header>() };
        let expected = Layout::of(definition, header.reader_count)?;
        if header.signature != expected.signature {
            return invalid("unknown signature");
        }
        if header.slot_count != expected.slot_count
            || header.grain_size != expected.grain_size
            || header.payload_stride != expected.payload_stride
            || header.slots_offset != expected.slots_offset
            || header.readers_offset != expected.readers_offset
            || header.payloads_offset != expected.payloads_offset
            || header.size != expected.size
        {
            return invalid("does not match the flow definition");
        }
        if (memory.len() as u64) < expected.size {
            return invalid("shorter than its layout");
        }
        Ok(Self::from_layout(memory, &expected))
    }

    /// Closes the ring of a writer that ended without closing it, so that its readers stop
    /// waiting. A missing object, or one this library did not write, is left alone.
    pub(crate) fn close_abandoned(name: &str) {
        let Ok(memory) = SharedMemory::open(name) else {
            return;
        };
        if memory.len() < size_of::<Header>() {
            return;
        }
        let header = unsafe { &*memory.as_ptr().cast::<Header>() };
        if [SIGNATURE, AUDIO_SIGNATURE].contains(&header.signature) {
            header.closed.store(1, Ordering::SeqCst);
            header.notify.fetch_add(1, Ordering::SeqCst);
            Bell::open(name, header.reader_count as usize).ring(&header.notify, |_| true);
        }
    }

    pub(crate) fn close(&self, bell: &Bell) {
        self.header().closed.store(1, Ordering::SeqCst);
        self.notify(bell);
    }

    /// Has waiting readers look at the ring again.
    pub(crate) fn notify(&self, bell: &Bell) {
        let word = &self.header().notify;
        word.fetch_add(1, Ordering::SeqCst);
        bell.ring(word, |i| {
            self.reader(i).state.load(Ordering::SeqCst) != READER_FREE
        });
    }

    /// As [`notify`](Self::notify), but without a call into the system while nobody waits. Only
    /// for audio flows, whose readers all count themselves in [`Header::waiting`].
    pub(crate) fn notify_waiting(&self, bell: &Bell) {
        let header = self.header();
        header.notify.fetch_add(1, Ordering::SeqCst);
        if header.waiting.load(Ordering::SeqCst) != 0 {
            bell.ring(&header.notify, |i| {
                self.reader(i).state.load(Ordering::SeqCst) != READER_FREE
            });
        }
    }

    fn from_layout(memory: SharedMemory, layout: &Layout) -> Self {
        Self {
            memory,
            slot_count: layout.slot_count as usize,
            reader_count: layout.reader_count as usize,
            grain_size: layout.grain_size as usize,
            payload_stride: layout.payload_stride as usize,
            slots_offset: layout.slots_offset as usize,
            readers_offset: layout.readers_offset as usize,
            payloads_offset: layout.payloads_offset as usize,
        }
    }

    pub(crate) fn header(&self) -> &Header {
        unsafe { &*self.memory.as_ptr().cast::<Header>() }
    }

    pub(crate) fn slot_count(&self) -> usize {
        self.slot_count
    }

    pub(crate) fn slot(&self, i: usize) -> &Slot {
        assert!(i < self.slot_count);
        unsafe {
            &*self
                .memory
                .as_ptr()
                .add(self.slots_offset + i * size_of::<Slot>())
                .cast::<Slot>()
        }
    }

    /// Mark `number` of an audio flow, counted since the first. Later ones take its place.
    pub(crate) fn mark(&self, number: u64) -> &Mark {
        let i = (number % self.slot_count as u64) as usize;
        unsafe { &*std::ptr::from_ref(self.slot(i)).cast::<Mark>() }
    }

    /// The samples of a channel of `audio`, whose flow this is of.
    pub(crate) fn track(&self, audio: &AudioFlow, channel: usize) -> Track {
        assert!(channel < audio.channels as usize);
        Track {
            start: unsafe {
                self.memory
                    .as_ptr()
                    .add(self.payloads_offset + channel * self.payload_stride)
            },
            len: self.grain_size / audio.format.bytes(),
            format: audio.format,
        }
    }

    pub(crate) fn reader_count(&self) -> usize {
        self.reader_count
    }

    pub(crate) fn reader(&self, i: usize) -> &ReaderEntry {
        assert!(i < self.reader_count);
        unsafe {
            &*self
                .memory
                .as_ptr()
                .add(self.readers_offset + i * size_of::<ReaderEntry>())
                .cast::<ReaderEntry>()
        }
    }

    /// Start of the payload of slot `i`, [`Self::grain_size`] bytes long.
    pub(crate) fn payload(&self, i: usize) -> *mut u8 {
        assert!(i < self.slot_count);
        unsafe {
            self.memory
                .as_ptr()
                .add(self.payloads_offset + i * self.payload_stride)
        }
    }

    pub(crate) fn grain_size(&self) -> usize {
        self.grain_size
    }

    pub(crate) fn latest(&self) -> Option<u64> {
        self.header().latest.load(Ordering::SeqCst).checked_sub(1)
    }

    pub(crate) fn is_closed(&self) -> bool {
        self.header().closed.load(Ordering::SeqCst) != 0
    }

    /// The slot holding committed grain `index`.
    pub(crate) fn find(&self, index: u64) -> Option<usize> {
        (0..self.slot_count).find(|&i| {
            let slot = self.slot(i);
            slot.state.load(Ordering::SeqCst) == SLOT_COMMITTED
                && slot.index.load(Ordering::SeqCst) == index
        })
    }

    /// The time of what slot `i` holds.
    pub(crate) fn time(&self, i: usize) -> Option<MediaTime> {
        let slot = self.slot(i);
        let has_time = slot.has_time.load(Ordering::SeqCst) != 0;
        has_time.then(|| MediaTime::from_nanos(slot.timestamp.load(Ordering::SeqCst)))
    }

    /// The index and time of the last committed grain that is not after `time`.
    pub(crate) fn last_by(&self, time: MediaTime) -> Option<(u64, MediaTime)> {
        let slots = (0..self.slot_count).filter_map(|i| {
            let slot = self.slot(i);
            let committed = slot.state.load(Ordering::SeqCst) == SLOT_COMMITTED;
            let at = self.time(i).filter(|&at| committed && at <= time)?;
            Some((slot.index.load(Ordering::SeqCst), at))
        });
        slots.max_by_key(|&(index, at)| (at, index))
    }

    /// The oldest index held by an attached reader, or [`NO_CURSOR`].
    pub(crate) fn min_cursor(&self) -> u64 {
        (0..self.reader_count)
            .map(|i| self.reader(i))
            .filter(|r| r.state.load(Ordering::SeqCst) == READER_ACTIVE)
            .map(|r| r.cursor.load(Ordering::SeqCst))
            .min()
            .unwrap_or(NO_CURSOR)
    }
}
