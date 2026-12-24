/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

//! The text of a one-line field being edited: its selection, the text an input method composes,
//! and what undo goes back to. Offsets are bytes.

use std::ops::Range;

#[cfg(any(feature = "automation", windows))]
use crate::platform::{Key, KeyEvent};
use crate::text::cluster;

/// Where the caret goes, or how far a deletion reaches.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Motion {
    Left,
    Right,
    WordLeft,
    WordRight,
    Start,
    End,
}

/// What the system's text input asks a field to do with the keys it interpreted.
#[derive(Debug, Clone, PartialEq, Eq)]
// Not every system asks for all of it.
#[cfg_attr(windows, allow(dead_code))]
pub(crate) enum EditCommand {
    Move { motion: Motion, extend: bool },
    Delete(Motion),
    SelectAll,
    Submit,
    Cancel,
    Tab { backward: bool },
}

impl EditCommand {
    /// What `key` does in a field, where the system does not say.
    #[cfg(any(feature = "automation", windows))]
    pub(crate) fn of(event: &KeyEvent) -> Option<Self> {
        let modifiers = event.modifiers;
        let word = modifiers.alt || modifiers.control;
        let motion = match event.key {
            Key::Left | Key::Backspace if modifiers.meta => Motion::Start,
            Key::Right if modifiers.meta => Motion::End,
            Key::Left | Key::Backspace if word => Motion::WordLeft,
            Key::Right | Key::Delete if word => Motion::WordRight,
            Key::Left | Key::Backspace => Motion::Left,
            Key::Right | Key::Delete => Motion::Right,
            Key::Home | Key::Up => Motion::Start,
            Key::End | Key::Down => Motion::End,
            _ => return None,
        };
        Some(match event.key {
            Key::Backspace | Key::Delete => Self::Delete(motion),
            _ => Self::Move {
                motion,
                extend: modifiers.shift,
            },
        })
    }
}

#[derive(Debug, Clone, PartialEq)]
struct Snapshot {
    text: String,
    anchor: usize,
    head: usize,
}

#[derive(Debug, Clone, Default)]
pub(crate) struct TextEdit {
    text: String,
    /// Where the selection started, and where it reaches: the caret.
    anchor: usize,
    head: usize,
    marked: Option<Range<usize>>,
    undo: Vec<Snapshot>,
    redo: Vec<Snapshot>,
    /// The last change was typing, which the next typing undoes together with.
    typing: bool,
}

fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

impl TextEdit {
    pub(crate) fn new(text: &str) -> Self {
        Self {
            text: text.into(),
            anchor: text.len(),
            head: text.len(),
            ..Self::default()
        }
    }

    pub(crate) fn text(&self) -> &str {
        &self.text
    }

    /// Start first.
    pub(crate) fn selection(&self) -> Range<usize> {
        self.anchor.min(self.head)..self.anchor.max(self.head)
    }

    pub(crate) fn selected_text(&self) -> &str {
        &self.text[self.selection()]
    }

    pub(crate) fn caret(&self) -> usize {
        self.head
    }

    pub(crate) fn marked(&self) -> Option<Range<usize>> {
        self.marked.clone()
    }

    /// Takes text set from outside, keeping the selection where it still fits and forgetting
    /// what undo would restore.
    pub(crate) fn replace_all(&mut self, text: &str) {
        let clamp = |at: usize| text.floor_char_boundary(at.min(text.len()));
        *self = Self {
            text: text.into(),
            anchor: clamp(self.anchor),
            head: clamp(self.head),
            ..Self::default()
        };
    }

    fn snapshot(&self) -> Snapshot {
        Snapshot {
            text: self.text.clone(),
            anchor: self.anchor,
            head: self.head,
        }
    }

    fn restore(&mut self, snapshot: Snapshot) {
        self.text = snapshot.text;
        self.anchor = snapshot.anchor;
        self.head = snapshot.head;
        self.marked = None;
        self.typing = false;
    }

    fn remember(&mut self, typing: bool) {
        if !(typing && self.typing) {
            self.undo.push(self.snapshot());
            self.redo.clear();
        }
        self.typing = typing;
    }

    fn splice(&mut self, range: Range<usize>, with: &str) {
        let at = range.start + with.len();
        self.text.replace_range(range, with);
        self.anchor = at;
        self.head = at;
    }

