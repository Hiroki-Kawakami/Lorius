/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

//! Which nodes look different from when they were last drawn. `Tree::paint_dirty` says that any
//! may.

use std::ops::BitOr;

use crate::core::tree::{NodeKind, Place, Tree};

/// Why a node is to be drawn again; several can be joined with `|`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Redraw(u8);

impl Redraw {
    pub(crate) const NONE: Self = Self(0);
    /// For a node in it.
    pub(crate) const WITHIN: Self = Self(1);
    /// It is on its way to how it is to look.
    pub(crate) const MOVED: Self = Self(1 << 1);
    pub(crate) const CHANGED: Self = Self(1 << 2);
    /// What it draws may show something else even where it is the same to look at from here, such
    /// as a texture.
    pub(crate) const RENEWED: Self = Self(1 << 3);

    pub(crate) fn any_of(self, others: Self) -> bool {
        self.0 & others.0 != 0
    }

    /// Whether there is a reason but for the nodes in it.
    pub(crate) fn is_own(self) -> bool {
        self.any_of(Self::MOVED | Self::CHANGED | Self::RENEWED)
    }
}

impl BitOr for Redraw {
    type Output = Self;

    fn bitor(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }
}

impl Tree {
    /// Has node `index` drawn again, and what it hands down to those in it.
    pub(crate) fn redraw(&mut self, index: usize, why: Redraw) {
        self.touched = true;
        let mut why = why;
        let mut at = Some(index);
        while let Some(index) = at {
            let Some(node) = self.nodes.get_mut(index).and_then(Option::as_mut) else {
                return;
            };
            let before = node.redraw;
            node.redraw = before | why;
            if before == Redraw::NONE {
                self.redrawn.push(index);
            }
            // Those around it know already.
            if before.any_of(Redraw::WITHIN) && why == Redraw::WITHIN {
                return;
            }
            at = node.parent;
            why = Redraw::WITHIN;
        }
    }

    /// Has the pictures in node `index` that move drawn again, with what they are in.
    pub(crate) fn redraw_moving(&mut self, index: usize) {
        let node = self.node(index);
        if node.moving.is_some() {
            self.redraw(index, Redraw::MOVED);
        }
        let node = self.node(index);
        let leaving = node.leaving.iter().map(|leaving| leaving.node);
        let inside: Vec<usize> = node.children.iter().copied().chain(leaving).collect();
        for child in inside {
            self.redraw_moving(child);
        }
    }

    pub(crate) fn redraw_canvases(&mut self) {
        for index in 0..self.nodes.len() {
            let node = self.nodes[index].as_ref();
            if node.is_some_and(|node| matches!(node.kind, NodeKind::Canvas(_))) {
                self.redraw(index, Redraw::CHANGED);
            }
        }
    }

    pub(crate) fn redraw_of(&self, place: Place) -> Redraw {
        self.placed_at(place)
            .map_or(Redraw::NONE, |index| self.node(index).redraw)
    }

    /// Forgets the reasons, once all is drawn.
    pub(crate) fn drawn(&mut self) {
        while let Some(index) = self.redrawn.pop() {
            if let Some(node) = self.nodes.get_mut(index).and_then(Option::as_mut) {
                node.redraw = Redraw::NONE;
            }
        }
    }
}
