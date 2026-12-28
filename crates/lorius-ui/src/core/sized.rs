/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

//! Boxes whose content is made in layout, once the size it is made for is known.

use std::cell::OnceCell;
use std::rc::Rc;

use lorius_gfx::{Rect, Size};

use crate::core::component::ViewCx;
use crate::core::element::{
    Built, Common, Element, Interaction, IntoElement, Kind, Widget, impl_widget,
};
use crate::core::geometry::Insets;
use crate::core::layout::{Offer, Pass};
use crate::core::safe_area::Reach;
use crate::core::state::ComponentId;
use crate::core::style::{Layout, Look};
use crate::core::tree::{NodeKind, Tree};

/// What of its size the content of a [`sized`] box is made for. That is up to what is around the
/// box; the rest is as the content wants.
#[derive(Clone, Copy)]
pub struct SizedBy<T> {
    side: Side,
    given: fn(Size) -> T,
}

impl SizedBy<Size> {
    pub const SIZE: Self = Self {
        side: Side::Both,
        given: |size| size,
    };
}

impl SizedBy<f32> {
    /// The box is as high as its content.
    pub const WIDTH: Self = Self {
        side: Side::Width,
        given: |size| size.width,
    };

    /// The box is as wide as its content. Widths are found before heights, so what is around it
    /// leaves room for that only where its height is known without them: with a height set, or
    /// filling something that has one, such as what scrolls across.
    pub const HEIGHT: Self = Self {
        side: Side::Height,
        given: |size| size.height,
    };
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Side {
    Both,
    Width,
    Height,
}

impl Side {
    /// `size` with nothing for what it is not about.
    fn of(self, size: Size) -> Size {
        match self {
            Self::Both => size,
            Self::Width => Size {
                height: 0.0,
                ..size
            },
            Self::Height => Size { width: 0.0, ..size },
        }
    }

    fn is_nothing(self, size: Size) -> bool {
        (self != Self::Height && size.width <= 0.0) || (self != Self::Width && size.height <= 0.0)
    }
}

type SizedView = Rc<dyn Fn(Size, &mut ViewCx) -> Element>;

#[derive(Clone)]
pub(crate) struct SizedSpec {
    side: Side,
    view: SizedView,
}

#[derive(Clone)]
pub struct SizedElement {
    common: Common,
    look: Look,
    interaction: Interaction,
    spec: SizedSpec,
}

impl_widget!(SizedElement);

/// A box filled by what `view` makes for the room in it, which it is given without the padding.
/// `view` runs in layout, when that room is another than before and with each view that places
/// the box, but not while there is no room. What it reads runs the view that places the box again.
///
/// The box has no size of its own on the sides that `by` names: set it, or have it grow or
/// stretch. While `view` returns the same kinds of elements, they keep their state.
pub fn sized<T: 'static, E: IntoElement>(
    by: SizedBy<T>,
    view: impl Fn(T, &mut ViewCx) -> E + 'static,
) -> Rc<SizedElement> {
    let SizedBy { side, given } = by;
    let view = move |size: Size, cx: &mut ViewCx| view(given(size), cx).into_element();
    Rc::new(SizedElement {
        common: Common::default(),
        look: Look::default(),
        interaction: Interaction::default(),
        spec: SizedSpec {
            side,
            view: Rc::new(view),
        },
    })
}

impl Widget for SizedElement {
    fn common(&self) -> &Common {
        &self.common
    }

    fn common_mut(&mut self) -> &mut Common {
        &mut self.common
    }

    fn build(&self, _: &mut ViewCx) -> Built {
        let kind = Kind::Sized(self.spec.clone());
        Built::spec(kind, self.look.clone(), self.interaction.clone())
    }
}

/// Holds what its view made last as its only child, if it has run.
pub(crate) struct SizedNode {
    pub(crate) side: Side,
    view: SizedView,
    /// The component whose view placed it.
    owner: ComponentId,
    /// What its content was made for.
    made_for: Option<Size>,
    /// A new view placed it, so its content is to be made again.
    stale: bool,
    /// The layout that last found it stale.
    renewed: u64,
}

impl SizedNode {
    pub(crate) fn new(spec: SizedSpec, owner: ComponentId) -> Self {
        Self {
            side: spec.side,
            view: spec.view,
            owner,
            made_for: None,
            stale: true,
            renewed: 0,
        }
    }

