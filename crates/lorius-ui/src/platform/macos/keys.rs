/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

use objc2_app_kit::{NSEvent, NSEventModifierFlags};

use crate::behavior::edit::{EditCommand, Motion};
use crate::platform::{Key, Modifiers};

pub(super) fn modifiers_of(flags: NSEventModifierFlags) -> Modifiers {
    Modifiers {
        shift: flags.contains(NSEventModifierFlags::Shift),
        control: flags.contains(NSEventModifierFlags::Control),
        alt: flags.contains(NSEventModifierFlags::Option),
        meta: flags.contains(NSEventModifierFlags::Command),
    }
}

/// Keys that type nothing are told apart by their virtual key codes, which do not depend on the
/// layout; the others by what they type.
pub(super) fn key_of(event: &NSEvent) -> Option<Key> {
    let named = match event.keyCode() {
        36 | 76 => Key::Enter,
        53 => Key::Escape,
        48 => Key::Tab,
        51 => Key::Backspace,
        117 => Key::Delete,
        49 => Key::Space,
        126 => Key::Up,
        125 => Key::Down,
        123 => Key::Left,
        124 => Key::Right,
        115 => Key::Home,
        119 => Key::End,
        116 => Key::PageUp,
        121 => Key::PageDown,
        122 => Key::F(1),
        120 => Key::F(2),
        99 => Key::F(3),
        118 => Key::F(4),
        96 => Key::F(5),
        97 => Key::F(6),
        98 => Key::F(7),
        100 => Key::F(8),
        101 => Key::F(9),
        109 => Key::F(10),
        103 => Key::F(11),
        111 => Key::F(12),
        _ => {
            let characters = event.charactersIgnoringModifiers()?.to_string();
            let mut chars = characters.chars();
            let c = chars.next()?;
            // Dead keys type nothing, and function keys type characters of the private area.
            if chars.next().is_some() || c.is_control() || ('\u{f700}'..='\u{f8ff}').contains(&c) {
                return None;
            }
            return Some(Key::Character(c.to_string()));
        }
    };
    Some(named)
}

/// What a text-editing command of AppKit's key bindings asks of a field.
pub(super) fn edit_command(selector: &str) -> Option<EditCommand> {
    if let Some(moved) = selector.strip_suffix("AndModifySelection:") {
        let motion = motion_of(moved)?;
        return Some(EditCommand::Move {
            motion,
            extend: true,
        });
    }
    let command = selector.strip_suffix(':')?;
    if let Some(motion) = motion_of(command) {
        return Some(EditCommand::Move {
            motion,
            extend: false,
        });
    }
    Some(match command {
        "deleteBackward" | "deleteBackwardByDecomposingPreviousCharacter" => {
            EditCommand::Delete(Motion::Left)
        }
        "deleteForward" => EditCommand::Delete(Motion::Right),
        "deleteWordBackward" => EditCommand::Delete(Motion::WordLeft),
        "deleteWordForward" => EditCommand::Delete(Motion::WordRight),
        "deleteToBeginningOfLine" => EditCommand::Delete(Motion::LineStart),
        "deleteToEndOfLine" => EditCommand::Delete(Motion::LineEnd),
        "deleteToBeginningOfParagraph" => EditCommand::Delete(Motion::ParagraphStart),
        "deleteToEndOfParagraph" => EditCommand::Delete(Motion::ParagraphEnd),
        "selectAll" => EditCommand::SelectAll,
        "insertNewline" | "insertLineBreak" | "insertNewlineIgnoringFieldEditor" => {
            EditCommand::Enter
        }
        "cancelOperation" => EditCommand::Cancel,
        "insertTab" => EditCommand::Tab { backward: false },
        "insertBacktab" => EditCommand::Tab { backward: true },
        _ => return None,
    })
}

fn motion_of(command: &str) -> Option<Motion> {
    Some(match command {
        "moveLeft" | "moveBackward" => Motion::Left,
        "moveRight" | "moveForward" => Motion::Right,
        "moveWordLeft" | "moveWordBackward" => Motion::WordLeft,
        "moveWordRight" | "moveWordForward" => Motion::WordRight,
        "moveUp" => Motion::Up,
        "moveDown" => Motion::Down,
        "pageUp" => Motion::PageUp,
        "pageDown" => Motion::PageDown,
        "moveToBeginningOfLine" | "moveToLeftEndOfLine" => Motion::LineStart,
        "moveToEndOfLine" | "moveToRightEndOfLine" => Motion::LineEnd,
        "moveToBeginningOfParagraph" | "moveParagraphBackward" => Motion::ParagraphStart,
        "moveToEndOfParagraph" | "moveParagraphForward" => Motion::ParagraphEnd,
        "moveToBeginningOfDocument" => Motion::Start,
        "moveToEndOfDocument" => Motion::End,
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn commands_move_extend_and_delete() {
        let moving = |motion, extend| Some(EditCommand::Move { motion, extend });
        assert_eq!(edit_command("moveLeft:"), moving(Motion::Left, false));
        assert_eq!(
            edit_command("moveUpAndModifySelection:"),
            moving(Motion::Up, true)
        );
        assert_eq!(
            edit_command("deleteWordBackward:"),
            Some(EditCommand::Delete(Motion::WordLeft))
        );
        assert_eq!(edit_command("noop:"), None);
    }
}
