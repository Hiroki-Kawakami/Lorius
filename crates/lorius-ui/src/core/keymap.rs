/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

//! Named actions, and the keymap that binds keystrokes to them in contexts.

use std::any::{Any, TypeId};
use std::rc::Rc;

use crate::platform::{Key, KeyEvent, Modifiers};

/// Something the user can ask for with a key. Elements handle it with
/// [`on_action`](crate::InteractExt::on_action).
pub trait Action: Clone + PartialEq + 'static {}

/// Declares actions without arguments: `actions![Save, Open];`.
#[macro_export]
macro_rules! actions {
    ($($(#[$meta:meta])* $name:ident),* $(,)?) => {
        $(
            $(#[$meta])*
            #[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
            pub struct $name;

            impl $crate::Action for $name {}
        )*
    };
}

actions![
    FocusNext,
    FocusPrevious,
    FocusLeft,
    FocusRight,
    FocusUp,
    FocusDown,
    /// Moves the focus to the first item of a collection, and selects it.
    FocusFirst,
    /// Moves the focus to the last item of a collection, and selects it.
    FocusLast,
    /// Moves the focus among items by as much as shows at once, and selects the one it comes to.
    FocusPageUp,
    /// Moves the focus among items by as much as shows at once, and selects the one it comes to.
    FocusPageDown,
    /// Moves the focus among items, and selects those from where selecting started.
    ExtendLeft,
    /// Moves the focus among items, and selects those from where selecting started.
    ExtendRight,
    /// Moves the focus among items, and selects those from where selecting started.
    ExtendUp,
    /// Moves the focus among items, and selects those from where selecting started.
    ExtendDown,
    /// Opens the item of a collection with the focus.
    OpenItem,
    /// Drops the focus.
    Blur,
    /// Presses the button with the focus, or turns what has it on or off.
    Activate,
    /// Takes the next of the choices with the focus.
    ChooseNext,
    /// Takes the previous of the choices with the focus.
    ChoosePrevious,
    /// Takes the first of the choices with the focus.
    ChooseFirst,
    /// Takes the last of the choices with the focus.
    ChooseLast,
    /// Asks for the tab after the one shown. An app that has tabs handles it.
    NextTab,
    /// Asks for the tab before the one shown. An app that has tabs handles it.
    PreviousTab,
    /// Moves the slider with the focus a step on.
    Increase,
    /// Moves the slider with the focus a step back.
    Decrease,
    /// Moves the slider with the focus to its start.
    ToMinimum,
    /// Moves the slider with the focus to its end.
    ToMaximum,
    /// Opens the context menu of what has the focus or is around it.
    OpenMenu,
    /// Opens what goes with the item of a menu with the focus.
    OpenSubmenu,
    /// Closes the submenu with the focus.
    CloseSubmenu,
    /// Takes the popover or dialog with the focus away.
    Dismiss,
    /// Accepts what a field, popover or dialog holds. Where nothing in a dialog handles it, it
    /// presses what [`confirms`](crate::InteractExt::confirms).
    Confirm,
    /// Gives up editing a field.
    Cancel,
    /// Ends the line in a field of many lines.
    NewLine,
    Copy,
    Cut,
    Paste,
    SelectAll,
    Undo,
    Redo,
    Quit,
    /// Moves the keyboard to the menu bar in the window, or back from there.
    FocusMenuBar,
    /// Goes to the menu after the one of a menu bar that is open or has the focus.
    NextMenu,
    /// Goes to the menu before the one of a menu bar that is open or has the focus.
    PreviousMenu,
    /// Asks for the app's settings. The app handles it.
    Settings,
    /// Asks for something new, such as a document. The app handles it.
    New,
    /// Asks to open something. The app handles it.
    Open,
    /// The app handles it.
    Save,
    /// Asks to save under another name. The app handles it.
    SaveAs,
    /// The app handles it.
    Print,
    /// Asks for what searches. The app handles it.
    Find,
    /// Closes the window, which may refuse as when the user closes it.
    CloseWindow,
    Minimize,
    /// Makes the window as large as is of use, or as it was before.
    Zoom,
    /// Has the window fill the screen, or be as it was before.
    ToggleFullScreen,
    /// Tells of the app. Where the system does not do that by itself, the app handles it.
    About,
    /// Hides the app, where the system can.
    Hide,
    /// Hides the other apps, where the system can.
    HideOthers,
    /// Shows all apps that are hidden, where the system can.
    ShowAll,
    /// Brings all windows of the app to the front, where the system can.
    BringAllToFront,
];

pub(crate) trait AnyAction {
    fn as_any(&self) -> &dyn Any;
    fn action_type(&self) -> TypeId;
    fn is_same(&self, other: &dyn AnyAction) -> bool;
}

impl<A: Action> AnyAction for A {
    fn as_any(&self) -> &dyn Any {
        self
    }

    fn action_type(&self) -> TypeId {
        TypeId::of::<A>()
    }

    fn is_same(&self, other: &dyn AnyAction) -> bool {
        other.as_any().downcast_ref() == Some(self)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Keystroke(pub(crate) KeyEvent);

impl Keystroke {
    pub(crate) fn parse(text: &str) -> Result<Self, String> {
        let (prefix, key) = match text.strip_suffix('-') {
            Some(prefix) => (prefix.strip_suffix('-').unwrap_or(prefix), "-"),
            None => text.rsplit_once('-').unwrap_or(("", text)),
        };
        let mut modifiers = Modifiers::default();
        for modifier in prefix.split('-').filter(|m| !m.is_empty()) {
            match modifier {
                "mod" => {
                    modifiers.control |= Modifiers::SHORTCUT.control;
                    modifiers.meta |= Modifiers::SHORTCUT.meta;
                }
                "ctrl" => modifiers.control = true,
                "alt" => modifiers.alt = true,
                "shift" => modifiers.shift = true,
                "meta" => modifiers.meta = true,
                _ => return Err(format!("\"{text}\": unknown modifier {modifier}")),
            }
        }
        let key = match key {
            "enter" => Key::Enter,
            "escape" => Key::Escape,
            "tab" => Key::Tab,
            "backspace" => Key::Backspace,
            "delete" => Key::Delete,
            "space" => Key::Space,
            "up" => Key::Up,
            "down" => Key::Down,
            "left" => Key::Left,
            "right" => Key::Right,
            "home" => Key::Home,
            "end" => Key::End,
            "pageup" => Key::PageUp,
            "pagedown" => Key::PageDown,
            "menu" => Key::Menu,
            _ => {
                let number = key.strip_prefix('f').and_then(|n| n.parse().ok());
                let mut chars = key.chars();
                match (number, chars.next(), chars.next()) {
                    (Some(n @ 1..=12), _, _) => Key::F(n),
                    (_, Some(c), None) if modifiers.shift && !c.is_lowercase() => {
                        return Err(format!(
                            "\"{text}\": write the character Shift types instead"
                        ));
                    }
                    (_, Some(c), None) if modifiers.shift => {
                        Key::Character(c.to_uppercase().collect())
                    }
                    (_, Some(c), None) => Key::Character(c.into()),
                    _ => return Err(format!("\"{text}\": unknown key {key}")),
                }
            }
        };
        Ok(Self(KeyEvent { key, modifiers }))
    }

    /// Shift does not count for keys that type a character, which tells it by itself.
    fn matches(&self, event: &KeyEvent) -> bool {
        let modifiers = |of: &KeyEvent| Modifiers {
            shift: of.modifiers.shift && !matches!(of.key, Key::Character(_)),
            ..of.modifiers
        };
        self.0.key == event.key && modifiers(&self.0) == modifiers(event)
    }
}

/// When a binding applies: context names with `!`, `&&`, `||` and parentheses, or nothing for
/// everywhere.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Predicate {
    Always,
    Name(String),
    Not(Box<Predicate>),
    And(Box<Predicate>, Box<Predicate>),
    Or(Box<Predicate>, Box<Predicate>),
}

type DepthOf<'a> = dyn Fn(&str) -> Option<usize> + 'a;

impl Predicate {
    fn parse(text: &str) -> Result<Self, String> {
        let tokens = tokenize(text)?;
        if tokens.is_empty() {
            return Ok(Self::Always);
        }
        let mut parser = Parser { tokens, at: 0 };
        let predicate = parser.or().map_err(|e| format!("\"{text}\": {e}"))?;
        match parser.tokens.get(parser.at) {
            Some(token) => Err(format!("\"{text}\": unexpected {token:?}")),
            None => Ok(predicate),
        }
    }

    /// `depth_of` gives the depth of a context on the focus path.
    fn holds(&self, depth_of: &DepthOf) -> bool {
        match self {
            Self::Always => true,
            Self::Name(name) => depth_of(name).is_some(),
            Self::Not(p) => !p.holds(depth_of),
            Self::And(a, b) => a.holds(depth_of) && b.holds(depth_of),
            Self::Or(a, b) => a.holds(depth_of) || b.holds(depth_of),
        }
    }

    /// The depth of the deepest context it asks for.
    fn depth(&self, depth_of: &DepthOf) -> Option<usize> {
        match self {
            Self::Always | Self::Not(_) => None,
            Self::Name(name) => depth_of(name),
            Self::And(a, b) | Self::Or(a, b) => a.depth(depth_of).max(b.depth(depth_of)),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Token {
    Name(String),
    Not,
    And,
    Or,
    Open,
    Close,
}

fn tokenize(text: &str) -> Result<Vec<Token>, String> {
    let mut tokens = Vec::new();
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        tokens.push(match c {
            c if c.is_whitespace() => continue,
            '!' => Token::Not,
            '(' => Token::Open,
            ')' => Token::Close,
            '&' | '|' => {
                if chars.next() != Some(c) {
                    return Err(format!("\"{text}\": {c} must be doubled"));
                }
                if c == '&' { Token::And } else { Token::Or }
            }
            c if c.is_alphanumeric() || c == '_' => {
                let mut name = String::from(c);
                while let Some(c) = chars.next_if(|c| c.is_alphanumeric() || *c == '_') {
                    name.push(c);
                }
                Token::Name(name)
            }
            c => return Err(format!("\"{text}\": unexpected {c}")),
        });
    }
    Ok(tokens)
}

struct Parser {
    tokens: Vec<Token>,
    at: usize,
}

impl Parser {
    fn take(&mut self, token: &Token) -> bool {
        let found = self.tokens.get(self.at) == Some(token);
        self.at += usize::from(found);
        found
    }

    fn or(&mut self) -> Result<Predicate, String> {
        let mut left = self.and()?;
        while self.take(&Token::Or) {
            left = Predicate::Or(Box::new(left), Box::new(self.and()?));
        }
        Ok(left)
    }

    fn and(&mut self) -> Result<Predicate, String> {
        let mut left = self.not()?;
        while self.take(&Token::And) {
            left = Predicate::And(Box::new(left), Box::new(self.not()?));
        }
        Ok(left)
    }

    fn not(&mut self) -> Result<Predicate, String> {
        let token = self.tokens.get(self.at).cloned();
        self.at += 1;
        match token {
            Some(Token::Not) => Ok(Predicate::Not(Box::new(self.not()?))),
            Some(Token::Name(name)) => Ok(Predicate::Name(name)),
            Some(Token::Open) => {
                let inner = self.or()?;
                if self.take(&Token::Close) {
                    Ok(inner)
                } else {
                    Err("missing )".into())
                }
            }
            Some(token) => Err(format!("unexpected {token:?}")),
            None => Err("ends early".into()),
        }
    }
}

struct Binding {
    keystroke: Keystroke,
    context: Predicate,
    action: Rc<dyn AnyAction>,
}

/// Keystrokes bound to actions, each in a context. When a key goes down, the bindings whose
/// context holds on the way from the root to the focus are tried, those naming a deeper context
/// first, then those bound later, until an element handles the action.
#[derive(Default)]
pub struct Keymap {
    bindings: Vec<Binding>,
}

/// A keymap with nothing bound.
pub fn keymap() -> Keymap {
    Keymap::default()
}

impl Keymap {
    /// `keystroke` is such as `mod-shift-s`, `space` or `!`, where `mod` is the modifier
    /// shortcuts use on the system. `context` is such as `Editor && !TextInput`, or empty for
    /// everywhere. Panics when either does not parse.
    pub fn bind(mut self, keystroke: &str, action: impl Action, context: &str) -> Self {
        self.bindings.push(Binding {
            keystroke: Keystroke::parse(keystroke).unwrap_or_else(|e| panic!("keystroke {e}")),
            context: Predicate::parse(context).unwrap_or_else(|e| panic!("context {e}")),
            action: Rc::new(action),
        });
        self
    }

    pub(crate) fn defaults() -> Self {
        let redo = if Modifiers::SHORTCUT.meta {
            "mod-shift-z"
        } else {
            "mod-y"
        };
        // Windows has no key to quit an app, only Alt+F4 to close a window.
        let quit = if cfg!(windows) {
            keymap()
        } else {
            keymap().bind("mod-q", Quit, "")
        };
        let menu = if cfg!(target_os = "macos") {
            quit.bind("ctrl-enter", OpenMenu, "")
        } else {
            quit.bind("menu", OpenMenu, "")
                .bind("shift-f10", OpenMenu, "")
        };
        let tabs = if cfg!(target_os = "macos") {
            menu.bind("mod-}", NextTab, "")
                .bind("mod-{", PreviousTab, "")
        } else {
            menu.bind("ctrl-pagedown", NextTab, "")
                .bind("ctrl-pageup", PreviousTab, "")
        };
        let window = if cfg!(target_os = "macos") {
            tabs.bind("mod-w", CloseWindow, "")
                .bind("mod-m", Minimize, "")
                .bind("ctrl-mod-f", ToggleFullScreen, "")
                .bind("mod-h", Hide, "")
                .bind("alt-mod-h", HideOthers, "")
        } else {
            tabs.bind("alt-f4", CloseWindow, "")
                .bind("f11", ToggleFullScreen, "")
        };
        window
            .bind("mod-,", Settings, "")
            .bind("mod-n", New, "")
            .bind("mod-o", Open, "")
            .bind("mod-s", Save, "")
            .bind("mod-shift-s", SaveAs, "")
            .bind("mod-p", Print, "")
            .bind("mod-f", Find, "")
            .bind("mod-x", Cut, "")
            .bind("mod-v", Paste, "")
            .bind("mod-z", Undo, "")
            .bind(redo, Redo, "")
            .bind("f10", FocusMenuBar, "")
            .bind("ctrl-tab", NextTab, "")
            .bind("ctrl-shift-tab", PreviousTab, "")
            .bind("tab", FocusNext, "")
            .bind("shift-tab", FocusPrevious, "")
            .bind("escape", Blur, "")
            .bind("mod-c", Copy, "")
            .bind("mod-a", SelectAll, "")
            .bind("down", FocusNext, "Popover && !TextInput")
            .bind("up", FocusPrevious, "Popover && !TextInput")
            .bind("right", NextMenu, "Popover && !TextInput")
            .bind("left", PreviousMenu, "Popover && !TextInput")
            .bind("right", NextMenu, "MenuBar")
            .bind("left", PreviousMenu, "MenuBar")
            .bind("down", Activate, "MenuBar")
            .bind("up", Activate, "MenuBar")
            .bind("space", Activate, "MenuBar")
            .bind("enter", Activate, "MenuBar")
            .bind("escape", Dismiss, "MenuBar")
            .bind("right", OpenSubmenu, "Popover && !TextInput")
            .bind("left", CloseSubmenu, "Popover && !TextInput")
            .bind("left", FocusLeft, "Collection && !TextInput")
            .bind("right", FocusRight, "Collection && !TextInput")
            .bind("up", FocusUp, "Collection && !TextInput")
            .bind("down", FocusDown, "Collection && !TextInput")
            .bind("home", FocusFirst, "Collection && !TextInput")
            .bind("end", FocusLast, "Collection && !TextInput")
            .bind("pageup", FocusPageUp, "Collection && !TextInput")
            .bind("pagedown", FocusPageDown, "Collection && !TextInput")
            .bind("shift-left", ExtendLeft, "Collection && !TextInput")
            .bind("shift-right", ExtendRight, "Collection && !TextInput")
            .bind("shift-up", ExtendUp, "Collection && !TextInput")
            .bind("shift-down", ExtendDown, "Collection && !TextInput")
            .bind("mod-a", SelectAll, "Collection && !TextInput")
            .bind("enter", OpenItem, "Collection && !TextInput && !Dialog")
            .bind("escape", Dismiss, "Popover")
            .bind("enter", Confirm, "Popover")
            .bind("space", Activate, "Button && !TextInput")
            .bind("enter", Activate, "Button && !TextInput && !Dialog")
            .bind("space", Activate, "DropDown")
            .bind("enter", Activate, "DropDown && !Dialog")
            .bind("down", Activate, "DropDown")
            .bind("up", Activate, "DropDown")
            .bind("space", Activate, "Toggle")
            .bind("space", Activate, "Choice")
            .bind("right", ChooseNext, "Choice")
            .bind("down", ChooseNext, "Choice")
            .bind("left", ChoosePrevious, "Choice")
            .bind("up", ChoosePrevious, "Choice")
            .bind("home", ChooseFirst, "Choice")
            .bind("end", ChooseLast, "Choice")
            .bind("right", ChooseNext, "Tabs")
            .bind("left", ChoosePrevious, "Tabs")
            .bind("home", ChooseFirst, "Tabs")
            .bind("end", ChooseLast, "Tabs")
            .bind("right", Increase, "Slider")
            .bind("up", Increase, "Slider")
            .bind("left", Decrease, "Slider")
            .bind("down", Decrease, "Slider")
            .bind("home", ToMinimum, "Slider")
            .bind("end", ToMaximum, "Slider")
            .bind("enter", Confirm, "TextInput")
            .bind("enter", NewLine, "TextArea")
            .bind("shift-enter", NewLine, "TextArea")
            .bind("mod-enter", Confirm, "TextArea")
            .bind("escape", Cancel, "TextInput")
            .bind("mod-c", Copy, "TextInput")
            .bind("mod-x", Cut, "TextInput")
            .bind("mod-v", Paste, "TextInput")
            .bind("mod-a", SelectAll, "TextInput")
            .bind("mod-z", Undo, "TextInput")
            .bind(redo, Redo, "TextInput")
    }

    /// The bindings of `later` come after those of `self`.
    pub(crate) fn then(mut self, later: Self) -> Self {
        self.bindings.extend(later.bindings);
        self
    }

    /// The actions bound to `event`, in the order to try them. `contexts` are those on the
    /// focus path with their depths.
    pub(crate) fn matching(
        &self,
        event: &KeyEvent,
        contexts: &[(usize, Rc<str>)],
    ) -> Vec<Rc<dyn AnyAction>> {
        let depth_of = |name: &str| depth_in(contexts, name);
        let mut matched: Vec<_> = self
            .bindings
            .iter()
            .enumerate()
            .filter(|(_, b)| b.keystroke.matches(event) && b.context.holds(&depth_of))
            .map(|(order, b)| (b.context.depth(&depth_of), order, &b.action))
            .collect();
        matched.sort_by_key(|&(depth, order, _)| std::cmp::Reverse((depth, order)));
        matched
            .into_iter()
            .map(|(_, _, action)| Rc::clone(action))
            .collect()
    }

    /// The keystroke that brings `action` about, those whose context holds first, but none that
    /// does something else now. `acts` tells whether anything would handle an action.
    pub(crate) fn keystroke_of(
        &self,
        action: &dyn AnyAction,
        contexts: &[(usize, Rc<str>)],
        acts: &dyn Fn(&dyn AnyAction) -> bool,
    ) -> Option<Keystroke> {
        let depth_of = |name: &str| depth_in(contexts, name);
        let mut bound: Vec<_> = self
            .bindings
            .iter()
            .enumerate()
            .filter(|(_, b)| b.action.is_same(action))
            .map(|(order, b)| {
                let holds = b.context.holds(&depth_of);
                let depth = b.context.depth(&depth_of).filter(|_| holds);
                (holds, depth, order, &b.keystroke)
            })
            .collect();
        bound.sort_by_key(|&(holds, depth, order, _)| std::cmp::Reverse((holds, depth, order)));
        let own = bound.into_iter().map(|(.., keystroke)| keystroke);
        let mut own = own.filter(|keystroke| {
            let matching = self.matching(&keystroke.0, contexts);
            let first = matching.into_iter().find(|bound| acts(&**bound));
            first.is_none_or(|first| first.is_same(action))
        });
        own.next().cloned()
    }
}

fn depth_in(contexts: &[(usize, Rc<str>)], name: &str) -> Option<usize> {
    let named = contexts
        .iter()
        .rfind(|(_, context)| context.split(' ').any(|context| context == name));
    named.map(|(depth, _)| *depth)
}

#[cfg(test)]
mod tests {
    use super::*;

    actions![First, Second, Third];

    fn key(text: &str) -> KeyEvent {
        Keystroke::parse(text).unwrap().0
    }

    #[test]
    fn keystrokes_parse() {
        let shifted = key("ctrl-shift-k");
        assert_eq!(shifted.key, Key::Character("K".into()));
        assert!(shifted.modifiers.control);
        assert_eq!(key("ctrl--").key, Key::Character("-".into()));
        assert!(key("ctrl--").modifiers.control);
        assert_eq!(key("-").key, Key::Character("-".into()));
        assert_eq!(key("f12").key, Key::F(12));
        assert_eq!(key("f").key, Key::Character("f".into()));
        assert_eq!(key("mod-s").modifiers, Modifiers::SHORTCUT);
        for wrong in ["shift-1", "hyper-a", "ab", "f13", ""] {
            assert!(Keystroke::parse(wrong).is_err(), "{wrong}");
        }
    }

    #[test]
    fn shift_counts_only_for_keys_that_type_nothing() {
        let typed = KeyEvent {
            key: Key::Character("!".into()),
            modifiers: Modifiers {
                shift: true,
                ..Modifiers::default()
            },
        };
        assert!(Keystroke(key("!")).matches(&typed));
        assert!(!Keystroke(key("tab")).matches(&key("shift-tab")));
    }

    #[test]
    fn predicates_parse_and_hold() {
        let on = |names: &'static [&'static str]| {
            move |name: &str| names.iter().position(|n| *n == name)
        };
        let p = Predicate::parse("List && !(TextInput || Menu)").unwrap();
        assert!(p.holds(&on(&["List"])));
        assert!(!p.holds(&on(&["List", "TextInput"])));
        assert!(!p.holds(&on(&["Menu"])));
        for wrong in ["A &", "(A", "A B", "&&"] {
            assert!(Predicate::parse(wrong).is_err(), "{wrong}");
        }
    }

    #[test]
    fn deeper_contexts_then_later_bindings_come_first() {
        let keymap = keymap()
            .bind("space", First, "")
            .bind("space", Second, "Window")
            .bind("space", Third, "Window && List")
            .bind("space", First, "TextInput");
        let contexts = [(0, "Window".into()), (2, "List".into())];
        let types: Vec<TypeId> = keymap
            .matching(&key("space"), &contexts)
            .iter()
            .map(|action| action.action_type())
            .collect();
        assert_eq!(
            types,
            [
                TypeId::of::<Third>(),
                TypeId::of::<Second>(),
                TypeId::of::<First>()
            ]
        );
        assert!(keymap.matching(&key("enter"), &contexts).is_empty());
    }

    #[test]
    fn the_keystroke_of_an_action_is_one_that_does_it() {
        #[derive(Clone, PartialEq)]
        struct Level(u8);
        impl Action for Level {}

        let keymap = keymap()
            .bind("ctrl-1", Level(1), "")
            .bind("ctrl-2", Level(2), "")
            .bind("ctrl-a", First, "")
            .bind("ctrl-b", First, "List")
            .bind("ctrl-c", Second, "")
            .bind("ctrl-c", Third, "");
        let shown = |action: &dyn AnyAction, contexts: &[(usize, Rc<str>)], third: bool| {
            let acts = |action: &dyn AnyAction| third || !action.as_any().is::<Third>();
            keymap.keystroke_of(action, contexts, &acts)
        };
        let is = |text: &str| Some(Keystroke(key(text)));
        assert_eq!(shown(&Level(2), &[], true), is("ctrl-2"));
        assert_eq!(shown(&First, &[], true), is("ctrl-a"));
        assert_eq!(shown(&First, &[(1, "List".into())], true), is("ctrl-b"));
        assert_eq!(shown(&Second, &[], true), None);
        assert_eq!(shown(&Second, &[], false), is("ctrl-c"));
    }
}
