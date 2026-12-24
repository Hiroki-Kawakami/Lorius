/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

//! Hands events to the app one after the other, on the thread it runs on.

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::mem::ManuallyDrop;

use super::{Event, Platform, WindowId};

type Handler = Box<dyn FnMut(&dyn Platform, Event)>;

thread_local! {
    /// Not dropped as the process ends, when what it holds of the system may be gone.
    static HANDLER: RefCell<ManuallyDrop<Option<Handler>>> =
        const { RefCell::new(ManuallyDrop::new(None)) };
    /// Events raised while the handler runs, delivered once it returns.
    static PENDING: RefCell<VecDeque<Event>> = const { RefCell::new(VecDeque::new()) };
    static AFTER_HANDLER: RefCell<Vec<Box<dyn FnOnce()>>> = const { RefCell::new(Vec::new()) };
    static NEXT_WINDOW: Cell<u64> = const { Cell::new(0) };
}

pub(super) fn set_handler(handler: impl FnMut(&dyn Platform, Event) + 'static) {
    HANDLER.with_borrow_mut(|slot| **slot = Some(Box::new(handler)));
}

/// Drops the handler, with all of the app that it holds.
#[cfg_attr(not(windows), allow(dead_code))]
pub(super) fn drop_handler() {
    let handler = HANDLER.with_borrow_mut(|slot| slot.take());
    drop(handler);
}

/// Whether the handler is running further up the stack, or there is none.
pub(super) fn is_busy() -> bool {
    HANDLER.with_borrow(|slot| slot.is_none())
}

/// Delivers `event`, or queues it when the handler is already running.
pub(super) fn dispatch(platform: &dyn Platform, event: Event) {
    PENDING.with_borrow_mut(|pending| pending.push_back(event));
    let Some(mut handler) = HANDLER.with_borrow_mut(|slot| slot.take()) else {
        return;
    };
    while let Some(event) = PENDING.with_borrow_mut(VecDeque::pop_front) {
        handler(platform, event);
    }
    HANDLER.with_borrow_mut(|slot| **slot = Some(handler));
    for work in AFTER_HANDLER.with_borrow_mut(std::mem::take) {
        work();
    }
}

/// Runs `work` once the handler returns. It is for what runs loops of the system's own, as
/// moving a window does: events raised meanwhile are then delivered as they come, instead of
/// waiting until the loop ends.
pub(super) fn after_handler(work: impl FnOnce() + 'static) {
    AFTER_HANDLER.with_borrow_mut(|after| after.push(Box::new(work)));
}

pub(super) fn next_window() -> WindowId {
    let id = WindowId(NEXT_WINDOW.get());
    NEXT_WINDOW.set(id.0 + 1);
    id
}

/// Whether the app is driven from outside, and so stays out of the way of the user's.
pub(super) fn automated() -> bool {
    cfg!(feature = "automation") && std::env::var_os("LORIUS_AUTOMATION").is_some()
}
