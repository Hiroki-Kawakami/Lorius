/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

//! A text being edited: its selection, the text an input method composes, and what undo goes
//! back to. Offsets are bytes of what shows, in which the composed text is; the text itself has
//! it only once it is settled.

pub(crate) mod change;
pub(crate) mod document;
pub(crate) mod motion;

use std::borrow::Cow;
use std::ops::Range;
use std::rc::Rc;

use change::{Change, Side};
use document::Document;
pub(crate) use motion::{Motion, Sight};
use motion::{Selection, word_at};

#[cfg(any(feature = "automation", windows))]
use crate::platform::{Key, KeyEvent};
use crate::text::lines::Spot;

/// What the system's text input asks a field to do with the keys it interpreted.
#[derive(Debug, Clone, PartialEq, Eq)]
// Not every system asks for all of it.
#[cfg_attr(windows, allow(dead_code))]
pub(crate) enum EditCommand {
    Move {
        motion: Motion,
        extend: bool,
    },
    Delete(Motion),
    SelectAll,
    /// Ends the line, or accepts a field of one line.
    Enter,
    Cancel,
    Tab {
        backward: bool,
    },
}

impl EditCommand {
    /// What `key` does in a field, where the system does not say.
    #[cfg(any(feature = "automation", windows))]
    pub(crate) fn of(event: &KeyEvent) -> Option<Self> {
        let motion = Motion::of(event)?;
        Some(match event.key {
            Key::Backspace | Key::Delete => Self::Delete(motion),
            _ => Self::Move {
                motion,
                extend: event.modifiers.shift,
            },
        })
    }

    pub(crate) fn needs_lines(&self) -> bool {
        match self {
            Self::Move { motion, .. } | Self::Delete(motion) => motion.needs_lines(),
            _ => false,
        }
    }
}

/// What an input method composes, shown in place of a part of the text.
#[derive(Debug, Clone)]
struct Composition {
    replaces: Range<usize>,
    text: String,
    selected: Range<usize>,
}

/// A text as it shows, which differs from the text itself by a change.
#[derive(Debug, Clone, Default)]
struct Shown {
    text: Rc<str>,
    change: Change,
}

/// What to undo or redo together.
#[derive(Debug, Clone)]
struct Step {
    /// Each after the ones that follow it.
    changes: Vec<Change>,
    selection: Selection,
}

#[derive(Debug, Clone, Default)]
pub(crate) struct TextEdit {
    document: Document,
    selection: Selection,
    composition: Option<Composition>,
    shown: Shown,
    undo: Vec<Step>,
    redo: Vec<Step>,
    /// The last change was typing, which the next typing undoes together with.
    typing: bool,
}

impl TextEdit {
    pub(crate) fn new(text: &str) -> Self {
        let mut edit = Self {
            document: Document::new(text),
            selection: Selection::at(text.len()),
            ..Self::default()
        };
        edit.show();
        edit
    }

