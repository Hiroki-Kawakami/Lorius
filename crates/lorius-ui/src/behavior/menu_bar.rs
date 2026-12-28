/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

//! What menu bars hold, with the menus that apps have in common, and a bar without a look.

use std::any::{TypeId, type_name};
use std::rc::Rc;

use crate::behavior::menu::{FilledMenu, MenuItem, item, separator};
use crate::behavior::press::PressExt;
use crate::core::action::{
    About, BringAllToFront, CloseWindow, Copy, Cut, Find, Hide, HideOthers, Minimize, New, Open,
    Paste, Print, Quit, Redo, Save, SaveAs, SelectAll, Settings, ShowAll, ToggleFullScreen, Undo,
    Zoom,
};
use crate::core::component::ViewCx;
use crate::core::element::{
    Built, Common, Element, ElementExt, Interact, InteractExt, Interaction, IntoElement, Kind,
    Unshare, Widget, impl_widget, row,
};
use crate::core::flyout::{Flyout, Make, Opens, make};
use crate::core::keymap::Action;
use crate::core::menus::{OpenMenuBar, ShownWhile};
use crate::core::style::{Align, Look, PaintExt};
use crate::lorius_strings as strings;
use crate::text::content::IntoText;

/// The menus of a menu bar: [`standard_menus`], or an array of [`item`]s, each with a
/// [`submenu`](MenuItem::submenu). One with nothing in it is left out.
#[derive(Clone)]
pub struct BarMenus(Menus);

#[derive(Clone)]
enum Menus {
    Standard(StandardMenus),
    /// Only those that the system expects of every app.
    Least,
    Given(Vec<MenuItem>),
}

impl BarMenus {
    pub(crate) fn least() -> Self {
        Self(Menus::Least)
    }

    /// In the order and words usual for a bar outside the windows, which is of the app, or for
    /// one in a window.
    pub(crate) fn make(self, outside: bool, app: &str) -> Vec<MenuItem> {
        let mut menus = match self.0 {
            Menus::Given(menus) => menus,
            Menus::Standard(standard) => standard.make(Bar::new(outside, app)),
            Menus::Least => {
                let mut bar = Bar::new(outside, app);
                bar.before.retain(|menu| menu.expected);
                bar.after.retain(|menu| menu.expected);
                StandardMenus::default().make(bar)
            }
        };
        menus.retain(|menu| !menu.submenu.is_empty());
        menus
    }
}

impl From<StandardMenus> for BarMenus {
    fn from(menus: StandardMenus) -> Self {
        Self(Menus::Standard(menus))
    }
}

impl From<Vec<MenuItem>> for BarMenus {
    fn from(menus: Vec<MenuItem>) -> Self {
        Self(Menus::Given(menus))
    }
}

impl<const N: usize> From<[MenuItem; N]> for BarMenus {
    fn from(menus: [MenuItem; N]) -> Self {
        Self(Menus::Given(menus.into()))
    }
}

/// The menus that apps on the system have in common, made by [`standard_menus`].
#[derive(Clone, Default)]
pub struct StandardMenus {
    changes: Vec<(TypeId, Change)>,
    own: Vec<MenuItem>,
}

#[derive(Clone)]
enum Change {
    Show,
    Leave,
    Replace(MenuItem),
    Before(Vec<MenuItem>),
    After(Vec<MenuItem>),
}

/// The menus that apps on the system have in common, with what the library and the system do by
/// themselves. What the app has to handle is added with [`with`](StandardMenus::with):
/// [`Settings`], [`New`], [`Open`], [`Save`], [`SaveAs`], [`Print`] and [`Find`].
///
/// Items are named by the actions they send. Where they are, what they say and their keys follow
/// the system, whatever the order of the calls. The methods panic for an action that no standard
/// item sends.
pub fn standard_menus() -> StandardMenus {
    StandardMenus::default()
}

impl StandardMenus {
    /// Adds the standard item that sends `action`.
    pub fn with<A: Action>(self, action: A) -> Self {
        self.change(action, Change::Show)
    }

    /// Leaves out the item that sends `action`.
    pub fn without<A: Action>(self, action: A) -> Self {
        self.change(action, Change::Leave)
    }

    /// Puts `item` in place of the one that sends `action`.
    pub fn replace<A: Action>(self, action: A, item: MenuItem) -> Self {
        self.change(action, Change::Replace(item))
    }

    /// Puts `items` before the one that sends `action`, or where that would be.
    pub fn before<A: Action>(self, action: A, items: impl IntoIterator<Item = MenuItem>) -> Self {
        self.change(action, Change::Before(items.into_iter().collect()))
    }

