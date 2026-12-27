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
use crate::core::layout::{Offer, Pass};
use crate::core::safe_area::Reach;
use crate::core::style::Look;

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
    pub(crate) nodes: Vec<(usize, Reach)>,
    /// What the box reaches.
    pub(crate) inner: Reach,
    /// The box in the window.
    pub(crate) content: Rect,
    /// Whether the box is as wide as what it is offered.
    pub(crate) fills_width: bool,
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
            fills_width: false,
        };
        self.pass.measure_alone(node, offer, reach)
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
        self.pass.tree.node_mut(node).left_out = false;
        self.pass.place(node, rect, reach);
    }

    /// Keeps child `index` with its state, but neither shows it nor lets it take input until it
    /// is placed again.
    pub(crate) fn leave_out(&mut self, index: usize) {
        self.pass.tree.node_mut(self.nodes[index].0).left_out = true;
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
            children: self.children.clone(),
        };
        Built::spec(kind, self.look.clone(), self.interaction.clone())
    }
}