    /// Without what is composed.
    pub(crate) fn text(&self) -> Cow<'_, str> {
        self.document.read(0..self.document.len())
    }

    /// Counts changes of the text itself.
    pub(crate) fn revision(&self) -> u64 {
        self.document.revision()
    }

    pub(crate) fn shown(&self) -> &Rc<str> {
        &self.shown.text
    }

    /// Start first.
    pub(crate) fn selection(&self) -> Range<usize> {
        match &self.composition {
            Some(composition) => {
                let Range { start, end } = composition.selected;
                self.composed_at(start)..self.composed_at(end)
            }
            None => self.selection.range(),
        }
    }

    pub(crate) fn selected_text(&self) -> &str {
        &self.shown.text[self.selection()]
    }

    pub(crate) fn caret(&self) -> Spot {
        match &self.composition {
            Some(composition) => Spot::at(self.composed_at(composition.selected.end)),
            None => self.selection.head,
        }
    }

    /// What is composed.
    pub(crate) fn marked(&self) -> Option<Range<usize>> {
        let composition = self.composition.as_ref()?;
        Some(self.composed_at(0)..self.composed_at(composition.text.len()))
    }

    /// Where byte `at` of what is composed shows.
    fn composed_at(&self, at: usize) -> usize {
        let replaced = self.composition.as_ref().map_or(0, |c| c.replaces.start);
        self.shown.change.map(replaced, Side::Before) + at
    }

    fn show(&mut self) {
        let change = self.composition.as_ref().map(|composition| {
            Change::replace(composition.replaces.clone(), composition.text.clone())
        });
        let change = change.unwrap_or_default();
        let text = self.text();
        let text = if change.is_empty() {
            Rc::from(text)
        } else {
            let mut shown = Document::new(&text);
            shown.apply(&change);
            Rc::from(shown.read(0..shown.len()))
        };
        self.shown = Shown { text, change };
    }

    /// Where `range` of what shows is in the text itself, with all of what is composed where
    /// it reaches into that.
    fn in_document(&self, range: Range<usize>) -> Range<usize> {
        let clamp = |at: usize| self.shown.text.floor_char_boundary(at);
        let (start, end) = (clamp(range.start), clamp(range.end.max(range.start)));
        let back = &self.shown.change;
        back.map_back(start, Side::Before)..back.map_back(end, Side::After)
    }

    /// Puts `text` in place of `range` of the text itself.
    fn change(&mut self, range: Range<usize>, text: &str, typing: bool) {
        let end = range.start + text.len();
        if self.document.read(range.clone()) != *text {
            let back = self.document.apply(&Change::replace(range, text));
            self.redo.clear();
            match self.undo.last_mut() {
                Some(step) if typing && self.typing => step.add(back),
                _ => self.undo.push(Step {
                    changes: vec![back],
                    selection: self.selection,
                }),
            }
        }
        self.typing = typing;
        self.composition = None;
        self.selection = Selection::at(end);
        self.show();
    }

    /// Takes over a change made elsewhere, keeping in place what is selected and composed and
    /// what undo goes back to.
    pub(crate) fn take(&mut self, change: &Change) {
        for steps in [&mut self.undo, &mut self.redo] {
            let mut over = change.clone();
            for step in steps.iter_mut().rev() {
                step.rebase(&mut over);
            }
            steps.retain(|step| !step.changes.is_empty());
        }
        self.document.apply(change);
        let before = |at| change.map(at, Side::Before);
        self.selection = self.selection.mapped(before);
        if let Some(Composition { replaces, .. }) = &mut self.composition {
            let start = change.map(replaces.start, Side::After);
            *replaces = start..before(replaces.end).max(start);
        }
        self.typing = false;
        self.show();
    }

    /// Takes a text set from outside, and forgets what undo would restore.
    pub(crate) fn replace_all(&mut self, text: &str) {
        self.undo.clear();
        self.redo.clear();
        let change = Change::between(&self.text(), text);
        self.take(&change);
    }

    /// Types `text` over the selection, or over the composed text, which it ends.
    pub(crate) fn insert(&mut self, text: &str) {
        let composed = self.composition.take().map(|c| c.replaces);
        let range = composed.unwrap_or_else(|| self.selection.range());
        self.change(range, text, true);
    }

    /// Pastes `text` over the selection, as one undo step of its own.
    pub(crate) fn paste(&mut self, text: &str) {
        self.settle();
        self.change(self.selection.range(), text, false);
    }

    /// Shows `text` as what an input method composes, over the selection or what it composed
    /// before, with `selected` of it marked; empty, it ends composing.
    pub(crate) fn compose(&mut self, text: &str, selected: Range<usize>) {
        if text.is_empty() {
            self.insert("");
            return;
        }
        let composed = self.composition.take().map(|c| c.replaces);
        let clamp = |at: usize| text.floor_char_boundary(at);
        self.composition = Some(Composition {
            replaces: composed.unwrap_or_else(|| self.selection.range()),
            text: text.into(),
            selected: clamp(selected.start)..clamp(selected.end),
        });
        self.show();
    }

    /// Puts `text` in place of `range`: typed, or with `selected`, as what an input method
    /// composes. What was composed and is not in the range is settled.
    pub(crate) fn replace(
        &mut self,
        range: Range<usize>,
        text: &str,
        selected: Option<Range<usize>>,
    ) {
        let around = |m: &Range<usize>| range.start <= m.start && m.end <= range.end;
        if self.marked().is_some_and(|marked| !around(&marked)) {
            self.settle();
        }
        let range = self.in_document(range);
        self.composition = None;
        self.selection = Selection::new(range.start, range.end);
        match selected {
            Some(selected) => self.compose(text, selected),
            None => self.insert(text),
        }
    }

    /// Selects `range`, which what is typed or composed next replaces.
    pub(crate) fn pick(&mut self, range: Range<usize>) {
        self.settle();
        let clamp = |at: usize| self.document.boundary(at);
        self.selection = Selection::new(clamp(range.start), clamp(range.end));
    }

    /// Keeps the composed text as typed.
    pub(crate) fn settle(&mut self) {
        if let Some(composition) = self.composition.take() {
            self.change(composition.replaces, &composition.text, true);
        }
    }

    pub(crate) fn move_caret(&mut self, motion: Motion, extend: bool, sight: Option<Sight>) {
        self.settle();
        self.typing = false;
        self.selection = self.selection.moved(motion, extend, &self.document, sight);
    }

    /// Deletes the selection, or from the caret as far as `motion` goes.
    pub(crate) fn delete(&mut self, motion: Motion, sight: Option<Sight>) {
        self.settle();
        let range = self.selection.deleted(motion, &self.document, sight);
        if !range.is_empty() {
            self.change(range, "", false);
        }
    }

    pub(crate) fn select_all(&mut self) {
        self.pick(0..usize::MAX);
        self.typing = false;
    }

    /// Puts the caret at `spot`, or with `extend` moves the selection's end there.
    pub(crate) fn place(&mut self, spot: Spot, extend: bool) {
        self.settle();
        self.typing = false;
        let at = self.document.boundary(spot.at);
        self.selection = self.selection.placed(Spot { at, ..spot }, extend);
    }

    /// Has the caret at the start or the end of what is selected, for the selection to change
    /// there.
    pub(crate) fn take_end(&mut self, start: bool) {
        let Range { start: from, end } = self.selection.range();
        let (anchor, head) = if start { (end, from) } else { (from, end) };
        self.selection = Selection::new(anchor, head);
    }

    /// Moves the end of the selection the caret is at to `spot`, leaving something selected.
    pub(crate) fn select_to(&mut self, spot: Spot) {
        if spot.at != self.selection.anchor {
            self.place(spot, true);
        }
    }

    /// Selects the word at `at`, or the run of other characters there.
    pub(crate) fn select_word(&mut self, at: usize) {
        self.settle();
        let range = word_at(&self.document, self.document.boundary(at));
        self.typing = false;
        self.pick(range);
    }

    /// Selects the paragraph at `at`, with the line break after it.
    pub(crate) fn select_paragraph(&mut self, at: usize) {
        self.settle();
        let paragraph = self.document.paragraph(self.document.boundary(at));
        let end = self.document.paragraph_after(paragraph.end);
        self.typing = false;
        self.pick(paragraph.start..end.unwrap_or(paragraph.end));
    }

    pub(crate) fn can_undo(&self) -> bool {
        self.composition.is_some() || !self.undo.is_empty()
    }

    pub(crate) fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    pub(crate) fn undo(&mut self) {
        // Composing is what was done last.
        if self.composition.take().is_none()
            && let Some(step) = self.undo.pop()
        {
            let back = self.go_back(step);
            self.redo.push(back);
        }
        self.show();
    }

    pub(crate) fn redo(&mut self) {
        self.settle();
        if let Some(step) = self.redo.pop() {
            let back = self.go_back(step);
            self.undo.push(back);
            self.show();
        }
    }

    /// Returns the way back from there.
    fn go_back(&mut self, step: Step) -> Step {
        let changes = step.changes.iter().rev();
        let back = Step {
            changes: changes.map(|change| self.document.apply(change)).collect(),
            selection: self.selection,
        };
        self.selection = step.selection;
        self.typing = false;
        back
    }
}

