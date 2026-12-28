/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

//! The menu bar of a window: what its items can do, how the keyboard and the pointer go through
//! one in the window, and what to show outside of it.

use std::rc::Rc;

use lorius_gfx::Point;

use crate::behavior::menu::{MenuItem, Shortcut};
use crate::behavior::menu_bar::BarMenus;
use crate::core::action::Activate;
use crate::core::component::{EventCx, ViewCx};
use crate::core::element::ActionHandler;
use crate::core::flyout::{How, Opens};
use crate::core::keymap::{Action, AnyAction};
use crate::core::tree::{NodeKind, Tree};
use crate::core::window::Window;
use crate::platform::{Key, KeyEvent, MenuEntry, Platform, SystemAction};

/// Opens the first menu of the menu bar in the window.
#[derive(Clone, PartialEq)]
pub(crate) struct OpenMenuBar;

impl Action for OpenMenuBar {}

/// When a part of the menu bar in the window shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ShownWhile {
    Used,
    Unused,
}

/// A menu bar in the window that has the keyboard.
#[derive(Debug, Clone, Copy)]
pub(crate) struct BarUse {
    window_bar: usize,
    /// Where the focus was.
    pub(crate) back: Option<usize>,
}

impl Tree {
    /// Where keys go, or would without the menu bar.
    pub(crate) fn path_behind_bar(&self) -> Vec<usize> {
        let focus = match self.bar {
            Some(bar) => bar.back.filter(|&back| self.is_live(back)),
            None => self.focus,
        };
        self.key_path(focus.or_else(|| self.key_dialog()))
    }

    /// Where the menu that is being made sends actions.
    fn path_of_menu(&self) -> Vec<usize> {
        let Some(mut opener) = self.opening else {
            return self.path_behind_bar();
        };
        while let Some(menu) = self.popover_around(opener)
            && let Some(How::Menu(_) | How::DropDown | How::Submenu | How::BarMenu) = self.how(menu)
            && let Some(parent) = self.node(menu).parent
        {
            opener = parent;
        }
        if self.is_title(opener) {
            self.path_behind_bar()
        } else {
            self.path_to(opener)
        }
    }

    fn shortcut_on(&self, item: &MenuItem, path: &[usize]) -> Option<Shortcut> {
        let bound = || {
            let action = item.action.as_deref()?;
            let acts = |action: &dyn AnyAction| self.can_act(path, action);
            let contexts = self.contexts(path);
            let keystroke = self.keymap.keystroke_of(action, &contexts, &acts);
            keystroke.map(Shortcut)
        };
        item.shortcut.clone().or_else(bound)
    }

    fn is_enabled(&self, item: &MenuItem, path: &[usize]) -> bool {
        let handled = |action: &Rc<dyn AnyAction>| self.can_act(path, &**action);
        !item.disabled
            && item.action.as_ref().is_none_or(handled)
            // What it does is of the window, which the dialog keeps from the user.
            && (item.on_choose.is_none() || self.modal().is_none())
    }

    /// `items` of a menu bar, with those disabled that would do nothing.
    pub(crate) fn enabled_items(&self, items: &[MenuItem]) -> Vec<MenuItem> {
        fn enabled(tree: &Tree, items: &[MenuItem], path: &[usize]) -> Vec<MenuItem> {
            let items = items.iter().map(|item| MenuItem {
                disabled: !tree.is_enabled(item, path),
                submenu: enabled(tree, &item.submenu, path),
                ..item.clone()
            });
            items.collect()
        }
        enabled(self, items, &self.path_behind_bar())
    }

    /// The item of the menus on node `index` that `at` leads to, by its place in each menu.
    #[cfg(feature = "automation")]
    pub(crate) fn item_in_menus(&self, index: usize, at: &[usize]) -> Option<MenuItem> {
        let (&first, rest) = at.split_first()?;
        let mut item = self.node(index).on.menus.as_ref()?.get(first)?;
        for &at in rest {
            item = item.submenu.get(at)?;
        }
        Some(item.clone())
    }

