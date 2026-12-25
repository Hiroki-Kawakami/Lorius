/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

//! Where a selection goes as the caret moves in a text. Offsets are bytes.

use std::ops::Range;

use super::document::Document;
#[cfg(any(feature = "automation", windows))]
use crate::platform::{Key, KeyEvent};
use crate::text::cluster;
use crate::text::lines::{Lines, Spot};

/// Where the caret goes, or how far a deletion reaches. Lines are those that show.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
// Not every system asks for all of it.
#[cfg_attr(windows, allow(dead_code))]
pub(crate) enum Motion {
    Left,
    Right,
    Up,
    Down,
    PageUp,
    PageDown,
    WordLeft,
    WordRight,
    LineStart,
    LineEnd,
    ParagraphStart,
    ParagraphEnd,
    Start,
    End,
}

impl Motion {
    /// Whether it goes by lines, for which the text must be laid out as it is.
    pub(crate) fn needs_lines(self) -> bool {
        use Motion::*;
        matches!(self, Up | Down | PageUp | PageDown | LineStart | LineEnd)
    }

    /// Where `event` moves the caret, or how far it deletes, where the system does not say.
    #[cfg(any(feature = "automation", windows))]
    pub(crate) fn of(event: &KeyEvent) -> Option<Self> {
        let modifiers = event.modifiers;
        let word = modifiers.alt || modifiers.control;
        Some(match event.key {
            Key::Left | Key::Backspace if modifiers.meta => Self::LineStart,
            Key::Right if modifiers.meta => Self::LineEnd,
            Key::Up if modifiers.meta => Self::Start,
            Key::Down if modifiers.meta => Self::End,
            Key::Home if modifiers.control => Self::Start,
            Key::End if modifiers.control => Self::End,
            Key::Left | Key::Backspace if word => Self::WordLeft,
            Key::Right | Key::Delete if word => Self::WordRight,
            Key::Left | Key::Backspace => Self::Left,
            Key::Right | Key::Delete => Self::Right,
            Key::Up => Self::Up,
            Key::Down => Self::Down,
            Key::PageUp => Self::PageUp,
            Key::PageDown => Self::PageDown,
            Key::Home => Self::LineStart,
            Key::End => Self::LineEnd,
            _ => return None,
        })
    }
}

/// The lines a caret moves in, and how many of them show at once.
#[derive(Clone, Copy)]
pub(crate) struct Sight<'a> {
    pub(crate) lines: &'a Lines,
    pub(crate) page: usize,
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub(crate) struct Selection {
    /// Where it started, and where it reaches: the caret.
    pub(crate) anchor: usize,
    pub(crate) head: Spot,
    /// How far across the caret aims at as it moves up and down.
    aim: Option<f32>,
}

fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

fn left(document: &Document, from: usize) -> usize {
    let start = document.paragraph(from).start;
    if from == start {
        return document.paragraph_before(start).unwrap_or(0);
    }
    start + cluster::before(&document.read(start..from), from - start)
}

fn right(document: &Document, from: usize) -> usize {
    let Range { start, end } = document.paragraph(from);
    if from >= end {
        return document.paragraph_after(end).unwrap_or(document.len());
    }
    start + cluster::after(&document.read(start..end), from - start)
}

fn word_left(document: &Document, mut from: usize) -> usize {
    loop {
        let start = document.paragraph(from).start;
        let text = document.read(start..from);
        let words = text.trim_end_matches(|c| !is_word(c));
        if !words.is_empty() {
            return start + words.trim_end_matches(is_word).len();
        }
        match document.paragraph_before(start) {
            Some(end) => from = end,
            None => return 0,
        }
    }
}

fn word_right(document: &Document, mut from: usize) -> usize {
    loop {
        let end = document.paragraph(from).end;
        let text = document.read(from..end);
        let words = text.trim_start_matches(|c| !is_word(c));
        if !words.is_empty() {
            return end - words.trim_start_matches(is_word).len();
        }
        match document.paragraph_after(end) {
            Some(start) => from = start,
            None => return document.len(),
        }
    }
}

/// The word at `at`, or the run of other characters there.
pub(super) fn word_at(document: &Document, at: usize) -> Range<usize> {
    let paragraph = document.paragraph(at);
    let before = document.read(paragraph.start..at);
    let after = document.read(at..paragraph.end);
    let next = after.chars().next().or_else(|| before.chars().next_back());
    let word = next.is_some_and(is_word);
    let same = |c: char| is_word(c) == word;
    let start = paragraph.start + before.trim_end_matches(same).len();
    start..paragraph.end - after.trim_start_matches(same).len()
}

