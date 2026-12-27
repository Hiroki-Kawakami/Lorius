/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

use std::rc::Rc;

use lorius_gfx::Point;
use lorius_ui::{
    Align, Built, Common, Element, ElementExt, Look, Paint, PaintExt, Style, ViewCx, Widget, row,
    style,
};

use crate::button::Button;
use crate::divider::Divider;
use crate::made::{Part, made};
use crate::theme::{Theme, control, face, rim, theme};

/// What a [`button_group`] holds: a [`button`](crate::button()) or a
/// [`divider`](crate::divider()).
pub trait GroupItem {
    #[doc(hidden)]
    fn grouped(self: Rc<Self>) -> Element;
}

impl GroupItem for Button {
    fn grouped(self: Rc<Self>) -> Element {
        self.in_group()
    }
}

impl GroupItem for Divider {
    fn grouped(self: Rc<Self>) -> Element {
        row([self]).padding_xy(0.5, 3.0)
    }
}

#[derive(Clone)]
pub struct ButtonGroup {
    common: Common,
    look: Look,
    items: Vec<Element>,
}

/// Buttons side by side in one box, for what belongs together. Each is pressed, selected and
/// disabled, opens things and takes Tab by itself; it has a face only while the pointer is on it,
/// it is pressed or it is selected, and being primary or danger only colors what it says. A
/// [`divider`](crate::divider()) goes where one is wanted.
pub fn button_group<const N: usize>(items: [Rc<dyn GroupItem>; N]) -> Rc<ButtonGroup> {
    Rc::new(ButtonGroup {
        common: Common::default(),
        look: Look::default(),
        items: items.into_iter().map(GroupItem::grouped).collect(),
    })
}

impl Paint for ButtonGroup {
    fn look_mut(&mut self) -> &mut Look {
        &mut self.look
    }
}

impl Widget for ButtonGroup {
    fn common(&self) -> &Common {
        &self.common
    }

    fn common_mut(&mut self) -> &mut Common {
        &mut self.common
    }

    fn build(&self, cx: &mut ViewCx) -> Built {
        let look = made(&theme(cx), Part::ButtonGroup, |theme| {
            control()
                .style(around(theme))
                .style(theme.control.clone())
                // Of the control, only the outside is for the box around the buttons.
                .style(style().padding(2.0).gap(1.0).align(Align::Stretch))
                .style(theme.button_group.whole.clone())
        });
        row([])
            .children(self.items.clone())
            .style(look)
            .look(self.look.clone())
            .into()
    }
}

fn around(theme: &Theme) -> Style {
    let gloss = theme.gloss;
    style()
        .background(face(gloss.face, gloss.sheen))
        .border(gloss.rim, rim(gloss.glint, gloss.line))
        .inner_shadow(Point::default(), 3.0, gloss.glow)
}
