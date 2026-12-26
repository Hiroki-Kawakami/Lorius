/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

//! State that views read: reading subscribes the component, and a change runs again only the
//! views that read what changed.

use std::cell::RefCell;
use std::collections::HashSet;
use std::rc::{Rc, Weak};

pub(crate) type ComponentId = u64;

/// Components of a window whose views are to run again at its next frame.
#[derive(Default)]
pub(crate) struct Dirty {
    ids: RefCell<HashSet<ComponentId>>,
}

impl Dirty {
    pub(crate) fn ids(&self) -> Vec<ComponentId> {
        self.ids.borrow().iter().copied().collect()
    }

    pub(crate) fn add(&self, id: ComponentId) {
        self.ids.borrow_mut().insert(id);
    }

    pub(crate) fn contains(&self, id: ComponentId) -> bool {
        self.ids.borrow().contains(&id)
    }

    pub(crate) fn remove(&self, id: ComponentId) {
        self.ids.borrow_mut().remove(&id);
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.ids.borrow().is_empty()
    }
}

/// A component that read some state.
#[derive(Clone)]
pub struct Subscriber {
    pub(crate) dirty: Weak<Dirty>,
    pub(crate) id: ComponentId,
}

impl Subscriber {
    /// Has the component's view run again before the next frame.
    pub fn notify(&self) {
        if let Some(dirty) = self.dirty.upgrade() {
            dirty.ids.borrow_mut().insert(self.id);
        }
    }
}

impl PartialEq for Subscriber {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id && Weak::ptr_eq(&self.dirty, &other.dirty)
    }
}

/// Those who read a value, for a [`Source`] to keep.
#[derive(Default)]
pub struct Subscribers(RefCell<Vec<Subscriber>>);

impl Subscribers {
    pub fn add(&self, subscriber: Subscriber) {
        let mut all = self.0.borrow_mut();
        if !all.contains(&subscriber) {
            all.push(subscriber);
        }
    }

    pub fn remove(&self, subscriber: &Subscriber) {
        self.0.borrow_mut().retain(|s| s != subscriber);
    }

    pub fn notify(&self) {
        for subscriber in self.0.borrow().iter() {
            subscriber.notify();
        }
    }
}

/// Where a [`State`] keeps its value. Implement it for values kept elsewhere, such as in a
/// document, and make a state of it with [`State::from_source`].
pub trait Source<T>: 'static {
    fn get(&self) -> T;
    /// Asks for the value to change; those who read it are notified once it did.
    fn set(&self, value: T);
    /// Adds a component to notify when the value changes, until [`unsubscribe`](Self::unsubscribe).
    fn subscribe(&self, subscriber: Subscriber);
    fn unsubscribe(&self, subscriber: &Subscriber);
}

/// A handle to a value. Reading it in a view subscribes the component, and setting it to a
/// different value runs again, at the next frame, the views that read it. Clones refer to the
/// same value.
pub struct State<T>(Rc<dyn Source<T>>);

impl<T> Clone for State<T> {
    fn clone(&self) -> Self {
        Self(Rc::clone(&self.0))
    }
}

/// A state holding `value`.
pub fn state<T: Clone + PartialEq + 'static>(value: T) -> State<T> {
    State(Rc::new(Local {
        value: RefCell::new(value),
        subscribers: Subscribers::default(),
    }))
}

impl<T: 'static> State<T> {
    pub fn from_source(source: impl Source<T>) -> Self {
        Self(Rc::new(source))
    }

    /// The value now, without subscribing, for event handlers. Views read with
    /// [`ViewCx::read`](crate::ViewCx::read).
    pub fn get(&self) -> T {
        self.0.get()
    }

    pub fn set(&self, value: T) {
        self.0.set(value);
    }

    pub fn update(&self, change: impl FnOnce(&mut T)) {
        let mut value = self.0.get();
        change(&mut value);
        self.0.set(value);
    }

    /// Returns what ends the subscription.
    pub(crate) fn subscribe(&self, subscriber: Subscriber) -> Box<dyn FnOnce()> {
        self.0.subscribe(subscriber.clone());
        let source = Rc::clone(&self.0);
        Box::new(move || source.unsubscribe(&subscriber))
    }
}

struct Local<T> {
    value: RefCell<T>,
    subscribers: Subscribers,
}

impl<T: Clone + PartialEq + 'static> Source<T> for Local<T> {
    fn get(&self) -> T {
        self.value.borrow().clone()
    }

    fn set(&self, value: T) {
        if *self.value.borrow() == value {
            return;
        }
        // Dropped after the borrow ends, as dropping it may read the state.
        let old = self.value.replace(value);
        self.subscribers.notify();
        drop(old);
    }

    fn subscribe(&self, subscriber: Subscriber) {
        self.subscribers.add(subscriber);
    }

    fn unsubscribe(&self, subscriber: &Subscriber) {
        self.subscribers.remove(subscriber);
    }
}