    /// Types `text` over the selection, or over the composed text, which it ends.
    pub(crate) fn insert(&mut self, text: &str) {
        let range = self.marked.take().unwrap_or_else(|| self.selection());
        self.remember(true);
        self.splice(range, text);
    }

    /// Pastes `text` over the selection, as one undo step of its own.
    pub(crate) fn paste(&mut self, text: &str) {
        self.unmark();
        self.remember(false);
        self.splice(self.selection(), text);
    }

    /// Shows `text` as what an input method composes, over the selection or what it composed
    /// before, with `selected` of it marked; empty, it ends composing.
    pub(crate) fn set_marked(&mut self, text: &str, selected: Range<usize>) {
        let range = self.marked.take().unwrap_or_else(|| {
            self.remember(true);
            self.selection()
        });
        let start = range.start;
        self.splice(range, text);
        if !text.is_empty() {
            let clamp = |at: usize| start + text.floor_char_boundary(at.min(text.len()));
            self.anchor = clamp(selected.start);
            self.head = clamp(selected.end);
            self.marked = Some(start..start + text.len());
        }
    }

    /// Selects `range`, which what is typed or composed next replaces.
    pub(crate) fn pick(&mut self, range: Range<usize>) {
        let clamp = |at: usize| self.text.floor_char_boundary(at.min(self.text.len()));
        let (start, end) = (clamp(range.start), clamp(range.end));
        self.marked = None;
        self.anchor = start;
        self.head = end;
    }

    /// Keeps the composed text as typed.
    pub(crate) fn unmark(&mut self) {
        if let Some(range) = self.marked.take() {
            self.anchor = range.end;
            self.head = range.end;
        }
    }

    fn word_left(&self, from: usize) -> usize {
        let before = self.text[..from].trim_end_matches(|c| !is_word(c));
        before.trim_end_matches(is_word).len()
    }

    fn word_right(&self, from: usize) -> usize {
        let after = self.text[from..].trim_start_matches(|c| !is_word(c));
        self.text.len() - after.trim_start_matches(is_word).len()
    }

    fn target(&self, motion: Motion) -> usize {
        match motion {
            Motion::Left => cluster::before(&self.text, self.head),
            Motion::Right => cluster::after(&self.text, self.head),
            Motion::WordLeft => self.word_left(self.head),
            Motion::WordRight => self.word_right(self.head),
            Motion::Start => 0,
            Motion::End => self.text.len(),
        }
    }

    pub(crate) fn move_caret(&mut self, motion: Motion, extend: bool) {
        let selection = self.selection();
        let to = match motion {
            Motion::Left if !extend && !selection.is_empty() => selection.start,
            Motion::Right if !extend && !selection.is_empty() => selection.end,
            _ => self.target(motion),
        };
        self.place(to, extend);
    }

    /// Deletes the selection, or from the caret as far as `motion` goes.
    pub(crate) fn delete(&mut self, motion: Motion) {
        let mut range = self.selection();
        if range.is_empty() {
            let to = self.target(motion);
            range = self.head.min(to)..self.head.max(to);
        }
        if !range.is_empty() {
            self.remember(false);
            self.splice(range, "");
        }
    }

    pub(crate) fn select_all(&mut self) {
        self.typing = false;
        self.anchor = 0;
        self.head = self.text.len();
    }

    /// Puts the caret at `at`, or with `extend` moves the selection's end there.
    pub(crate) fn place(&mut self, at: usize, extend: bool) {
        self.typing = false;
        self.head = self.text.floor_char_boundary(at.min(self.text.len()));
        if !extend {
            self.anchor = self.head;
        }
    }

    /// Has the caret at the start or the end of what is selected, for the selection to change
    /// there.
    pub(crate) fn take_end(&mut self, start: bool) {
        let Range { start: from, end } = self.selection();
        (self.anchor, self.head) = if start { (end, from) } else { (from, end) };
    }

    /// Moves the end of the selection the caret is at to `at`, leaving something selected.
    pub(crate) fn select_to(&mut self, at: usize) {
        if at != self.anchor {
            self.place(at, true);
        }
    }

