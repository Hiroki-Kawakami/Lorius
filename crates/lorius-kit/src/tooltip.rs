/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

use std::rc::Rc;

use lorius_ui::{
    ElementExt, Interact, IntoText, OpenExt, PaintExt, Unshare, ViewCx, appear, column, text,
};

use crate::float::surface;
use crate::made::{Part, made};
use crate::theme::theme;

/// What can say more about itself.
pub trait TooltipExt: Sized {
    /// Shows `text` near the element when a mouse rests on it. It does not name the element:
    /// one with only an icon needs a [`label`](ElementExt::label) too.
    fn tooltip(self, text: impl IntoText) -> Self;
}

impl<T: Interact + Unshare + ?Sized> TooltipExt for Rc<T> {
    fn tooltip(self, words: impl IntoText) -> Self {
        let words = words.into_text();
        self.hint(move |cx: &mut ViewCx| {
            let look = made(&theme(cx), Part::Tooltip, |theme| {
                surface(theme)
                    .radius(5.0)
                    .padding_xy(7.0, 3.0)
                    .max_width(280.0)
                    .animate(appear(theme.motion.float, |f| f.opacity(0.0)))
                    .style(theme.tooltip.clone())
            });
            column([text(words.clone())]).role("tooltip").style(look)
        })
    }
}