    /// Puts `items` after the one that sends `action`, or where that would be.
    pub fn after<A: Action>(self, action: A, items: impl IntoIterator<Item = MenuItem>) -> Self {
        self.change(action, Change::After(items.into_iter().collect()))
    }

    /// Adds a menu of the app's own, after those before it and where the system has such menus.
    pub fn menu(mut self, menu: MenuItem) -> Self {
        self.own.push(menu);
        self
    }

    fn change<A: Action>(mut self, _: A, change: Change) -> Self {
        let action = TypeId::of::<A>();
        let known = Bar::new(false, "").slots().any(|slot| slot.is(action));
        assert!(known, "{} is not in the standard menus", type_name::<A>());
        self.changes.push((action, change));
        self
    }

    fn make(self, bar: Bar) -> Vec<MenuItem> {
        let changes = &self.changes;
        let before = bar.before.into_iter().map(|menu| menu.make(changes));
        let mut menus: Vec<MenuItem> = before.collect();
        menus.extend(self.own);
        menus.extend(bar.after.into_iter().map(|menu| menu.make(changes)));
        menus
    }
}

/// The standard menus before and after those of the app.
struct Bar {
    before: Vec<Menu>,
    after: Vec<Menu>,
}

struct Menu {
    title: MenuItem,
    /// With lines between them.
    groups: Vec<Vec<Slot>>,
    /// The system expects it of every app.
    expected: bool,
}

struct Slot {
    item: MenuItem,
    shows: Shows,
}

#[derive(Clone, Copy, PartialEq)]
enum Shows {
    Always,
    Asked,
    /// It is only a place to put others at.
    Never,
}

fn slot(text: impl IntoText, action: impl Action) -> Slot {
    Slot {
        item: item(text).sends(action),
        shows: Shows::Always,
    }
}

impl Slot {
    fn key(mut self, key: char) -> Self {
        self.item = self.item.access_key(key);
        self
    }

    fn asked(mut self) -> Self {
        self.shows = Shows::Asked;
        self
    }

    fn never(mut self) -> Self {
        self.shows = Shows::Never;
        self
    }

    fn is(&self, action: TypeId) -> bool {
        let own = self.item.action.as_ref();
        own.is_some_and(|own| own.action_type() == action)
    }

    fn make(self, changes: &[(TypeId, Change)], out: &mut Vec<MenuItem>) {
        let own: Vec<&Change> = changes
            .iter()
            .filter(|(action, _)| self.is(*action))
            .map(|(_, change)| change)
            .collect();
        for change in &own {
            if let Change::Before(items) = change {
                out.extend(items.iter().cloned());
            }
        }
        let replaced = own.iter().rev().find_map(|change| match change {
            Change::Replace(item) => Some(item.clone()),
            _ => None,
        });
        let asked = replaced.is_some() || own.iter().any(|c| matches!(c, Change::Show));
        let left = own.iter().any(|c| matches!(c, Change::Leave));
        if !left && (self.shows == Shows::Always || self.shows == Shows::Asked && asked) {
            out.push(replaced.unwrap_or(self.item));
        }
        for change in &own {
            if let Change::After(items) = change {
                out.extend(items.iter().cloned());
            }
        }
    }
}

impl Menu {
    fn new<const N: usize>(title: MenuItem, groups: [Vec<Slot>; N]) -> Self {
        Self {
            title,
            groups: groups.into(),
            expected: false,
        }
    }

    fn expected(mut self) -> Self {
        self.expected = true;
        self
    }

    fn make(self, changes: &[(TypeId, Change)]) -> MenuItem {
        let mut items = Vec::new();
        for group in self.groups {
            let mut shown = Vec::new();
            for slot in group {
                slot.make(changes, &mut shown);
            }
            if !items.is_empty() && !shown.is_empty() {
                items.push(separator());
            }
            items.append(&mut shown);
        }
        self.title.submenu(items)
    }
}

impl Bar {
    fn new(outside: bool, app: &str) -> Self {
        if outside {
            Self::outside(app)
        } else {
            Self::in_window(app)
        }
    }

    fn slots(&self) -> impl Iterator<Item = &Slot> {
        let menus = self.before.iter().chain(&self.after);
        menus.flat_map(|menu| &menu.groups).flatten()
    }

