/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

//! Popovers and dialogs: content shown over the window, in windows of the system's own, which
//! may reach outside it.

use std::rc::Rc;

use lorius_gfx::{Color, Point, Rect, Size};

use crate::core::component::{EventCx, ViewCx};
use crate::core::element::{Built, Common, Element, EventHandler, Kind, Widget};
use crate::core::focus::NodeHandle;
use crate::core::geometry::{Insets, SafeArea};
use crate::core::layout::{Offer, Pass};
use crate::core::safe_area::Reach;
use crate::core::tree::{NodeKind, Tree};

/// Between a popover and its anchor.
const GAP: f32 = 4.0;

/// Where a popover goes beside its anchor. It moves to the other side, or along, to stay on the
/// screen.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Placement {
    #[default]
    Below,
    Above,
}

#[derive(Clone, PartialEq)]
pub(crate) enum Anchor {
    Node(NodeHandle),
    Point(Point),
}

pub(crate) struct PopoverSpec {
    pub(crate) form: Form,
    pub(crate) on_dismiss: Option<EventHandler>,
    pub(crate) content: Element,
}

#[derive(Clone, PartialEq)]
pub(crate) enum Form {
    Popover {
        anchor: Anchor,
        placement: Placement,
    },
    Dialog {
        title: String,
        closable: bool,
        scrim: Option<Color>,
    },
}

/// Holds its content as its only child, in the window's coordinates.
pub(crate) struct PopoverNode {
    pub(crate) form: Form,
    pub(crate) on_dismiss: Option<EventHandler>,
    /// How far the user moved a dialog from where layout puts it.
    pub(crate) moved: Point,
}

pub struct Popover {
    common: Common,
    spec: PopoverSpec,
}

/// `content` beside the element `anchor` names, for as long as a view places it. It takes no
/// room where it is placed.
///
/// The focus moves into it when it appears, and back to the anchor when it is gone. Tab stays
/// inside it, and keys pressed in it reach only it. A press outside it or Escape asks
/// [`on_dismiss`](Popover::on_dismiss) to take it away.
pub fn popover(anchor: &NodeHandle, placement: Placement, content: Element) -> Box<Popover> {
    Box::new(Popover {
        common: Common::default(),
        spec: PopoverSpec {
            form: Form::Popover {
                anchor: Anchor::Node(anchor.clone()),
                placement,
            },
            on_dismiss: None,
            content,
        },
    })
}

/// A [`popover`] with its top left at `point` of the window, as for a menu at a secondary click.
/// Where the screen has no room it goes left of the point or up.
pub fn popover_at(point: Point, content: Element) -> Box<Popover> {
    Box::new(Popover {
        common: Common::default(),
        spec: PopoverSpec {
            form: Form::Popover {
                anchor: Anchor::Point(point),
                placement: Placement::Below,
            },
            on_dismiss: None,
            content,
        },
    })
}

impl Popover {
    pub fn on_dismiss(mut self: Box<Self>, handler: impl Fn(&mut EventCx) + 'static) -> Box<Self> {
        self.spec.on_dismiss = Some(Rc::new(handler));
        self
    }
}

impl Widget for Popover {
    fn common_mut(&mut self) -> &mut Common {
        &mut self.common
    }

    fn build(self: Box<Self>, _: &mut ViewCx) -> Built {
        Built::node(Kind::Popover(self.spec))
    }
}

pub struct Dialog {
    common: Common,
    title: String,
    closable: bool,
    scrim: Option<Color>,
    on_dismiss: Option<EventHandler>,
    content: Element,
}

/// `content` in a window of its own over the middle of the window, for as long as a view places
/// it. What is under it takes neither the pointer nor the keyboard.
///
/// The focus moves to its first text field, or to the dialog itself, where Enter sends
/// [`Confirm`](crate::Confirm). Escape asks [`on_dismiss`](Dialog::on_dismiss) to take it away.
pub fn dialog(title: impl Into<String>, content: Element) -> Box<Dialog> {
    Box::new(Dialog {
        common: Common::default(),
        title: title.into(),
        closable: false,
        scrim: None,
        on_dismiss: None,
        content,
    })
}

impl Dialog {
    pub fn on_dismiss(mut self: Box<Self>, handler: impl Fn(&mut EventCx) + 'static) -> Box<Self> {
        self.on_dismiss = Some(Rc::new(handler));
        self
    }

    /// Shows the system's close button over the top of the content, which counts to the
    /// dialog's safe area; see [`title_bar`](crate::title_bar). It does what Escape does.
    pub fn closable(mut self: Box<Self>) -> Box<Self> {
        self.closable = true;
        self
    }

    /// Covers the window under the dialog with `color`.
    pub fn scrim(mut self: Box<Self>, color: Color) -> Box<Self> {
        self.scrim = Some(color);
        self
    }
}

impl Widget for Dialog {
    fn common_mut(&mut self) -> &mut Common {
        &mut self.common
    }

    fn build(self: Box<Self>, _: &mut ViewCx) -> Built {
        Built::node(Kind::Popover(PopoverSpec {
            form: Form::Dialog {
                title: self.title,
                closable: self.closable,
                scrim: self.scrim,
            },
            on_dismiss: self.on_dismiss,
            content: self.content,
        }))
    }
}

