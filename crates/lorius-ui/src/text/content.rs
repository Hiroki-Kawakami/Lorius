/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

//! What can be shown as text: a string, or one with parts that look different.

use std::borrow::Cow;
use std::fmt;
use std::ops::Range;
use std::rc::Rc;

use lorius_gfx::Color;

use crate::core::style::{Family, TextStyle};

/// A string that elements can show, with what looks different in it. Implement it for a type of
/// the app to show that as it is.
pub trait TextContent: 'static {
    fn as_str(&self) -> &str;

    /// The parts that differ from the rest, in the order of the text and none over another.
    fn spans(&self) -> &[TextSpan] {
        &[]
    }
}

/// Text as elements hold it. Clones share it.
pub type SharedText = Rc<dyn TextContent>;

impl fmt::Debug for dyn TextContent {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.as_str().fmt(f)
    }
}

impl PartialEq for dyn TextContent {
    fn eq(&self, other: &Self) -> bool {
        self.as_str() == other.as_str() && self.spans() == other.spans()
    }
}

impl TextContent for String {
    fn as_str(&self) -> &str {
        self
    }
}

/// What elements that show text take: a string, or any other [`TextContent`].
pub trait IntoText {
    fn into_text(self) -> SharedText;
}

impl<T: TextContent> IntoText for T {
    fn into_text(self) -> SharedText {
        Rc::new(self)
    }
}

impl IntoText for SharedText {
    fn into_text(self) -> SharedText {
        self
    }
}

impl IntoText for &SharedText {
    fn into_text(self) -> SharedText {
        Rc::clone(self)
    }
}

macro_rules! into_text {
    ($($type:ty),*) => {
        $(impl IntoText for $type {
            fn into_text(self) -> SharedText {
                Rc::new(String::from(self))
            }
        })*
    };
}

into_text!(&str, &mut str, &String, char, Box<str>, Cow<'_, str>);

/// How a part of a text differs from the rest. What is not set is as in the rest.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct SpanStyle {
    pub foreground: Option<Color>,
    pub background: Option<Color>,
    /// 100 to 900, as in CSS.
    pub weight: Option<u16>,
    pub family: Option<Family>,
    pub underline: bool,
    pub strikethrough: bool,
}

/// Which bytes of a text have a style of their own.
#[derive(Debug, Clone, PartialEq)]
pub struct TextSpan {
    pub range: Range<usize>,
    pub style: SpanStyle,
}

/// A piece of a [`rich_text`]; made by [`span`].
#[derive(Debug, Clone, PartialEq)]
pub struct Span {
    text: String,
    style: SpanStyle,
}

/// `text` as a piece of a [`rich_text`].
pub fn span(text: impl Into<String>) -> Span {
    Span {
        text: text.into(),
        style: SpanStyle::default(),
    }
}

impl Span {
    pub fn foreground(mut self, color: Color) -> Self {
        self.style.foreground = Some(color);
        self
    }

    /// Fills what is behind the piece, as high as its lines.
    pub fn background(mut self, color: Color) -> Self {
        self.style.background = Some(color);
        self
    }

    /// 100 to 900, as in CSS.
    pub fn weight(mut self, weight: u16) -> Self {
        self.style.weight = Some(weight);
        self
    }

    pub fn family(mut self, family: Family) -> Self {
        self.style.family = Some(family);
        self
    }

    pub fn underline(mut self) -> Self {
        self.style.underline = true;
        self
    }

    pub fn strikethrough(mut self) -> Self {
        self.style.strikethrough = true;
        self
    }
}

/// A string with parts that look different; made by [`rich_text`].
#[derive(Debug, Clone, Default, PartialEq)]
pub struct RichText {
    text: String,
    spans: Vec<TextSpan>,
}

