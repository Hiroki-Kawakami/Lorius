/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

use std::rc::Rc;

use lorius_gfx::Color;
use lorius_ui::{
    Align, Animated, Built, Common, Condition, Element, ElementExt, Interact, Interaction, Look,
    Motion, Paint, PaintExt, Style, ViewCx, Widget, row, transition,
};

use crate::made::{Part, made};
use crate::theme::{Theme, face, rim, soft, theme};

#[derive(Clone)]
pub struct ListRow {
    common: Common,
    look: Look,
    interaction: Interaction,
    children: Vec<Element>,
}

/// `children` side by side as a line of a list: an item of a [`collection`](lorius_ui::collection)
/// of [`rows`](lorius_ui::ListLayout::rows) as high as the theme's `row`, which selects it, or
/// one by itself with [`on_press`](lorius_ui::PressExt::on_press).
pub fn list_row<const N: usize>(children: [Element; N]) -> Rc<ListRow> {
    Rc::new(ListRow {
        common: Common::default(),
        look: Look::default(),
        interaction: Interaction::default(),
        children: children.into(),
    })
    .role("list-item")
}

impl Paint for ListRow {
    fn look_mut(&mut self) -> &mut Look {
        &mut self.look
    }
}

impl Interact for ListRow {
    fn interaction_mut(&mut self) -> &mut Interaction {
        &mut self.interaction
    }
}

impl Widget for ListRow {
    fn common(&self) -> &Common {
        &self.common
    }

    fn common_mut(&mut self) -> &mut Common {
        &mut self.common
    }

    fn build(&self, cx: &mut ViewCx) -> Built {
        let look = made(&theme(cx), Part::ListRow, |theme| {
            line(theme).style(theme.list_row.clone())
        });
        let mut element = row([])
            .children(self.children.clone())
            .style(look)
            .look(self.look.clone());
        *Rc::make_mut(&mut element).interaction_mut() = self.interaction.clone();
        element.into()
    }
}

fn line(theme: &Theme) -> Style {
    highlighted(theme)
        .height(theme.row)
        .padding_xy(7.0, 0.0)
        .gap(6.0)
        .align(Align::Center)
        .radius(4.0)
        .text_style(theme.text)
}

/// The look of an item of a list as the pointer, the selection and the focus are on it.
pub(crate) fn highlighted(theme: &Theme) -> Style {
    let colors = &theme.colors;
    let flat = |color| face(color, [0.0; 3]);
    soft(theme)
        .background(flat(Color::TRANSPARENT))
        .when(Condition::HOVERED, |v| {
            v.background(flat(theme.gloss.face_hovered))
        })
        .when(Condition::SELECTED, |v| {
            v.background(flat(colors.accent.alpha(0.24)))
                .animate(transition(Animated::COLOR, Motion::NONE))
        })
        .when(Condition::SELECTED | Condition::HOVERED, |v| {
            v.background(flat(colors.accent.alpha(0.32)))
        })
        .when(Condition::INACTIVE, |v| {
            v.background(flat(colors.ink.alpha(0.15)))
        })
        .when(Condition::FOCUS_VISIBLE, |v| {
            v.border(theme.gloss.focus_rim, rim(colors.accent, colors.accent))
        })
        .when(Condition::DISABLED, |v| v.foreground(colors.ink_faint))
}
