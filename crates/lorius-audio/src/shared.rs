/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

//! Between the thread of the audio device and others. The former never waits, and never frees
//! anything.

use std::ptr;
use std::sync::atomic::{AtomicBool, AtomicPtr, AtomicU64, Ordering, fence};
use std::sync::{Mutex, PoisonError};

/// One that the audio thread may try to lock. Some systems allocate at the first lock of a
/// mutex, which is done here.
pub(crate) fn mutex<T>(value: T) -> Mutex<T> {
    let mutex = Mutex::new(value);
    drop(mutex.lock());
    mutex
}

/// Settings that any thread changes, for the audio thread to take over at its next block.
pub(crate) struct Settings<T> {
    value: Mutex<T>,
    changed: AtomicBool,
}

impl<T> Settings<T> {
    pub(crate) fn new(value: T) -> Self {
        Self {
            value: mutex(value),
            changed: AtomicBool::new(true),
        }
    }

    pub(crate) fn change<R>(&self, change: impl FnOnce(&mut T) -> R) -> R {
        let mut value = self.value.lock().unwrap_or_else(PoisonError::into_inner);
        let result = change(&mut value);
        self.changed.store(true, Ordering::Release);
        result
    }

    pub(crate) fn look<R>(&self, look: impl FnOnce(&T) -> R) -> R {
        look(&self.value.lock().unwrap_or_else(PoisonError::into_inner))
    }

    /// Calls `take` if there was a change, or at a later block if one is going on.
    pub(crate) fn adopt(&self, take: impl FnOnce(&mut T)) {
        if self.changed.load(Ordering::Acquire)
            && let Ok(mut value) = self.value.try_lock()
        {
            self.changed.store(false, Ordering::Relaxed);
            take(&mut value);
        }
    }
}

/// What links items of a [`Stack`].
pub(crate) trait Linked {
    fn next(&mut self) -> &mut *mut Self;
}

/// Boxes that one thread leaves for another, without allocating.
pub(crate) struct Stack<T: Linked>(AtomicPtr<T>);

// The boxes are owned by whoever took them.
unsafe impl<T: Linked + Send> Sync for Stack<T> {}

impl<T: Linked> Stack<T> {
    pub(crate) fn new() -> Self {
        Self(AtomicPtr::new(ptr::null_mut()))
    }

    pub(crate) fn push(&self, item: Box<T>) {
        let item = Box::into_raw(item);
        let mut top = self.0.load(Ordering::Relaxed);
        loop {
            unsafe { *(*item).next() = top };
            match self
                .0
                .compare_exchange_weak(top, item, Ordering::AcqRel, Ordering::Relaxed)
            {
                Ok(_) => return,
                Err(now) => top = now,
            }
        }
    }

    /// Takes all, and calls `take` with each in the order they were pushed.
    pub(crate) fn take_all(&self, mut take: impl FnMut(Box<T>)) {
        let mut from = self.0.swap(ptr::null_mut(), Ordering::AcqRel);
        let mut first = ptr::null_mut();
        while !from.is_null() {
            let next = unsafe { (*from).next() };
            let rest = *next;
            *next = first;
            first = from;
            from = rest;
        }
        while !first.is_null() {
            let mut item = unsafe { Box::from_raw(first) };
            first = std::mem::replace(item.next(), ptr::null_mut());
            take(item);
        }
    }
}

impl<T: Linked> Drop for Stack<T> {
    fn drop(&mut self) {
        self.take_all(drop);
    }
}

/// Replaces something the audio thread has, which gives the former back to be dropped.
pub(crate) struct Handoff<T> {
    new: AtomicPtr<T>,
    old: AtomicPtr<T>,
}

unsafe impl<T: Send> Sync for Handoff<T> {}
unsafe impl<T: Send> Send for Handoff<T> {}

impl<T> Handoff<T> {
    pub(crate) fn new() -> Self {
        Self {
            new: AtomicPtr::new(ptr::null_mut()),
            old: AtomicPtr::new(ptr::null_mut()),
        }
    }

    pub(crate) fn give(&self, value: T) {
        let new = Box::into_raw(Box::new(value));
        free(self.new.swap(new, Ordering::AcqRel));
        self.collect();
    }

    /// Drops what the audio thread gave back.
    pub(crate) fn collect(&self) {
        free(self.old.swap(ptr::null_mut(), Ordering::AcqRel));
    }

    /// For the audio thread. Returns whether `current` was replaced.
    pub(crate) fn take(&self, current: &mut Option<Box<T>>) -> bool {
        if self.new.load(Ordering::Relaxed).is_null() || !self.old.load(Ordering::Acquire).is_null()
        {
            return false;
        }
        let new = self.new.swap(ptr::null_mut(), Ordering::AcqRel);
        if new.is_null() {
            return false;
        }
        if let Some(old) = current.replace(unsafe { Box::from_raw(new) }) {
            self.old.store(Box::into_raw(old), Ordering::Release);
        }
        true
    }
}

impl<T> Drop for Handoff<T> {
    fn drop(&mut self) {
        free(*self.new.get_mut());
        free(*self.old.get_mut());
    }
}

fn free<T>(value: *mut T) {
    if !value.is_null() {
        drop(unsafe { Box::from_raw(value) });
    }
}

/// Some numbers that one thread writes together and others read together.
pub(crate) struct Together<const N: usize> {
    begun: AtomicU64,
    written: AtomicU64,
    /// Written in turn, so that one is whole even while the writer is held up.
    values: [[AtomicU64; N]; 2],
}

impl<const N: usize> Together<N> {
    pub(crate) fn new() -> Self {
        Self {
            begun: AtomicU64::new(0),
            written: AtomicU64::new(0),
            values: std::array::from_fn(|_| std::array::from_fn(|_| AtomicU64::new(0))),
        }
    }

    pub(crate) fn write(&self, values: [u64; N]) {
        let number = self.written.load(Ordering::Relaxed) + 1;
        self.begun.store(number, Ordering::Relaxed);
        fence(Ordering::Release);
        for (to, value) in self.values[number as usize % 2].iter().zip(values) {
            to.store(value, Ordering::Relaxed);
        }
        self.written.store(number, Ordering::Release);
    }

    /// `None` before the first write.
    pub(crate) fn read(&self) -> Option<[u64; N]> {
        loop {
            let number = self.written.load(Ordering::Acquire);
            if number == 0 {
                return None;
            }
            let from = &self.values[number as usize % 2];
            let values = std::array::from_fn(|i| from[i].load(Ordering::Relaxed));
            fence(Ordering::Acquire);
            // Only the second write from here on is to the same place.
            if self.begun.load(Ordering::Relaxed) < number + 2 {
                return Some(values);
            }
        }
    }
}
