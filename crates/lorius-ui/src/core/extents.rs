/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

//! The lengths of the lines of a collection, of which only some have been measured.

use std::ops::Range;

/// How many lines one entry of the tree of sums stands for.
const BLOCK: usize = 64;
/// How long lines are taken to be while none has been measured.
const GUESS: f64 = 20.0;
/// Without a least length, a collection would build all of its items where they are empty.
const LEAST: f32 = 1.0;

#[derive(Debug, Clone, Copy, Default, PartialEq)]
struct Sum {
    length: f64,
    known: usize,
}

impl Sum {
    fn add(&mut self, other: Self) {
        self.length += other.length;
        self.known += other.known;
    }
}

/// Lines one after another with a gap between them. Those not measured count as long as the
/// measured ones are on average.
pub(crate) struct Extents {
    /// NaN where not measured.
    lengths: Vec<f32>,
    /// A Fenwick tree over the blocks of `lengths`.
    sums: Vec<Sum>,
    total: Sum,
    guess: f64,
    gap: f64,
    /// How many items share a line.
    columns: usize,
}

impl Default for Extents {
    fn default() -> Self {
        Self {
            lengths: Vec::new(),
            sums: Vec::new(),
            total: Sum::default(),
            guess: GUESS,
            gap: 0.0,
            columns: 1,
        }
    }
}

fn sum_of(lengths: &[f32]) -> Sum {
    let known = lengths.iter().filter(|length| !length.is_nan());
    known.fold(Sum::default(), |sum, &length| Sum {
        length: sum.length + f64::from(length),
        known: sum.known + 1,
    })
}

impl Extents {
    pub(crate) fn len(&self) -> usize {
        self.lengths.len()
    }

    /// The items of line `line` of a collection of `count`.
    pub(crate) fn items(&self, line: usize, count: usize) -> Range<usize> {
        let first = line * self.columns;
        first..(first + self.columns).min(count)
    }

    pub(crate) fn line_of(&self, item: usize) -> usize {
        item / self.columns
    }

    /// Has the lines hold `count` items, `columns` in each.
    pub(crate) fn arrange(&mut self, count: usize, columns: usize, gap: f32) {
        self.gap = f64::from(gap);
        if self.columns != columns {
            self.columns = columns;
            self.forget();
        }
        self.resize(count.div_ceil(columns));
    }

    fn forget(&mut self) {
        self.rebuild(Vec::new());
    }

    fn resize(&mut self, lines: usize) {
        for line in lines..self.len() {
            self.put(line, f32::NAN);
        }
        self.lengths.resize(lines, f32::NAN);
        let blocks = lines.div_ceil(BLOCK);
        self.sums.truncate(blocks);
        while self.sums.len() < blocks {
            let at = self.sums.len() + 1;
            let mut sum = Sum::default();
            let mut back = 1;
            while back < at.isolate_lowest_one() {
                sum.add(self.sums[at - back - 1]);
                back *= 2;
            }
            self.sums.push(sum);
        }
    }

    fn rebuild(&mut self, lengths: Vec<f32>) {
        self.sums = lengths.chunks(BLOCK).map(sum_of).collect();
        self.total = Sum::default();
        for at in 1..=self.sums.len() {
            let above = at + at.isolate_lowest_one();
            if above <= self.sums.len() {
                let sum = self.sums[at - 1];
                self.sums[above - 1].add(sum);
            }
        }
        self.lengths = lengths;
        self.total = self.before_block(self.sums.len());
        self.settle_guess();
    }

    fn settle_guess(&mut self) {
        if self.total.known > 0 {
            self.guess = self.total.length / self.total.known as f64;
        }
    }

    fn put(&mut self, line: usize, length: f32) {
        let before = std::mem::replace(&mut self.lengths[line], length);
        if before == length || (before.is_nan() && length.is_nan()) {
            return;
        }
        let change = |sum: &mut Sum| {
            if !before.is_nan() {
                sum.length -= f64::from(before);
                sum.known -= 1;
            }
            if !length.is_nan() {
                sum.length += f64::from(length);
                sum.known += 1;
            }
        };
        change(&mut self.total);
        let mut at = line / BLOCK + 1;
        while at <= self.sums.len() {
            change(&mut self.sums[at - 1]);
            at += at.isolate_lowest_one();
        }
        self.settle_guess();
    }

    /// Takes line `line` to be `length` long.
    pub(crate) fn measured(&mut self, line: usize, length: f32) {
        let length = if length.is_finite() { length } else { LEAST };
        self.put(line, length.max(LEAST));
    }

    /// Follows items that came and went. `first` and `last` are two items that stayed, as where
    /// each was and is; what lies between is to be measured again, so it need not be right.
    /// `None` where no item is known to have stayed.
    pub(crate) fn follow(&mut self, stayed: Option<[(usize, usize); 2]>, count: usize) {
        let Some(stayed) = stayed else {
            self.forget();
            return;
        };
        let [first, last] = stayed.map(|(was, is)| (was / self.columns, is / self.columns));
        if first.0 == first.1 && last.0 == last.1 {
            return;
        }
        let lengths = (0..count.div_ceil(self.columns)).map(|line| {
            let (was, is) = if line > last.1 { last } else { first };
            let before = (line + was).checked_sub(is);
            let known = before.and_then(|before| self.lengths.get(before));
            known.copied().unwrap_or(f32::NAN)
        });
        self.rebuild(lengths.collect());
    }