    /// Does what choosing `item` does, of a menu bar that has not taken the keyboard.
    pub(crate) fn choose(&mut self, item: &MenuItem, cx: &mut EventCx) {
        let path = self.path_behind_bar();
        if !item.submenu.is_empty() || !self.is_enabled(item, &path) {
            return;
        }
        item.choose(cx);
        // No menu of the window's own is open.
        cx.closes = false;
        let sent = cx.sent.take();
        self.follow(cx);
        if let Some(action) = sent {
            self.act(&path, &*action, cx);
            self.follow(cx);
        }
    }

    /// What the system is to show outside of the window, with the items its entries stand for
    /// by their ids.
    fn system_menus(&self) -> (Vec<MenuEntry>, Vec<MenuItem>) {
        fn add(
            tree: &Tree,
            items: &[MenuItem],
            path: &[usize],
            all: &mut Vec<MenuItem>,
        ) -> Vec<MenuEntry> {
            let mut entries = Vec::with_capacity(items.len());
            for item in items {
                let id = all.len();
                all.push(item.clone());
                let action = item.action.as_deref();
                let known = action.and_then(|action| SystemAction::of(action.as_any()));
                let handled = action.is_some_and(|action| tree.handler_on(path, action).is_some());
                let by_system = known.is_some_and(|known| tree.performs.contains(&known));
                let shortcut = tree.shortcut_on(item, path).map(|shortcut| shortcut.0.0);
                let bound = shortcut.as_ref().zip(action).is_some_and(|(key, action)| {
                    let matching = tree.keymap.matching(key, &tree.contexts(path));
                    matching.iter().any(|bound| bound.is_same(action))
                });
                entries.push(MenuEntry {
                    id,
                    text: item.text.as_str().to_owned(),
                    separator: item.separator,
                    shortcut,
                    bound,
                    checked: item.checked,
                    enabled: tree.is_enabled(item, path),
                    submenu: add(tree, &item.submenu, path, all),
                    filled: item.filled,
                    action: known,
                    by_system: by_system
                        && !handled
                        && !item.disabled
                        && item.on_choose.is_none()
                        && item.shortcut.is_none(),
                });
            }
            entries
        }
        let placed = self.system_bar.filter(|&index| self.is_live(index));
        let menus = placed.and_then(|index| self.node(index).on.menus.clone());
        let menus = menus.unwrap_or_else(|| BarMenus::least().make(true, &self.app_name).into());
        let mut all = Vec::new();
        let entries = add(self, &menus, &self.path_behind_bar(), &mut all);
        (entries, all)
    }

    /// What handles `action` of the nodes on `path`, and which of them.
    pub(crate) fn handler_on(
        &self,
        path: &[usize],
        action: &dyn AnyAction,
    ) -> Option<(usize, ActionHandler)> {
        let type_id = action.action_type();
        let mut live = path.iter().rev().filter(|&&i| self.is_live(i));
        live.find_map(|&index| {
            let actions = &self.node(index).on.actions;
            let handler = actions.iter().rfind(|(t, _)| *t == type_id);
            handler.map(|(_, handler)| (index, Rc::clone(handler)))
        })
    }

    pub(crate) fn is_title(&self, index: usize) -> bool {
        let opens = self.node(index).on.opens.as_ref();
        opens.is_some_and(|(opens, _)| *opens == Opens::BarMenu)
    }

    fn window_bar(&self) -> Option<usize> {
        self.window_bar
            .filter(|&index| self.is_live(index) && self.node(index).on.window_menu_bar)
    }

    /// Whether node `index` does not show now, in what may.
    pub(crate) fn is_hidden(&self, index: usize) -> bool {
        self.node(index).left_out || self.is_unused(index)
    }

    /// Whether node `index` is a part of a menu bar that does not show now.
    pub(crate) fn is_unused(&self, index: usize) -> bool {
        match self.node(index).on.shown_while {
            Some(ShownWhile::Used) => self.bar.is_none(),
            Some(ShownWhile::Unused) => self.bar.is_some(),
            None => false,
        }
    }

    fn set_bar(&mut self, bar: Option<BarUse>) {
        self.layout_dirty |= self.bar.is_some() != bar.is_some();
        self.bar = bar;
    }

    /// The titles of the menu bar in the window whose menus can be opened.
    fn titles(&self) -> Vec<usize> {
        let titles = self
            .window_bar()
            .map(|window_bar| self.node(window_bar).children.iter());
        let titles = titles.into_iter().flatten().copied();
        titles
            .filter(|&index| self.is_title(index) && self.takes_focus(index))
            .collect()
    }

