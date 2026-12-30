/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

//! What elements open by themselves: context menus, drop-downs, submenus and hints. The tree
//! keeps whether they show.

use std::cell::OnceCell;
use std::rc::Rc;
use std::time::Duration;

use lorius_gfx::{Point, Rect};

use crate::core::action::{Copy, Paste, SelectAll};
use crate::core::component::{EventCx, ViewCx};
use crate::core::element::{Element, IntoElement, Widget};
use crate::core::focus::Focusable;
use crate::core::keymap::{Action, AnyAction};
use crate::core::popover::{Anchor, Placement, Popover};
use crate::core::state::Uses;
use crate::core::style::Condition;
use crate::core::tree::Tree;
use crate::core::window::Window;
use crate::platform::{Key, KeyEvent, Platform, PointerButton};

/// How long the pointer rests on an item before what goes with it opens, or what goes with
/// another closes. It leaves time to cross other items on the way into a submenu.
const SUBMENU_AFTER: Duration = Duration::from_millis(200);
const HINT_AFTER: Duration = Duration::from_millis(600);
/// How soon after one hint the next shows at once.
const HINT_AGAIN: Duration = Duration::from_millis(400);
/// How long after a key the next one adds to what was typed to find an item.
const TYPING: Duration = Duration::from_millis(1000);

type Show = Box<dyn FnOnce(Rect, &mut EventCx)>;

/// What a context menu or a drop-down shows. Any element makes one, shown in a popover.
pub struct Flyout(Kind);

enum Kind {
    Popover(Element),
    Outside(Show),
}

impl Flyout {
    /// Has `show` show it by other means, such as a menu of the system. It gets the frame of
    /// what is dropped down from, or an empty one where a context menu goes, in the window's
    /// coordinates.
    pub fn outside(show: impl FnOnce(Rect, &mut EventCx) + 'static) -> Self {
        Self(Kind::Outside(Box::new(show)))
    }
}

impl From<Element> for Flyout {
    fn from(element: Element) -> Self {
        Self(Kind::Popover(element))
    }
}

impl<W: Widget> From<Rc<W>> for Flyout {
    fn from(element: Rc<W>) -> Self {
        Self(Kind::Popover(element))
    }
}

pub(crate) type Make = Rc<dyn Fn(&mut ViewCx) -> Flyout>;

pub(crate) fn make<F: Into<Flyout>>(content: impl Fn(&mut ViewCx) -> F + 'static) -> Make {
    Rc::new(move |cx| content(cx).into())
}

pub(crate) fn make_element<E: IntoElement>(content: impl Fn(&mut ViewCx) -> E + 'static) -> Make {
    Rc::new(move |cx| content(cx).into_element().into())
}

/// What pressing an element opens.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Opens {
    DropDown,
    Submenu,
    BarMenu,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum How {
    Menu(Point),
    DropDown,
    Submenu,
    BarMenu,
    Hint,
}

impl From<Opens> for How {
    fn from(opens: Opens) -> Self {
        match opens {
            Opens::DropDown => Self::DropDown,
            Opens::Submenu => Self::Submenu,
            Opens::BarMenu => Self::BarMenu,
        }
    }
}

/// What a node opened.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Shown {
    pub(crate) how: How,
    pub(crate) popover: usize,
}

impl Tree {
    /// How popover `index` was opened, if by an element.
    pub(crate) fn how(&self, index: usize) -> Option<How> {
        let shown = self.node(self.node(index).parent?).shown;
        shown.filter(|s| s.popover == index).map(|s| s.how)
    }

    pub(crate) fn is_hint(&self, popover: usize) -> bool {
        self.how(popover) == Some(How::Hint)
    }

    /// The innermost popover around node `index`, or itself.
    pub(crate) fn popover_around(&self, index: usize) -> Option<usize> {
        let mut at = Some(index);
        while let Some(index) = at.filter(|&index| !self.is_popover(index)) {
            at = self.node(index).parent;
        }
        at
    }

    /// Popover `index`, and as long as that is a submenu, the menu it is one of.
    pub(crate) fn menus_from(&self, index: usize) -> Vec<usize> {
        let mut menus = vec![index];
        let mut at = index;
        while self.how(at) == Some(How::Submenu)
            && let Some(parent) = self.node(at).parent
            && let Some(around) = self.popover_around(parent)
        {
            menus.push(around);
            at = around;
        }
        menus
    }

