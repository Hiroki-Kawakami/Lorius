/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

//! Layouts of one's own.

use std::rc::Rc;

use lorius_gfx::{Rect, Size};

use crate::core::component::ViewCx;
use crate::core::element::{Built, Common, Element, Interaction, Kind, Widget, impl_widget};
use crate::core::geometry::{RectExt, Sides};
use crate::core::layout::{Offer, Pass, clamp};
use crate::core::safe_area::Reach;
use crate::core::style::{Align, Layout, Look};

/// Sizes and places the children of [`arranged`].
pub trait Arrange: 'static {
    /// The size the children want together. Offered nothing in a direction, there is no limit.
    fn measure(&self, width: Option<f32>, height: Option<f32>, children: &mut Children) -> Size;

    /// Places every child in a box of `size`.
    fn place(&self, size: Size, children: &mut Children);

    /// The sides of the box that child `index` of `count` always reaches, where
    /// [`safe_area`](crate::ElementExt::safe_area) in the child applies. It must not depend on
    /// the sizes of anything.
    fn reaches(&self, index: usize, count: usize) -> Sides {
        let _ = (index, count);
        Sides::NONE
    }
}

/// The children of an [`arranged`] box, by index.
pub struct Children<'a, 'b> {
    pub(crate) pass: &'a mut Pass<'b>,
    /// The node of the box.
    pub(crate) index: usize,
    pub(crate) nodes: Vec<(usize, Reach)>,
    /// What the box reaches.
    pub(crate) inner: Reach,
    /// The box in the window.
    pub(crate) content: Rect,
    /// Whether the box is as wide as what it is offered.
    pub(crate) fills_width: bool,
    /// Whether it is as high as that.
    pub(crate) fills_height: bool,
    /// Takes where children go in place of the children themselves, to find out about that alone.
    pub(crate) frames: Option<Vec<(usize, Rect, Reach)>>,
}

/// What an element takes of a grid.
pub(crate) struct Slot {
    /// `None` where it shows nothing.
    pub(crate) child: Option<usize>,
    pub(crate) columns: usize,
    pub(crate) rows: usize,
}

/// `room` within the limits of `layout`.
fn stretched(room: Size, layout: &Layout) -> Size {
    Size {
        width: clamp(room.width, layout.min_width, layout.max_width),
        height: clamp(room.height, layout.min_height, layout.max_height),
    }
}

impl Children<'_, '_> {
    pub fn len(&self) -> usize {
        self.nodes.len()
    }

    pub fn is_empty(&self) -> bool {
        self.nodes.is_empty()
    }

    /// The size child `index` wants within what is offered.
    pub fn measure(&mut self, index: usize, width: Option<f32>, height: Option<f32>) -> Size {
        let (node, reach) = self.nodes[index];
        let offer = Offer {
            width,
            height,
            ..Offer::UNLIMITED
        };
        self.pass.measure_alone(node, offer, reach)
    }

    /// As [`measure`](Self::measure), for a child aligned by `align` in a room as large as the
    /// box.
    pub(crate) fn measure_over(
        &mut self,
        index: usize,
        width: Option<f32>,
        height: Option<f32>,
        align: (Align, Align),
    ) -> Size {
        let (node, reach) = self.nodes[index];
        let fills = align.0 == Align::Stretch;
        let offer = Offer {
            width,
            height,
            fills_width: fills && self.fills_width && width.is_some(),
            fills_height: align.1 == Align::Stretch && self.fills_height && height.is_some(),
        };
        if fills {
            self.pass.measure(node, offer, reach)
        } else {
            self.pass.measure_alone(node, offer, reach)
        }
    }

    /// As [`measure`](Self::measure), for a child that is `width` wide once the box has its width.
    pub(crate) fn measure_filling(
        &mut self,
        index: usize,
        width: Option<f32>,
        height: Option<f32>,
    ) -> Size {
        let (node, reach) = self.nodes[index];
        let offer = Offer {
            width,
            height,
            fills_width: self.fills_width && width.is_some(),
            fills_height: false,
        };
        self.pass.measure(node, offer, reach)
    }

    /// Places child `index`, from the top left of the box.
    pub fn place(&mut self, index: usize, rect: Rect) {
        let (node, reach) = self.nodes[index];
        let rect = Rect {
            x: self.content.x + rect.x,
            y: self.content.y + rect.y,
            ..rect
        };
        debug_assert!(!rect.center().x.is_nan() && !rect.center().y.is_nan());
        if let Some(frames) = &mut self.frames {
            frames.push((node, rect, reach));
            return;
        }
        self.pass.tree.node_mut(node).left_out = false;
        self.pass.place(node, rect, reach);
    }

    /// Keeps child `index` with its state, but neither shows it nor lets it take input until it
    /// is placed again.
    pub(crate) fn leave_out(&mut self, index: usize) {
        if self.frames.is_none() {
            self.pass.tree.node_mut(self.nodes[index].0).left_out = true;
        }
    }

    /// How far the collection around, whose items stay, is scrolled across, and how far below the
    /// top of the box it ends.
    pub(crate) fn around(&self) -> (f32, f32) {
        let tree = &self.pass.tree;
        let around = self.nodes.first();
        let around = around.and_then(|&(node, _)| tree.steady_around(node));
        around.map_or((0.0, 0.0), |around| {
            let node = tree.node(around);
            let end = node.frame.y + node.frame.height;
            (node.scroll.offset.x, end - self.content.y)
        })
    }

    /// Says that child `index` has what is in it go across with the collection around, whose
    /// items stay, and shows it only from `from` on, or that it does not.
    pub(crate) fn go_across(&mut self, index: usize, from: Option<f32>) {
        self.pass.tree.node_mut(self.nodes[index].0).goes_across = from;
    }