    fn span(&self, sum: Sum, lines: usize) -> f64 {
        sum.length + (lines - sum.known) as f64 * self.guess + lines as f64 * self.gap
    }

    fn before_block(&self, block: usize) -> Sum {
        let mut sum = Sum::default();
        let mut at = block;
        while at > 0 {
            sum.add(self.sums[at - 1]);
            at -= at.isolate_lowest_one();
        }
        sum
    }

    /// Where line `line` starts, or for the number of lines, a gap after the end of the last.
    pub(crate) fn start(&self, line: usize) -> f64 {
        let block = line / BLOCK;
        let mut sum = self.before_block(block);
        sum.add(sum_of(&self.lengths[block * BLOCK..line]));
        self.span(sum, line)
    }

    pub(crate) fn length(&self, line: usize) -> f64 {
        let length = self.lengths[line];
        if length.is_nan() {
            self.guess
        } else {
            f64::from(length)
        }
    }

    pub(crate) fn end(&self, line: usize) -> f64 {
        self.start(line) + self.length(line)
    }

    pub(crate) fn total(&self) -> f64 {
        (self.span(self.total, self.len()) - self.gap).max(0.0)
    }

    /// The last line that starts at `at` or before, or the first.
    pub(crate) fn line_at(&self, at: f64) -> usize {
        let whole = self.len() / BLOCK;
        let (mut block, mut sum) = (0, Sum::default());
        let mut step = whole.checked_ilog2().map_or(0, |bits| 1 << bits);
        while step > 0 {
            if block + step <= whole {
                let mut more = sum;
                more.add(self.sums[block + step - 1]);
                if self.span(more, (block + step) * BLOCK) <= at {
                    (block, sum) = (block + step, more);
                }
            }
            step /= 2;
        }
        let mut line = block * BLOCK;
        let mut start = self.span(sum, line);
        while line + 1 < self.len() {
            start += self.length(line) + self.gap;
            if start > at {
                break;
            }
            line += 1;
        }
        line.min(self.len().saturating_sub(1))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn measured(count: usize, length: impl Fn(usize) -> Option<f32>) -> Extents {
        let mut extents = Extents::default();
        extents.arrange(count, 1, 2.0);
        for line in 0..count {
            if let Some(length) = length(line) {
                extents.measured(line, length);
            }
        }
        extents
    }

    /// Compares with sums over all lines.
    fn check(extents: &Extents) {
        let known = sum_of(&extents.lengths);
        assert_eq!(extents.total.known, known.known);
        assert!((extents.total.length - known.length).abs() < 1e-6);
        let mut start = 0.0;
        for line in 0..extents.len() {
            assert!((extents.start(line) - start).abs() < 1e-6, "{line}");
            assert_eq!(extents.line_at(start + 0.5), line);
            start += extents.length(line) + extents.gap;
        }
        assert!((extents.total() - (start - extents.gap).max(0.0)).abs() < 1e-6);
    }

    #[test]
    fn sums_hold_as_lines_are_measured_and_come_and_go() {
        let mut extents = measured(1000, |i| (i % 3 != 0).then_some((i % 17 + 5) as f32));
        check(&extents);
        for count in [1300, 700, 64, 63, 65, 0, 500] {
            extents.arrange(count, 1, 2.0);
            for line in (0..count).step_by(7) {
                extents.measured(line, (line % 11 + 3) as f32);
            }
            check(&extents);
        }
    }

    #[test]
    fn what_is_not_measured_is_as_long_as_the_others_on_average() {
        let extents = measured(100, |i| match i {
            0 => Some(10.0),
            1 => Some(30.0),
            _ => None,
        });
        assert_eq!(extents.length(50), 20.0);
        assert_eq!(extents.start(3), 66.0);
    }

    #[test]
    fn lengths_go_along_with_their_lines() {
        let length = |i: usize| (i + 1) as f32;
        let mut extents = measured(200, |i| Some(length(i)));
        // 5 more before all, 3 less after the second that stayed.
        extents.follow(Some([(50, 55), (60, 65)]), 202);
        extents.arrange(202, 1, 2.0);
        assert_eq!(extents.length(5), 1.0);
        assert_eq!(extents.length(201), 197.0);
        check(&extents);
        extents.follow(Some([(55, 45), (65, 57)]), 194);
        extents.arrange(194, 1, 2.0);
        assert_eq!((extents.length(44), extents.length(58)), (50.0, 62.0));
        check(&extents);
        extents.follow(None, 10);
        extents.arrange(10, 1, 2.0);
        assert!(extents.lengths.iter().all(|length| length.is_nan()));
        check(&extents);
    }

    #[test]
    fn other_columns_leave_only_the_average() {
        let mut extents = measured(100, |_| Some(30.0));
        extents.arrange(100, 3, 2.0);
        assert_eq!((extents.len(), extents.total.known), (34, 0));
        assert_eq!(extents.length(7), 30.0);
        assert_eq!(extents.items(33, 100), 99..100);
        check(&extents);
    }
}