    /// Returns what was used for it too.
    fn make_flyout(&mut self, index: usize, how: How) -> Option<(Flyout, OnceCell<Rc<Uses>>)> {
        let node = self.node(index);
        let on = &node.on;
        let make = match how {
            How::Menu(_) => on.context_menu.clone(),
            How::DropDown | How::Submenu | How::BarMenu => on
                .opens
                .as_ref()
                .filter(|(opens, _)| How::from(*opens) == how)
                .map(|(_, make)| Rc::clone(make)),
            How::Hint => on.hint.clone(),
        };
        // A hint may tell why something is disabled.
        let (make, owner) = (make?, node.owner?);
        if node.is_disabled() && how != How::Hint {
            return None;
        }
        let outer = self.opening.replace(index);
        let uses = OnceCell::new();
        let made = make(&mut ViewCx {
            tree: self,
            id: owner,
            uses: &uses,
        });
        self.opening = outer;
        Some((made, uses))
    }

    fn place_flyout(
        &mut self,
        index: usize,
        how: How,
        content: Element,
        uses: OnceCell<Rc<Uses>>,
        old: Option<usize>,
    ) {
        let node = self.node(index);
        let (style, owner) = (node.text_style, node.owner.expect("made by a component"));
        let (anchor, placement) = match how {
            How::Menu(at) => (Anchor::Point(at), Placement::Below),
            How::DropDown | How::BarMenu | How::Hint => (Anchor::Holder, Placement::Below),
            How::Submenu => (Anchor::Holder, Placement::Right),
        };
        let mut popover = Popover::new(anchor, placement, content);
        if how == How::DropDown {
            popover = popover.fit_width();
        }
        // Its widgets ask what they are made for as well.
        let outer = self.opening.replace(index);
        let popover = self.reconcile(popover, old, style, owner, uses);
        self.opening = outer;
        let node = self.node_mut(popover);
        node.parent = Some(index);
        node.opened_by = Some(index);
        self.node_mut(index).shown = Some(Shown { how, popover });
    }

    /// Opens what node `index` has for `how`. With `enter`, the focus moves into it.
    pub(crate) fn open_flyout(&mut self, index: usize, how: How, enter: bool, cx: &mut EventCx) {
        self.close_flyout(index);
        let Some((Flyout(made), uses)) = self.make_flyout(index, how) else {
            return;
        };
        let content = match made {
            Kind::Popover(content) => content,
            Kind::Outside(show) => {
                let at = match how {
                    How::Menu(at) => Rect::new(at.x, at.y, 0.0, 0.0),
                    _ => self.frame_in_window(index),
                };
                cx.from = Some(index);
                show(at, cx);
                cx.closes = false;
                if let Some(action) = cx.sent.take() {
                    self.send(Some(index), &*action, cx);
                }
                return;
            }
        };
        if let How::Menu(_) = how {
            self.menu_return = self.focus;
        }
        let before = self.end_popover_of(index);
        self.place_flyout(index, how, content, uses, None);
        if let (Some(from), Some(shown)) = (before, self.node(index).shown) {
            self.node_mut(shown.popover).new_from = Some(from);
        }
        if how != How::Hint {
            self.typed.0.clear();
            self.set_condition(index, Condition::OPEN, true);
        }
        if enter {
            self.check_focus();
        } else {
            self.popover_opened = None;
        }
    }

    /// Gives what node `index` opened the content its new view says.
    pub(crate) fn refresh_flyout(&mut self, index: usize) {
        let Some(Shown { how, popover }) = self.node(index).shown else {
            return;
        };
        match self.make_flyout(index, how) {
            Some((Flyout(Kind::Popover(content)), uses)) => {
                self.place_flyout(index, how, content, uses, Some(popover));
            }
            _ => self.close_flyout(index),
        }
    }

    /// Takes away what node `index` opened, and gives the focus back if it was in there.
    pub(crate) fn close_flyout(&mut self, index: usize) {
        let Some(Shown { how, popover }) = self.node_mut(index).shown.take() else {
            return;
        };
        let node = self.node_mut(index);
        node.condition = node.condition.with(Condition::OPEN, false);
        let held = self
            .focus
            .is_some_and(|focus| self.path_to(focus).contains(&popover));
        self.take_away(popover);
        if !held {
            return;
        }
        let back = match how {
            How::Menu(_) => self.menu_return.take(),
            _ => Some(index),
        };
        let back = back.filter(|&back| self.takes_focus(back));
        if let Some(back) = back.or_else(|| self.popover_around(index)) {
            self.return_focus(Some(back));
        }
    }

