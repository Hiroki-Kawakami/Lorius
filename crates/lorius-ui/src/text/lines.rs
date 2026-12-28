/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

//! A text laid out in lines, and where in it what is. Offsets are bytes of the text; distances
//! are from the top left of the first line.

use std::ops::Range;
use std::rc::Rc;

use lorius_gfx::{Point, Rect};

use super::content::{FontRun, TextContent, font_runs, runs_in};
use super::{InFonts, ShapedText, Shaper};
use crate::core::style::TextStyle;

/// How much of a line as high as wide a selected line break looks like.
const BREAK: f32 = 0.3;

/// How a text is laid out.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Setting<'a> {
    pub(crate) style: &'a TextStyle,
    /// The parts of the text in other fonts.
    pub(crate) runs: &'a [FontRun],
    /// What lines break to fit.
    pub(crate) width: Option<f32>,
    /// More than that end in "…".
    pub(crate) max_lines: Option<usize>,
    /// Line breaks in the text do not end lines.
    pub(crate) one_line: bool,
}

impl<'a> Setting<'a> {
    pub(crate) fn new(style: &'a TextStyle) -> Self {
        Self {
            style,
            runs: &[],
            width: None,
            max_lines: None,
            one_line: false,
        }
    }

    fn fonts(&self) -> InFonts<'a> {
        InFonts {
            style: self.style,
            runs: self.runs,
        }
    }
}

/// Its range and top are from the start of its paragraph.
#[derive(Debug)]
struct Line {
    range: Range<usize>,
    top: f32,
    height: f32,
    /// Without the spaces it breaks at.
    width: f32,
    shaped: ShapedText,
    /// How much of its text shows before the "…" that it ends with.
    kept: Option<usize>,
}

#[derive(Debug)]
struct Paragraph {
    text: Rc<str>,
    lines: Vec<Line>,
    height: f32,
}

#[derive(Debug, Clone)]
struct Placed {
    paragraph: Rc<Paragraph>,
    start: usize,
    top: f32,
}

#[derive(Debug, Default)]
pub(crate) struct Lines {
    /// At least one.
    paragraphs: Vec<Placed>,
    length: usize,
    pub(crate) width: f32,
    pub(crate) height: f32,
    /// What its lines broke to fit.
    room: Option<f32>,
}

/// A place for a caret. Where a line goes on in the next one, one offset is at the end of the
/// first and at the start of the second.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Spot {
    pub(crate) at: usize,
    /// At the end of the first of these lines.
    pub(crate) ends_line: bool,
}

impl Spot {
    pub(crate) fn at(at: usize) -> Self {
        Self {
            at,
            ends_line: false,
        }
    }
}

/// Which line: of which paragraph, and which of its own.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct LineId(usize, usize);

/// A line where it is in the text.
#[derive(Debug, Clone)]
pub(crate) struct LineAt<'a> {
    pub(crate) range: Range<usize>,
    pub(crate) top: f32,
    pub(crate) height: f32,
    pub(crate) baseline: f32,
    pub(crate) shaped: &'a ShapedText,
    /// It ends where a line had no more room.
    pub(crate) goes_on: bool,
    /// Where the last byte is that shows before the "…" that it ends with, which looks as that.
    last_shown: Option<usize>,
}

/// Where in a line something behind or across a part of a text goes.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Mark {
    /// As high as the line.
    pub(crate) rect: Rect,
    pub(crate) baseline: f32,
    pub(crate) cap_height: f32,
}

impl LineAt<'_> {
    /// The box of its letters from `start` to `end` across.
    fn letters(&self, start: f32, end: f32) -> Rect {
        let top = self.baseline - self.shaped.ascent;
        let height = self.shaped.ascent + self.shaped.descent;
        Rect::new(start, top, end - start, height)
    }
}