/// One text of `spans`, one right after another, for whatever shows text.
pub fn rich_text(spans: impl IntoIterator<Item = Span>) -> RichText {
    let mut whole = RichText::default();
    for Span { text, style } in spans {
        let start = whole.text.len();
        whole.text.push_str(&text);
        if !text.is_empty() && style != SpanStyle::default() {
            whole.spans.push(TextSpan {
                range: start..whole.text.len(),
                style,
            });
        }
    }
    whole
}

impl RichText {
    /// `content` with `added` put in at `at`, which looks as what it is in the middle of.
    pub(crate) fn with_added(content: &dyn TextContent, at: usize, added: &str) -> Self {
        let mut text = content.as_str().to_owned();
        text.insert_str(at, added);
        let mut spans = content.spans().to_vec();
        for TextSpan { range, .. } in &mut spans {
            if range.start >= at {
                range.start += added.len();
            }
            if range.end > at {
                range.end += added.len();
            }
        }
        Self { text, spans }
    }
}

impl TextContent for RichText {
    fn as_str(&self) -> &str {
        &self.text
    }

    fn spans(&self) -> &[TextSpan] {
        &self.spans
    }
}

/// A part of a text in another font.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct FontRun {
    pub(crate) range: Range<usize>,
    weight: Option<u16>,
    family: Option<Family>,
}

impl FontRun {
    /// In a text of `style`.
    pub(crate) fn style(&self, style: &TextStyle) -> TextStyle {
        TextStyle {
            weight: self.weight.unwrap_or(style.weight),
            family: self.family.unwrap_or(style.family),
            ..*style
        }
    }
}

fn told_runs(content: &dyn TextContent) -> impl Iterator<Item = FontRun> {
    let spans = content.spans().iter();
    spans
        .filter(|span| span.style.weight.is_some() || span.style.family.is_some())
        .map(|TextSpan { range, style }| FontRun {
            range: range.clone(),
            weight: style.weight,
            family: style.family,
        })
}

/// The parts of `content` in other fonts. Those that are not as [`TextContent::spans`] has to
/// tell them are left out.
pub(crate) fn font_runs(content: &dyn TextContent) -> Vec<FontRun> {
    let text = content.as_str();
    let mut after = 0;
    let fits = told_runs(content).filter(|FontRun { range, .. }| {
        let fits = after <= range.start && !range.is_empty() && text.get(range.clone()).is_some();
        if fits {
            after = range.end;
        } else {
            eprintln!("[lorius] no span can be at {range:?} of a text");
        }
        fits
    });
    fits.collect()
}

/// The parts of `runs` in `range` of their text, from the start of that.
pub(crate) fn runs_in(runs: &[FontRun], range: &Range<usize>) -> Vec<FontRun> {
    let inside = runs.iter().filter_map(|run| {
        let start = run.range.start.max(range.start);
        let end = run.range.end.min(range.end);
        (start < end).then(|| FontRun {
            range: start - range.start..end - range.start,
            ..run.clone()
        })
    });
    inside.collect()
}

/// Whether both take the same room in the same style.
pub(crate) fn lays_out_as(a: &SharedText, b: &SharedText) -> bool {
    Rc::ptr_eq(a, b) || (a.as_str() == b.as_str() && told_runs(&**a).eq(told_runs(&**b)))
}

/// Whether both say and look the same.
pub(crate) fn same(a: &SharedText, b: &SharedText) -> bool {
    Rc::ptr_eq(a, b) || **a == **b
}

/// What to draw a text with.
#[derive(Clone, Copy)]
pub(crate) struct Ink<'a> {
    pub(crate) color: Color,
    pub(crate) spans: &'a [TextSpan],
    /// Parts have no colors of their own.
    pub(crate) plain: bool,
}

impl<'a> Ink<'a> {
    pub(crate) fn new(color: Color) -> Self {
        Self {
            color,
            spans: &[],
            plain: false,
        }
    }

    pub(crate) fn of(content: &'a dyn TextContent, color: Color) -> Self {
        Self {
            spans: content.spans(),
            ..Self::new(color)
        }
    }