    /// Asks the topmost popover to go away, with the menus it came out of; a dialog stays.
    /// Returns false when a handler asked to close the window.
    pub(crate) fn dismiss_menus(&mut self) -> bool {
        match self.top() {
            Some(top) if !self.is_dialog(top) => self.dismiss_from(top),
            _ => true,
        }
    }

    /// Asks popover `index` to go away with the menus it came out of.
    fn dismiss_from(&mut self, index: usize) -> bool {
        let outermost = self.menus_from(index).pop().unwrap_or(index);
        if self.how(outermost) == Some(How::BarMenu) {
            self.leave_bar();
            return true;
        }
        self.dismiss(outermost)
    }

    /// Does what a handler asked `cx` for about what it was in, dialogs to open and files.
    pub(crate) fn follow(&mut self, cx: &mut EventCx) {
        loop {
            let closes = std::mem::take(&mut cx.closes);
            let sent = cx.sent.take();
            let dialogs = std::mem::take(&mut cx.dialogs);
            let files = std::mem::take(&mut cx.files);
            if !closes && sent.is_none() && dialogs.is_empty() && files.is_empty() {
                return;
            }
            let origin = self.origin(cx.from);
            let host = origin.and_then(|origin| self.component_around(origin));
            let origin = origin.map(|origin| self.place(origin));
            for ask in files {
                self.files.ask(ask, &self.token, origin);
            }
            let from = match cx.from {
                Some(from) => Some(from).filter(|&from| self.is_live(from)),
                None => self.focus.or_else(|| self.key_dialog()).or(self.root),
            };
            let popover = match from {
                Some(from) => self.popover_around(from),
                None => self.top(),
            };
            let behind = popover.and_then(|popover| self.node(popover).parent);
            let outermost = popover.and_then(|popover| self.menus_from(popover).pop());
            let opener = outermost
                .filter(|&menu| matches!(self.how(menu), Some(How::Menu(_))))
                .and_then(|menu| self.node(menu).parent);
            match popover {
                Some(dialog) if self.is_dialog(dialog) => {
                    if closes {
                        self.close_dialog(dialog);
                    }
                }
                Some(popover) => {
                    if (closes || sent.is_some()) && !self.dismiss_from(popover) {
                        cx.close_window = true;
                    }
                }
                // Without `from`, what it was in is gone already.
                None => cx.close_window |= closes && from.is_some(),
            }
            if let Some(action) = sent {
                self.send(opener, &*action, cx);
            }
            if !dialogs.is_empty() {
                let mut hosts = host.into_iter().chain(behind).chain(self.root);
                if let Some(host) = hosts.find(|&host| self.is_live(host)) {
                    self.show_dialogs(origin, host, dialogs);
                }
            }
        }
    }

    /// Sends `action` to node `to`, or else to where the focus is.
    fn send(&mut self, to: Option<usize>, action: &dyn AnyAction, cx: &mut EventCx) {
        let path = match to.filter(|&to| self.is_live(to)) {
            Some(to) => {
                if self.is_field(to) {
                    self.set_focus(Some(to), self.keyboard_last);
                }
                self.path_to(to)
            }
            None => self.focus_path(),
        };
        self.act(&path, action, cx);
    }

    /// Opens the context menu of the innermost node of `path` that has one, for a key.
    pub(crate) fn open_context_menu(&mut self, path: &[usize], cx: &mut EventCx) -> bool {
        let holds = |&&index: &&usize| {
            let node = self.node(index);
            node.on.context_menu.is_some() && !node.is_disabled()
        };
        let Some(&index) = path.iter().rev().find(holds) else {
            return false;
        };
        let at = match self.text_state() {
            Some(state) if self.focus == Some(index) => state.caret,
            _ => self.frame_in_window(self.focus.unwrap_or(index)),
        };
        let at = Point {
            x: at.x,
            y: at.y + at.height,
        };
        self.open_flyout(index, How::Menu(at), true, cx);
        true
    }

    /// Whether what a context menu is being made for can do `action`.
    pub(crate) fn opener_can(&self, action: &dyn AnyAction) -> bool {
        let Some(opener) = self.opening else {
            return false;
        };
        let path = self.path_to(opener);
        if self.handler_on(&path, action).is_some() {
            return true;
        }
        let action = action.as_any();
        if action.is::<Paste>() && self.can_paste(&path) {
            return true;
        }
        if self.is_field(opener) {
            return self.field_can(opener, action).unwrap_or(false);
        }
        let selection = self.text_selection.as_ref();
        if action.is::<Copy>() {
            selection.is_some_and(|selection| !selection.is_empty())
        } else {
            action.is::<SelectAll>() && self.can_select_text(&self.path_to(opener))
        }
    }

