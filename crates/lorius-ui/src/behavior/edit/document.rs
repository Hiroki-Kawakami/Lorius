/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

use std::borrow::Cow;
use std::ops::Range;

use super::change::Change;

/// A text that is read in parts, so that how it is kept can change.
#[derive(Debug, Clone, Default)]
pub(crate) struct Document {
    text: String,
    /// Counts changes.
    revision: u64,
}

impl Document {
    pub(crate) fn new(text: &str) -> Self {
        Self {
            text: text.into(),
            revision: 0,
        }
    }

    pub(crate) fn len(&self) -> usize {
        self.text.len()
    }

    pub(crate) fn revision(&self) -> u64 {
        self.revision
    }

    pub(crate) fn read(&self, range: Range<usize>) -> Cow<'_, str> {
        Cow::Borrowed(&self.text[range])
    }

    /// The last place at or before `at` where a character starts.
    pub(crate) fn boundary(&self, at: usize) -> usize {
        self.text.floor_char_boundary(at.min(self.text.len()))
    }

    /// The paragraph `at` is in, without the line break that ends it.
    pub(crate) fn paragraph(&self, at: usize) -> Range<usize> {
        let start = self.text[..at].rfind('\n').map_or(0, |before| before + 1);
        let end = self.text[at..].find('\n').map_or(self.len(), |to| at + to);
        let ends_with_return = end < self.len() && self.text[start..end].ends_with('\r');
        let end = end - usize::from(ends_with_return);
        start..end.max(at)
    }

    /// The end of the paragraph before the one that starts at `start`.
    pub(crate) fn paragraph_before(&self, start: usize) -> Option<usize> {
        let before = self.text[..start].strip_suffix('\n')?;
        Some(before.strip_suffix('\r').unwrap_or(before).len())
    }

    /// The start of the paragraph after the one that ends at `end`.
    pub(crate) fn paragraph_after(&self, end: usize) -> Option<usize> {
        let to = self.text[end..].find('\n')?;
        Some(end + to + 1)
    }

    /// Returns what takes `change` back.
    pub(crate) fn apply(&mut self, change: &Change) -> Change {
        let mut back = Change::default();
        let (mut taken, mut given) = (0, 0);
        for splice in change.splices() {
            let start = splice.range.start + given - taken;
            let range = start..start + splice.range.len();
            back.push(start..start + splice.text.len(), &self.text[range.clone()]);
            self.text.replace_range(range, &splice.text);
            taken += splice.range.len();
            given += splice.text.len();
        }
        self.revision += u64::from(!change.is_empty());
        back
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_change_can_be_taken_back() {
        let mut document = Document::new("one two");
        let mut change = Change::replace(0..3, "three");
        change.push(4..4, "x");
        let back = document.apply(&change);
        assert_eq!(document.read(0..document.len()), "three xtwo");
        document.apply(&back);
        assert_eq!(document.read(0..document.len()), "one two");
    }

    #[test]
    fn paragraphs_leave_out_their_line_breaks() {
        let document = Document::new("ab\r\n\ncd");
        assert_eq!(document.paragraph(1), 0..2);
        assert_eq!(document.paragraph(4), 4..4);
        assert_eq!(document.paragraph(7), 5..7);
        assert_eq!(document.paragraph_before(4), Some(2));
        assert_eq!(document.paragraph_before(0), None);
        assert_eq!(document.paragraph_after(2), Some(4));
        assert_eq!(document.paragraph_after(7), None);
    }
}
