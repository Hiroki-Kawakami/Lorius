/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

//! State that views read: reading subscribes the component, and a change runs again only the
//! views that read what changed.

use std::any::TypeId;
use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::hash::{Hash, Hasher};
use std::rc::{Rc, Weak};

pub(crate) type ComponentId = u64;

/// Components of a window whose views are to run again at its next frame.
#[derive(Default)]
pub(crate) struct Dirty {
    ids: RefCell<HashSet<ComponentId>>,
    /// Whose state changed.
    changed: RefCell<Vec<Weak<Uses>>>,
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

    /// The nodes made with state that changed since this was last asked.
    pub(crate) fn take_changed(&self) -> Vec<usize> {
        let changed = std::mem::take(&mut *self.changed.borrow_mut());
        let changed = changed.iter().filter_map(Weak::upgrade);
        changed
            .filter_map(|uses| {
                uses.changed.set(false);
                uses.node.get()
            })
            .collect()
    }
}

/// What a view, or the making of one element that a view placed, took from elsewhere.
#[derive(Default)]
pub(crate) struct Uses {
    /// The node the element became; `None` for a view.
    pub(crate) node: Cell<Option<usize>>,
    changed: Cell<bool>,
    /// Each ends a subscription.
    reads: RefCell<Vec<Box<dyn FnOnce()>>>,
    /// The types of values that were looked for, and the components that provided them.
    found: RefCell<Vec<(TypeId, Option<ComponentId>)>>,
}

impl Uses {
    pub(crate) fn add_read(&self, end: Box<dyn FnOnce()>) {
        self.reads.borrow_mut().push(end);
    }

    pub(crate) fn add_found(&self, kind: TypeId, from: Option<ComponentId>) {
        self.found.borrow_mut().push((kind, from));
    }

    /// Whether `is_other` holds for any of the values that were looked for.
    pub(crate) fn found_any(
        &self,
        mut is_other: impl FnMut(TypeId, Option<ComponentId>) -> bool,
    ) -> bool {
        let found = self.found.borrow();
        found.iter().any(|&(kind, from)| is_other(kind, from))
    }
}

impl Drop for Uses {
    fn drop(&mut self) {
        for end in self.reads.take() {
            end();
        }
    }
}

/// A component that read some state.
#[derive(Clone)]
pub struct Subscriber {
    pub(crate) dirty: Weak<Dirty>,
    pub(crate) id: ComponentId,
    pub(crate) uses: Weak<Uses>,
}

impl Subscriber {
    /// Has the component's view run again before the next frame.
    pub fn notify(&self) {
        let Some(dirty) = self.dirty.upgrade() else {
            return;
        };
        dirty.add(self.id);
        if let Some(uses) = self.uses.upgrade()
            && !uses.changed.replace(true)
        {
            dirty.changed.borrow_mut().push(Weak::clone(&self.uses));
        }
    }
}

impl PartialEq for Subscriber {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id
            && Weak::ptr_eq(&self.dirty, &other.dirty)
            && Weak::ptr_eq(&self.uses, &other.uses)
    }
}

impl Eq for Subscriber {}

impl Hash for Subscriber {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.uses.as_ptr().hash(state);
    }
}

/// Those who read a value, for a [`Source`] to keep.
#[derive(Default)]
pub struct Subscribers(RefCell<HashSet<Subscriber>>);

impl Subscribers {
    pub fn add(&self, subscriber: Subscriber) {
        self.0.borrow_mut().insert(subscriber);
    }

    pub fn remove(&self, subscriber: &Subscriber) {
        self.0.borrow_mut().remove(subscriber);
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

    /// Tells it from others for as long as it is there.
    pub(crate) fn address(&self) -> *const () {
        Rc::as_ptr(&self.0).cast()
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