impl Selection {
    pub(crate) fn new(anchor: usize, head: usize) -> Self {
        Self {
            anchor,
            head: Spot::at(head),
            aim: None,
        }
    }

    pub(crate) fn at(at: usize) -> Self {
        Self::new(at, at)
    }

    /// Start first.
    pub(crate) fn range(&self) -> Range<usize> {
        self.anchor.min(self.head.at)..self.anchor.max(self.head.at)
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.anchor == self.head.at
    }

    /// With the caret at `head`, and with `extend` still from where it started.
    pub(crate) fn placed(self, head: Spot, extend: bool) -> Self {
        Self {
            anchor: if extend { self.anchor } else { head.at },
            head,
            aim: None,
        }
    }

    pub(crate) fn mapped(self, map: impl Fn(usize) -> usize) -> Self {
        Self::new(map(self.anchor), map(self.head.at))
    }

    /// Where the caret goes by `motion`, and what it aims at from then on. Without lines, the
    /// text counts as one.
    pub(crate) fn target(
        &self,
        motion: Motion,
        document: &Document,
        sight: Option<Sight>,
    ) -> (Spot, Option<f32>) {
        let from = self.head.at;
        let at = match motion {
            Motion::Left => left(document, from),
            Motion::Right => right(document, from),
            Motion::WordLeft => word_left(document, from),
            Motion::WordRight => word_right(document, from),
            Motion::ParagraphStart => document.paragraph(from).start,
            Motion::ParagraphEnd => document.paragraph(from).end,
            Motion::Start => 0,
            Motion::End => document.len(),
            Motion::LineStart | Motion::LineEnd => {
                let Some(Sight { lines, .. }) = sight else {
                    let end = motion == Motion::LineEnd;
                    return (Spot::at(if end { document.len() } else { 0 }), None);
                };
                let line = lines.line(lines.line_of(self.head));
                if motion == Motion::LineStart {
                    line.range.start
                } else {
                    let end = Spot {
                        at: line.range.end,
                        ends_line: line.goes_on,
                    };
                    return (end, None);
                }
            }
            Motion::Up | Motion::Down | Motion::PageUp | Motion::PageDown => {
                let up = matches!(motion, Motion::Up | Motion::PageUp);
                let beyond = Spot::at(if up { 0 } else { document.len() });
                let Some(Sight { lines, page }) = sight else {
                    return (beyond, None);
                };
                let by = match motion {
                    Motion::Up | Motion::Down => 1,
                    _ => page.max(1) as isize,
                };
                let aim = self.aim.unwrap_or_else(|| lines.x_of(self.head));
                let to = lines.step(lines.line_of(self.head), if up { -by } else { by });
                let spot = to.map_or(beyond, |to| lines.spot_in(to, aim));
                return (spot, Some(aim));
            }
        };
        (Spot::at(at), None)
    }

    pub(crate) fn moved(
        self,
        motion: Motion,
        extend: bool,
        document: &Document,
        sight: Option<Sight>,
    ) -> Self {
        let range = self.range();
        let (head, aim) = match motion {
            Motion::Left if !extend && !range.is_empty() => (Spot::at(range.start), None),
            Motion::Right if !extend && !range.is_empty() => (Spot::at(range.end), None),
            _ => self.target(motion, document, sight),
        };
        Self {
            aim,
            ..self.placed(head, extend)
        }
    }

    /// What deleting by `motion` takes away: what is selected, else what the caret would go
    /// over. At the end of a line it is what holds that and the next one together.
    pub(crate) fn deleted(
        &self,
        motion: Motion,
        document: &Document,
        sight: Option<Sight>,
    ) -> Range<usize> {
        if !self.is_empty() {
            return self.range();
        }
        let from = self.head.at;
        let to = |motion| self.target(motion, document, sight).0.at;
        let mut to_there = to(motion);
        if to_there == from {
            to_there = match motion {
                Motion::LineStart | Motion::ParagraphStart => to(Motion::Left),
                Motion::LineEnd | Motion::ParagraphEnd => to(Motion::Right),
                _ => from,
            };
        }
        from.min(to_there)..from.max(to_there)
    }
}