    fn is_for(&self, room: Size) -> bool {
        let is_near = |a: f32, b: f32| (a - b).abs() < 0.01;
        let made_for = self.made_for.filter(|_| !self.stale);
        made_for.is_some_and(|made_for| {
            is_near(made_for.width, room.width) && is_near(made_for.height, room.height)
        })
    }
}

impl Tree {
    fn sized_mut(&mut self, index: usize) -> &mut SizedNode {
        match &mut self.node_mut(index).kind {
            NodeKind::Sized(sized) => sized,
            _ => unreachable!("sized node"),
        }
    }

    /// Has node `index` and all in it be measured anew in this layout.
    fn forget_measured(&mut self, index: usize) {
        let mut left = vec![index];
        while let Some(index) = left.pop() {
            let node = self.node_mut(index);
            node.measured = Default::default();
            left.extend(&node.children);
        }
    }
}

impl Pass<'_> {
    /// The content of node `index`, made for `room`; `None` where there is no room for any.
    fn content_for(&mut self, index: usize, room: Size) -> Option<usize> {
        let layout = self.tree.layouts;
        let sized = self.tree.sized_mut(index);
        if sized.side.is_nothing(room) {
            return None;
        }
        let room = sized.side.of(room);
        if sized.is_for(room) {
            return self.tree.node(index).children.first().copied();
        }
        sized.made_for = Some(room);
        if std::mem::take(&mut sized.stale) {
            sized.renewed = layout;
        }
        let resized = sized.renewed != layout;
        let (view, owner) = (Rc::clone(&sized.view), sized.owner);
        let uses = OnceCell::new();
        let element = view(
            room,
            &mut ViewCx {
                tree: self.tree,
                id: owner,
                uses: &uses,
            },
        );
        let node = self.tree.node_mut(index);
        let text_style = node.text_style;
        let before = std::mem::take(&mut node.children).first().copied();
        let around = std::mem::replace(&mut self.tree.at_once, resized);
        let child = self
            .tree
            .reconcile(element, before, text_style, owner, uses);
        self.tree.at_once = around;
        let key = self.tree.node(child).key;
        self.tree.node_mut(child).parent = Some(index);
        self.tree.come_back(index, child, key);
        self.tree.node_mut(index).children = vec![child];
        self.tree.forget_measured(child);
        Some(child)
    }

    /// The room for the content of node `index`, where `room` is offered.
    pub(crate) fn measure_sized(
        &mut self,
        index: usize,
        room: Offer,
        layout: &Layout,
        padding: Insets,
        inner: Reach,
    ) -> Size {
        let least = |side: Option<f32>, padding: f32| side.map_or(0.0, |side| side - padding);
        match self.tree.sized_mut(index).side {
            Side::Both => Size::default(),
            Side::Width => {
                let Some(width) = room.width.filter(|_| room.fills_width) else {
                    self.leave_open();
                    return Size::default();
                };
                let width = width.max(least(layout.min_width, padding.horizontal()));
                let settled = Size { width, height: 0.0 };
                let content = self.content_for(index, settled);
                let offer = Offer {
                    width: Some(width),
                    ..room
                };
                Size {
                    width,
                    height: content.map_or(0.0, |child| self.measure(child, offer, inner).height),
                }
            }
            Side::Height => {
                let Some(height) = room.height.filter(|_| room.fills_height) else {
                    return Size::default();
                };
                let height = height.max(least(layout.min_height, padding.vertical()));
                let settled = Size { width: 0.0, height };
                let content = self.content_for(index, settled);
                let offer = Offer {
                    height: Some(height),
                    ..room
                };
                Size {
                    width: content
                        .map_or(0.0, |child| self.measure_alone(child, offer, inner).width),
                    height,
                }
            }
        }
    }

    pub(crate) fn place_sized(&mut self, index: usize, content: Rect, inner: Reach) {
        let made = self.content_for(index, content.size());
        if let Some(&child) = self.tree.node(index).children.first() {
            self.tree.node_mut(child).left_out = made.is_none();
        }
        if let Some(child) = made {
            self.place(child, content, inner);
        }
    }

    /// The content of node `index`, whose room is `content`, if that has a first line of text.
    pub(crate) fn sized_content(&mut self, index: usize, content: Rect) -> Option<usize> {
        match self.tree.sized_mut(index).side {
            Side::Width => self.content_for(index, content.size()),
            _ => None,
        }
    }
}