    fn open_title(&self) -> Option<usize> {
        let mut titles = self.titles().into_iter();
        titles.find(|&index| self.node(index).shown.is_some())
    }

    /// The title of a menu bar at `point`, unless something lies over it.
    pub(crate) fn title_at(&self, point: Point) -> Option<usize> {
        let titles = self.titles();
        let path = self.path_at(point);
        path.into_iter().rfind(|index| titles.contains(index))
    }

    fn enter_bar(&mut self) -> bool {
        let Some(window_bar) = self.window_bar() else {
            return false;
        };
        if self.bar.is_none() {
            let back = self.focus;
            self.set_bar(Some(BarUse { window_bar, back }));
        }
        true
    }

    /// Closes the menu of the menu bar that is open, and gives the focus back to where it was.
    /// Returns whether the bar had it.
    pub(crate) fn leave_bar(&mut self) -> bool {
        if let Some(open) = self.open_title() {
            self.close_flyout(open);
        }
        let Some(bar) = self.bar else {
            return false;
        };
        self.set_bar(None);
        self.paint_dirty = true;
        let back = bar.back.filter(|&back| self.takes_focus(back));
        self.return_focus(back);
        true
    }

    /// Forgets where the focus was once it moved from the menu bar to elsewhere by itself.
    pub(crate) fn check_bar(&mut self) {
        let Some(bar) = self.bar else {
            return;
        };
        let inside = |focus| {
            let path = self.path_to(focus);
            path.contains(&bar.window_bar) && !path.iter().any(|&index| self.is_hidden(index))
        };
        if !self.is_live(bar.window_bar) || !self.focus.is_some_and(inside) {
            self.set_bar(None);
        }
    }

    /// Moves the keyboard to the menu bar in the window, or back.
    pub(crate) fn toggle_bar(&mut self) -> bool {
        if self.leave_bar() {
            return true;
        }
        let first = self.titles().first().copied();
        let free = self.top().is_none() && self.key_dialog().is_none();
        let Some(first) = first.filter(|_| free) else {
            return false;
        };
        self.keyboard_last = true;
        self.enter_bar();
        self.set_focus(Some(first), true);
        true
    }

    /// Opens the menu of `title` in place of another one of the bar.
    pub(crate) fn open_bar_menu(&mut self, title: usize, cx: &mut EventCx) {
        if !self.enter_bar() {
            return;
        }
        if let Some(open) = self.open_title() {
            self.close_flyout(open);
        }
        self.open_flyout(title, How::BarMenu, true, cx);
    }

    pub(crate) fn open_first_menu(&mut self, cx: &mut EventCx) -> bool {
        let first = self.titles().first().copied();
        if let Some(first) = first {
            self.open_bar_menu(first, cx);
        }
        first.is_some()
    }

    pub(crate) fn press_title(&mut self, title: usize, cx: &mut EventCx) {
        self.keyboard_last = false;
        if self.node(title).shown.is_some() {
            self.leave_bar();
        } else {
            self.open_bar_menu(title, cx);
        }
    }

    /// While a menu of the bar is open, opens that of the title the pointer came on.
    pub(crate) fn bar_follows(&mut self, path: &[usize], cx: &mut EventCx) {
        let title = path.iter().rfind(|&&index| self.is_title(index)).copied();
        if let Some(title) = title.filter(|&title| self.takes_focus(title))
            && self.open_title().is_some_and(|open| open != title)
        {
            self.keyboard_last = false;
            self.open_bar_menu(title, cx);
        }
    }

    /// Goes to the title beside the one with the focus or an open menu, around the end. Returns
    /// false without one.
    pub(crate) fn step_title(&mut self, forward: bool, cx: &mut EventCx) -> bool {
        let titles = self.titles();
        if titles.len() < 2 {
            return false;
        }
        let open = self.open_title();
        let at = open.or(self.focus);
        let Some(at) = titles.iter().position(|&title| Some(title) == at) else {
            return false;
        };
        let step = if forward { 1 } else { titles.len() - 1 };
        let next = titles[(at + step) % titles.len()];
        if open.is_some() {
            self.open_bar_menu(next, cx);
        } else {
            self.set_focus(Some(next), true);
        }
        true
    }

