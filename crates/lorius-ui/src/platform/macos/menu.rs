/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

//! The app's `NSMenu`, which shows the menus of the window that has the keyboard.

use std::cell::{Cell, OnceCell, RefCell};
use std::collections::BTreeMap;

use objc2::rc::Retained;
use objc2::runtime::{AnyObject, NSObject, ProtocolObject, Sel};
use objc2::{MainThreadOnly, define_class, msg_send, sel};
use objc2_app_kit::{
    NSApplication, NSControlStateValueOff, NSControlStateValueOn, NSEventModifierFlags, NSMenu,
    NSMenuDelegate, NSMenuItem, NSMenuItemValidation,
};
use objc2_foundation::{
    MainThreadMarker, NSBundle, NSDictionary, NSNumber, NSObjectProtocol, NSProcessInfo, NSString,
    NSUserDefaults,
};

use super::window::native;
use super::{KEY_PANELS, WINDOWS, dispatch, on_main};
use crate::behavior::menu::FilledMenu;
use crate::platform::queue::after_handler;
use crate::platform::{Event, Key, KeyEvent, MenuEntry, SystemAction, WindowEvent, WindowId};

struct Shown {
    window: WindowId,
    entries: Vec<MenuEntry>,
    /// One for each entry at the top.
    menus: Vec<Retained<NSMenu>>,
    /// By the ids of entries.
    items: Vec<Retained<NSMenuItem>>,
}

thread_local! {
    static BARS: RefCell<BTreeMap<WindowId, Vec<MenuEntry>>> = const { RefCell::new(BTreeMap::new()) };
    static SHOWN: RefCell<Option<Shown>> = const { RefCell::new(None) };
    static TARGET: OnceCell<Retained<Target>> = const { OnceCell::new() };
    /// AppKit is handling a key, and may look for it in the menus.
    static KEY_SENT: Cell<bool> = const { Cell::new(false) };
    /// How many menus of the bar are open.
    static OPEN: Cell<usize> = const { Cell::new(0) };
}

/// Keeps AppKit from adding an item of its own for full screen where the app has none.
pub(super) fn leave_out_full_screen() {
    let key = NSString::from_str("NSFullScreenMenuItemEverywhere");
    let off = NSNumber::new_bool(false);
    let defaults = NSDictionary::from_slices(&[&*key], &[off.as_ref() as &AnyObject]);
    unsafe { NSUserDefaults::standardUserDefaults().registerDefaults(&defaults) };
}

/// Runs `send`, which has AppKit handle a key that went down.
pub(super) fn sending_key(send: impl FnOnce()) {
    let outer = KEY_SENT.replace(true);
    send();
    KEY_SENT.set(outer);
}

pub(super) fn app_name() -> String {
    let bundle = NSBundle::mainBundle();
    let name = ["CFBundleDisplayName", "CFBundleName"]
        .into_iter()
        .find_map(|key| {
            let name = bundle.objectForInfoDictionaryKey(&NSString::from_str(key))?;
            name.downcast::<NSString>().ok()
        });
    name.unwrap_or_else(|| NSProcessInfo::processInfo().processName())
        .to_string()
}

pub(super) fn set(mtm: MainThreadMarker, window: WindowId, menus: &[MenuEntry]) {
    BARS.with_borrow_mut(|bars| bars.insert(window, menus.to_vec()));
    let shown = SHOWN.with_borrow(|shown| shown.as_ref().map(|shown| shown.window));
    if shown.is_none_or(|shown| shown == window) {
        show(mtm, window);
    }
}

/// Shows the menus of `window`, or of the one it is a panel of.
pub(super) fn show_for(mtm: MainThreadMarker, window: WindowId) {
    let parent = KEY_PANELS.with_borrow(|panels| {
        let mut panels = panels.iter();
        panels.find_map(|(&parent, stack)| stack.contains(&window).then_some(parent))
    });
    show(mtm, parent.unwrap_or(window));
}

pub(super) fn forget(window: WindowId) {
    BARS.with_borrow_mut(|bars| bars.remove(&window));
}