    /// The nodes in popover `index` that take the focus as the pointer comes on them.
    fn items(&self, index: usize) -> Vec<usize> {
        let mut order = Vec::new();
        self.tab_order(index, &mut order);
        order.retain(|&i| self.node(i).on.focusable == Focusable::TabAndHover);
        order
    }

    /// Of the nodes in popover `index`, the one chosen, for the focus to start on.
    pub(crate) fn chosen_item(&self, index: usize) -> Option<usize> {
        self.items(index)
            .into_iter()
            .find(|&i| self.node(i).condition.contains(Condition::SELECTED))
    }

    fn called(&self, index: usize) -> Option<&str> {
        let node = self.node(index);
        if let Some(label) = &node.label {
            return Some(label);
        }
        self.text_of(index)
            .or_else(|| node.children.iter().find_map(|&child| self.called(child)))
    }

    /// Moves the focus to the item whose name starts with what is typed. A space counts only
    /// where a name goes on with it, since it else presses an item.
    pub(crate) fn find_by_typing(&mut self, event: &KeyEvent) -> bool {
        let typed = match &event.key {
            Key::Character(typed) => typed.to_lowercase(),
            Key::Space => " ".into(),
            _ => return false,
        };
        let modifiers = event.modifiers;
        if modifiers.control || modifiers.alt || modifiers.meta || self.focused_field().is_some() {
            return false;
        }
        let Some(popover) = self.focus.and_then(|focus| self.popover_around(focus)) else {
            return false;
        };
        let items = self.items(popover);
        if items.is_empty() {
            return false;
        }
        let (before, at) = std::mem::take(&mut self.typed);
        let goes_on = !before.is_empty() && self.now.saturating_sub(at) < TYPING;
        let start = if goes_on { before } else { String::new() } + &typed;
        let from = items.iter().position(|&i| self.focus == Some(i));
        // One letter goes on to the next item with it; more of them may still mean this one.
        let from = from.map_or(0, |from| from + usize::from(!goes_on));
        let mut around = (0..items.len()).map(|i| items[(from + i) % items.len()]);
        let found = around.find(|&i| {
            self.called(i)
                .is_some_and(|name| name.to_lowercase().starts_with(&start))
        });
        if event.key == Key::Space && found.is_none() {
            return false;
        }
        self.typed = (start, self.now);
        if let Some(found) = found {
            self.set_focus(Some(found), true);
        }
        true
    }

    /// Has the focus follow a mouse on `path` among the items of a menu.
    pub(crate) fn focus_follows(&mut self, path: &[usize]) {
        if self.focused_field().is_some() {
            return;
        }
        let Some(&popover) = path.iter().rfind(|&&i| self.is_popover(i)) else {
            return;
        };
        let item = path.iter().rfind(|&&i| {
            self.node(i).on.focusable == Focusable::TabAndHover && self.takes_focus(i)
        });
        let on_item = |tree: &Self, i: usize| tree.node(i).on.focusable == Focusable::TabAndHover;
        let to = match item {
            Some(&item) => item,
            None if self.focus.is_some_and(|f| on_item(self, f)) => popover,
            None => return,
        };
        if self.focus != Some(to) {
            self.keyboard_last = false;
            // An item seen in part stays where the pointer is.
            let reveal = self.reveal.take();
            self.set_focus(Some(to), false);
            self.reveal = reveal;
        }
    }

    /// Closes the submenus of the menu around `item` that are not its own.
    pub(crate) fn close_other_submenus(&mut self, item: usize) {
        let Some(menu) = self.popover_around(item) else {
            return;
        };
        let opener = self.takers().into_iter().find_map(|popover| {
            let parent = self.node(popover).parent?;
            let of_menu = self.how(popover) == Some(How::Submenu)
                && self.popover_around(parent) == Some(menu);
            (of_menu && parent != item).then_some(parent)
        });
        if let Some(opener) = opener {
            self.close_flyout(opener);
        }
    }
}

/// What the pointer rests on, and since when.
#[derive(Default)]
pub(super) struct Resting {
    item: Option<usize>,
    /// Until what goes with the item is dealt with.
    item_since: Option<Duration>,
    hint: Option<usize>,
    hint_since: Option<Duration>,
    /// Whose hint shows.
    hinted: Option<usize>,
    /// When a hint last showed.
    hint_shown: Option<Duration>,
}