    /// Whether access keys do anything in the window.
    pub(crate) fn has_access_keys(&self) -> bool {
        !self.metrics.has_system_menu_bar
    }

    pub(crate) fn shows_access_keys(&self) -> bool {
        let in_menu = || {
            let around = self.focus.and_then(|focus| self.popover_around(focus));
            around.is_some_and(|popover| self.how(popover).is_some())
        };
        self.has_access_keys()
            && (self.alt_held || self.keyboard_last && (self.bar.is_some() || in_menu()))
    }

    /// Presses the item of the open menu or opens the menu of the bar that has the key as its
    /// access key. Returns whether there is one.
    pub(crate) fn press_access_key(&mut self, event: &KeyEvent, cx: &mut EventCx) -> bool {
        let Key::Character(typed) = &event.key else {
            return false;
        };
        let held = event.modifiers;
        if !self.has_access_keys() || held.control || held.meta {
            return false;
        }
        if !held.alt && self.focused_field().is_some() {
            return false;
        }
        let typed = typed.to_lowercase();
        let has_key = |tree: &Self, index: usize| {
            let key = tree.node(index).on.access_key;
            key.is_some_and(|key| key.to_lowercase().eq(typed.chars())) && tree.takes_focus(index)
        };
        let menu = self.focus.and_then(|focus| self.popover_around(focus));
        if let Some(menu) = menu.filter(|&menu| !self.is_dialog(menu)) {
            let mut inside = Vec::new();
            self.nodes_in(menu, &mut inside);
            if let Some(item) = inside.into_iter().find(|&index| has_key(self, index)) {
                self.set_focus(Some(item), true);
                return self.act(&self.path_to(item), &Activate, cx);
            }
        }
        if !held.alt && self.bar.is_none() || self.key_dialog().is_some() {
            return false;
        }
        let title = self
            .titles()
            .into_iter()
            .find(|&title| has_key(self, title));
        let Some(title) = title else {
            return false;
        };
        self.dismiss_menus();
        self.open_bar_menu(title, cx);
        true
    }

    fn nodes_in(&self, index: usize, out: &mut Vec<usize>) {
        for &child in &self.node(index).children {
            if !matches!(self.node(child).kind, NodeKind::Popover(_)) {
                out.push(child);
                self.nodes_in(child, out);
            }
        }
    }
}

impl Window {
    /// Tells the system what to show outside of the window, where that changed.
    pub(super) fn sync_menus(&mut self, platform: &dyn Platform) {
        self.tree.menus_dirty = false;
        if !self.tree.metrics.has_system_menu_bar {
            return;
        }
        let (entries, items) = self.tree.system_menus();
        self.system_items = items;
        if entries != self.system_menus {
            platform.set_menu_bar(self.id, &entries);
            self.system_menus = entries;
        }
    }

    /// Does what `item` of a menu bar is for. Returns false when a handler asked to close the
    /// window.
    pub(crate) fn choose(&mut self, item: &MenuItem, platform: &dyn Platform) -> bool {
        let mut cx = self.tree.event_cx(None);
        self.tree.choose(item, &mut cx);
        self.tree.exchange_clipboard(platform, &mut cx);
        self.tree.apply_focus_request(true);
        self.sync_text(platform);
        !cx.close_window
    }

    /// Runs `change` on the menu bar in the window. Returns false when a handler asked to close
    /// the window.
    pub(super) fn with_bar(
        &mut self,
        platform: &dyn Platform,
        change: impl FnOnce(&mut Tree, &mut EventCx),
    ) -> bool {
        let mut cx = self.tree.event_cx(None);
        change(&mut self.tree, &mut cx);
        self.tree.follow(&mut cx);
        self.sync_text(platform);
        !cx.close_window
    }
}

impl ViewCx<'_> {
    /// The keystroke for a menu to show with `item`: the one given, or else one bound to the
    /// action it sends that brings it about where the menu sends it.
    pub fn shortcut(&self, item: &MenuItem) -> Option<Shortcut> {
        self.tree.shortcut_on(item, &self.tree.path_of_menu())
    }
}

#[cfg(all(test, feature = "automation"))]
mod tests {
    use std::cell::Cell;

    use super::*;
    use crate::automation::{TestApp, open};
    use crate::platform::{Modifiers, WindowEvent};
    use crate::*;

