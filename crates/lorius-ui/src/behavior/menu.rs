/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

//! What menus hold, without a look.

use std::fmt;
use std::rc::Rc;

use crate::core::component::EventCx;
use crate::core::element::EventHandler;
use crate::core::flyout::Flyout;
use crate::core::keymap::{Action, AnyAction, Keystroke};
use crate::core::style::Icon;
use crate::platform::Key;

/// A line of a menu, for what shows menus to show as it does. See [`item`] and [`separator`].
#[derive(Clone, Default)]
pub struct MenuItem {
    pub text: String,
    pub icon: Option<Icon>,
    pub shortcut: Option<Shortcut>,
    /// `None` for what is never checked.
    pub checked: Option<bool>,
    pub danger: bool,
    pub disabled: bool,
    /// Says nothing and divides the items around it.
    pub separator: bool,
    /// Opens beside the item, which then does nothing else.
    pub submenu: Vec<MenuItem>,
    on_choose: Option<EventHandler>,
    action: Option<Rc<dyn AnyAction>>,
}

/// Something to choose in a menu, saying `text`.
pub fn item(text: impl Into<String>) -> MenuItem {
    MenuItem {
        text: text.into(),
        ..MenuItem::default()
    }
}

/// A line between the items of a menu.
pub fn separator() -> MenuItem {
    MenuItem {
        separator: true,
        ..MenuItem::default()
    }
}

impl MenuItem {
    pub fn on_choose(mut self, handler: impl Fn(&mut EventCx) + 'static) -> Self {
        self.on_choose = Some(Rc::new(handler));
        self
    }

    /// Sends `action` when the item is chosen, as a key bound to it would: to what a context
    /// menu was opened on, or else to what has the focus once the menu is gone.
    pub fn sends(mut self, action: impl Action) -> Self {
        self.action = Some(Rc::new(action));
        self
    }

    pub fn icon(mut self, icon: Icon) -> Self {
        self.icon = Some(icon);
        self
    }

    /// Shows `keystroke`, written as for [`Keymap::bind`](crate::Keymap::bind), which is what
    /// makes it do something. Panics when it does not parse.
    pub fn shortcut(mut self, keystroke: &str) -> Self {
        self.shortcut = Some(Shortcut::parse(keystroke));
        self
    }

    pub fn checked(mut self, checked: bool) -> Self {
        self.checked = Some(checked);
        self
    }

    /// Warns of what cannot be undone.
    pub fn danger(mut self) -> Self {
        self.danger = true;
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    pub fn submenu(mut self, items: impl IntoIterator<Item = MenuItem>) -> Self {
        self.submenu = items.into_iter().collect();
        self
    }

    /// Does what the item is for, and takes the menu away. For what shows menus.
    pub fn choose(&self, cx: &mut EventCx) {
        cx.close_popover();
        if let Some(action) = &self.action {
            cx.sent = Some(Rc::clone(action));
        }
        if let Some(handler) = &self.on_choose {
            handler(cx);
        }
    }
}

/// A keystroke to show, as the system writes it: `⇧⌘E` or `Ctrl+Shift+E`.
#[derive(Debug, Clone, PartialEq)]
pub struct Shortcut(Keystroke);

impl Shortcut {
    fn parse(keystroke: &str) -> Self {
        Self(Keystroke::parse(keystroke).unwrap_or_else(|e| panic!("keystroke {e}")))
    }

    fn write(&self, mac: bool) -> String {
        let (key, held) = (&self.0.0.key, self.0.0.modifiers);
        let modifiers = [
            (held.control, "⌃", "Ctrl+"),
            (held.alt, "⌥", "Alt+"),
            (held.shift, "⇧", "Shift+"),
            (held.meta, "⌘", "Win+"),
        ];
        let mut shown = String::new();
        for (_, symbol, word) in modifiers.into_iter().filter(|(held, ..)| *held) {
            shown += if mac { symbol } else { word };
        }
        let (symbol, word) = match key {
            Key::Character(typed) => {
                shown += &typed.to_uppercase();
                return shown;
            }
            Key::F(number) => return format!("{shown}F{number}"),
            Key::Enter => ("↩", "Enter"),
            Key::Escape => ("⎋", "Esc"),
            Key::Tab => ("⇥", "Tab"),
            Key::Backspace => ("⌫", "Backspace"),
            Key::Delete => ("⌦", "Del"),
            Key::Space => ("Space", "Space"),
            Key::Up => ("↑", "Up"),
            Key::Down => ("↓", "Down"),
            Key::Left => ("←", "Left"),
            Key::Right => ("→", "Right"),
            Key::Home => ("↖", "Home"),
            Key::End => ("↘", "End"),
            Key::PageUp => ("⇞", "PgUp"),
            Key::PageDown => ("⇟", "PgDn"),
            Key::Menu => ("Menu", "Menu"),
        };
        shown + if mac { symbol } else { word }
    }
}

impl fmt::Display for Shortcut {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.write(cfg!(target_os = "macos")))
    }
}

type MakeMenu = Rc<dyn Fn(Vec<MenuItem>) -> Flyout>;

/// What parts of a component library show their own menus with, such as that of a text field.
/// The default leaves that to the library.
#[derive(Clone, Default)]
pub struct Menus(Option<MakeMenu>);

impl Menus {
    pub fn new<F: Into<Flyout>>(menu: impl Fn(Vec<MenuItem>) -> F + 'static) -> Self {
        Self(Some(Rc::new(move |items| menu(items).into())))
    }

    /// The menu of `items`, made with `default` where nothing else was given.
    pub fn make<F: Into<Flyout>>(
        &self,
        items: Vec<MenuItem>,
        default: impl FnOnce(Vec<MenuItem>) -> F,
    ) -> Flyout {
        match &self.0 {
            Some(menu) => menu(items),
            None => default(items).into(),
        }
    }
}

impl PartialEq for Menus {
    fn eq(&self, other: &Self) -> bool {
        match (&self.0, &other.0) {
            (Some(a), Some(b)) => Rc::ptr_eq(a, b),
            (a, b) => a.is_none() && b.is_none(),
        }
    }
}

impl fmt::Debug for Menus {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let given = if self.0.is_some() { "given" } else { "default" };
        write!(f, "Menus({given})")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shortcuts_show_as_each_system_writes_them() {
        let shown = |keystroke: &str| {
            let shortcut = Shortcut::parse(keystroke);
            (shortcut.write(true), shortcut.write(false))
        };
        assert_eq!(shown("ctrl-e"), ("⌃E".into(), "Ctrl+E".into()));
        assert_eq!(
            shown("ctrl-alt-shift-delete"),
            ("⌃⌥⇧⌦".into(), "Ctrl+Alt+Shift+Del".into())
        );
        assert_eq!(shown("shift-f10"), ("⇧F10".into(), "Shift+F10".into()));
    }
}
