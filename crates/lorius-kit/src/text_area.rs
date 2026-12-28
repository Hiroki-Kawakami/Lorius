/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

use std::rc::Rc;

use lorius_ui::{
    Built, Common, EventCx, Interact, Interaction, IntoText, Look, OpenExt, Paint, PaintExt,
    SharedText, TextArea as Input, ViewCx, Widget, text_area as input,
};

use crate::made::{Part, made};
use crate::text_field::{edit_menu, field, placeholder};
use crate::theme::theme;

#[derive(Clone)]
pub struct TextArea {
    input: Rc<Input>,
    placeholder: Option<SharedText>,
    look: Look,
    invalid: bool,
}

/// Lines of text to edit, showing `value`, which the view keeps up to date from
/// [`on_change`](TextArea::on_change). It grows with its text from three lines on, and scrolls it
/// where it cannot. Its [`context_menu`](OpenExt::context_menu) is one for editing unless another
/// is set.
pub fn text_area(value: impl Into<String>) -> Rc<TextArea> {
    Rc::new(TextArea {
        input: input(value).min_lines(3).context_menu(edit_menu),
        placeholder: None,
        look: Look::default(),
        invalid: false,
    })
}

impl TextArea {
    /// Shown while the field is empty.
    pub fn placeholder(mut self: Rc<Self>, text: impl IntoText) -> Rc<Self> {
        Rc::make_mut(&mut self).placeholder = Some(text.into_text());
        self
    }

    /// Is at least as high as that many lines; three unless this says so. With one, it is as
    /// high as a [`text_field`](crate::text_field).
    pub fn min_lines(self: Rc<Self>, lines: usize) -> Rc<Self> {
        self.change(|input| input.min_lines(lines))
    }

    /// Does not grow higher than that many lines.
    pub fn max_lines(self: Rc<Self>, lines: usize) -> Rc<Self> {
        self.change(|input| input.max_lines(lines))
    }

    /// Runs with the whole text after each edit by the user, but not while an input method
    /// composes.
    pub fn on_change(self: Rc<Self>, handler: impl Fn(&str, &mut EventCx) + 'static) -> Rc<Self> {
        self.change(|input| input.on_change(handler))
    }

    /// Runs on [`Confirm`](lorius_ui::action::Confirm), which is `mod-enter`. Without it, that
    /// goes to what is around the field.
    pub fn on_submit(self: Rc<Self>, handler: impl Fn(&mut EventCx) + 'static) -> Rc<Self> {
        self.change(|input| input.on_submit(handler))
    }

    /// Runs on Escape. Without it, Escape goes to what is around the field.
    pub fn on_cancel(self: Rc<Self>, handler: impl Fn(&mut EventCx) + 'static) -> Rc<Self> {
        self.change(|input| input.on_cancel(handler))
    }

    /// Whether the field shows that its text will not do.
    pub fn invalid(mut self: Rc<Self>, invalid: bool) -> Rc<Self> {
        Rc::make_mut(&mut self).invalid = invalid;
        self
    }

    fn change(mut self: Rc<Self>, change: impl FnOnce(Rc<Input>) -> Rc<Input>) -> Rc<Self> {
        let this = Rc::make_mut(&mut self);
        // Changing one that is still held here would copy its text.
        let taken = std::mem::replace(&mut this.input, input(""));
        this.input = change(taken);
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
        Rc::make_mut(&mut self.input).interaction_mut()
    }
}

impl Widget for TextArea {
    fn common(&self) -> &Common {
        self.input.common()
    }

    fn common_mut(&mut self) -> &mut Common {
        Rc::make_mut(&mut self.input).common_mut()
    }

    fn build(&self, cx: &mut ViewCx) -> Built {
        let invalid = self.invalid;
        let look = made(&theme(cx), Part::TextArea { invalid }, |theme| {
            let mut look = field(theme, invalid);
            // What the height of a field leaves around its line is around these.
            if let Some(height) = look.layout.height.take() {
                let around = ((height - theme.text.line_height) / 2.0).max(0.0);
                let padding = look.layout.padding.get_or_insert_default();
                padding.top = padding.top.max(around);
                padding.bottom = padding.bottom.max(around);
            }
            look
        });
        let mut input = Rc::clone(&self.input);
        if let Some(text) = &self.placeholder {
            let on = Rc::make_mut(&mut input).interaction_mut();
            let text = placeholder(text, on);
            input = input.placeholder(text);
        }
        input.style(look).look(self.look.clone()).into()
    }
}
