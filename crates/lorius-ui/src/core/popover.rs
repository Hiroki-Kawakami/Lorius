/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

//! Popovers, and dialogs as far as they are such: content shown over the window, in windows of
//! the system's own, which may reach outside it.

use std::rc::Rc;

use lorius_gfx::{Color, Point, Rect, Size};

use crate::core::component::{EventCx, ViewCx};
use crate::core::element::{Built, Common, Element, EventHandler, Kind, Widget};
use crate::core::events::CloseRequest;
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

#[derive(Clone)]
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
        /// `None` for an alert.
        title: Option<String>,
        /// What lies under it takes no input.
        modal: bool,
        scrim: Option<Color>,
    },
}

/// Holds its content as its only child, in the window's coordinates.
pub(crate) struct PopoverNode {
    /// Higher than those of the ones made before it.
    pub(crate) serial: u64,
    /// Of a dialog, higher than those of the ones it is over.
    pub(crate) order: u64,
    pub(crate) form: Form,
    pub(crate) on_dismiss: Option<EventHandler>,
    /// Of a dialog, whether it has kept clear of the others.
    pub(crate) placed: bool,
    /// How far a dialog is from the middle of the window.
    pub(crate) moved: Point,
}

#[derive(Clone)]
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
pub fn popover(anchor: &NodeHandle, placement: Placement, content: Element) -> Rc<Popover> {
    Popover::new(Anchor::Node(anchor.clone()), placement, content)
}

/// A [`popover`] with its top left at `point` of the window, as for a menu at a secondary click.
/// Where the screen has no room it goes left of the point or up.
pub fn popover_at(point: Point, content: Element) -> Rc<Popover> {
    Popover::new(Anchor::Point(point), Placement::Below, content)
}