/// As much of `text` as fits together with the "…" that ends it, which stands for all of it up
/// to `end`, and how much of it that is. The "…" is as what is before it.
fn ellipsized(
    shaper: &mut dyn Shaper,
    text: &str,
    fonts: InFonts,
    width: Option<f32>,
    end: usize,
) -> (ShapedText, usize) {
    let mut cut = text.len();
    if let Some(width) = width {
        let styles = fonts.runs.iter().map(|run| run.style(fonts.style));
        // Which of them it is in is not known yet.
        let widths = std::iter::once(*fonts.style)
            .chain(styles)
            .map(|style| shaper.shape("…", (&style).into()).width);
        let room = width - widths.fold(0.0, f32::max);
        let shaped = shaper.shape(text, fonts);
        let fits = shaped.carets.iter().rfind(|(_, x)| *x <= room + 0.5);
        cut = fits.map_or(0, |(at, _)| *at);
    }
    let kept = text[..cut].trim_end();
    let shown = format!("{kept}…");
    let mut runs = runs_in(fonts.runs, &(0..kept.len()));
    if let Some(last) = runs.last_mut().filter(|run| run.range.end == kept.len()) {
        last.range.end = shown.len();
    }
    let runs = &runs;
    let mut shaped = shaper.shape(&shown, InFonts { runs, ..fonts });
    if let Some(last) = shaped.carets.last_mut() {
        last.0 = end;
    }
    let last = kept.char_indices().next_back().map_or(0, |(at, _)| at);
    for glyph in &mut shaped.glyphs {
        glyph.at = glyph.at.min(last);
    }
    (shaped, kept.len())
}

impl Paragraph {
    /// `after` tells that more text follows, and how far it goes from the start of this.
    fn lay(
        shaper: &mut dyn Shaper,
        text: &str,
        setting: &Setting,
        left: usize,
        after: Option<usize>,
    ) -> Self {
        let fonts = setting.fonts();
        let whole = shaper.shape(text, fonts);
        let ends = match setting.width {
            Some(width) if whole.width > width + 0.5 => shaper.breaks(text, fonts, width, left),
            _ => vec![text.len()],
        };
        let complete = ends.last() == Some(&text.len());
        let count = ends.len();
        let mut whole = (count == 1).then_some(whole);
        let height = setting.style.line_height;
        let mut start = 0;
        let lines = ends.into_iter().enumerate().map(|(i, end)| {
            let elided = i + 1 == left && (!complete || after.is_some());
            let mut range = start..end;
            start = end;
            let runs = runs_in(fonts.runs, &(range.start..text.len()));
            let from_here = InFonts {
                runs: &runs,
                ..fonts
            };
            let (shaped, kept) = if elided {
                let to = after.unwrap_or(text.len());
                let shown = &text[range.start..];
                range.end = to;
                let end = to - range.start;
                let (shaped, kept) = ellipsized(shaper, shown, from_here, setting.width, end);
                (shaped, Some(kept))
            } else {
                let whole = whole.take();
                let shape = || {
                    let runs = &runs_in(&runs, &(0..range.len()));
                    shaper.shape(&text[range.clone()], InFonts { runs, ..fonts })
                };
                (whole.unwrap_or_else(shape), None)
            };
            let width = if i + 1 < count {
                shaped.caret_x(text[range.clone()].trim_end().len())
            } else {
                shaped.width
            };
            Line {
                range,
                top: i as f32 * height,
                height,
                width,
                shaped,
                kept,
            }
        });
        let lines: Vec<Line> = lines.collect();
        Self {
            text: text.into(),
            height: count as f32 * height,
            lines,
        }
    }
}

impl Lines {
    /// Lays out `content` in the fonts its parts have.
    pub(crate) fn of(
        shaper: &mut dyn Shaper,
        content: &dyn TextContent,
        setting: &Setting,
    ) -> Self {
        let runs = &font_runs(content);
        let setting = Setting { runs, ..*setting };
        Self::lay(shaper, content.as_str(), &setting, None)
    }