fn show(mtm: MainThreadMarker, window: WindowId) {
    let Some(entries) = BARS.with_borrow(|bars| bars.get(&window).cloned()) else {
        return;
    };
    let before = SHOWN.take();
    let kept = before.filter(|before| {
        let same = |(a, b): (&MenuEntry, &MenuEntry)| a.filled == b.filled;
        before.entries.len() == entries.len() && before.entries.iter().zip(&entries).all(same)
    });
    let shown = match kept {
        Some(before) => before.with(mtm, window, entries),
        None => Shown::new(mtm, window, entries),
    };
    SHOWN.set(Some(shown));
}

impl Shown {
    fn new(mtm: MainThreadMarker, window: WindowId, entries: Vec<MenuEntry>) -> Self {
        let app = NSApplication::sharedApplication(mtm);
        let bar = NSMenu::new(mtm);
        let (mut menus, mut items) = (Vec::new(), Vec::new());
        for entry in &entries {
            let item = make_item(mtm, entry, &mut items);
            bar.addItem(&item);
            let menu = item.submenu().unwrap_or_else(|| NSMenu::new(mtm));
            if entry.filled == Some(FilledMenu::Windows) {
                app.setWindowsMenu(Some(&menu));
            }
            menus.push(menu);
        }
        app.setMainMenu(Some(&bar));
        Self {
            window,
            entries,
            menus,
            items,
        }
    }

    /// Keeps the menus themselves, which may be open, and what AppKit added to them.
    fn with(self, mtm: MainThreadMarker, window: WindowId, entries: Vec<MenuEntry>) -> Self {
        let mut items = Vec::new();
        for ((menu, old), new) in self.menus.iter().zip(&self.entries).zip(&entries) {
            let top = self.items[old.id].clone();
            update(&top, new, Some(old));
            menu.setTitle(&NSString::from_str(&new.text));
            items.push(top);
            if has_same_shape(&old.submenu, &new.submenu) {
                update_all(&self.items, &old.submenu, &new.submenu, &mut items);
                continue;
            }
            for entry in &old.submenu {
                menu.removeItem(&self.items[entry.id]);
            }
            for (at, entry) in new.submenu.iter().enumerate() {
                let item = make_item(mtm, entry, &mut items);
                menu.insertItem_atIndex(&item, at as isize);
            }
        }
        Self {
            window,
            entries,
            menus: self.menus,
            items,
        }
    }
}

fn has_same_shape(a: &[MenuEntry], b: &[MenuEntry]) -> bool {
    a.len() == b.len()
        && a.iter().zip(b).all(|(a, b)| {
            a.separator == b.separator
                && a.filled == b.filled
                && a.submenu.is_empty() == b.submenu.is_empty()
                && has_same_shape(&a.submenu, &b.submenu)
        })
}

fn update_all(
    own: &[Retained<NSMenuItem>],
    old: &[MenuEntry],
    new: &[MenuEntry],
    items: &mut Vec<Retained<NSMenuItem>>,
) {
    for (old, new) in old.iter().zip(new) {
        let item = &own[old.id];
        update(item, new, Some(old));
        items.push(item.clone());
        update_all(own, &old.submenu, &new.submenu, items);
    }
}

/// Makes the item for `entry` with all that is in it, and adds those to `items` in the order of
/// their ids.
fn make_item(
    mtm: MainThreadMarker,
    entry: &MenuEntry,
    items: &mut Vec<Retained<NSMenuItem>>,
) -> Retained<NSMenuItem> {
    let item = if entry.separator {
        NSMenuItem::separatorItem(mtm)
    } else {
        NSMenuItem::new(mtm)
    };
    items.push(item.clone());
    if entry.separator {
        return item;
    }
    update(&item, entry, None);
    if entry.submenu.is_empty() && entry.filled.is_none() {
        return item;
    }
    let menu = NSMenu::initWithTitle(NSMenu::alloc(mtm), &NSString::from_str(&entry.text));
    for entry in &entry.submenu {
        menu.addItem(&make_item(mtm, entry, items));
    }
    if entry.filled == Some(FilledMenu::Services) {
        NSApplication::sharedApplication(mtm).setServicesMenu(Some(&menu));
    } else {
        let target = target(mtm);
        menu.setDelegate(Some(ProtocolObject::from_ref(&*target)));
    }
    item.setSubmenu(Some(&menu));
    item
}