impl Popover {
    pub(crate) fn new(anchor: Anchor, placement: Placement, content: Element) -> Rc<Self> {
        Rc::new(Self {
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
    pub fn fit_width(mut self: Rc<Self>) -> Rc<Self> {
        if let Form::Popover { fit_width, .. } = &mut Rc::make_mut(&mut self).spec.form {
            *fit_width = true;
        }
        self
    }

    pub fn on_dismiss(mut self: Rc<Self>, handler: impl Fn(&mut EventCx) + 'static) -> Rc<Self> {
        Rc::make_mut(&mut self).spec.on_dismiss = Some(Rc::new(handler));
        self
    }
}

impl Widget for Popover {
    fn common(&self) -> &Common {
        &self.common
    }

    fn common_mut(&mut self) -> &mut Common {
        &mut self.common
    }

    fn build(&self, _: &mut ViewCx) -> Built {
        Built::node(Kind::Popover(self.spec.clone()))
    }
}

impl Tree {
    /// The popovers and dialogs shown, bottom to top. Popovers are over all dialogs but one that
    /// blocks what is under it, each after the one it was placed in.
    pub(crate) fn popovers(&self) -> Vec<usize> {
        fn visit(tree: &Tree, index: usize, popovers: &mut Vec<usize>, dialogs: &mut Vec<usize>) {
            let node = tree.node(index);
            if tree.is_popover(index) && !tree.is_dialog(index) {
                popovers.push(index);
            }
            for &child in node.children.iter().chain(&node.attached) {
                if tree.node(child).left_out {
                    visit(tree, child, &mut Vec::new(), dialogs);
                } else {
                    visit(tree, child, popovers, dialogs);
                }
            }
            if let Some(shown) = node.shown {
                visit(tree, shown.popover, popovers, dialogs);
            }
            dialogs.extend(node.dialogs.iter().map(|dialog| dialog.popover));
        }
        let mut out = Vec::new();
        let mut popovers = Vec::new();
        let mut dialogs = Vec::new();
        let mut next = self.root;
        while let Some(index) = next {
            if self.is_dialog(index) {
                if self.blocks(index) {
                    out.append(&mut popovers);
                }
                out.push(index);
            }
            visit(self, index, &mut popovers, &mut dialogs);
            let first = (0..dialogs.len()).min_by_key(|&at| self.order(dialogs[at]));
            next = first.map(|at| dialogs.swap_remove(at));
        }
        out.append(&mut popovers);
        out
    }

    fn order(&self, index: usize) -> u64 {
        match &self.node(index).kind {
            NodeKind::Popover(popover) => popover.order,
            _ => 0,
        }
    }

    /// Puts dialog `index` over the others that the user can turn to.
    pub(crate) fn raise(&mut self, index: usize) {
        self.next_popover += 1;
        let order = self.next_popover;
        if let NodeKind::Popover(popover) = &mut self.node_mut(index).kind {
            popover.order = order;
        }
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

    /// Puts dialog `index` over the others that the same dialog blocks. Returns it with all that
    /// is over it then, bottom to top.
    pub(crate) fn raise_blocked(&mut self, index: usize) -> Vec<usize> {
        let mut dialogs = self.popovers();
        dialogs.retain(|&p| self.is_dialog(p));
        let at = dialogs.iter().position(|&p| p == index);
        let mut over = dialogs.split_off(at.map_or(dialogs.len(), |at| at + 1));
        let blocker = over.iter().position(|&p| self.blocks(p));
        let mut raised = vec![index];
        raised.extend(over.drain(blocker.unwrap_or(over.len())..));
        for &dialog in &raised {
            self.raise(dialog);
        }
        raised
    }

    /// Whether what lies under popover `index` takes no input.
    fn blocks(&self, index: usize) -> bool {
        matches!(
            &self.node(index).kind,
            NodeKind::Popover(PopoverNode {
                form: Form::Dialog { modal: true, .. },
                ..
            })
        )
    }

    pub(crate) fn is_alert(&self, index: usize) -> bool {
        matches!(
            &self.node(index).kind,
            NodeKind::Popover(PopoverNode {
                form: Form::Dialog { title: None, .. },
                ..
            })
        )
    }

    /// The innermost dialog around node `index`, or itself.
    pub(crate) fn dialog_around(&self, index: usize) -> Option<usize> {
        let path = self.path_to(index);
        path.into_iter().rfind(|&i| self.is_dialog(i))
    }

    /// The topmost dialog that what lies under takes no input.
    pub(crate) fn modal(&self) -> Option<usize> {
        self.popovers().into_iter().rfind(|&p| self.blocks(p))
    }

    /// The popovers that take input: from the topmost dialog that blocks the rest up, or all
    /// without one.
    pub(crate) fn active_popovers(&self) -> Vec<usize> {
        let mut popovers = self.takers();
        if let Some(at) = popovers.iter().rposition(|&p| self.blocks(p)) {
            popovers.drain(..at);
        }
        popovers
    }

    /// The topmost popover that is not a dialog, or else [`modal`](Self::modal).
    pub(crate) fn top(&self) -> Option<usize> {
        let top = self.takers().last().copied();
        top.filter(|&top| !self.is_dialog(top))
            .or_else(|| self.modal())
    }

    /// The dialog that has the keyboard, unless the window itself does.
    pub(crate) fn key_dialog(&self) -> Option<usize> {
        let active =
            |dialog: &usize| self.is_live(*dialog) && self.active_popovers().contains(dialog);
        self.keyed.filter(active).or_else(|| self.modal())
    }

    /// Takes that the user moved the keyboard to `dialog`, or without one to the window itself:
    /// the focus goes to where it last was there.
    pub(crate) fn take_key(&mut self, dialog: Option<usize>) {
        let kept = self.kept_focus.get(&dialog).copied();
        if let Some(dialog) = dialog {
            self.raise(dialog);
        }
        self.keyed = dialog;
        self.return_focus(kept.or(dialog));
    }

    /// The topmost popover, if it is not a dialog and `point` is neither on it nor on the menus
    /// it came out of.
    pub(crate) fn popover_away_from(&self, point: Point) -> Option<usize> {
        let top = self.top()?;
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
        if self.is_dialog(index) {
            if self.may_close(CloseRequest::Dialog, Some(index)) && self.is_live(index) {
                self.close_dialog(index);
            }
            return true;
        }
        let NodeKind::Popover(node) = &self.node(index).kind else {
            return true;
        };
        let on_dismiss = node.on_dismiss.clone();
        let mut cx = self.event_cx(Some(index));
        if let Some(handler) = on_dismiss {
            handler(&mut cx);
        }
        // It would be asked again.
        cx.closes = false;
        self.follow(&mut cx);
        !cx.close_window
    }

    /// How far a dialog of `size` that has yet to show is to be from the middle of `window`, to
    /// leave the title bars of those already there in sight.
    fn step_aside(&self, window: Size, size: Size) -> Point {
        let step = self.dialog_title_bar.0;
        let whole = Rect::new(0.0, 0.0, window.width, window.height);
        let area = self.screen.unwrap_or(whole);
        let mut there: Vec<Point> = Vec::new();
        for index in self.popovers() {
            if let NodeKind::Popover(node) = &self.node(index).kind
                && node.placed
                && !self.is_alert(index)
            {
                there.push(node.moved);
            }
        }
        let mut by = Point::default();
        while there
            .iter()
            .any(|at| (at.x - by.x).abs() < 1.0 && (at.y - by.y).abs() < 1.0)
        {
            by.x += step;
            by.y += step;
            let right = (window.width + size.width) / 2.0 + by.x;
            let bottom = (window.height + size.height) / 2.0 + by.y;
            if step <= 0.0 || right > area.x + area.width || bottom > area.y + area.height {
                return Point::default();
            }
        }
        by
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
        let (form, placed, mut moved) = (node.form.clone(), node.placed, node.moved);
        let Some(&content) = self.tree.node(index).children.first() else {
            return;
        };
        let (frame, reach) = match form {
            Form::Dialog { title, .. } => {
                let mut reach = Reach::default();
                let is_alert = title.is_none();
                if !is_alert {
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
                let offer = Offer::within(room);
                let mut size = self.measure(content, offer, reach);
                size.width = own.unwrap_or(size.width.max(least)).min(window.width);
                size.height = self.height_at(content, size.width, offer, reach);
                if !placed && !is_alert {
                    moved = self.tree.step_aside(window, size);
                }
                if let NodeKind::Popover(node) = &mut self.tree.node_mut(index).kind {
                    (node.placed, node.moved) = (true, moved);
                }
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
                let offer = Offer::within(area.size());
                let mut size = self.measure_alone(content, offer, Reach::default());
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
                            .map_or_else(Rect::default, |anchor| self.tree.frame_in_window(anchor));
                        if fit_width {
                            size.width = size.width.max(anchor.width).min(area.width);
                            let reach = Reach::default();
                            size.height = self.height_at(content, size.width, offer, reach);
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
