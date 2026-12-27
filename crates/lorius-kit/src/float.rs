/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

use std::rc::Rc;

use lorius_gfx::Point;
use lorius_ui::{
    Built, Common, Element, Interact, Interaction, Look, Paint, PaintExt, Style, ViewCx, Widget,
    column, style,
};

use crate::made::{Part, made};
use crate::theme::{Theme, closing, face, rim, theme};

#[derive(Clone)]
pub struct Float {
    common: Common,
    look: Look,
    interaction: Interaction,
    content: Element,
}

/// The surface of what is over the window, around `content`: for popovers, and for
/// [`context_menu`](lorius_ui::OpenExt::context_menu) and
/// [`drop_down`](lorius_ui::OpenExt::drop_down) where they show more than a [`menu`](crate::menu).
pub fn float(content: Element) -> Rc<Float> {
    Rc::new(Float {
        common: Common::default(),
        look: Look::default(),
        interaction: Interaction::default(),
        content,
    })
}

impl Paint for Float {
    fn look_mut(&mut self) -> &mut Look {
        &mut self.look
    }
}

impl Interact for Float {
    fn interaction_mut(&mut self) -> &mut Interaction {
        &mut self.interaction
    }
}

impl Widget for Float {
    fn common(&self) -> &Common {
        &self.common
    }

    fn common_mut(&mut self) -> &mut Common {
        &mut self.common
    }

    fn build(&self, cx: &mut ViewCx) -> Built {
        let look = made(&theme(cx), Part::Float, |theme| {
            surface(theme)
                .padding(12.0)
                .animate(closing(theme))
                .style(theme.float.clone())
        });
        let mut element = column([self.content.clone()])
            .style(look)
            .look(self.look.clone());
        *Rc::make_mut(&mut element).interaction_mut() = self.interaction.clone();
        element.into()
    }
}

pub(crate) fn surface(theme: &Theme) -> Style {
    let (colors, gloss) = (&theme.colors, theme.gloss);
    style()
        .radius(8.0)
        .text_style(theme.text)
        .foreground(colors.ink)
        .selection(colors.selection())
        .background(face(colors.float, [0.012, 0.0, 0.0]))
        .border(gloss.rim, rim(gloss.float_glint, gloss.float_line))
        .shadow(Point { x: 0.0, y: 6.0 }, 20.0, gloss.shadow)
}
