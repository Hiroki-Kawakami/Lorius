/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

use windows::Win32::Foundation::{LPARAM, WPARAM};
use windows::Win32::UI::Input::KeyboardAndMouse::*;

use crate::platform::{Key, KeyEvent, Modifiers};

fn is_down(key: VIRTUAL_KEY) -> bool {
    unsafe { GetKeyState(i32::from(key.0)) < 0 }
}

pub(super) fn modifiers() -> Modifiers {
    Modifiers {
        shift: is_down(VK_SHIFT),
        control: is_down(VK_CONTROL),
        alt: is_down(VK_MENU),
        meta: is_down(VK_LWIN) || is_down(VK_RWIN),
    }
}

/// The key of a message such as `WM_KEYDOWN`; `None` for dead keys and those without a name.
pub(super) fn key_of(wparam: WPARAM, lparam: LPARAM) -> Option<KeyEvent> {
    let virtual_key = VIRTUAL_KEY(wparam.0 as u16);
    let mut modifiers = modifiers();
    let named = named(virtual_key);
    let scan_code = (lparam.0 >> 16) as u32 & 0xff;
    let extended = lparam.0 & (1 << 24) != 0;
    let place = named.clone().or_else(|| {
        let us = us_character(scan_code).filter(|_| !extended)?;
        Some(Key::Character(us.into()))
    });
    let key = named.or_else(|| {
        // AltGr shows as Control and Alt, and picks another character instead of asking for a
        // shortcut.
        if is_down(VK_RMENU)
            && modifiers.control
            && let Some(typed) = character(virtual_key, scan_code, &[VK_SHIFT, VK_CONTROL, VK_MENU])
        {
            modifiers.control = false;
            modifiers.alt = false;
            return Some(Key::Character(typed));
        }
        character(virtual_key, scan_code, &[VK_SHIFT]).map(Key::Character)
    })?;
    let (was_down, goes_up) = (lparam.0 & (1 << 30) != 0, lparam.0 & (1 << 31) != 0);
    Some(KeyEvent {
        key,
        modifiers,
        place,
        repeat: was_down && !goes_up,
    })
}

/// What the key with `scan_code` types on a keyboard for US English.
fn us_character(scan_code: u32) -> Option<char> {
    /// From scan code 2 on, with spaces for keys that are none.
    const KEYS: &[u8] = b"1234567890-=  qwertyuiop[]  asdfghjkl;'` \\zxcvbnm,./";
    let at = usize::try_from(scan_code.checked_sub(2)?).ok()?;
    let key = KEYS.get(at).map(|&key| char::from(key));
    key.filter(|&key| key != ' ')
}

fn named(key: VIRTUAL_KEY) -> Option<Key> {
    Some(match key {
        VK_RETURN => Key::Enter,
        VK_ESCAPE => Key::Escape,
        VK_TAB => Key::Tab,
        VK_BACK => Key::Backspace,
        VK_DELETE => Key::Delete,
        VK_SPACE => Key::Space,
        VK_UP => Key::Up,
        VK_DOWN => Key::Down,
        VK_LEFT => Key::Left,
        VK_RIGHT => Key::Right,
        VK_HOME => Key::Home,
        VK_END => Key::End,
        VK_PRIOR => Key::PageUp,
        VK_NEXT => Key::PageDown,
        VK_APPS => Key::Menu,
        VIRTUAL_KEY(code @ 0x70..=0x7b) => Key::F((code - 0x6f) as u8),
        _ => return None,
    })
}

/// What the key types in the layout in use while those of `held` that are down count.
fn character(key: VIRTUAL_KEY, scan_code: u32, held: &[VIRTUAL_KEY]) -> Option<String> {
    /// Leaves dead keys pressed before as they are.
    const KEEP_STATE: u32 = 1 << 2;
    let mut state = [0; 256];
    for &held in held.iter().filter(|&&held| is_down(held)) {
        state[usize::from(held.0)] = 0x80;
    }
    let mut typed = [0; 8];
    let count = unsafe {
        let layout = GetKeyboardLayout(0);
        let key = u32::from(key.0);
        ToUnicodeEx(key, scan_code, &state, &mut typed, KEEP_STATE, Some(layout))
    };
    // Negative for a dead key.
    let typed = String::from_utf16(typed.get(..usize::try_from(count).ok()?)?).ok()?;
    let mut chars = typed.chars();
    let only = chars.next().filter(|c| !c.is_control())?;
    chars.next().is_none().then(|| only.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scan_codes_tell_places() {
        let codes = [0x02, 0x0d, 0x10, 0x1b, 0x1e, 0x28, 0x29, 0x2b, 0x2c, 0x35];
        let keys = codes.map(us_character).map(Option::unwrap);
        assert_eq!(String::from_iter(keys), "1=q]a'`\\z/");
        for none in [0, 1, 0x0e, 0x1c, 0x1d, 0x2a, 0x36, 0x48] {
            assert_eq!(us_character(none), None);
        }
    }

    #[test]
    fn keys_that_type_nothing_have_names() {
        assert_eq!(named(VK_F1), Some(Key::F(1)));
        assert_eq!(named(VK_F12), Some(Key::F(12)));
        assert_eq!(named(VK_NEXT), Some(Key::PageDown));
        assert_eq!(named(VK_A), None);
    }
}
