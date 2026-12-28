/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

use std::rc::Rc;

use lorius_ui::{
    Alert, Align, Built, Common, Dialog, Element, ElementExt, Insets, IntoElement, IntoText,
    PaintExt, SharedText, Style, TextStyle, ViewCx, Widget, appear, column, disappear, row, spacer,
    style, text, title_bar,
};

use crate::made::{Part, made};
use crate::theme::{Theme, face, theme};

const PADDING: f32 = 16.0;
const MAX_WIDTH: f32 = 440.0;

/// What `content` makes under a bar with `title` and the close button, in a
/// [`dialog`](lorius_ui::dialog()). At the end of the content, [`actions`] go. It is as wide as
/// what is in it up to 440 points, unless `width` or `max_width` is set.
pub fn dialog<E: IntoElement>(
    title: impl Into<String>,
    content: impl Fn(&mut ViewCx) -> E + 'static,
) -> Dialog {
    let title = title.into();
    let shown = title.clone();
    let inside = move |cx: &mut ViewCx| {
        let theme = theme(cx);
        let name = TextStyle {
            weight: 650,
            ..theme.text
        };
        let bar = title_bar([text(shown.clone())
            .max_lines(1)
            .trim()
            .text_style(name)
            .style(theme.dialog.title.clone())])
        .padding_xy(PADDING, 0.0);
        let below = Insets {
            top: theme.gap,
            ..Insets::all(PADDING)
        };
        let content = column([content(cx).into_element()]).padding_insets(below);
        column([bar, content]).style(made(&theme, Part::Dialog, surface))
    };
    lorius_ui::dialog(title, inside).max_width(MAX_WIDTH)
}

/// What `content` makes in an [`alert`](lorius_ui::alert()), over a dimmed window. A [`heading`]
/// goes at the start of the content and [`actions`] at the end. It is as wide as a [`dialog`].
pub fn alert<E: IntoElement>(content: impl Fn(&mut ViewCx) -> E + 'static) -> Alert {
    let inside = move |cx: &mut ViewCx| {
        let theme = theme(cx);
        column([content(cx).into_element()])
            .padding(PADDING)
            .style(made(&theme, Part::Dialog, surface))
    };
    lorius_ui::alert(inside)
        .scrim(|cx| theme(cx).colors.scrim)
        .max_width(MAX_WIDTH)
}

fn surface(theme: &Theme) -> Style {
    style()
        .text_style(theme.text)
        .foreground(theme.colors.ink)
        .selection(theme.colors.selection())
        .background(face(theme.colors.float, [0.012, 0.0, 0.0]))
        .animate(appear(theme.motion.dialog, |f| f.opacity(0.0).scale(0.96)))
        .animate(disappear(theme.motion.dialog, |f| f.opacity(0.0)))
        .style(theme.dialog.whole.clone())
}

#[derive(Clone)]
pub struct Heading {
    common: Common,
    text: SharedText,
}

/// What an [`alert`] asks or tells, above the rest of it.
pub fn heading(text: impl IntoText) -> Rc<Heading> {
    Rc::new(Heading {
        common: Common::default(),
        text: text.into_text(),
    })
}

impl Widget for Heading {
    fn common(&self) -> &Common {
        &self.common
    }

    fn common_mut(&mut self) -> &mut Common {
        &mut self.common
    }

    fn build(&self, cx: &mut ViewCx) -> Built {
        let theme = theme(cx);
        let large = TextStyle {
            size: theme.text.size * 1.1,
            line_height: (theme.text.line_height * 1.1).round(),
            weight: 650,
            ..theme.text
        };
        text(self.text.clone())
            .text_style(large)
            .style(theme.dialog.title.clone())
            .into()
    }
}

#[derive(Clone)]
pub struct Actions {
    common: Common,
    leading: Vec<Element>,
    buttons: Vec<Element>,
}

/// The buttons at the end of a [`dialog`] or an [`alert`], from the left to the right as given,
/// against the right side. Enter presses the [`primary`](crate::Button::primary) one.
pub fn actions<const N: usize>(buttons: [Element; N]) -> Rc<Actions> {
    Rc::new(Actions {
        common: Common::default(),
        leading: Vec::new(),
        buttons: buttons.into(),
    })
}

impl Actions {
    /// Adds a button at the left side, away from the others.
    pub fn leading(mut self: Rc<Self>, button: Element) -> Rc<Self> {
        Rc::make_mut(&mut self).leading.push(button);
        self
    }
}

impl Widget for Actions {
    fn common(&self) -> &Common {
        &self.common
    }

    fn common_mut(&mut self) -> &mut Common {
        &mut self.common
    }

    fn build(&self, cx: &mut ViewCx) -> Built {
        let theme = theme(cx);
        let button = |button: Element| -> Element { row([button.grow(1.0)]).min_width(76.0) };
        let gap: Element = spacer();
        let buttons = self
            .leading
            .iter()
            .cloned()
            .map(button)
            .chain([gap])
            .chain(self.buttons.iter().cloned().map(button));
        // With the gap above it, as far from the rest as from the edges.
        let above = Insets {
            top: (PADDING - theme.gap).max(0.0),
            ..Insets::ZERO
        };
        row([])
            .children(buttons)
            .gap(theme.gap + 2.0)
            .align(Align::Center)
            .padding_insets(above)
            .style(theme.dialog.actions.clone())
            .into()
    }
}