    fn outside(app: &str) -> Self {
        let mut services = item(strings::services());
        services.filled = Some(FilledMenu::Services);
        let services = Slot {
            item: services,
            shows: Shows::Always,
        };
        let mut window = item(strings::window());
        window.filled = Some(FilledMenu::Windows);
        Self {
            before: vec![
                Menu::new(
                    item(app),
                    [
                        vec![slot(strings::about(app), About)],
                        vec![slot(strings::settings(), Settings).asked()],
                        vec![services],
                        vec![
                            slot(strings::hide(app), Hide),
                            slot(strings::hide_others(), HideOthers),
                            slot(strings::show_all(), ShowAll),
                        ],
                        vec![slot(strings::quit(app), Quit)],
                    ],
                )
                .expected(),
                Menu::new(
                    item(strings::file()),
                    [
                        vec![
                            slot(strings::new(), New).asked(),
                            slot(strings::open(), Open).asked(),
                        ],
                        vec![
                            slot(strings::close(), CloseWindow),
                            slot(strings::save(), Save).asked(),
                            slot(strings::save_as(), SaveAs).asked(),
                        ],
                        vec![slot(strings::print(), Print).asked()],
                    ],
                ),
                Menu::new(
                    item(strings::edit()),
                    [
                        vec![slot(strings::undo(), Undo), slot(strings::redo(), Redo)],
                        vec![
                            slot(strings::cut(), Cut),
                            slot(strings::copy(), Copy),
                            slot(strings::paste(), Paste),
                            slot(strings::select_all(), SelectAll),
                        ],
                        vec![slot(strings::find(), Find).asked()],
                    ],
                )
                .expected(),
                Menu::new(
                    item(strings::view()),
                    [vec![slot(strings::enter_full_screen(), ToggleFullScreen)]],
                ),
            ],
            after: vec![
                Menu::new(
                    window,
                    [
                        vec![
                            slot(strings::minimize(), Minimize),
                            slot(strings::zoom(), Zoom),
                        ],
                        vec![slot(strings::bring_all_to_front(), BringAllToFront)],
                    ],
                )
                .expected(),
            ],
        }
    }

    fn in_window(app: &str) -> Self {
        let menu = |title: &str, key: char| item(title).access_key(key);
        Self {
            before: vec![
                Menu::new(
                    menu(strings::file(), 'f'),
                    [
                        vec![
                            slot(strings::new(), New).key('n').asked(),
                            slot(strings::open(), Open).key('o').asked(),
                        ],
                        vec![
                            slot(strings::save(), Save).key('s').asked(),
                            slot(strings::save_as(), SaveAs).key('a').asked(),
                        ],
                        vec![slot(strings::print(), Print).key('p').asked()],
                        vec![slot(strings::settings(), Settings).key('t').asked()],
                        vec![
                            slot(strings::hide(app), Hide).never(),
                            slot(strings::hide_others(), HideOthers).never(),
                            slot(strings::show_all(), ShowAll).never(),
                        ],
                        vec![
                            slot(strings::close_window(), CloseWindow).key('c'),
                            slot(strings::exit(), Quit).key('x'),
                        ],
                    ],
                ),
                Menu::new(
                    menu(strings::edit(), 'e'),
                    [
                        vec![
                            slot(strings::undo(), Undo).key('u'),
                            slot(strings::redo(), Redo).key('r'),
                        ],
                        vec![
                            slot(strings::cut(), Cut).key('t'),
                            slot(strings::copy(), Copy).key('c'),
                            slot(strings::paste(), Paste).key('p'),
                        ],
                        vec![slot(strings::select_all(), SelectAll).key('a')],
                        vec![slot(strings::find(), Find).key('f').asked()],
                    ],
                ),
                Menu::new(
                    menu(strings::view(), 'v'),
                    [vec![
                        slot(strings::full_screen(), ToggleFullScreen).key('f'),
                    ]],
                ),
            ],
            after: vec![
                Menu::new(
                    menu(strings::window(), 'w'),
                    [
                        vec![
                            slot(strings::minimize(), Minimize).never(),
                            slot(strings::zoom(), Zoom).never(),
                        ],
                        vec![slot(strings::bring_all_to_front(), BringAllToFront).never()],
                    ],
                ),
                Menu::new(
                    menu(strings::help(), 'h'),
                    [vec![slot(strings::about(app), About).key('a')]],
                ),
            ],
        }
    }
}

#[derive(Clone)]
pub struct SystemMenuBar {
    common: Common,
    menus: BarMenus,
}