    pub(crate) fn in_span(&self, style: &SpanStyle) -> Color {
        let own = style.foreground.filter(|_| !self.plain);
        own.unwrap_or(self.color)
    }

    /// Of what is at byte `at`.
    pub(crate) fn at(&self, at: usize) -> Color {
        if self.spans.is_empty() || self.plain {
            return self.color;
        }
        let next = self.spans.partition_point(|span| span.range.end <= at);
        match self.spans.get(next) {
            Some(span) if span.range.start <= at => self.in_span(&span.style),
            _ => self.color,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RED: Color = Color::rgb(0xff0000);
    const BLUE: Color = Color::rgb(0x0000ff);

    fn ranges(content: &dyn TextContent) -> Vec<Range<usize>> {
        let spans = content.spans().iter();
        spans.map(|span| span.range.clone()).collect()
    }

    #[test]
    fn pieces_become_one_text() {
        let text = rich_text([
            span("a "),
            span("bc").foreground(RED),
            span("").underline(),
            span(" d").weight(700),
        ]);
        assert_eq!((text.as_str(), ranges(&text)), ("a bc d", vec![2..4, 4..6]));
        let runs = font_runs(&text);
        assert_eq!(runs.len(), 1);
        assert_eq!(runs[0].style(&TextStyle::default()).weight, 700);
        assert_eq!(runs_in(&runs, &(3..5))[0].range, 1..2);
        assert!(runs_in(&runs, &(0..4)).is_empty());
    }

    #[test]
    fn what_is_shown_as_text_needs_no_more_than_a_string() {
        struct Name(&'static str);

        impl TextContent for Name {
            fn as_str(&self) -> &str {
                self.0
            }
        }

        let all = [
            "a".into_text(),
            'a'.into_text(),
            String::from("a").into_text(),
            (&String::from("a")).into_text(),
            Cow::Borrowed("a").into_text(),
            Name("a").into_text(),
            (Rc::new(Name("a")) as SharedText).into_text(),
            rich_text([span("a")]).into_text(),
        ];
        assert!(all.iter().all(|text| same(text, &all[0])));
        let underlined = rich_text([span("a").underline()]).into_text();
        assert!(!same(&underlined, &all[0]) && lays_out_as(&underlined, &all[0]));
    }

    #[test]
    fn what_is_added_moves_what_is_after_it() {
        let text = rich_text([
            span("ab").foreground(RED),
            span("cd").foreground(BLUE),
            span("e").underline(),
        ]);
        let added = |at| ranges(&RichText::with_added(&text, at, "--"));
        assert_eq!(added(2), [0..2, 4..6, 6..7]);
        assert_eq!(added(3), [0..2, 2..6, 6..7]);
        assert_eq!(added(5), [0..2, 2..4, 4..5]);
    }

    #[test]
    fn spans_that_cannot_be_are_left_out() {
        struct Wrong(Vec<TextSpan>);

        impl TextContent for Wrong {
            fn as_str(&self) -> &str {
                "aあb"
            }

            fn spans(&self) -> &[TextSpan] {
                &self.0
            }
        }

        let bold = |range| TextSpan {
            range,
            style: SpanStyle {
                weight: Some(700),
                ..SpanStyle::default()
            },
        };
        let wrong = Wrong(vec![bold(0..4), bold(1..4), bold(2..5), bold(4..9)]);
        let kept: Vec<_> = font_runs(&wrong).into_iter().map(|run| run.range).collect();
        assert_eq!(kept, vec![0..4]);
    }

    #[test]
    fn colors_are_those_of_the_span_a_byte_is_in() {
        let text = rich_text([span("a"), span("b").foreground(RED), span("c").underline()]);
        let ink = Ink::of(&text, BLUE);
        assert_eq!([0, 1, 2, 3].map(|at| ink.at(at)), [BLUE, RED, BLUE, BLUE]);
        assert_eq!(Ink { plain: true, ..ink }.at(1), BLUE);
    }
}