    struct Page {
        zooms: Option<State<u32>>,
        text: State<String>,
        menus: bool,
    }

    impl Component for Page {
        type State = ();

        fn init(&self, _: &mut InitCx) {}

        fn view(&self, _: &(), cx: &mut ViewCx) -> Element {
            let typed = self.text.clone();
            let mut page = column([text_input(cx.read(&self.text))
                .on_change(move |text, _| typed.set(text.into()))
                .height(20.0)]);
            if self.menus {
                let shown = item("Find").sends(action::Find).shortcut("mod-k");
                let menus = standard_menus()
                    .with(action::Save)
                    .replace(action::Find, shown);
                page = column([page, system_menu_bar(menus)]);
            }
            if let Some(zooms) = self.zooms.clone() {
                page = page.on_action(move |_: &action::Zoom, _| zooms.update(|n| *n += 1));
            }
            page
        }
    }

    fn show(zooms: Option<State<u32>>, menus: bool) -> (TestApp, State<String>) {
        let text = state("words".to_owned());
        let page = Page {
            zooms,
            text: text.clone(),
            menus,
        };
        let mut app = open(page, 200.0, 100.0);
        app.set_has_system_menu_bar(true);
        (app, text)
    }

    fn entry(app: &mut TestApp, text: &str) -> MenuEntry {
        fn find(entries: &[MenuEntry], text: &str) -> Option<MenuEntry> {
            entries.iter().find_map(|entry| {
                let found = (entry.text == text).then(|| entry.clone());
                found.or_else(|| find(&entry.submenu, text))
            })
        }
        app.send(WindowEvent::MenuOpening);
        find(&app.platform().menu_bar(), text).unwrap()
    }

    #[test]
    fn a_window_without_a_menu_bar_has_the_least() {
        let (app, _) = show(None, false);
        let menus = app.platform().menu_bar();
        let titles: Vec<&str> = menus.iter().map(|menu| menu.text.as_str()).collect();
        assert_eq!(titles, ["App", "Edit", "Window"]);
    }

    #[test]
    fn the_system_does_what_the_app_does_not() {
        let (mut app, _) = show(None, true);
        assert!(entry(&mut app, "Zoom").by_system);
        assert!(!entry(&mut app, "Save").enabled);
        let zoom = entry(&mut app, "Zoom").id;
        app.send(WindowEvent::MenuChosen(zoom));
        assert_eq!(app.platform().performed(), [SystemAction::Zoom]);

        let zooms = state(0);
        let (mut app, _) = show(Some(zooms.clone()), true);
        let zoom = entry(&mut app, "Zoom");
        assert!(zoom.enabled && !zoom.by_system);
        app.send(WindowEvent::MenuChosen(zoom.id));
        assert_eq!(zooms.get(), 1);
        assert!(app.platform().performed().is_empty());
    }

    #[test]
    fn entries_follow_the_focus_as_the_menu_opens() {
        let (mut app, _) = show(None, true);
        assert!(!entry(&mut app, "Cut").enabled);
        app.key("tab");
        app.key("mod-a");
        let cut = entry(&mut app, "Cut");
        assert!(cut.enabled && cut.bound);
        app.send(WindowEvent::MenuChosen(cut.id));
        assert_eq!(app.clipboard().as_deref(), Some("words"));
    }

    #[test]
    fn a_shortcut_that_is_given_only_shows() {
        let (mut app, _) = show(None, true);
        let find = entry(&mut app, "Find");
        assert_eq!(find.shortcut.unwrap().key, Key::Character("k".into()));
        assert!(!find.bound);
    }

    #[test]
    fn a_key_offered_is_left_where_nothing_takes_it() {
        let (mut app, text) = show(None, true);
        app.key("tab");
        let mut offer = |key: &str| {
            let taken = Rc::new(Cell::new(false));
            let modifiers = Modifiers {
                meta: cfg!(target_os = "macos"),
                control: !cfg!(target_os = "macos"),
                ..Modifiers::default()
            };
            let key = KeyEvent::new(Key::Character(key.into()), modifiers);
            app.send(WindowEvent::KeyOffered(key, Rc::clone(&taken)));
            taken.get()
        };
        assert!(offer("a"));
        assert!(!offer("s"));
        assert_eq!(text.get(), "words");
    }
}
