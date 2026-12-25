/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

//! What an edit does to a text, and where that leaves positions in it and other edits.

use std::ops::Range;

/// `text` in place of `range`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Splice {
    pub(crate) range: Range<usize>,
    pub(crate) text: String,
}

/// Where a position goes when text is put right there, or in place of what is around it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Side {
    Before,
    After,
}

/// Splices made at once: in order, not touching, each in terms of the text before all of them.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Change(Vec<Splice>);

/// Where `at` goes as each `(start, before, after)` of `spans` turns `before` bytes at `start`
/// into `after` bytes.
fn moved(at: usize, side: Side, spans: impl Iterator<Item = (usize, usize, usize)>) -> usize {
    let (mut taken, mut given) = (0, 0);
    for (start, before, after) in spans {
        if at < start || (at == start && before > 0) {
            break;
        }
        if at < start + before || before == 0 && at == start {
            let start = start + given - taken;
            return match side {
                Side::Before => start,
                Side::After => start + after,
            };
        }
        taken += before;
        given += after;
    }
    at + given - taken
}

impl Change {
    pub(crate) fn replace(range: Range<usize>, text: impl Into<String>) -> Self {
        let mut change = Self::default();
        change.push(range, &text.into());
        change
    }

    /// The least that turns `from` into `to`.
    pub(crate) fn between(from: &str, to: &str) -> Self {
        let same = |(a, b): &(char, char)| a == b;
        let start: usize = from
            .chars()
            .zip(to.chars())
            .take_while(same)
            .map(|(c, _)| c.len_utf8())
            .sum();
        let (from_rest, to_rest) = (&from[start..], &to[start..]);
        let end: usize = from_rest
            .chars()
            .rev()
            .zip(to_rest.chars().rev())
            .take_while(same)
            .map(|(c, _)| c.len_utf8())
            .sum();
        Self::replace(start..from.len() - end, &to_rest[..to_rest.len() - end])
    }

    /// Adds a splice that starts no earlier than the last one ends.
    pub(crate) fn push(&mut self, range: Range<usize>, text: &str) {
        if range.is_empty() && text.is_empty() {
            return;
        }
        match self.0.last_mut() {
            Some(last) if last.range.end == range.start => {
                last.range.end = range.end;
                last.text.push_str(text);
            }
            _ => self.0.push(Splice {
                range,
                text: text.into(),
            }),
        }
    }

    pub(crate) fn splices(&self) -> &[Splice] {
        &self.0
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Where `at` of the text before is in the text after.
    pub(crate) fn map(&self, at: usize, side: Side) -> usize {
        let spans = self.0.iter();
        moved(
            at,
            side,
            spans.map(|s| (s.range.start, s.range.len(), s.text.len())),
        )
    }

    /// Where `at` of the text after was in the text before.
    pub(crate) fn map_back(&self, at: usize, side: Side) -> usize {
        let (mut taken, mut given) = (0, 0);
        let spans = self.0.iter().map(|s| {
            let start = s.range.start + given - taken;
            taken += s.range.len();
            given += s.text.len();
            (start, s.text.len(), s.range.len())
        });
        moved(at, side, spans)
    }

    /// The same change for the text that `other`, made to the same text, leaves. What both put
    /// in one place comes from this one first with `first`. Either one and then the other made
    /// this way end in the same text.
    pub(crate) fn rebased(&self, other: &Self, first: bool) -> Self {
        let mut rebased = Self::default();
        for splice in &self.0 {
            let Range { start, end } = splice.range;
            let tied = other.0.iter().find(|s| s.range.start == start);
            let within = |s: &&Splice| s.range.start < start && start < s.range.end;
            let at = match (tied, other.0.iter().find(within)) {
                (Some(_), _) if first => other.map(start, Side::Before),
                (Some(tied), _) => other.map(start, Side::Before) + tied.text.len(),
                (None, Some(_)) => other.map(start, Side::After),
                (None, None) => other.map(start, Side::Before),
            };
            rebased.push(at..at, &splice.text);
            // What of its range the other one left.
            let mut from = start;
            for gone in &other.0 {
                let to = gone.range.start.clamp(from, end);
                if from < to {
                    let left = other.map(from, Side::After)..other.map(to, Side::Before);
                    rebased.push(left, "");
                }
                from = gone.range.end.clamp(from, end);
            }
            if from < end {
                let left = other.map(from, Side::After)..other.map(end, Side::Before);
                rebased.push(left, "");
            }
        }
        rebased
    }
}

#[cfg(test)]
mod tests {
    use super::super::document::Document;
    use super::*;

    fn applied(text: &str, change: &Change) -> String {
        let mut document = Document::new(text);
        document.apply(change);
        document.read(0..document.len()).into_owned()
    }

    fn change(splices: &[(Range<usize>, &str)]) -> Change {
        let mut change = Change::default();
        for (range, text) in splices {
            change.push(range.clone(), text);
        }
        change
    }

    #[test]
    fn positions_move_with_the_text() {
        let change = change(&[(2..2, "xx"), (4..6, "y")]);
        assert_eq!(applied("abcdefgh", &change), "abxxcdygh");
        let map = |at| (change.map(at, Side::Before), change.map(at, Side::After));
        assert_eq!([map(1), map(2), map(3)], [(1, 1), (2, 4), (5, 5)]);
        assert_eq!([map(4), map(5), map(6)], [(6, 6), (6, 7), (7, 7)]);
        for at in [0, 1, 3, 4, 6, 8] {
            let there = change.map(at, Side::After);
            assert_eq!(change.map_back(there, Side::Before), at);
        }
        assert_eq!(change.map_back(3, Side::After), 2);
    }

    #[test]
    fn the_difference_is_no_more_than_what_differs() {
        let between = Change::between;
        assert_eq!(between("日本", "日木"), change(&[(3..6, "木")]));
        assert_eq!(between("aa", "aaa"), change(&[(2..2, "a")]));
        assert!(between("abc", "abc").is_empty());
    }

    #[test]
    fn changes_to_one_text_meet_in_either_order() {
        const TEXT: &str = "abcdefgh";
        // Every way to choose two splices with small steps, against each other.
        let mut changes = Vec::new();
        for start in 0..=TEXT.len() {
            for end in start..=TEXT.len().min(start + 3) {
                for text in ["", "X", "YZ"] {
                    let one = change(&[(start..end, text)]);
                    if end + 2 < TEXT.len() {
                        changes.push(change(&[(start..end, text), (end + 1..end + 2, "W")]));
                    }
                    changes.push(one);
                }
            }
        }
        for a in &changes {
            for b in &changes {
                let one = applied(&applied(TEXT, a), &b.rebased(a, false));
                let other = applied(&applied(TEXT, b), &a.rebased(b, true));
                assert_eq!(one, other, "{a:?} and {b:?}");
            }
        }
    }
}
