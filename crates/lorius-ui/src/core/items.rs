/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

//! What a collection shows, and what tells one item from another.

use std::borrow::Borrow;
use std::hash::Hash;
use std::ops::Range;
use std::rc::Rc;

/// Something with a key of its own, such as an ID: no two in one collection have the same, and
/// it stays when the thing changes or moves.
#[diagnostic::on_unimplemented(
    message = "nothing tells one `{Self}` in a collection from another",
    note = "implement `Keyed` for it, give the collection `keyed(items, |item| …)`, or give it a range where the position is enough"
)]
pub trait Keyed {
    type Key: Clone + Eq + Hash + 'static;

    fn key(&self) -> Self::Key;
}

impl<T: Keyed + ?Sized> Keyed for Rc<T> {
    type Key = T::Key;

    fn key(&self) -> T::Key {
        (**self).key()
    }
}

/// Things in an order. Implement it for what is kept elsewhere than in memory, and give a
/// collection that with [`keyed`].
pub trait Items: 'static {
    type Item: 'static;

    fn len(&self) -> usize;

    fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// The item at `index`, which is less than [`len`](Self::len).
    fn get(&self, index: usize) -> impl Borrow<Self::Item>;
}

/// [`Items`] told apart by a key: those of [`Keyed`] things, those of [`keyed`], and a range,
/// whose key is the [`Position`].
pub trait KeyedItems: Items {
    type Key: Hash + 'static;

    fn key(&self, index: usize) -> Self::Key;
}

/// The key of an item known only by where it is. It cannot be selected, as another item is
/// there once the order changes.
#[derive(Debug, Hash)]
pub struct Position(usize);

impl Items for Range<usize> {
    type Item = usize;

    fn len(&self) -> usize {
        self.end.saturating_sub(self.start)
    }

    fn get(&self, index: usize) -> impl Borrow<usize> {
        self.start + index
    }
}

impl KeyedItems for Range<usize> {
    type Key = Position;

    fn key(&self, index: usize) -> Position {
        Position(self.start + index)
    }
}

macro_rules! slices {
    ($($type:ty),*) => {$(
        impl<T: 'static> Items for $type {
            type Item = T;

            fn len(&self) -> usize {
                self[..].len()
            }

            fn get(&self, index: usize) -> impl Borrow<T> {
                &self[index]
            }
        }

        impl<T: Keyed + 'static> KeyedItems for $type {
            type Key = T::Key;

            fn key(&self, index: usize) -> T::Key {
                self[index].key()
            }
        }
    )*};
}

slices!(Vec<T>, Rc<[T]>, Rc<Vec<T>>);

/// See [`keyed`].
pub struct KeyedBy<S, F> {
    items: S,
    key: F,
}

/// `items`, each with the key that `key` gives for it, for things that are not [`Keyed`]. No two
/// have the same key.
pub fn keyed<S: Items, K: Clone + Eq + Hash + 'static, F: Fn(&S::Item) -> K + 'static>(
    items: S,
    key: F,
) -> KeyedBy<S, F> {
    KeyedBy { items, key }
}

impl<S: Items, F: 'static> Items for KeyedBy<S, F> {
    type Item = S::Item;

    fn len(&self) -> usize {
        self.items.len()
    }

    fn get(&self, index: usize) -> impl Borrow<S::Item> {
        self.items.get(index)
    }
}

impl<S: Items, K: Clone + Eq + Hash + 'static, F: Fn(&S::Item) -> K + 'static> KeyedItems
    for KeyedBy<S, F>
{
    type Key = K;

    fn key(&self, index: usize) -> K {
        (self.key)(self.items.get(index).borrow())
    }
}
