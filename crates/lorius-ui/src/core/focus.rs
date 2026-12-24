/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

//! Which node has the keyboard focus, how keys reach nodes, and handles that name a node.

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};

use lorius_gfx::Point;

use crate::core::app::request_quit;
use crate::core::collection::Toward;
use crate::core::component::EventCx;
use crate::core::flyout::{How, Opens};
use crate::core::keymap::{
    Action, Activate, AnyAction, Blur, CloseSubmenu, Dismiss, FocusDown, FocusLeft, FocusNext,
    FocusPrevious, FocusRight, FocusUp, Keymap, OpenMenu, OpenSubmenu, Quit,
};
use crate::core::state::{State, state};
use crate::core::style::Condition;
use crate::core::tree::{NodeKind, Tree};
use crate::platform::{Key, KeyEvent};

/// How an element takes the focus. A disabled one takes it in no way.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Focusable {
    #[default]
    None,
    /// From Tab, as a button does.
    Tab,
    /// From Tab and clicks, as a row of a list does.
    TabAndClick,
    /// From Tab, and from a mouse that comes on it, as an item of a menu does. In a popover,
    /// typing the start of its name goes to it too.
    TabAndHover,
}

/// What handles asked of their window.
#[derive(Default)]
pub(crate) struct Requests {
    pub(crate) focus: RefCell<Option<NodeHandle>>,
    pub(crate) scroll: RefCell<Vec<(NodeHandle, ScrollTarget)>>,
    pub(crate) actions: RefCell<Vec<(NodeHandle, Rc<dyn AnyAction>)>>,
    /// Text for the clipboard, from the field with the focus.
    pub(crate) copied: RefCell<Option<String>>,
    /// The field with the focus wants what is in the clipboard.
    pub(crate) paste: Cell<bool>,
}

/// Where [`NodeHandle::scroll_to`] moves a scroller.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ScrollTarget {
    Start,
    End,
    /// A collection's item, moving as little as shows it.
    Index(usize),
}

pub(crate) struct Inner {
    node: Cell<Option<usize>>,
    pub(crate) focused: State<bool>,
    requests: Weak<Requests>,
}

/// Names the element a view [`track`](crate::ElementExt::track)s it with, for event handlers to
/// act on it. It names one at a time, and none once that is gone. Clones name the same one.
/// What it is asked happens once the handler has returned and its changes are shown.
#[derive(Clone)]
pub struct NodeHandle(pub(crate) Rc<Inner>);

impl PartialEq for NodeHandle {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

impl NodeHandle {
    pub(crate) fn new(requests: &Rc<Requests>) -> Self {
        Self(Rc::new(Inner {
            node: Cell::new(None),
            focused: state(false),
            requests: Rc::downgrade(requests),
        }))
    }

    /// Moves the [`scroll`](crate::scroll) or [`collection`](crate::collection) it names.
    pub fn scroll_to(&self, target: ScrollTarget) {
        if let Some(requests) = self.0.requests.upgrade() {
            requests.scroll.borrow_mut().push((self.clone(), target));
        }
    }

    /// Sends `action` as a key bound to it would with the focus on the element.
    pub fn dispatch<A: Action>(&self, action: A) {
        if let Some(requests) = self.0.requests.upgrade() {
            let action = (self.clone(), Rc::new(action) as Rc<dyn AnyAction>);
            requests.actions.borrow_mut().push(action);
        }
    }

    /// Moves the focus to the element, whatever its [`Focusable`], unless it is disabled.
    pub fn focus(&self) {
        if let Some(requests) = self.0.requests.upgrade() {
            *requests.focus.borrow_mut() = Some(self.clone());
        }
    }

    pub(crate) fn index(&self) -> Option<usize> {
        self.0.node.get()
    }
}

/// Makes `handle` name no node, if it named `index`.
pub(crate) fn detach(handle: &NodeHandle, index: usize) {
    if handle.index() == Some(index) {
        handle.0.node.set(None);
        handle.0.focused.set(false);
    }
}

impl Tree {
    pub(crate) fn track(&mut self, index: usize, handles: Vec<NodeHandle>) {
        let old = std::mem::take(&mut self.node_mut(index).tracked);
        for gone in old.iter().filter(|old| !handles.contains(old)) {
            detach(gone, index);
        }
        for handle in &handles {
            handle.0.node.set(Some(index));
            handle.0.focused.set(self.focus == Some(index));
        }
        self.node_mut(index).tracked = handles;
    }

    pub(crate) fn takes_focus(&self, index: usize) -> bool {
        self.is_live(index) && !self.node(index).is_disabled()
    }