/// Shows nothing and takes no room, but has the system show `menus` outside the window while
/// that is in front. It is for where the system has a place for them, as
/// [`WindowInfo::has_system_menu_bar`](crate::WindowInfo::has_system_menu_bar) says; elsewhere
/// it does nothing. There is one in a window.
pub fn system_menu_bar(menus: impl Into<BarMenus>) -> Rc<SystemMenuBar> {
    Rc::new(SystemMenuBar {
        common: Common::default(),
        menus: menus.into(),
    })
}

impl Widget for SystemMenuBar {
    fn common(&self) -> &Common {
        &self.common
    }

    fn common_mut(&mut self) -> &mut Common {
        &mut self.common
    }

    fn build(&self, cx: &mut ViewCx) -> Built {
        let menus = self.menus.clone().make(true, &cx.tree.app_name);
        let interaction = Interaction {
            menus: Some(menus.into()),
            ..Interaction::default()
        };
        Built::spec(Kind::Empty, Look::default(), interaction)
    }
}

type MakeTitle = Rc<dyn Fn(&MenuItem) -> Rc<dyn Interact>>;
type MakeMenu = Rc<dyn Fn(Vec<MenuItem>) -> Flyout>;

#[derive(Clone)]
pub struct WindowMenuBar {
    common: Common,
    look: Look,
    interaction: Interaction,
    menus: BarMenus,
    title: MakeTitle,
    menu: MakeMenu,
    form: Form,
}

#[derive(Clone)]
enum Form {
    Titles,
    /// With what shows while the bar is not used.
    Folded([Element; 2]),
    Button(Rc<dyn Interact>),
}

impl_widget!(WindowMenuBar);

/// A menu bar in the window. `title` makes the element for each menu, and `menu` shows its items
/// when it opens. There is one in a window.
///
/// A press on a title opens its menu, and while one is open, the pointer opens another by coming
/// on its title. F10 moves the keyboard to the bar and back, as does Alt alone where the system
/// uses it for that. There the arrow keys go through the menus, and Escape leads back out. Titles
/// do not take the focus from Tab. The context in the keymap is `MenuBar`.
///
/// What an item [`sends`](MenuItem::sends) goes to what had the focus before. While nothing
/// there handles it, the item is disabled.
pub fn window_menu_bar<T: Interact, F: Into<Flyout>>(
    menus: impl Into<BarMenus>,
    title: impl Fn(&MenuItem) -> Rc<T> + 'static,
    menu: impl Fn(Vec<MenuItem>) -> F + 'static,
) -> Rc<WindowMenuBar> {
    Rc::new(WindowMenuBar {
        common: Common::default(),
        look: Look::default(),
        interaction: Interaction::default(),
        menus: menus.into(),
        title: Rc::new(move |menu| title(menu)),
        menu: Rc::new(move |items| menu(items).into()),
        form: Form::Titles,
    })
}

impl WindowMenuBar {
    /// Shows the titles only while the bar is used, and else `button`, which opens the first
    /// menu, with `rest` in the room after it. Both keep their state meanwhile.
    pub fn folded<T: Interact + Clone>(
        mut self: Rc<Self>,
        button: Rc<T>,
        rest: impl IntoElement,
    ) -> Rc<Self> {
        let button = button.on_press(|cx| cx.sent = Some(Rc::new(OpenMenuBar)));
        Rc::make_mut(&mut self).form = Form::Folded([button, rest.into_element()]);
        self
    }

    /// Shows `button` in place of the titles. It opens a menu with all the menus in it as
    /// submenus, and is called "Menu" unless it has a label.
    pub fn as_button<T: Interact>(mut self: Rc<Self>, button: Rc<T>) -> Rc<Self> {
        Rc::make_mut(&mut self).form = Form::Button(button);
        self
    }
}

impl Widget for WindowMenuBar {
    fn common(&self) -> &Common {
        &self.common
    }

    fn common_mut(&mut self) -> &mut Common {
        &mut self.common
    }

