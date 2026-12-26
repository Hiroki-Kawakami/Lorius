/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

//! Which items of a collection are selected, and how presses and keys change that.

use std::collections::HashSet;
use std::hash::Hash;
use std::rc::Rc;

use crate::core::component::EventCx;

/// The items selected in a [`collection`](crate::collection()), by key. It keeps the keys of
/// items the collection does not show, such as while a filter hides them, until something else
/// is selected or [`retain`](Self::retain) drops them.
#[derive(Debug, Clone)]
pub struct Selection<K> {
    keys: Rc<HashSet<K>>,
    several: bool,
    /// Where Shift selects from.
    start: Option<K>,
    /// The one selected last, for the focus to start on.
    last: Option<K>,
}

impl<K: Eq + Hash> PartialEq for Selection<K> {
    fn eq(&self, other: &Self) -> bool {
        self.keys == other.keys
            && self.several == other.several
            && self.start == other.start
            && self.last == other.last
    }
}

impl<K: Clone + Eq + Hash> Selection<K> {
    fn new(several: bool) -> Self {
        Self {
            keys: Rc::default(),
            several,
            start: None,
            last: None,
        }
    }

    /// Of one item at most. Nothing is selected yet.
    pub fn single() -> Self {
        Self::new(false)
    }

    /// Of any number of items. Nothing is selected yet.
    pub fn multiple() -> Self {
        Self::new(true)
    }

    pub fn contains(&self, key: &K) -> bool {
        self.keys.contains(key)
    }

    pub fn len(&self) -> usize {
        self.keys.len()
    }

    pub fn is_empty(&self) -> bool {
        self.keys.is_empty()
    }

    /// The keys, in no order.
    pub fn iter(&self) -> impl Iterator<Item = &K> {
        self.keys.iter()
    }

    /// The one selected last, if it still is: with [`single`](Self::single), the one selected.
    pub fn last(&self) -> Option<&K> {
        self.last.as_ref()
    }

    /// Selects `keys` and nothing else. Of one item at most, that is the last of them.
    pub fn set(&mut self, keys: impl IntoIterator<Item = K>) {
        self.clear();
        for key in keys {
            self.insert(key);
        }
    }

    /// Selects `key` too, or in place of the other of one item at most.
    pub fn insert(&mut self, key: K) {
        let keys = Rc::make_mut(&mut self.keys);
        if !self.several {
            keys.clear();
        }
        keys.insert(key.clone());
        self.start = Some(key.clone());
        self.last = Some(key);
    }

    pub fn remove(&mut self, key: &K) {
        self.retain(|kept| kept != key);
    }

    pub fn clear(&mut self) {
        *self = Self::new(self.several);
    }

    /// Keeps only what `keep` says, as after items were deleted.
    pub fn retain(&mut self, keep: impl Fn(&K) -> bool) {
        Rc::make_mut(&mut self.keys).retain(|key| keep(key));
        self.last.take_if(|key| !keep(key));
        self.start.take_if(|key| !keep(key));
    }
}

/// What the user asks of a selection, with the index of the item it is about.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Pick {
    Only(usize),
    Toggle(usize),
    /// All from where the last one started.
    Through(usize),
    All,
    Nothing,
}

/// The selection of a collection, by index.
#[derive(Clone)]
pub(crate) struct Selecting {
    pub(crate) is_selected: Rc<dyn Fn(usize) -> bool>,
    pub(crate) last: Rc<dyn Fn() -> Option<usize>>,
    pub(crate) pick: PickHandler,
}

type PickHandler = Rc<dyn Fn(Pick, &mut EventCx)>;

impl Selecting {
    pub(crate) fn new<K: Clone + Eq + Hash + 'static>(
        selection: &Selection<K>,
        count: usize,
        key: Rc<dyn Fn(usize) -> K>,
        handler: impl Fn(Selection<K>, &mut EventCx) + 'static,
    ) -> Self {
        let (shown, starting, picked) = (selection.clone(), selection.clone(), selection.clone());
        let (key_shown, key_starting) = (Rc::clone(&key), Rc::clone(&key));
        Self {
            is_selected: Rc::new(move |index| shown.contains(&key_shown(index))),
            last: Rc::new(move || {
                let last = starting.last()?;
                (0..count).find(|&index| key_starting(index) == *last)
            }),
            pick: Rc::new(move |pick, cx| {
                let next = picked.after(pick, count, &*key);
                if next != picked {
                    handler(next, cx);
                }
            }),
        }
    }
}

impl<K: Clone + Eq + Hash> Selection<K> {
    fn after(&self, pick: Pick, count: usize, key: &dyn Fn(usize) -> K) -> Self {
        let mut next = self.clone();
        match pick {
            Pick::Toggle(index) if self.several => {
                let key = key(index);
                if self.contains(&key) {
                    next.remove(&key);
                    next.start = Some(key);
                } else {
                    next.insert(key);
                }
            }
            Pick::Through(index) if self.several => {
                let start = self.start.as_ref();
                let start = start.and_then(|start| (0..count).find(|&i| key(i) == *start));
                let start = start.unwrap_or(index);
                next.set((start.min(index)..=start.max(index)).map(key));
                next.start = Some(key(start));
                next.last = Some(key(index));
            }
            Pick::Only(index) | Pick::Toggle(index) | Pick::Through(index) => {
                next.set([key(index)]);
            }
            Pick::All if self.several => {
                next.set((0..count).map(key));
                next.start = self.start.clone();
                next.last = self.last.clone();
            }
            Pick::All => {}
            Pick::Nothing => next.clear(),
        }
        next
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn selected(selection: &Selection<usize>) -> Vec<usize> {
        let mut keys: Vec<usize> = selection.iter().copied().collect();
        keys.sort();
        keys
    }

    #[test]
    fn picks_select_by_key_from_where_the_last_started() {
        let key = |index| index * 10;
        let mut selection = Selection::multiple();
        let mut pick = |pick, expected: &[usize]| {
            selection = selection.after(pick, 6, &key);
            assert_eq!(selected(&selection), expected, "{pick:?}");
        };
        pick(Pick::Only(2), &[20]);
        pick(Pick::Through(4), &[20, 30, 40]);
        pick(Pick::Through(1), &[10, 20]);
        pick(Pick::Toggle(5), &[10, 20, 50]);
        pick(Pick::Toggle(1), &[20, 50]);
        pick(Pick::Through(2), &[10, 20]);
        pick(Pick::All, &[0, 10, 20, 30, 40, 50]);
        pick(Pick::Nothing, &[]);
    }

    #[test]
    fn of_one_at_most_every_pick_takes_the_place_of_the_other() {
        let mut selection = Selection::single();
        selection.set([1, 2]);
        assert_eq!(selected(&selection), [2]);
        for pick in [Pick::Toggle(3), Pick::Through(4), Pick::Only(5)] {
            selection = selection.after(pick, 9, &|index| index);
            assert_eq!(selection.len(), 1);
        }
        selection = selection.after(Pick::All, 9, &|index| index);
        assert_eq!(selected(&selection), [5]);
    }

    #[test]
    fn what_is_not_shown_stays_until_it_is_dropped() {
        let mut selection = Selection::multiple();
        selection.set([7, 100]);
        selection = selection.after(Pick::Toggle(3), 9, &|index| index);
        assert_eq!(selected(&selection), [3, 7, 100]);
        selection.retain(|key| *key < 9);
        assert_eq!(selected(&selection), [3, 7]);
        assert_eq!(selection.last(), Some(&3));
    }
}
