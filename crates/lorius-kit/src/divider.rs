/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

use lorius_ui::{Align, Built, Common, Look, Paint, PaintExt, ViewCx, Widget, row, style};

use crate::theme::theme;

pub struct Divider {
    common: Common,
    look: Look,
}

/// A line between regions, across the row or column it is in. Its `basis` is how thick it is.
pub fn divider() -> Box<Divider> {
    Box::new(Divider {
        common: Common::default(),
        look: Look::default(),
    })
}

impl Paint for Divider {
    fn look_mut(&mut self) -> &mut Look {
        &mut self.look
    }
}

impl Widget for Divider {
    fn common_mut(&mut self) -> &mut Common {
        &mut self.common
    }

    fn build(self: Box<Self>, cx: &mut ViewCx) -> Built {
        let theme = theme(cx);
        let line = style()
            .basis(1.0)
            .align_self(Align::Stretch)
            .background(theme.colors.line);
        row([])
            .style(line)
            .style(theme.divider)
            .look(self.look)
            .into()
    }
}