    fn build(&self, cx: &mut ViewCx) -> Built {
        let Self {
            look,
            interaction,
            menus,
            title,
            menu,
            form,
            ..
        } = self.clone();
        let menus = menus.make(false, &cx.tree.app_name);
        let (menus, unused, mut button) = match form {
            Form::Titles => (menus, None, None),
            Form::Folded(parts) => (menus, Some(parts), None),
            Form::Button(button) => {
                let menu = item(strings::menu()).submenu(menus);
                (vec![menu], None, Some(button))
            }
        };
        let shown_while = unused.is_some().then_some(ShownWhile::Used);
        let titles = menus.into_iter().map(|item| {
            let mut element = button.take().unwrap_or_else(|| title(&item));
            let items: Rc<[MenuItem]> = item.submenu.into();
            let changed = Unshare::unshare(&mut element);
            let common = changed.common_mut();
            common.role.get_or_insert_with(|| "menu-item".into());
            common
                .label
                .get_or_insert_with(|| item.text.as_str().into());
            let on = changed.interaction_mut();
            on.shown_while = shown_while;
            on.menus = Some(Rc::clone(&items));
            on.opens = Some((Opens::BarMenu, opens(items, &menu)));
            element
                .disabled(item.disabled)
                .access_key(item.access_key)
                .key_context("MenuBar")
                .key(item.text.as_str())
        });
        let unused = unused.map(|parts| {
            let mut whole = row(parts).align(Align::Center).grow(1.0).basis(0.0).key(0);
            Rc::make_mut(&mut whole).interaction_mut().shown_while = Some(ShownWhile::Unused);
            whole
        });
        let mut bar = row([])
            .children(unused)
            .children(titles.map(|title| -> Element { title }))
            .role("menu-bar")
            .look(look);
        *Rc::make_mut(&mut bar).interaction_mut() = Interaction {
            window_menu_bar: true,
            ..interaction
        };
        bar.into()
    }
}

fn opens(items: Rc<[MenuItem]>, menu: &MakeMenu) -> Make {
    let menu = Rc::clone(menu);
    make(move |cx| menu(cx.tree.enabled_items(&items)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::action::Activate;

    /// The items of each menu, `-` for lines.
    fn shown(menus: StandardMenus, outside: bool) -> Vec<(String, String)> {
        let menus = BarMenus::from(menus).make(outside, "App");
        let words = |item: &MenuItem| match item.separator {
            true => "-".to_owned(),
            false => item.text.as_str().to_owned(),
        };
        menus
            .iter()
            .map(|menu| {
                let items: Vec<String> = menu.submenu.iter().map(words).collect();
                (menu.text.as_str().to_owned(), items.join(", "))
            })
            .collect()
    }

    fn is(menus: &[(&str, &str)]) -> Vec<(String, String)> {
        let menus = menus.iter();
        menus.map(|&(a, b)| (a.to_owned(), b.to_owned())).collect()
    }

    #[test]
    fn standard_menus_follow_what_is_usual_for_the_bar() {
        let menus = || standard_menus().with(Settings).with(Save).with(Open);
        assert_eq!(
            shown(menus(), true),
            is(&[
                (
                    "App",
                    "About App, -, Settings…, -, Services, -, Hide App, Hide Others, Show All, \
                     -, Quit App"
                ),
                ("File", "Open…, -, Close, Save"),
                ("Edit", "Undo, Redo, -, Cut, Copy, Paste, Select All"),
                ("View", "Enter Full Screen"),
                ("Window", "Minimize, Zoom, -, Bring All to Front"),
            ])
        );
        assert_eq!(
            shown(menus(), false),
            is(&[
                (
                    "File",
                    "Open…, -, Save, -, Settings…, -, Close Window, Exit"
                ),
                ("Edit", "Undo, Redo, -, Cut, Copy, Paste, -, Select All"),
                ("View", "Full Screen"),
                ("Help", "About App"),
            ])
        );
    }

    #[test]
    fn changes_go_by_action_and_not_by_their_order() {
        let menus = standard_menus()
            .after(Save, [item("Export")])
            .menu(item("Device").submenu([item("Connect")]))
            .replace(Undo, item("Back").sends(Undo))
            .without(Redo)
            .before(Print, [item("Preview")])
            .menu(item("Empty"))
            .after(Zoom, [item("Center")])
            .with(Save);
        assert_eq!(
            shown(menus, false),
            is(&[
                ("File", "Save, Export, -, Preview, -, Close Window, Exit"),
                ("Edit", "Back, -, Cut, Copy, Paste, -, Select All"),
                ("View", "Full Screen"),
                ("Device", "Connect"),
                ("Window", "Center"),
                ("Help", "About App"),
            ])
        );
    }

    #[test]
    fn both_bars_know_the_same_actions() {
        let types = |outside| {
            let bar = Bar::new(outside, "App");
            let types = bar.slots().filter_map(|slot| slot.item.action.as_ref());
            let mut types: Vec<TypeId> = types.map(|action| action.action_type()).collect();
            types.sort();
            types
        };
        assert_eq!(types(true), types(false));
    }

    #[test]
    #[should_panic(expected = "not in the standard menus")]
    fn other_actions_are_told_of() {
        let _ = standard_menus().with(Activate);
    }
}
