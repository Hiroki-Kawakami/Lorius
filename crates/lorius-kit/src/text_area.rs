/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

use lorius_ui::{
    Built, Common, EventCx, Interact, Interaction, Look, OpenExt, Paint, PaintExt,
    TextArea as Input, ViewCx, Widget, text_area as input,
};

use crate::text_field::{edit_menu, field, invalid};
use crate::theme::theme;

pub struct TextArea {
    input: Box<Input>,
    look: Look,
    invalid: bool,
}

/// Lines of text to edit, showing `value`, which the view keeps up to date from
/// [`on_change`](TextArea::on_change). It grows with its text from three lines on, and scrolls it
/// where it cannot. Its [`context_menu`](OpenExt::context_menu) is one for editing unless another
/// is set.
pub fn text_area(value: impl Into<String>) -> Box<TextArea> {
    Box::new(TextArea {
        input: input(value).min_lines(3).context_menu(edit_menu),
        look: Look::default(),
        invalid: false,
    })
}

impl TextArea {
    /// Shown while the field is empty.
    pub fn placeholder(mut self: Box<Self>, text: impl Into<String>) -> Box<Self> {
        self.input = self.input.placeholder(text);
        self
    }

    /// Is at least as high as that many lines; three unless this says so. With one, it is as
    /// high as a [`text_field`](crate::text_field).
    pub fn min_lines(mut self: Box<Self>, lines: usize) -> Box<Self> {
        self.input = self.input.min_lines(lines);
        self
    }

    /// Does not grow higher than that many lines.
    pub fn max_lines(mut self: Box<Self>, lines: usize) -> Box<Self> {
        self.input = self.input.max_lines(lines);
        self
    }

    /// Runs with the whole text after each edit by the user, but not while an input method
    /// composes.
    pub fn on_change(
        mut self: Box<Self>,
        handler: impl Fn(&str, &mut EventCx) + 'static,
    ) -> Box<Self> {
        self.input = self.input.on_change(handler);
        self
    }

    /// Runs on [`Confirm`](lorius_ui::action::Confirm), which is `mod-enter`. Without it, that
    /// goes to what is around the field.
    pub fn on_submit(mut self: Box<Self>, handler: impl Fn(&mut EventCx) + 'static) -> Box<Self> {
        self.input = self.input.on_submit(handler);
        self
    }

    /// Runs on Escape. Without it, Escape goes to what is around the field.
    pub fn on_cancel(mut self: Box<Self>, handler: impl Fn(&mut EventCx) + 'static) -> Box<Self> {
        self.input = self.input.on_cancel(handler);
        self
    }

    /// Whether the field shows that its text will not do.
    pub fn invalid(mut self: Box<Self>, invalid: bool) -> Box<Self> {
        self.invalid = invalid;
        self
    }
}

impl Paint for TextArea {
    fn look_mut(&mut self) -> &mut Look {
        &mut self.look
    }
}

impl Interact for TextArea {
    fn interaction_mut(&mut self) -> &mut Interaction {
        self.input.interaction_mut()
    }
}

impl Widget for TextArea {
    fn common_mut(&mut self) -> &mut Common {
        self.input.common_mut()
    }

    fn build(self: Box<Self>, cx: &mut ViewCx) -> Built {
        let theme = theme(cx);
        let mut look = field(&theme)
            .style(theme.control.clone())
            .style(theme.field.clone());
        if self.invalid {
            look = look.style(invalid(&theme));
        }
        // What the height of a field leaves around its line is around these.
        if let Some(height) = look.layout.height.take() {
            let around = ((height - theme.text.line_height) / 2.0).max(0.0);
            let padding = look.layout.padding.get_or_insert_default();
            padding.top = padding.top.max(around);
            padding.bottom = padding.bottom.max(around);
        }
        self.input.style(look).look(self.look).into()
    }
}
