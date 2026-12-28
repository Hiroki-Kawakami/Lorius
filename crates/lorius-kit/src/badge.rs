/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

use std::rc::Rc;

use lorius_gfx::Color;
use lorius_ui::{
    Align, Built, Common, IntoText, Look, Paint, PaintExt, SharedText, Style, TextStyle, ViewCx,
    Widget, row, style, text,
};

use crate::made::{Part, made};
use crate::theme::{Theme, rim, theme};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum Kind {
    Plain,
    Ok,
    Warn,
    Danger,
}

#[derive(Clone)]
pub struct Badge {
    common: Common,
    look: Look,
    text: SharedText,
    kind: Kind,
}

/// A word or a number that marks what it is beside.
pub fn badge(text: impl IntoText) -> Rc<Badge> {
    Rc::new(Badge {
        common: Common::default(),
        look: Look::default(),
        text: text.into_text(),
        kind: Kind::Plain,
    })
}

impl Badge {
    /// Says that all is well.
    pub fn ok(mut self: Rc<Self>) -> Rc<Self> {
        Rc::make_mut(&mut self).kind = Kind::Ok;
        self
    }

    /// Says that something wants attention.
    pub fn warn(mut self: Rc<Self>) -> Rc<Self> {
        Rc::make_mut(&mut self).kind = Kind::Warn;
        self
    }

    /// Says that something is wrong.
    pub fn danger(mut self: Rc<Self>) -> Rc<Self> {
        Rc::make_mut(&mut self).kind = Kind::Danger;
        self
    }
}

impl Paint for Badge {
    fn look_mut(&mut self) -> &mut Look {
        &mut self.look
    }
}

impl Widget for Badge {
    fn common(&self) -> &Common {
        &self.common
    }

    fn common_mut(&mut self) -> &mut Common {
        &mut self.common
    }

    fn build(&self, cx: &mut ViewCx) -> Built {
        let look = made(&theme(cx), Part::Badge(self.kind), |theme| {
            whole(theme, self.kind)
        });
        row([text(self.text.clone()).max_lines(1)])
            .style(look)
            .look(self.look.clone())
            .into()
    }
}

fn whole(theme: &Theme, kind: Kind) -> Style {
    let colors = &theme.colors;
    let size = theme.text.size / 1.2;
    let shape = style()
        .height((size * 1.6).round())
        .padding_xy(6.0, 0.0)
        .radius(4.0)
        .align(Align::Center)
        .text_style(TextStyle {
            size,
            line_height: (size * 1.4).round(),
            weight: 650,
            ..theme.text
        });
    let face = match kind {
        Kind::Plain => plain(theme),
        Kind::Ok => tinted(theme, colors.ok),
        Kind::Warn => tinted(theme, colors.warn),
        Kind::Danger => tinted(theme, colors.danger),
    };
    shape.style(face).style(theme.badge.clone())
}

fn plain(theme: &Theme) -> Style {
    let gloss = theme.gloss;
    style()
        .foreground(theme.colors.ink)
        .background(gloss.face)
        .border(gloss.rim, rim(gloss.glint, gloss.line))
}

fn tinted(theme: &Theme, color: Color) -> Style {
    let line = color.alpha(0.6);
    style()
        .foreground(color)
        .background(color.alpha(0.12))
        .border(theme.gloss.rim, rim(line, line))
}
