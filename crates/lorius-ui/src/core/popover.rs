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
use crate::core::flyout::How;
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
    Right,
    Left,
}

#[derive(Clone, PartialEq)]
pub(crate) enum Anchor {
    Node(NodeHandle),
    /// The node that opened it.
    Holder,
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
        fit_width: bool,
    },
    Dialog {
        title: String,
        closable: bool,
        scrim: Option<Color>,
    },
}

/// Holds its content as its only child, in the window's coordinates.
pub(crate) struct PopoverNode {
    /// Higher than those of the ones made before it.
    pub(crate) serial: u64,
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
    Popover::new(Anchor::Node(anchor.clone()), placement, content)
}

/// A [`popover`] with its top left at `point` of the window, as for a menu at a secondary click.
/// Where the screen has no room it goes left of the point or up.
pub fn popover_at(point: Point, content: Element) -> Box<Popover> {
    Popover::new(Anchor::Point(point), Placement::Below, content)
}

impl Popover {
    pub(crate) fn new(anchor: Anchor, placement: Placement, content: Element) -> Box<Self> {
        Box::new(Self {
            common: Common::default(),
            spec: PopoverSpec {
                form: Form::Popover {
                    anchor,
                    placement,
                    fit_width: false,
                },
                on_dismiss: None,
                content,
            },
        })
    }

    /// Makes it at least as wide as its anchor.
    pub fn fit_width(mut self: Box<Self>) -> Box<Self> {
        if let Form::Popover { fit_width, .. } = &mut self.spec.form {
            *fit_width = true;
        }
        self
    }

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
/// it, or shown by a handler with [`show_dialog`](EventCx::show_dialog). What is under it takes
/// neither the pointer nor the keyboard.
///
/// The focus moves to its first text field, or to the dialog itself. Wherever it is in there,
/// Enter sends [`Confirm`](crate::Confirm), which presses what
/// [`confirms`](crate::InteractExt::confirms); Space presses what has the focus. Escape asks
/// [`on_dismiss`](Dialog::on_dismiss) to take it away. It is as large as its content, unless
/// `width`, `min_width` or `max_width` is set on it.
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
    /// The popovers and dialogs shown, bottom to top: each after the one it was placed in, and
    /// those handlers showed after the others, in the order they were.
    pub(crate) fn popovers(&self) -> Vec<usize> {
        fn visit(tree: &Tree, index: usize, out: &mut Vec<usize>, later: &mut Vec<usize>) {
            let node = tree.node(index);
            if let NodeKind::Popover(_) = node.kind {
                out.push(index);
            }
            for &child in node.children.iter().chain(&node.attached) {
                visit(tree, child, out, later);
            }
            if let Some(shown) = node.shown {
                visit(tree, shown.popover, out, later);
            }
            later.extend(node.dialogs.iter().map(|dialog| dialog.popover));
        }
        let mut out = Vec::new();
        let mut later = Vec::new();
        let mut next = self.root;
        while let Some(index) = next {
            visit(self, index, &mut out, &mut later);
            let first = (0..later.len()).min_by_key(|&at| self.serial(later[at]));
            next = first.map(|at| later.swap_remove(at));
        }
        out
    }

    /// Tells popover `index` from others that had or will have its index.
    pub(crate) fn serial(&self, index: usize) -> u64 {
        match &self.node(index).kind {
            NodeKind::Popover(popover) => popover.serial,
            _ => 0,
        }
    }

    /// [`popovers`](Self::popovers) without hints, which take no input.
    pub(crate) fn takers(&self) -> Vec<usize> {
        let mut popovers = self.popovers();
        popovers.retain(|&p| !self.is_hint(p));
        popovers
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
        let mut popovers = self.takers();
        if let Some(at) = popovers.iter().rposition(|&p| self.is_dialog(p)) {
            popovers.drain(..at);
        }
        popovers
    }