    /// Selects the word at `at`, or the run of other characters there.
    pub(crate) fn select_word(&mut self, at: usize) {
        self.typing = false;
        let (before, after) = self.text.split_at(at.min(self.text.len()));
        let next = after.chars().next().or_else(|| before.chars().next_back());
        let word = next.is_some_and(is_word);
        let same = |c: char| is_word(c) == word;
        self.anchor = before.trim_end_matches(same).len();
        self.head = self.text.len() - after.trim_start_matches(same).len();
    }

    pub(crate) fn undo(&mut self) {
        if let Some(snapshot) = self.undo.pop() {
            self.redo.push(self.snapshot());
            self.restore(snapshot);
        }
    }

    pub(crate) fn redo(&mut self) {
        if let Some(snapshot) = self.redo.pop() {
            self.undo.push(self.snapshot());
            self.restore(snapshot);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typing_replaces_the_selection_and_undoes_as_one() {
        let mut edit = TextEdit::new("Scene");
        edit.select_all();
        for typed in ["W", "i", "d", "e"] {
            edit.insert(typed);
        }
        edit.move_caret(Motion::Left, false);
        edit.insert("!");
        assert_eq!(edit.text(), "Wid!e");
        edit.undo();
        assert_eq!(edit.text(), "Wide", "moving split the typing");
        edit.undo();
        assert_eq!((edit.text(), edit.selection()), ("Scene", 0..5));
        edit.redo();
        assert_eq!(edit.text(), "Wide");
    }

    #[test]
    fn motions_step_over_characters_and_words() {
        let mut edit = TextEdit::new("日本 語 two-words");
        edit.move_caret(Motion::WordLeft, false);
        edit.move_caret(Motion::WordLeft, true);
        assert_eq!(edit.selected_text(), "two-");
        edit.move_caret(Motion::Left, false);
        assert_eq!(&edit.text()[edit.caret()..], "two-words", "to the start");
        edit.delete(Motion::WordLeft);
        assert_eq!(edit.text(), "日本 two-words");
        edit.move_caret(Motion::Start, false);
        edit.move_caret(Motion::WordRight, false);
        edit.delete(Motion::Left);
        assert_eq!(edit.text(), "日 two-words");
    }

    #[test]
    fn a_step_crosses_a_whole_emoji() {
        let mut edit = TextEdit::new("a👨‍👩‍👧");
        edit.delete(Motion::Left);
        assert_eq!(edit.text(), "a");
    }

    #[test]
    fn composing_text_stays_marked_until_typed() {
        let mut edit = TextEdit::new("A");
        edit.set_marked("に", 3..3);
        edit.set_marked("日本", 0..6);
        assert_eq!((edit.text(), edit.marked()), ("A日本", Some(1..7)));
        assert_eq!(edit.selection(), 1..7);
        edit.insert("日本");
        assert_eq!((edit.text(), edit.marked()), ("A日本", None));
        edit.undo();
        assert_eq!(edit.text(), "A", "composing undoes with the typing it ends");
        edit.set_marked("x", 1..1);
        edit.set_marked("", 0..0);
        assert_eq!((edit.text(), edit.marked()), ("A", None));
    }

    #[test]
    fn text_typed_before_can_be_composed_anew() {
        let mut edit = TextEdit::new("貴社の記者");
        edit.pick(9..15);
        edit.set_marked("汽車", 0..6);
        assert_eq!((edit.text(), edit.marked()), ("貴社の汽車", Some(9..15)));
        edit.insert("帰社");
        assert_eq!((edit.text(), edit.caret()), ("貴社の帰社", 15));
        edit.undo();
        assert_eq!(edit.text(), "貴社の記者");
    }

    #[test]
    fn words_are_selected_where_clicked() {
        let mut edit = TextEdit::new("lower third");
        for (at, word) in [(2, "lower"), (5, " "), (11, "third")] {
            edit.select_word(at);
            assert_eq!(edit.selected_text(), word);
        }
    }

    #[test]
    fn text_from_outside_keeps_the_caret_where_it_fits() {
        let mut edit = TextEdit::new("日本語");
        edit.insert("x");
        edit.replace_all("日本");
        assert_eq!(edit.caret(), 6);
        edit.undo();
        assert_eq!(edit.text(), "日本", "nothing to undo across it");
    }
}
