/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

//! Children over one another.

use std::rc::Rc;

use lorius_gfx::{Rect, Size};

use crate::core::arrange::{Arrange, Children};
use crate::core::component::ViewCx;
use crate::core::element::{
    Built, Common, Element, Interaction, IntoElement, Kind, Widget, impl_widget,
};
use crate::core::geometry::Sides;
use crate::core::layout::aligned;
use crate::core::style::{Align, Look};

#[derive(Clone)]
pub struct Stack {
    common: Common,
    look: Look,
    interaction: Interaction,
    children: Vec<Element>,
}

impl_widget!(Stack);

/// Children over one another, the last in front, in a box as large as the largest of them. Each
/// fills the box unless [`align`](crate::ElementExt::align) says otherwise.
pub fn stack<const N: usize>(children: [Element; N]) -> Rc<Stack> {
    Rc::new(Stack {
        common: Common::default(),
        look: Look::default(),
        interaction: Interaction::default(),
        children: children.into(),
    })
}

impl Stack {
    /// Adds children in front of those there are. Give each a [`key`](crate::ElementExt::key)
    /// where they come and go.
    pub fn children<E: IntoElement>(
        mut self: Rc<Self>,
        children: impl IntoIterator<Item = E>,
    ) -> Rc<Self> {
        let children = children.into_iter().map(IntoElement::into_element);
        Rc::make_mut(&mut self).children.extend(children);
        self
    }
}

impl Widget for Stack {
    fn common(&self) -> &Common {
        &self.common
    }

    fn common_mut(&mut self) -> &mut Common {
        &mut self.common
    }

    fn build(&self, _: &mut ViewCx) -> Built {
        let kind = Kind::Arranged {
            arrange: Rc::new(Layers),
            tracks: Some(Rc::default()),
            children: self.children.clone(),
        };
        Built::spec(kind, self.look.clone(), self.interaction.clone())
    }
}

struct Layers;

/// Where child `at` goes. Its reach becomes as that says.
fn settle(at: usize, children: &mut Children) -> (Align, Align) {
    let (own, given) = (children.layout(at), children.box_layout());
    let of = |own: Option<Align>, given| match own.or(given).unwrap_or_default() {
        Align::Baseline => Align::Start,
        align => align,
    };
    let align = (
        of(own.align_self_x, given.align_x),
        of(own.align_self_y, given.align_y),
    );
    children.reach_as_aligned(at, align, Sides::ALL);
    align
}

impl Arrange for Layers {
    fn measure(&self, width: Option<f32>, height: Option<f32>, children: &mut Children) -> Size {
        let mut largest = Size::default();
        for at in 0..children.len() {
            let size = if settle(at, children).0 == Align::Stretch {
                children.measure_filling(at, width, height)
            } else {
                children.measure(at, width, height)
            };
            largest.width = largest.width.max(size.width);
            largest.height = largest.height.max(size.height);
        }
        largest
    }

    fn place(&self, size: Size, children: &mut Children) {
        for at in 0..children.len() {
            let align = settle(at, children);
            let Size { width, height } = children.size_in(at, size.width, Some(size.height), align);
            let x = aligned(align.0, size.width, width);
            let y = aligned(align.1, size.height, height);
            children.place(at, Rect::new(x, y, width, height));
        }
    }
}