impl Window {
    /// Notes what of `path`, on which the pointer now is, waits for it to rest.
    pub(super) fn rest_on(&mut self, path: &[usize]) {
        let now = self.tree.now;
        let of = |holds: &dyn Fn(usize) -> bool| path.iter().rfind(|&&i| holds(i)).copied();
        let item = of(&|i| self.tree.node(i).on.focusable == Focusable::TabAndHover);
        let hint = of(&|i| self.tree.node(i).on.hint.is_some());
        if item != self.resting.item {
            self.resting.item = item;
            self.resting.item_since = Some(now);
        }
        if hint != self.resting.hint {
            self.hide_hint();
            self.resting.hint = hint;
            self.resting.hint_since = Some(now);
        }
    }

    /// Hides the hint until the pointer comes on something anew.
    pub(super) fn hide_hint(&mut self) {
        self.resting.hint_since = None;
        if let Some(index) = self.resting.hinted.take()
            && self.tree.is_live(index)
            && self
                .tree
                .node(index)
                .shown
                .is_some_and(|s| s.how == How::Hint)
        {
            self.resting.hint_shown = Some(self.tree.now);
            self.tree.close_flyout(index);
        }
    }

    /// Opens and closes what waited for the pointer to rest.
    pub(super) fn rest(&mut self) {
        let now = self.tree.now;
        let is_over = |since: Option<Duration>, wait: Duration| {
            since.is_some_and(|since| now.saturating_sub(since) >= wait)
        };
        if is_over(self.resting.item_since, SUBMENU_AFTER) {
            self.resting.item_since = None;
            let item = self.resting.item.filter(|&item| self.tree.is_live(item));
            if let Some(item) = item {
                self.tree.close_other_submenus(item);
                let node = self.tree.node(item);
                let opens = node.on.opens.as_ref().map(|(opens, _)| *opens);
                if opens == Some(Opens::Submenu) && node.shown.is_none() {
                    let mut cx = self.tree.event_cx(None);
                    self.tree.open_flyout(item, How::Submenu, false, &mut cx);
                }
            }
        }
        let again = self
            .resting
            .hint_shown
            .is_some_and(|shown| now - shown < HINT_AGAIN);
        let wait = if again { Duration::ZERO } else { HINT_AFTER };
        if !self.is_pressing() && is_over(self.resting.hint_since, wait) {
            self.resting.hint_since = None;
            let menu = self.tree.top().filter(|&top| !self.tree.is_dialog(top));
            let hint = self.resting.hint.filter(|&hint| {
                self.tree.is_live(hint)
                    && self.tree.node(hint).shown.is_none()
                    && (menu.is_none() || self.tree.popover_around(hint) == menu)
            });
            if let Some(hint) = hint {
                let mut cx = self.tree.event_cx(None);
                self.tree.open_flyout(hint, How::Hint, false, &mut cx);
                self.resting.hinted = Some(hint);
            }
        }
    }

    /// Does what the secondary button does on node `index`. Returns false when a handler asked
    /// to close the window.
    pub(super) fn secondary(
        &mut self,
        index: usize,
        by: &PointerButton,
        platform: &dyn Platform,
    ) -> bool {
        self.tree.keyboard_last = false;
        let at = by.pointer.position;
        if !self.select(&self.tree.path_at(at), by, true) {
            return false;
        }
        if !self.tree.is_live(index) {
            return true;
        }
        let on = &self.tree.node(index).on;
        if let Some(handler) = on.on_secondary_click.clone() {
            return self.click(index, &*handler, by, platform);
        }
        if !by.pointer.is_touch() && self.tree.is_field(index) {
            self.tree.set_focus(Some(index), false);
            self.tree.place_outside_selection(index, at);
        } else if !by.pointer.is_touch() {
            self.tree.text_leave_outside(at);
        }
        self.show_flyout(index, How::Menu(at), true, platform)
    }

    /// Opens what node `index` has for `how`. Returns false when that asked to close the window.
    pub(super) fn show_flyout(
        &mut self,
        index: usize,
        how: How,
        enter: bool,
        platform: &dyn Platform,
    ) -> bool {
        let mut cx = self.tree.event_cx(None);
        self.tree.open_flyout(index, how, enter, &mut cx);
        self.tree.follow(&mut cx);
        self.tree.exchange_clipboard(platform, &mut cx);
        self.sync_text(platform);
        !cx.close_window
    }
}

impl ViewCx<'_> {
    /// While making a context menu: whether the text field or the text it opens on can do
    /// `action` now, such as copy when something is selected.
    pub fn can(&self, action: impl Action) -> bool {
        self.tree.opener_can(&action)
    }
}