    /// Moves the focus into a popover that appeared, or back from one that went away, and lets
    /// go of it when its node is gone.
    pub(crate) fn check_focus(&mut self) {
        if self.focus.is_some_and(|focus| !self.takes_focus(focus)) {
            self.set_focus(None, false);
        }
        let returning = self.focus_return.take();
        if let Some(popover) = self.popover_opened.take() {
            let mut order = Vec::new();
            self.tab_order(popover, &mut order);
            if self.is_dialog(popover) {
                let field = order.into_iter().find(|&i| self.is_field(i));
                self.set_focus(Some(field.unwrap_or(popover)), false);
                return;
            }
            if let Some(chosen) = self.chosen_item(popover) {
                self.set_focus(Some(chosen), self.keyboard_last);
                return;
            }
            match order.first() {
                Some(&first) if self.keyboard_last => self.focus_stop(first, true),
                // Opened by the pointer, as a menu: the focus waits on the popover itself, so
                // that the first arrow or Tab goes to its first or last item.
                _ => self.set_focus(Some(popover), false),
            }
        } else if self.focus.is_none()
            && let Some(anchor) = returning.and_then(|anchor| anchor.index())
            && self.takes_focus(anchor)
        {
            self.set_focus(Some(anchor), self.keyboard_last);
        }
    }

    /// The nodes Tab reaches in `index`, in tree order, popovers left out; a collection is one
    /// stop.
    pub(crate) fn tab_order(&self, index: usize, out: &mut Vec<usize>) {
        let node = self.node(index);
        if let NodeKind::Collection(collection) = &node.kind {
            if collection.count > 0 && self.takes_focus(index) {
                out.push(index);
            }
            return;
        }
        if node.on.focusable != Focusable::None && self.takes_focus(index) {
            out.push(index);
        }
        for &child in &node.children {
            if !self.is_popover(child) {
                self.tab_order(child, out);
            }
        }
    }

    /// Asks layout to build item `item` of `collection`, show it and focus it.
    fn focus_item(&mut self, collection: usize, item: usize) {
        if let NodeKind::Collection(node) = &mut self.node_mut(collection).kind {
            node.cursor = Some((node.key(item), item));
        }
        self.focus_item = Some((collection, item));
        self.layout_dirty = true;
    }

    /// Where in an item of a collection the focus goes: its first node that Tab would reach,
    /// else the item itself.
    pub(crate) fn item_focus_target(&self, node: usize) -> usize {
        let mut order = Vec::new();
        self.tab_order(node, &mut order);
        order.first().copied().unwrap_or(node)
    }

    fn focus_stop(&mut self, index: usize, visible: bool) {
        match &self.node(index).kind {
            NodeKind::Collection(collection) => {
                let item = collection.cursor.map_or(0, |(_, item)| item);
                self.focus_item(index, item);
            }
            _ => self.set_focus(Some(index), visible),
        }
    }

    /// Makes each collection around the focus take the item it is in as its cursor.
    fn follow_cursor(&mut self) {
        for pair in self.focus_path().windows(2) {
            let (parent, child) = (pair[0], pair[1]);
            if let NodeKind::Collection(collection) = &mut self.node_mut(parent).kind
                && let Some((&key, &(index, _))) = collection
                    .built
                    .iter()
                    .find(|(_, (_, node))| *node == child)
            {
                collection.cursor = Some((key, index));
            }
        }
    }

    pub(crate) fn set_focus(&mut self, focus: Option<usize>, visible: bool) {
        let before = self.focus.filter(|&old| self.is_live(old));
        let focus = focus.filter(|&index| self.takes_focus(index));
        self.focus = focus;
        self.mark_focus_path();
        self.paint_dirty = true;
        if let Some(old) = before {
            let node = self.node_mut(old);
            let both = Condition::FOCUSED | Condition::FOCUS_VISIBLE;
            node.condition = node.condition.with(both, false);
            if focus != Some(old) {
                for handle in &node.tracked {
                    handle.0.focused.set(false);
                }
                if let NodeKind::TextInput(field) = &mut node.kind {
                    field.edit.unmark();
                }
                if let Some(handler) = node.on.on_blur.clone() {
                    handler(&mut EventCx::default());
                }
            }
        }
        let Some(new) = focus else {
            return;
        };
        self.caret_since = self.now;
        let node = self.node_mut(new);
        node.condition = node
            .condition
            .with(Condition::FOCUSED, true)
            .with(Condition::FOCUS_VISIBLE, visible);
        for handle in &node.tracked {
            handle.0.focused.set(true);
        }
        if before != Some(new)
            && let Some(handler) = node.on.on_focus.clone()
        {
            handler(&mut EventCx::default());
        }
        self.follow_cursor();
        self.reveal = Some(new);
        self.layout_dirty = true;
    }

