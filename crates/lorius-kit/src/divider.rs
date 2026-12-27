/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

use std::rc::Rc;

use lorius_ui::{Align, Built, Common, Look, Paint, PaintExt, ViewCx, Widget, row, style};

use crate::made::{Part, made};
use crate::theme::theme;

#[derive(Clone)]
pub struct Divider {
    common: Common,
    look: Look,
}

/// A line between regions, across the row or column it is in. Its `basis` is how thick it is.
pub fn divider() -> Rc<Divider> {
    Rc::new(Divider {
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
    fn common(&self) -> &Common {
        &self.common
    }

    fn common_mut(&mut self) -> &mut Common {
        &mut self.common
    }

    fn build(&self, cx: &mut ViewCx) -> Built {
        let line = made(&theme(cx), Part::Divider, |theme| {
            style()
                .basis(1.0)
                .align_self(Align::Stretch)
                .background(theme.colors.line)
                .style(theme.divider.clone())
        });
        row([]).style(line).look(self.look.clone()).into()
    }
}