    /// Has child `index` reach `sides` of the box, in place of what
    /// [`reaches`](Arrange::reaches) said.
    pub(crate) fn set_reach(&mut self, index: usize, sides: Sides) {
        self.nodes[index].1 = self.inner.only(sides);
    }

    pub(crate) fn layout(&self, index: usize) -> &Layout {
        &self.pass.tree.node(self.nodes[index].0).layout
    }

    /// For each element the box was given, the room it has in a grid, if it has any.
    pub(crate) fn slots(&self) -> Vec<Option<Slot>> {
        let tree = &self.pass.tree;
        let mut shown = self
            .nodes
            .iter()
            .map(|&(node, _)| node)
            .enumerate()
            .peekable();
        let given = tree.node(self.index).children.iter().map(|&node| {
            let child = shown.next_if(|&(_, shown)| shown == node);
            let layout = &tree.node(node).layout;
            (child.is_some() || tree.is_blank(node)).then(|| Slot {
                child: child.map(|(at, _)| at),
                columns: layout.column_span.unwrap_or(1),
                rows: layout.row_span.unwrap_or(1),
            })
        });
        given.collect()
    }

    pub(crate) fn box_layout(&self) -> &Layout {
        &self.pass.tree.node(self.index).layout
    }

    fn has_shape(&self, index: usize) -> bool {
        self.layout(index).aspect_ratio.is_some() || self.pass.tree.keeps_size(self.nodes[index].0)
    }

    /// Whether child `index`, aligned by `align`, is as wide and as high as its room.
    fn stretches(&self, index: usize, (x, y): (Align, Align)) -> (bool, bool) {
        let layout = self.layout(index);
        let free = !self.has_shape(index);
        (
            free && x == Align::Stretch && layout.width.is_none(),
            free && y == Align::Stretch && layout.height.is_none(),
        )
    }

    /// Has child `index`, aligned by `align`, reach those of `sides` that it is always at.
    pub(crate) fn reach_as_aligned(&mut self, index: usize, align: (Align, Align), sides: Sides) {
        let layout = self.layout(index);
        let limited = (layout.max_width.is_some(), layout.max_height.is_some());
        let stretches = self.stretches(index, align);
        let along = |align, whole: bool, start, end| match align {
            Align::Stretch if whole => start | end,
            Align::Start | Align::Stretch => start,
            Align::Center | Align::Baseline => Sides::NONE,
            Align::End => end,
        };
        let across = along(
            align.0,
            stretches.0 && !limited.0,
            Sides::LEFT,
            Sides::RIGHT,
        );
        let down = along(
            align.1,
            stretches.1 && !limited.1,
            Sides::TOP,
            Sides::BOTTOM,
        );
        self.set_reach(index, (across | down) & sides);
    }

    /// The size of child `index`, aligned by `align`, in a room of `width` and `height`, which is
    /// settled where it is given.
    pub(crate) fn size_in(
        &mut self,
        index: usize,
        width: f32,
        height: Option<f32>,
        align: (Align, Align),
    ) -> Size {
        let (fills_x, fills_y) = self.stretches(index, align);
        let room = Size {
            width,
            height: height.unwrap_or(0.0),
        };
        let whole = stretched(room, self.layout(index));
        let (node, reach) = self.nodes[index];
        let width = if fills_x {
            whole.width
        } else {
            let offer = Offer {
                width: Some(width),
                height,
                fills_width: false,
                fills_height: fills_y && height.is_some(),
            };
            let wanted = self.pass.measure_alone(node, offer, reach).width;
            let room = Size {
                width: wanted.min(width),
                ..room
            };
            stretched(room, self.layout(index)).width
        };
        if fills_y && height.is_some() {
            return Size { width, ..whole };
        }
        let offer = Offer {
            width: Some(width),
            height,
            fills_width: true,
            fills_height: false,
        };
        let wanted = self.pass.measure(node, offer, reach).height;
        let room = Size {
            width,
            height: height.map_or(wanted, |height| wanted.min(height)),
        };
        Size {
            width,
            height: stretched(room, self.layout(index)).height,
        }
    }

    /// How far below the top of child `index`, once it is of `size`, its first line of text has
    /// its baseline.
    pub(crate) fn baseline(&mut self, index: usize, size: Size) -> Option<f32> {
        let (node, reach) = self.nodes[index];
        self.pass.baseline(node, size, reach)
    }
}

#[derive(Clone)]
pub struct Arranged {
    common: Common,
    look: Look,
    interaction: Interaction,
    arrange: Rc<dyn Arrange>,
    children: Vec<Element>,
}

impl_widget!(Arranged);

/// A box whose children `arrange` places.
pub fn arranged<const N: usize>(arrange: impl Arrange, children: [Element; N]) -> Rc<Arranged> {
    Rc::new(Arranged {
        common: Common::default(),
        look: Look::default(),
        interaction: Interaction::default(),
        arrange: Rc::new(arrange),
        children: children.into(),
    })
}

impl Arranged {
    /// Adds children after those there are.
    pub fn children<E: crate::core::element::IntoElement>(
        mut self: Rc<Self>,
        children: impl IntoIterator<Item = E>,
    ) -> Rc<Self> {
        let children = children.into_iter().map(|child| child.into_element());
        Rc::make_mut(&mut self).children.extend(children);
        self
    }
}

impl Widget for Arranged {
    fn common(&self) -> &Common {
        &self.common
    }

    fn common_mut(&mut self) -> &mut Common {
        &mut self.common
    }

    fn build(&self, _: &mut ViewCx) -> Built {
        let kind = Kind::Arranged {
            arrange: Rc::clone(&self.arrange),
            tracks: None,
            children: self.children.clone(),
        };
        Built::spec(kind, self.look.clone(), self.interaction.clone())
    }
}