    /// Puts what the focus is on and is in, up to a popover, in `FOCUS_WITHIN`, and nothing else.
    pub(crate) fn mark_focus_path(&mut self) {
        for index in std::mem::take(&mut self.focus_within) {
            self.set_condition(index, Condition::FOCUS_WITHIN, false);
        }
        let mut at = self.focus;
        while let Some(index) = at {
            self.set_condition(index, Condition::FOCUS_WITHIN, true);
            self.focus_within.push(index);
            at = self.node(index).parent.filter(|_| !self.is_popover(index));
        }
    }

    /// Moves the focus where a handle asked. With `keep`, a request for a handle that names no
    /// node yet waits for the next call.
    pub(crate) fn apply_focus_request(&mut self, keep: bool) {
        let Some(handle) = self.requests.focus.take() else {
            return;
        };
        match handle.index() {
            Some(index) => self.set_focus(Some(index), self.keyboard_last),
            None if keep => *self.requests.focus.borrow_mut() = Some(handle),
            None => {}
        }
    }

    pub(crate) fn path_to(&self, target: usize) -> Vec<usize> {
        let mut path = vec![target];
        while let Some(parent) = path.last().and_then(|&i| self.node(i).parent) {
            path.push(parent);
        }
        path.reverse();
        path
    }

    /// The nodes from the root to the focus, or to the first element in what has it: a popover,
    /// or without a focus the window.
    pub(crate) fn focus_path(&self) -> Vec<usize> {
        let Some(mut target) = self.focus.or(self.root) else {
            return Vec::new();
        };
        while let NodeKind::Component(_) | NodeKind::Popover(_) = self.node(target).kind
            && let Some(&child) = self.node(target).children.first()
        {
            target = child;
        }
        self.path_to(target)
    }

    /// Hands the actions handles asked to send to their nodes. With `keep`, a request for a
    /// handle that names no node yet waits for the next call. Returns false when a handler
    /// asked to close the window.
    pub(crate) fn apply_action_requests(&mut self, keep: bool) -> bool {
        let mut cx = EventCx::default();
        for (handle, action) in self.requests.actions.take() {
            match handle.index() {
                Some(index) => {
                    let path = self.path_to(index);
                    self.act(&path, &*action, &mut cx);
                    self.follow(&mut cx);
                }
                None if keep => self.requests.actions.borrow_mut().push((handle, action)),
                None => {}
            }
        }
        !cx.close
    }

    /// Runs what `event` is bound to, from the innermost popover the focus is in: what holds a
    /// popover does not take its keys. Returns whether something took it.
    pub(crate) fn key_down(&mut self, event: &KeyEvent, keymap: &Keymap, cx: &mut EventCx) -> bool {
        self.keyboard_last = true;
        let mut path = self.focus_path();
        if let Some(at) = path.iter().rposition(|&i| self.is_popover(i)) {
            path.drain(..at);
        }
        let contexts: Vec<(usize, Rc<str>)> = path
            .iter()
            .enumerate()
            .filter_map(|(depth, &i)| Some((depth, self.node(i).on.key_context.clone()?)))
            .collect();
        let handled = event.key == Key::Space && self.find_by_typing(event)
            || keymap
                .matching(event, &contexts)
                .into_iter()
                .any(|action| self.act(&path, &*action, cx));
        self.follow(cx);
        let handled = handled || self.find_by_typing(event);
        if let Some(focus) = self.focus {
            self.close_other_submenus(focus);
        }
        self.apply_focus_request(true);
        handled
    }

    /// Hands `action` to the nodes of `path` from its end, until one handles it, or else does
    /// what the library itself does for it. Returns whether anything did.
    pub(crate) fn act(&mut self, path: &[usize], action: &dyn AnyAction, cx: &mut EventCx) -> bool {
        let type_id = action.action_type();
        let activates = action.as_any().is::<Activate>();
        for &index in path.iter().rev().filter(|&&i| self.is_live(i)) {
            let on = &self.node(index).on;
            let handler = on.actions.iter().rfind(|(t, _)| *t == type_id);
            if let Some(handler) = handler.map(|(_, handler)| Rc::clone(handler)) {
                handler(action.as_any(), cx);
                return true;
            }
            if activates && let Some((opens, _)) = on.opens {
                self.open_flyout(index, opens.into(), true, cx);
                return true;
            }
        }
        self.act_builtin(path, action, cx)
    }