/// Has `item` say what `entry` does, where that is not what `before` did.
fn update(item: &NSMenuItem, entry: &MenuEntry, before: Option<&MenuEntry>) {
    item.setTag(entry.id as isize);
    if entry.separator {
        return;
    }
    // AppKit changes some titles and keys itself, as those of what fills the screen.
    if before.is_none_or(|before| before.text != entry.text) {
        item.setTitle(&NSString::from_str(&entry.text));
    }
    if before.is_none_or(|before| before.shortcut != entry.shortcut) {
        let none = (String::new(), NSEventModifierFlags::empty());
        let (key, held) = entry.shortcut.as_ref().map_or(none, key_equivalent);
        item.setKeyEquivalent(&NSString::from_str(&key));
        item.setKeyEquivalentModifierMask(held);
    }
    item.setState(if entry.checked == Some(true) {
        NSControlStateValueOn
    } else {
        NSControlStateValueOff
    });
    if !entry.submenu.is_empty() || entry.filled.is_some() {
        return;
    }
    let of_system = entry.action.filter(|_| entry.by_system).map(selector);
    let target = of_system.is_none().then(|| target(item.mtm()));
    unsafe {
        item.setAction(Some(of_system.unwrap_or(sel!(choose:))));
        item.setTarget(target.as_ref().map(|target| target.as_ref()));
    }
}

fn selector(action: SystemAction) -> Sel {
    match action {
        SystemAction::About => sel!(orderFrontStandardAboutPanel:),
        SystemAction::Hide => sel!(hide:),
        SystemAction::HideOthers => sel!(hideOtherApplications:),
        SystemAction::ShowAll => sel!(unhideAllApplications:),
        SystemAction::BringAllToFront => sel!(arrangeInFront:),
        SystemAction::CloseWindow => sel!(performClose:),
        SystemAction::Minimize => sel!(performMiniaturize:),
        SystemAction::Zoom => sel!(performZoom:),
        SystemAction::ToggleFullScreen => sel!(toggleFullScreen:),
        SystemAction::Undo => sel!(undo:),
        SystemAction::Redo => sel!(redo:),
        SystemAction::Cut => sel!(cut:),
        SystemAction::Copy => sel!(copy:),
        SystemAction::Paste => sel!(paste:),
        SystemAction::SelectAll => sel!(selectAll:),
    }
}

/// As `NSMenuItem` wants it: function keys are characters of the private area.
fn key_equivalent(shortcut: &KeyEvent) -> (String, NSEventModifierFlags) {
    let mut held = shortcut.modifiers;
    let key = match &shortcut.key {
        Key::Character(typed) => {
            // Else Shift is what types it.
            held.shift &= typed.chars().any(char::is_alphabetic);
            typed.to_lowercase()
        }
        Key::Enter => "\r".into(),
        Key::Escape => "\u{1b}".into(),
        Key::Tab => "\t".into(),
        Key::Backspace => "\u{8}".into(),
        Key::Delete => "\u{f728}".into(),
        Key::Space => " ".into(),
        Key::Up => "\u{f700}".into(),
        Key::Down => "\u{f701}".into(),
        Key::Left => "\u{f702}".into(),
        Key::Right => "\u{f703}".into(),
        Key::Home => "\u{f729}".into(),
        Key::End => "\u{f72b}".into(),
        Key::PageUp => "\u{f72c}".into(),
        Key::PageDown => "\u{f72d}".into(),
        Key::Menu => "\u{f735}".into(),
        Key::F(number) => {
            let key = char::from_u32(0xf703 + u32::from(*number));
            key.map(String::from).unwrap_or_default()
        }
    };
    let flags = [
        (held.shift, NSEventModifierFlags::Shift),
        (held.control, NSEventModifierFlags::Control),
        (held.alt, NSEventModifierFlags::Option),
        (held.meta, NSEventModifierFlags::Command),
    ];
    let flags = flags.into_iter().filter(|(held, _)| *held);
    let flags = flags.fold(NSEventModifierFlags::empty(), |all, (_, flag)| all | flag);
    (key, flags)
}

/// Does `action` once the handler returns.
pub(super) fn perform(mtm: MainThreadMarker, window: WindowId, action: SystemAction) {
    after_handler(move || {
        let app = NSApplication::sharedApplication(mtm);
        let window = native(window);
        match (action, window) {
            (SystemAction::Minimize, Some(window)) => window.miniaturize(None),
            (SystemAction::Zoom, Some(window)) => window.zoom(None),
            (SystemAction::ToggleFullScreen, Some(window)) => window.toggleFullScreen(None),
            _ => {
                unsafe { app.sendAction_to_from(selector(action), None, None) };
            }
        }
    });
}