    /// Lays out `text`, taking over from `before`, laid out with the same setting, the
    /// paragraphs that are the same. Neither has parts in other fonts then.
    pub(crate) fn lay(
        shaper: &mut dyn Shaper,
        text: &str,
        setting: &Setting,
        before: Option<&Self>,
    ) -> Self {
        let mut texts = Vec::new();
        let mut start = 0;
        if setting.one_line {
            texts.push((0, text));
        } else {
            for part in text.split('\n') {
                let shown = part.strip_suffix('\r').unwrap_or(part);
                // A return at the very end of the text breaks no line.
                let ends = start + part.len() == text.len();
                texts.push((start, if ends { part } else { shown }));
                start += part.len() + 1;
            }
        }
        let known = before.map_or(&[][..], |before| &before.paragraphs);
        let same =
            |(placed, (_, text)): &(&Placed, &(usize, &str))| *placed.paragraph.text == **text;
        let front = known.iter().zip(&texts).take_while(same).count();
        let back = known[front..].iter().rev().zip(texts[front..].iter().rev());
        let back = back.take_while(same).count();

        let mut lines = Self {
            paragraphs: Vec::with_capacity(texts.len()),
            length: text.len(),
            room: setting.width,
            ..Self::default()
        };
        let mut left = setting.max_lines.unwrap_or(usize::MAX);
        let count = texts.len();
        for (i, (start, part)) in texts.into_iter().enumerate() {
            let paragraph = if i < front {
                Rc::clone(&known[i].paragraph)
            } else if i >= count - back {
                Rc::clone(&known[known.len() + i - count].paragraph)
            } else {
                let after = (i + 1 < count).then_some(text.len() - start);
                let runs = &runs_in(setting.runs, &(start..start + part.len()));
                let setting = Setting { runs, ..*setting };
                Rc::new(Paragraph::lay(shaper, part, &setting, left, after))
            };
            let widest = paragraph.lines.iter().map(|line| line.width);
            lines.width = widest.fold(lines.width, f32::max);
            left -= paragraph.lines.len().min(left);
            let top = lines.height;
            lines.height += paragraph.height;
            lines.paragraphs.push(Placed {
                paragraph,
                start,
                top,
            });
            if left == 0 {
                break;
            }
        }
        lines
    }

    /// From the top of the first line's capitals to the last line's baseline.
    pub(crate) fn trimmed_height(&self) -> f32 {
        let cap_height = self.line(LineId(0, 0)).shaped.cap_height;
        cap_height + self.line(self.last()).top
    }

    /// From the top of the first line to the top of its capitals.
    pub(crate) fn above_capitals(&self) -> f32 {
        let line = self.line(LineId(0, 0));
        line.baseline - line.shaped.cap_height
    }

    pub(crate) fn first_baseline(&self) -> f32 {
        self.line(LineId(0, 0)).baseline
    }

    pub(crate) fn breaks_lines(&self) -> bool {
        self.paragraphs.iter().any(|p| p.paragraph.lines.len() > 1)
    }

    fn last(&self) -> LineId {
        let paragraph = self.paragraphs.len() - 1;
        LineId(
            paragraph,
            self.paragraphs[paragraph].paragraph.lines.len() - 1,
        )
    }