impl Tree {
    /// The popovers and dialogs shown, bottom to top: each after the one it was placed in.
    pub(crate) fn popovers(&self) -> Vec<usize> {
        fn visit(tree: &Tree, index: usize, out: &mut Vec<usize>) {
            let node = tree.node(index);
            if let NodeKind::Popover(_) = node.kind {
                out.push(index);
            }
            for &child in node.children.iter().chain(&node.attached) {
                visit(tree, child, out);
            }
        }
        let mut out = Vec::new();
        if let Some(root) = self.root {
            visit(self, root, &mut out);
        }
        out
    }

    pub(crate) fn is_popover(&self, index: usize) -> bool {
        matches!(self.node(index).kind, NodeKind::Popover(_))
    }

    pub(crate) fn is_dialog(&self, index: usize) -> bool {
        matches!(
            &self.node(index).kind,
            NodeKind::Popover(PopoverNode {
                form: Form::Dialog { .. },
                ..
            })
        )
    }

    /// The topmost dialog: what lies under it takes no input.
    pub(crate) fn modal(&self) -> Option<usize> {
        self.popovers().into_iter().rfind(|&p| self.is_dialog(p))
    }

    /// The color the topmost dialog covers the window with.
    pub(crate) fn scrim(&self) -> Option<Color> {
        match &self.node(self.modal()?).kind {
            NodeKind::Popover(PopoverNode {
                form: Form::Dialog { scrim, .. },
                ..
            }) => *scrim,
            _ => None,
        }
    }

    /// The popovers that take input: from the topmost dialog up, or all without one.
    pub(crate) fn active_popovers(&self) -> Vec<usize> {
        let mut popovers = self.popovers();
        if let Some(at) = popovers.iter().rposition(|&p| self.is_dialog(p)) {
            popovers.drain(..at);
        }
        popovers
    }

    /// Asks popover `index` to go away. Returns false when a handler asked to close the window.
    pub(crate) fn dismiss(&mut self, index: usize) -> bool {
        let mut cx = EventCx::default();
        if let NodeKind::Popover(PopoverNode {
            on_dismiss: Some(handler),
            ..
        }) = &self.node(index).kind
        {
            Rc::clone(handler)(&mut cx);
        }
        !cx.close
    }

    /// Asks the topmost popover to go away, for a press outside it or the window losing the
    /// keyboard; a dialog stays.
    pub(crate) fn dismiss_topmost(&mut self) -> bool {
        match self.popovers().last() {
            Some(&top) if !self.is_dialog(top) => self.dismiss(top),
            _ => true,
        }
    }

    /// Moves dialog `index` as the user dragged it.
    pub(crate) fn move_dialog(&mut self, index: usize, by: Point) {
        if let NodeKind::Popover(node) = &mut self.node_mut(index).kind {
            node.moved.x += by.x;
            node.moved.y += by.y;
            self.layout_dirty = true;
        }
    }
}

impl Pass<'_> {
    pub(crate) fn place_popover(&mut self, index: usize, window: Size) {
        let NodeKind::Popover(node) = &self.tree.node(index).kind else {
            return;
        };
        let (form, moved) = (node.form.clone(), node.moved);
        let Some(&content) = self.tree.node(index).children.first() else {
            return;
        };
        let (frame, reach) = match form {
            Form::Dialog { closable, .. } => {
                let mut reach = Reach::default();
                if closable {
                    let (height, controls) = self.tree.dialog_title_bar;
                    reach.controls = controls;
                    reach.area = SafeArea {
                        hidden: Insets {
                            top: height,
                            ..Insets::ZERO
                        },
                        ..SafeArea::default()
                    };
                }
                let size = self.measure(content, Offer::within(window), reach);
                let x = ((window.width - size.width) / 2.0).round() + moved.x;
                let y = ((window.height - size.height) / 2.0).round() + moved.y;
                (Rect::new(x, y, size.width, size.height), reach)
            }
            Form::Popover { anchor, placement } => {
                let area =
                    self.tree
                        .screen
                        .unwrap_or(Rect::new(0.0, 0.0, window.width, window.height));
                let size = self.measure(content, Offer::within(area.size()), Reach::default());
                let frame = match anchor {
                    Anchor::Node(handle) => {
                        let anchor = handle.index().filter(|&a| self.tree.is_live(a));
                        let anchor = anchor.map(|a| self.tree.node(a).frame);
                        beside(anchor.unwrap_or_default(), placement, GAP, size, area)
                    }
                    Anchor::Point(at) => {
                        let mut anchor = Rect::new(at.x, at.y, 0.0, 0.0);
                        if at.x + size.width > area.x + area.width {
                            anchor.x -= size.width;
                        }
                        beside(anchor, placement, 0.0, size, area)
                    }
                };
                (frame, Reach::default())
            }
        };
        self.tree.node_mut(index).frame = frame;
        self.place(content, frame, reach);
    }
}

/// On the side asked for if `size` fits there, else on the other if it fits there, and moved
/// along to stay in `area`.
fn beside(anchor: Rect, placement: Placement, gap: f32, size: Size, area: Rect) -> Rect {
    let (right, bottom) = (area.x + area.width, area.y + area.height);
    let below = anchor.y + anchor.height + gap;
    let above = anchor.y - gap - size.height;
    let fits_below = below + size.height <= bottom;
    let fits_above = above >= area.y;
    let y = match placement {
        Placement::Below if fits_below || !fits_above => below,
        Placement::Above if !fits_above && fits_below => below,
        _ => above,
    };
    Rect::new(
        anchor.x.min(right - size.width).max(area.x),
        y.min(bottom - size.height).max(area.y),
        size.width,
        size.height,
    )
}