/// Whether a window that AppKit or another library made has the keyboard, which knows the
/// app's items only by the actions of AppKit.
fn is_key_foreign(mtm: MainThreadMarker) -> bool {
    let key = NSApplication::sharedApplication(mtm).keyWindow();
    key.is_some_and(|key| {
        WINDOWS.with_borrow(|windows| !windows.values().any(|open| open.window == key))
    })
}

fn find_entry(entries: &[MenuEntry], id: usize) -> Option<&MenuEntry> {
    entries.iter().find_map(|entry| {
        if entry.id == id {
            Some(entry)
        } else {
            find_entry(&entry.submenu, id)
        }
    })
}

/// The entry of `item`, without those in it, and the window it is of.
fn entry_of(item: &NSMenuItem) -> Option<(WindowId, MenuEntry)> {
    let id = usize::try_from(item.tag()).ok()?;
    SHOWN.with_borrow(|shown| {
        let shown = shown.as_ref()?;
        let entry = find_entry(&shown.entries, id)?;
        Some((shown.window, entry.clone()))
    })
}

fn is_valid(mtm: MainThreadMarker, item: &NSMenuItem) -> bool {
    let Some((_, entry)) = entry_of(item) else {
        return false;
    };
    if is_key_foreign(mtm)
        && let Some(action) = entry.action
    {
        let app = NSApplication::sharedApplication(mtm);
        return unsafe { app.targetForAction(selector(action)) }.is_some();
    }
    entry.enabled && (entry.bound || !KEY_SENT.get())
}

fn tell(mtm: MainThreadMarker, event: WindowEvent) {
    let shown = SHOWN.with_borrow(|shown| shown.as_ref().map(|shown| shown.window));
    if let Some(window) = shown {
        dispatch(mtm, Event::Window { window, event });
    }
}

fn target(mtm: MainThreadMarker) -> Retained<Target> {
    TARGET.with(|target| target.get_or_init(|| Target::new(mtm)).clone())
}

define_class!(
    // SAFETY: NSObject has no subclassing requirements, and the class does not implement Drop.
    #[unsafe(super = NSObject)]
    #[thread_kind = MainThreadOnly]
    struct Target;

    unsafe impl NSObjectProtocol for Target {}

    unsafe impl NSMenuItemValidation for Target {
        #[unsafe(method(validateMenuItem:))]
        fn validate(&self, item: &NSMenuItem) -> bool {
            is_valid(self.mtm(), item)
        }
    }

    unsafe impl NSMenuDelegate for Target {
        #[unsafe(method(menuNeedsUpdate:))]
        fn needs_update(&self, _menu: &NSMenu) {
            if !KEY_SENT.get() && OPEN.get() == 0 {
                tell(self.mtm(), WindowEvent::MenuOpening);
            }
        }

        #[unsafe(method(menuWillOpen:))]
        fn will_open(&self, _menu: &NSMenu) {
            // A key opened it.
            if KEY_SENT.replace(false) {
                tell(self.mtm(), WindowEvent::MenuOpening);
            }
            if OPEN.replace(OPEN.get() + 1) == 0 {
                tell(self.mtm(), WindowEvent::MenusHeld(true));
            }
        }

        #[unsafe(method(menuDidClose:))]
        fn did_close(&self, _menu: &NSMenu) {
            OPEN.set(OPEN.get().saturating_sub(1));
            // AppKit sends the action of the item chosen only after this.
            on_main(|mtm| {
                if OPEN.get() == 0 {
                    tell(mtm, WindowEvent::MenusHeld(false));
                }
            });
        }
    }

    impl Target {
        #[unsafe(method(choose:))]
        fn choose(&self, item: &NSMenuItem) {
            let Some((window, entry)) = entry_of(item) else {
                return;
            };
            if is_key_foreign(self.mtm())
                && let Some(action) = entry.action
            {
                let app = NSApplication::sharedApplication(self.mtm());
                unsafe { app.sendAction_to_from(selector(action), None, Some(item)) };
                return;
            }
            let event = WindowEvent::MenuChosen(entry.id);
            dispatch(self.mtm(), Event::Window { window, event });
        }
    }
);

impl Target {
    fn new(mtm: MainThreadMarker) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(());
        unsafe { msg_send![super(this), init] }
    }
}