    pub(crate) fn line(&self, LineId(paragraph, line): LineId) -> LineAt<'_> {
        let placed = &self.paragraphs[paragraph];
        let Line {
            range,
            top,
            height,
            shaped,
            kept,
            ..
        } = &placed.paragraph.lines[line];
        let top = placed.top + top;
        let start = placed.start + range.start;
        LineAt {
            range: start..placed.start + range.end,
            top,
            height: *height,
            baseline: top + shaped.baseline(*height),
            shaped,
            goes_on: line + 1 < placed.paragraph.lines.len(),
            last_shown: kept.map(|kept| start + kept.saturating_sub(1)),
        }
    }

    /// The line `by` lines further down, unless there are not as many.
    pub(crate) fn step(&self, from: LineId, by: isize) -> Option<LineId> {
        let LineId(mut paragraph, line) = from;
        let mut line = line as isize + by;
        while line < 0 {
            paragraph = paragraph.checked_sub(1)?;
            line += self.paragraphs[paragraph].paragraph.lines.len() as isize;
        }
        loop {
            let count = self.paragraphs.get(paragraph)?.paragraph.lines.len() as isize;
            if line < count {
                return Some(LineId(paragraph, line as usize));
            }
            line -= count;
            paragraph += 1;
        }
    }

    pub(crate) fn line_of(&self, spot: Spot) -> LineId {
        let after = self.paragraphs.partition_point(|p| p.start <= spot.at);
        let paragraph = after.saturating_sub(1);
        let placed = &self.paragraphs[paragraph];
        let at = spot.at.saturating_sub(placed.start);
        let lines = &placed.paragraph.lines;
        let before = |line: &Line| line.range.end < at || (line.range.end == at && !spot.ends_line);
        LineId(
            paragraph,
            lines.partition_point(before).min(lines.len() - 1),
        )
    }

    /// The line at `y`, or the nearest.
    pub(crate) fn line_at(&self, y: f32) -> LineId {
        let after = self.paragraphs.partition_point(|p| p.top <= y);
        let paragraph = after.saturating_sub(1);
        let placed = &self.paragraphs[paragraph];
        let lines = &placed.paragraph.lines;
        let after = lines.partition_point(|line| placed.top + line.top <= y);
        LineId(paragraph, after.saturating_sub(1))
    }

    /// The lines that reach between `top` and `bottom`.
    pub(crate) fn between(&self, top: f32, bottom: f32) -> impl Iterator<Item = LineAt<'_>> {
        let first = Some(self.line_at(top));
        let ids = std::iter::successors(first, |&id| self.step(id, 1));
        ids.map(|id| self.line(id))
            .take_while(move |line| line.top < bottom)
    }

    pub(crate) fn all(&self) -> impl Iterator<Item = LineAt<'_>> {
        self.between(0.0, f32::INFINITY)
    }

    fn x_in(&self, line: &LineAt, at: usize) -> f32 {
        let x = line.shaped.caret_x(at.saturating_sub(line.range.start));
        // Spaces a line breaks at go on past its room.
        match self.room {
            Some(room) if line.goes_on => x.min(room),
            _ => x,
        }
    }

    pub(crate) fn x_of(&self, spot: Spot) -> f32 {
        self.x_in(&self.line(self.line_of(spot)), spot.at)
    }

    /// The box of a caret, without a width.
    pub(crate) fn caret(&self, spot: Spot) -> Rect {
        let line = self.line(self.line_of(spot));
        let x = self.x_in(&line, spot.at);
        line.letters(x, x)
    }

    /// The top and the height of the line `spot` is in.
    pub(crate) fn span(&self, spot: Spot) -> (f32, f32) {
        let line = self.line(self.line_of(spot));
        (line.top, line.height)
    }

    /// The place for a caret in `line` nearest to `x`.
    pub(crate) fn spot_in(&self, line: LineId, x: f32) -> Spot {
        let line = self.line(line);
        let at = line.range.start + line.shaped.offset_at(x);
        Spot {
            at,
            ends_line: line.goes_on && at == line.range.end,
        }
    }

    pub(crate) fn spot_at(&self, point: Point) -> Spot {
        self.spot_in(self.line_at(point.y), point.x)
    }

    /// The boxes of the letters in `range`, one for each line.
    pub(crate) fn letters(&self, range: Range<usize>) -> Vec<Rect> {
        let boxes = self.underlines(range).into_iter();
        boxes.map(|(letters, _)| letters).collect()
    }

    /// The same, each with where the baseline is.
    pub(crate) fn underlines(&self, range: Range<usize>) -> Vec<(Rect, f32)> {
        let boxes = self.parts(range).map(|(line, start, end, _)| {
            let (start, end) = (self.x_in(&line, start), self.x_in(&line, end));
            (line.letters(start, end), line.baseline)
        });
        boxes.collect()
    }

    /// Where what marks `range` goes, for each line it shows in. An "…" is marked as what is
    /// before it.
    pub(crate) fn marks(&self, range: Range<usize>) -> impl Iterator<Item = Mark> {
        let (first, past) = (range.start, range.end);
        self.parts(range).filter_map(move |(line, start, end, _)| {
            let end = match line.last_shown {
                Some(last) if first > last => return None,
                Some(last) if past > last => line.range.end,
                _ => end,
            };
            let (from, to) = (self.x_in(&line, start), self.x_in(&line, end));
            let left = from.min(to);
            Some(Mark {
                rect: Rect::new(left, line.top, from.max(to) - left, line.height),
                baseline: line.baseline,
                cap_height: line.shaped.cap_height,
            })
        })
    }

    /// What to fill behind `range` for it to look selected: whole lines high, with a little for
    /// each line break.
    pub(crate) fn selection(&self, range: Range<usize>) -> Vec<Rect> {
        let boxes = self.parts(range).map(|(line, start, end, breaks)| {
            let (start, mut end) = (self.x_in(&line, start), self.x_in(&line, end));
            if breaks {
                end += line.height * BREAK;
            }
            Rect::new(start, line.top, end - start, line.height)
        });
        boxes.collect()
    }

    /// The box of the part of `range` in each line, with where that ends.
    pub(crate) fn boxes(&self, range: Range<usize>) -> impl Iterator<Item = (Rect, usize)> {
        self.parts(range).map(|(line, start, end, _)| {
            let (from, to) = (self.x_in(&line, start), self.x_in(&line, end));
            (Rect::new(from, line.top, to - from, line.height), end)
        })
    }

    /// The parts of `range` in each line, with whether the line break after it is in it too.
    fn parts(&self, range: Range<usize>) -> impl Iterator<Item = (LineAt<'_>, usize, usize, bool)> {
        let first = (!range.is_empty()).then(|| self.line_of(Spot::at(range.start)));
        let ids = std::iter::successors(first, |&id| self.step(id, 1));
        ids.map(|id| self.line(id))
            .take_while({
                let end = range.end;
                move |line| line.range.start < end
            })
            .map(move |line| {
                let start = range.start.max(line.range.start);
                let end = range.end.min(line.range.end);
                let breaks = range.end > line.range.end && !line.goes_on;
                (line, start, end, breaks)
            })
    }

    pub(crate) fn len(&self) -> usize {
        self.length
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::style::Family;
    use crate::text::FixedShaper;
    use crate::text::content::{rich_text, span};

    /// 5 points a character.
    const STYLE: TextStyle = TextStyle {
        family: Family::System,
        size: 10.0,
        weight: 400,
        line_height: 12.0,
        letter_spacing: 0.0,
    };

    fn lay(text: &str, width: Option<f32>, max_lines: Option<usize>) -> Lines {
        let setting = Setting {
            width,
            max_lines,
            ..Setting::new(&STYLE)
        };
        Lines::lay(&mut FixedShaper, text, &setting, None)
    }

    fn widths(text: &str, width: Option<f32>, max_lines: Option<usize>) -> Vec<f32> {
        let lines = lay(text, width, max_lines);
        let paragraphs = lines.paragraphs.iter();
        paragraphs
            .flat_map(|p| p.paragraph.lines.iter().map(|line| line.width))
            .collect()
    }

    fn ranges(lines: &Lines) -> Vec<Range<usize>> {
        lines.all().map(|line| line.range).collect()
    }

    #[test]
    fn lines_break_at_words_and_line_breaks() {
        assert_eq!(widths("one two three", Some(40.0), None), [35.0, 25.0]);
        assert_eq!(widths("one\n\ntwo four", None, None), [15.0, 0.0, 40.0]);
        assert_eq!(widths("abcdef", Some(20.0), None), [20.0, 10.0]);
        assert_eq!(widths("", Some(20.0), None), [0.0]);
    }

    #[test]
    fn the_last_line_allowed_ends_with_an_ellipsis() {
        assert_eq!(widths("one two three", Some(40.0), Some(1)), [40.0]);
        assert_eq!(widths("one two three", Some(40.0), Some(2)), [35.0, 25.0]);
        assert_eq!(widths("one\ntwo", None, Some(1)), [20.0]);
        assert_eq!(widths("abc", Some(1.0), Some(1)), [5.0]);
    }

    #[test]
    fn an_ellipsis_stands_for_the_rest_of_the_text() {
        let lines = lay("one\ntwo", None, Some(1));
        assert_eq!(ranges(&lines), vec![0..7]);
        let end = Point { x: 100.0, y: 0.0 };
        assert_eq!(lines.spot_at(end), Spot::at(7));
        assert_eq!(lines.x_of(Spot::at(5)), 15.0);
    }

    /// Of `text`, with what is in `bold` twice as wide.
    fn lay_bold(
        text: &str,
        bold: Range<usize>,
        width: Option<f32>,
        max_lines: Option<usize>,
    ) -> Lines {
        let content = rich_text([
            span(&text[..bold.start]),
            span(&text[bold.clone()]).weight(700),
            span(&text[bold.end..]),
        ]);
        let setting = Setting {
            width,
            max_lines,
            ..Setting::new(&STYLE)
        };
        Lines::of(&mut FixedShaper, &content, &setting)
    }

    #[test]
    fn parts_in_other_fonts_keep_them_on_each_line() {
        let lines = lay_bold("one two\nsix", 4..9, None, None);
        let widths: Vec<_> = lines.all().map(|line| line.shaped.width).collect();
        assert_eq!(widths, [50.0, 20.0]);
        let lines = lay_bold("one two six", 4..7, Some(40.0), None);
        assert_eq!(ranges(&lines), [0..4, 4..8, 8..11]);
        let widths: Vec<_> = lines.all().map(|line| line.shaped.width).collect();
        assert_eq!(widths, [20.0, 35.0, 15.0]);
    }

    #[test]
    fn an_ellipsis_is_as_what_is_before_it() {
        let lines = lay_bold("one two", 1..5, Some(35.0), Some(1));
        let line = lines.all().next().unwrap();
        assert_eq!((line.shaped.width, line.last_shown), (35.0, Some(2)));
        assert_eq!(line.shaped.glyphs.last().unwrap().at, 2);
        let marked = |range| -> Vec<_> {
            let marks = lines.marks(range);
            marks.map(|mark| (mark.rect.x, mark.rect.width)).collect()
        };
        assert_eq!(marked(0..1), [(0.0, 5.0)]);
        assert_eq!(marked(1..5), [(5.0, 30.0)]);
        assert_eq!(marked(5..7), []);
    }

    #[test]
    fn a_place_between_two_lines_is_in_either() {
        let lines = lay("one two three\r\nx", Some(40.0), None);
        assert_eq!(ranges(&lines), [0..8, 8..13, 15..16]);
        let next = Spot::at(8);
        let end = Spot {
            at: 8,
            ends_line: true,
        };
        assert_eq!((lines.caret(next).x, lines.caret(next).y), (0.0, 13.0));
        assert_eq!((lines.caret(end).x, lines.caret(end).y), (40.0, 1.0));
        assert_eq!(lines.spot_at(Point { x: 90.0, y: 3.0 }), end);
        assert_eq!(lines.spot_at(Point { x: 1.0, y: 13.0 }), next);
        assert_eq!(lines.spot_at(Point { x: 90.0, y: 99.0 }), Spot::at(16));
        assert_eq!(lines.spot_at(Point { x: 90.0, y: 14.0 }), Spot::at(13));
    }

    #[test]
    fn steps_go_through_paragraphs() {
        let lines = lay("one two three\n\nx", Some(40.0), None);
        let first = lines.line_of(Spot::at(0));
        let start = |by| lines.step(first, by).map(|id| lines.line(id).range.start);
        assert_eq!(
            [start(1), start(2), start(3)],
            [Some(8), Some(14), Some(15)]
        );
        assert_eq!((start(4), start(-1)), (None, None));
        let last = lines.line_of(Spot::at(16));
        assert_eq!(lines.step(last, -3), Some(first));
    }

    #[test]
    fn a_selection_fills_a_part_of_each_line() {
        let lines = lay("one two three\nx", Some(40.0), None);
        let filled = lines.selection(4..15);
        let parts: Vec<_> = filled.iter().map(|r| (r.x, r.y, r.width)).collect();
        let line_break = 12.0 * BREAK;
        assert_eq!(
            parts,
            [
                (20.0, 0.0, 20.0),
                (0.0, 12.0, 25.0 + line_break),
                (0.0, 24.0, 5.0)
            ]
        );
        assert!(lines.selection(4..4).is_empty());
        assert_eq!(lines.letters(8..9), [Rect::new(0.0, 13.0, 5.0, 10.0)]);
    }

    #[test]
    fn paragraphs_that_stay_are_not_laid_out_again() {
        let setting = Setting::new(&STYLE);
        let before = Lines::lay(&mut FixedShaper, "a\nb\nc\nd", &setting, None);
        let after = Lines::lay(&mut FixedShaper, "a\nb!\nx\nc\nd", &setting, Some(&before));
        let is_kept = |now: usize, was: usize| {
            Rc::ptr_eq(
                &after.paragraphs[now].paragraph,
                &before.paragraphs[was].paragraph,
            )
        };
        assert!(is_kept(0, 0) && is_kept(3, 2) && is_kept(4, 3));
        assert_eq!(ranges(&after), [0..1, 2..4, 5..6, 7..8, 9..10]);
        assert_eq!(after.height, 60.0);
        let same = Lines::lay(&mut FixedShaper, "a\na", &setting, None);
        let fewer = Lines::lay(&mut FixedShaper, "a", &setting, Some(&same));
        assert_eq!(ranges(&fewer), vec![0..1]);
    }
}