    fn act_builtin(&mut self, path: &[usize], action: &dyn AnyAction, cx: &mut EventCx) -> bool {
        let any = action.as_any();
        if let Some(&field) = path.last().filter(|&&f| self.is_field(f))
            && self.field_action(field, any, cx)
        {
            return true;
        }
        if any.is::<FocusNext>() {
            self.step_focus(true);
        } else if any.is::<FocusPrevious>() {
            self.step_focus(false);
        } else if any.is::<FocusLeft>() {
            return self.arrow_focus(path, Toward::Left);
        } else if any.is::<FocusRight>() {
            return self.arrow_focus(path, Toward::Right);
        } else if any.is::<FocusUp>() {
            return self.arrow_focus(path, Toward::Up);
        } else if any.is::<FocusDown>() {
            return self.arrow_focus(path, Toward::Down);
        } else if any.is::<Blur>() {
            self.set_focus(None, false);
        } else if any.is::<Quit>() {
            request_quit(true);
        } else if any.is::<OpenMenu>() {
            return self.open_context_menu(path, cx);
        } else if any.is::<OpenSubmenu>() {
            let opens = |&&i: &&usize| {
                let opens = self.node(i).on.opens.as_ref();
                opens.is_some_and(|(opens, _)| *opens == Opens::Submenu)
            };
            let Some(&item) = path.iter().rev().find(opens) else {
                return false;
            };
            self.open_flyout(item, How::Submenu, true, cx);
        } else if any.is::<CloseSubmenu>() {
            let submenu = path.iter().rfind(|&&i| self.is_popover(i));
            let submenu = submenu.filter(|&&i| self.how(i) == Some(How::Submenu));
            let Some(&submenu) = submenu else {
                return false;
            };
            self.dismiss(submenu);
        } else if any.is::<Dismiss>() {
            let Some(&popover) = path.iter().rfind(|&&i| self.is_popover(i)) else {
                return false;
            };
            if !self.dismiss(popover) {
                cx.close_window();
            }
        } else {
            return false;
        }
        true
    }

    /// Moves the focus to the next or previous node that Tab reaches, around the end: within
    /// the innermost popover the focus is in, or else the topmost one.
    pub(crate) fn step_focus(&mut self, forward: bool) {
        let path = self.focus_path();
        let scope = path
            .iter()
            .rfind(|&&i| self.is_popover(i))
            .copied()
            .or_else(|| self.takers().last().copied())
            .or(self.root);
        let mut order = Vec::new();
        if let Some(scope) = scope {
            self.tab_order(scope, &mut order);
        }
        if order.is_empty() {
            return;
        }
        let at = self.focus.and_then(|_| {
            let mut inner = path.iter().rev();
            inner.find_map(|n| order.iter().position(|i| i == n))
        });
        let next = match (at, forward) {
            (Some(at), true) => (at + 1) % order.len(),
            (Some(at), false) => (at + order.len() - 1) % order.len(),
            (None, true) => 0,
            (None, false) => order.len() - 1,
        };
        self.focus_stop(order[next], true);
    }

    /// Moves the focus to the item an arrow leads to in the innermost collection it is in.
    /// Returns false when it is in none.
    fn arrow_focus(&mut self, path: &[usize], toward: Toward) -> bool {
        for &index in path.iter().rev() {
            let NodeKind::Collection(node) = &self.node(index).kind else {
                continue;
            };
            let next = match node.cursor {
                Some((_, item)) => node.layout.neighbor(item, toward),
                None => (node.count > 0).then_some(0),
            };
            if let Some(next) = next {
                self.focus_item(index, next);
            }
            return true;
        }
        false
    }

    /// Moves the focus to the innermost node at `point` that clicks focus, or drops it.
    pub(crate) fn focus_at(&mut self, point: Point) {
        self.focus_from_pointer(self.path_at(point));
    }

    /// As [`focus_at`](Self::focus_at), for a press on node `index`.
    pub(crate) fn focus_pressed(&mut self, index: usize) {
        self.focus_from_pointer(self.path_to(index));
    }

    fn focus_from_pointer(&mut self, path: Vec<usize>) {
        self.keyboard_last = false;
        let takes_clicks = |i: usize| {
            let focusable = self.node(i).on.focusable;
            matches!(focusable, Focusable::TabAndClick | Focusable::TabAndHover)
        };
        let found = path
            .iter()
            .rfind(|&&i| takes_clicks(i) && self.takes_focus(i))
            // A popover keeps the keyboard, so that Escape and Enter still reach it.
            .or_else(|| path.iter().rfind(|&&i| self.is_popover(i)));
        self.set_focus(found.copied().or_else(|| self.modal()), false);
    }
}