impl Step {
    /// Adds what takes back typing that went on after this.
    fn add(&mut self, back: Change) {
        if let Some(last) = self.changes.last_mut()
            && let ([before], [after]) = (last.splices(), back.splices())
            && before.range.end == after.range.start
            && after.text.is_empty()
        {
            let range = before.range.start..after.range.end;
            *last = Change::replace(range, before.text.clone());
        } else {
            self.changes.push(back);
        }
    }

    /// Makes the step one for the text that `over` leaves, and `over` one for the text that the
    /// step leaves.
    fn rebase(&mut self, over: &mut Change) {
        for change in self.changes.iter_mut().rev() {
            let next = over.rebased(change, true);
            *change = change.rebased(over, false);
            *over = next;
        }
        self.changes.retain(|change| !change.is_empty());
        self.selection = self.selection.mapped(|at| over.map(at, Side::Before));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::style::TextStyle;
    use crate::text::FixedShaper;
    use crate::text::lines::{Lines, Setting};

    #[test]
    fn typing_replaces_the_selection_and_undoes_as_one() {
        let mut edit = TextEdit::new("Scene");
        edit.select_all();
        for typed in ["W", "i", "d", "e"] {
            edit.insert(typed);
        }
        edit.move_caret(Motion::Left, false, None);
        edit.insert("!");
        assert_eq!(edit.text(), "Wid!e");
        edit.undo();
        assert_eq!(edit.text(), "Wide", "moving split the typing");
        edit.undo();
        assert_eq!((&*edit.text(), edit.selection()), ("Scene", 0..5));
        edit.redo();
        assert_eq!(edit.text(), "Wide");
        edit.redo();
        assert_eq!((&*edit.text(), edit.caret().at), ("Wid!e", 4));
    }

    #[test]
    fn motions_step_over_characters_and_words() {
        let mut edit = TextEdit::new("日本 語 two-words");
        edit.move_caret(Motion::WordLeft, false, None);
        edit.move_caret(Motion::WordLeft, true, None);
        assert_eq!(edit.selected_text(), "two-");
        edit.move_caret(Motion::Left, false, None);
        assert_eq!(&edit.text()[edit.caret().at..], "two-words", "to the start");
        edit.delete(Motion::WordLeft, None);
        assert_eq!(edit.text(), "日本 two-words");
        edit.move_caret(Motion::Start, false, None);
        edit.move_caret(Motion::WordRight, false, None);
        edit.delete(Motion::Left, None);
        assert_eq!(edit.text(), "日 two-words");
    }

    #[test]
    fn a_step_crosses_a_whole_emoji() {
        let mut edit = TextEdit::new("a👨‍👩‍👧");
        edit.delete(Motion::Left, None);
        assert_eq!(edit.text(), "a");
    }

    #[test]
    fn motions_go_on_past_line_breaks() {
        let mut edit = TextEdit::new("one\r\n\ntwo");
        edit.move_caret(Motion::ParagraphStart, false, None);
        assert_eq!(edit.caret().at, 6);
        edit.move_caret(Motion::Left, false, None);
        edit.move_caret(Motion::Left, false, None);
        assert_eq!(edit.caret().at, 3, "a line break is one step");
        edit.move_caret(Motion::Right, false, None);
        assert_eq!(edit.caret().at, 5);
        edit.move_caret(Motion::WordLeft, false, None);
        assert_eq!(edit.caret().at, 0);
        edit.move_caret(Motion::WordRight, false, None);
        edit.move_caret(Motion::WordRight, false, None);
        assert_eq!(edit.caret().at, 9);
        edit.place(Spot::at(3), false);
        edit.delete(Motion::ParagraphEnd, None);
        assert_eq!(edit.text(), "one\ntwo", "it joins the lines");
        edit.select_paragraph(1);
        assert_eq!(edit.selected_text(), "one\n");
    }

    #[test]
    fn carets_keep_their_aim_going_up_and_down() {
        let style = TextStyle {
            size: 10.0,
            line_height: 12.0,
            ..TextStyle::default()
        };
        let text = "one two three\nx\nlonger";
        let setting = Setting {
            width: Some(40.0),
            ..Setting::new(&style)
        };
        let lines = Lines::lay(&mut FixedShaper, text, &setting, None);
        let sight = Some(Sight {
            lines: &lines,
            page: 3,
        });
        let mut edit = TextEdit::new(text);
        let mut go = |motion| {
            edit.move_caret(motion, false, sight);
            edit.caret().at
        };
        assert_eq!(go(Motion::LineStart), 16);
        assert_eq!(go(Motion::LineEnd), 22);
        assert_eq!(go(Motion::Left), 21);
        assert_eq!(go(Motion::Up), 15);
        assert_eq!(go(Motion::Up), 13);
        assert_eq!(go(Motion::Up), 5);
        assert_eq!(go(Motion::Up), 0, "past the first line");
        assert_eq!(go(Motion::PageDown), 21);
        assert_eq!(go(Motion::PageUp), 5);
        assert_eq!(go(Motion::LineEnd), 8);
        assert!(edit.caret().ends_line);
        edit.move_caret(Motion::LineStart, true, sight);
        assert_eq!(edit.selected_text(), "one two ");
    }

    #[test]
    fn composing_text_stays_marked_until_typed() {
        let mut edit = TextEdit::new("A");
        edit.compose("に", 3..3);
        edit.compose("日本", 0..6);
        assert_eq!((&**edit.shown(), edit.marked()), ("A日本", Some(1..7)));
        assert_eq!((&*edit.text(), edit.selection()), ("A", 1..7));
        edit.insert("日本");
        assert_eq!((&*edit.text(), edit.marked()), ("A日本", None));
        edit.undo();
        assert_eq!(edit.text(), "A", "composing undoes with the typing it ends");
        edit.compose("x", 1..1);
        edit.compose("", 0..0);
        assert_eq!((&**edit.shown(), edit.marked()), ("A", None));
    }

    #[test]
    fn text_typed_before_can_be_composed_anew() {
        let mut edit = TextEdit::new("貴社の記者");
        edit.replace(9..15, "汽車", Some(0..6));
        assert_eq!(
            (&**edit.shown(), edit.marked()),
            ("貴社の汽車", Some(9..15))
        );
        edit.replace(9..15, "帰社", None);
        assert_eq!((&*edit.text(), edit.caret().at), ("貴社の帰社", 15));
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
        assert_eq!(edit.caret().at, 6);
        edit.undo();
        assert_eq!(edit.text(), "日本", "nothing to undo across it");
        edit.place(Spot::at(6), false);
        edit.replace_all("a日本");
        assert_eq!(edit.caret().at, 7);
    }

    #[test]
    fn changes_from_elsewhere_leave_the_rest_alone() {
        let mut edit = TextEdit::new("one two");
        edit.insert("!");
        edit.place(Spot::at(4), false);
        edit.insert("x");
        edit.compose("か", 3..3);
        // Someone writes in front, and takes away what was typed first.
        let mut change = Change::replace(0..0, "zero ");
        change.push(8..9, "");
        edit.take(&change);
        assert_eq!(&**edit.shown(), "zero one xかtwo");
        assert_eq!(edit.marked(), Some(10..13));
        edit.insert("か");
        assert_eq!(edit.text(), "zero one xかtwo");
        edit.undo();
        assert_eq!(edit.text(), "zero one xtwo");
        edit.undo();
        assert_eq!((&*edit.text(), edit.caret().at), ("zero one two", 9));
        edit.undo();
        assert_eq!(edit.text(), "zero one two");
        edit.redo();
        assert_eq!(edit.text(), "zero one xtwo");
    }
}