    /// The topmost popover, if it is not a dialog and `point` is neither on it nor on the menus
    /// it came out of.
    pub(crate) fn popover_away_from(&self, point: Point) -> Option<usize> {
        let top = *self.takers().last()?;
        let root = self.pointer_root(point);
        let on_it = root.is_some_and(|root| self.menus_from(top).contains(&root));
        (!self.is_dialog(top) && !on_it).then_some(top)
    }

    /// Asks popover `index` to go away. Returns false when a handler asked to close the window.
    pub(crate) fn dismiss(&mut self, index: usize) -> bool {
        if self.how(index).is_some()
            && let Some(opener) = self.node(index).parent
        {
            self.close_flyout(opener);
            return true;
        }
        let NodeKind::Popover(node) = &self.node(index).kind else {
            return true;
        };
        let mut cx = EventCx {
            from: Some(index),
            ..EventCx::default()
        };
        let own = self.is_from_handler(index);
        match node.on_dismiss.clone() {
            Some(handler) => handler(&mut cx),
            None => cx.close_popover = own,
        }
        // One that a view placed would be asked again.
        cx.close_popover &= own;
        self.follow(&mut cx);
        !cx.close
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
                let layout = &self.tree.node(index).layout;
                let (own, least) = (layout.width, layout.min_width.unwrap_or(0.0));
                let most = own.or(layout.max_width).unwrap_or(f32::INFINITY);
                let room = Size {
                    width: most.min(window.width),
                    ..window
                };
                let mut size = self.measure(content, Offer::within(room), reach);
                size.width = own.unwrap_or(size.width.max(least)).min(window.width);
                let x = ((window.width - size.width) / 2.0).round() + moved.x;
                let y = ((window.height - size.height) / 2.0).round() + moved.y;
                (Rect::new(x, y, size.width, size.height), reach)
            }
            Form::Popover {
                anchor,
                placement,
                fit_width,
            } => {
                let area =
                    self.tree
                        .screen
                        .unwrap_or(Rect::new(0.0, 0.0, window.width, window.height));
                let mut size = self.measure(content, Offer::within(area.size()), Reach::default());
                let how = self.tree.how(index);
                let holder = self.tree.node(index).parent;
                let frame = match anchor {
                    Anchor::Node(_) | Anchor::Holder => {
                        let anchor = match &anchor {
                            Anchor::Node(handle) => handle.index(),
                            _ => holder,
                        };
                        let anchor = anchor.filter(|&a| self.tree.is_live(a));
                        let mut anchor = anchor
                            .map_or_else(Rect::default, |anchor| self.tree.node(anchor).frame);
                        if fit_width {
                            size.width = size.width.max(anchor.width).min(area.width);
                        }
                        match how {
                            Some(How::Hint) => anchor.x += (anchor.width - size.width) / 2.0,
                            // So that the first item is level with the one it goes with.
                            Some(How::Submenu) => anchor.y -= GAP,
                            _ => {}
                        }
                        beside(anchor, placement, GAP, size, area)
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
    let after = |start: f32, length: f32| start + length + gap;
    let side = |after: f32, before: f32, length: f32, start: f32, end: f32, wants_after: bool| {
        let (fits_after, fits_before) = (after + length <= end, before >= start);
        let goes_after = if wants_after {
            fits_after || !fits_before
        } else {
            fits_after && !fits_before
        };
        if goes_after { after } else { before }
    };
    let (mut x, mut y) = (anchor.x, anchor.y);
    match placement {
        Placement::Below | Placement::Above => {
            let below = after(anchor.y, anchor.height);
            let above = anchor.y - gap - size.height;
            let wants_below = placement == Placement::Below;
            y = side(below, above, size.height, area.y, bottom, wants_below);
        }
        Placement::Right | Placement::Left => {
            let on_right = after(anchor.x, anchor.width);
            let on_left = anchor.x - gap - size.width;
            let wants_right = placement == Placement::Right;
            x = side(on_right, on_left, size.width, area.x, right, wants_right);
        }
    }
    Rect::new(
        x.min(right - size.width).max(area.x),
        y.min(bottom - size.height).max(area.y),
        size.width,
        size.height,
    )
}
