/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

//! Which edges of a region a node reaches, and so what lies over it there. It follows from the
//! structure of the tree alone, never from coordinates: those depend on the padding it decides.

use crate::core::geometry::{Insets, SafeArea, Sides};
use crate::core::style::{Align, Direction, Justify};
use crate::core::tree::{NodeKind, Tree};
use crate::platform::Controls;

/// What lies over the edges a node reaches; zero on the sides it does not reach.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub(crate) struct Reach {
    pub(crate) area: SafeArea,
    /// The window buttons over the top.
    pub(crate) controls: Controls,
}

impl Reach {
    pub(crate) fn only(self, sides: Sides) -> Self {
        let control = |side, value| {
            if sides.contains(side | Sides::TOP) {
                value
            } else {
                0.0
            }
        };
        Self {
            area: SafeArea {
                hidden: self.area.hidden.only(sides),
                margin: self.area.margin.only(sides),
            },
            controls: Controls {
                leading: control(Sides::LEFT, self.controls.leading),
                trailing: control(Sides::RIGHT, self.controls.trailing),
            },
        }
    }

    pub(crate) fn covered_by(self, cover: SafeArea) -> Self {
        Self {
            area: SafeArea {
                hidden: self.area.hidden.zip(cover.hidden, |a, b| a + b),
                margin: self.area.margin.zip(cover.margin, f32::max),
            },
            ..self
        }
    }

    /// `padding` made to keep clear of what lies over `sides`.
    pub(crate) fn padding(self, padding: Insets, sides: Sides) -> Insets {
        let area = self.only(sides).area;
        area.hidden
            .zip(padding.zip(area.margin, f32::max), |hidden, room| {
                hidden + room
            })
    }
}

impl Tree {
    /// The padding of node `index`, which reaches `reach`, and what those inside it reach.
    pub(crate) fn insets(&self, index: usize, reach: Reach) -> (Insets, Reach) {
        let node = self.node(index);
        let layout = &node.layout;
        let reach = layout.cover.map_or(reach, |cover| reach.covered_by(cover));
        let own = layout.padding.unwrap_or_default();
        let applied = match layout.safe_area {
            Some(sides) => sides,
            None if node.scrolls() => Sides::ALL,
            None => Sides::NONE,
        };
        let mut padding = reach.padding(own, applied);
        let mut left = padding.zero_sides().without(applied);
        if let NodeKind::Flex {
            title_bar: true, ..
        } = node.kind
        {
            padding.left = padding.left.max(reach.controls.leading);
            padding.right = padding.right.max(reach.controls.trailing);
            left = left.without(Sides::TOP);
        }
        (padding, reach.only(left))
    }

    /// What each of `children`, those in the flow of `index`, reaches of what `reach` is for the
    /// content of `index`.
    pub(crate) fn child_reaches(
        &self,
        index: usize,
        direction: Direction,
        children: &[usize],
        reach: Reach,
    ) -> Vec<Reach> {
        if reach == Reach::default() {
            return vec![reach; children.len()];
        }
        let layout = &self.node(index).layout;
        let (start, end, cross_start, cross_end) = match direction {
            Direction::Row => (Sides::LEFT, Sides::RIGHT, Sides::TOP, Sides::BOTTOM),
            Direction::Column => (Sides::TOP, Sides::BOTTOM, Sides::LEFT, Sides::RIGHT),
        };
        let filled = children
            .iter()
            .any(|&c| self.node(c).layout.grow.unwrap_or(0.0) > 0.0);
        let (from_start, to_end) = match layout.justify.unwrap_or_default() {
            _ if filled => (true, true),
            Justify::Start => (true, false),
            Justify::Center => (false, false),
            Justify::End => (false, true),
            Justify::SpaceBetween => (true, children.len() > 1),
        };
        let last = children.len().wrapping_sub(1);
        let sides_of = |(position, &child): (usize, &usize)| {
            let own = &self.node(child).layout;
            let mut sides = Sides::NONE;
            if position == 0 && from_start {
                sides = sides | start;
            }
            if position == last && to_end {
                sides = sides | end;
            }
            let (fixed, max) = match direction {
                Direction::Row => (own.height, own.max_height),
                Direction::Column => (own.width, own.max_width),
            };
            let sized = fixed.is_some() || max.is_some() || own.aspect_ratio.is_some();
            sides
                | match own.align_self.or(layout.align).unwrap_or_default() {
                    Align::Stretch if !sized => cross_start | cross_end,
                    Align::Stretch | Align::Start => cross_start,
                    Align::Center => Sides::NONE,
                    Align::End => cross_end,
                }
        };
        children
            .iter()
            .enumerate()
            .map(|child| reach.only(sides_of(child)))
            .collect()
    }

    /// What an absolute child reaches: the edges it is placed right at.
    pub(crate) fn absolute_reach(&self, child: usize, reach: Reach) -> Reach {
        let edges = self.node(child).layout.absolute.unwrap_or_default();
        let at = |edge: Option<f32>, side| {
            if edge.is_some_and(|distance| distance <= 0.0) {
                side
            } else {
                Sides::NONE
            }
        };
        reach.only(
            at(edges.left, Sides::LEFT)
                | at(edges.top, Sides::TOP)
                | at(edges.right, Sides::RIGHT)
                | at(edges.bottom, Sides::BOTTOM),
        )
    }
}
