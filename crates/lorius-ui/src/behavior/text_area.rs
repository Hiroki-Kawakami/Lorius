/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

use std::rc::Rc;

use crate::behavior::field::{FieldSpec, Rows};
use crate::core::component::{EventCx, ViewCx};
use crate::core::element::{Built, Common, Interaction, Kind, Widget, impl_widget};
use crate::core::style::Look;
use crate::text::content::IntoText;

#[derive(Clone)]
pub struct TextArea {
    common: Common,
    look: Look,
    interaction: Interaction,
    spec: FieldSpec,
}

impl_widget!(TextArea);

/// A text field of many lines showing `value`, which the view keeps:
/// [`on_change`](TextArea::on_change) tells each edit, and the view gives the new text back.
/// Lines break where they have no more room. It grows with its text and scrolls it where it
/// cannot. Its contexts in the keymap are `TextInput` and `TextArea`.
pub fn text_area(value: impl Into<String>) -> Rc<TextArea> {
    Rc::new(TextArea {
        common: Common {
            role: Some("text-area".into()),
            ..Common::default()
        },
        look: Look::default(),
        interaction: Interaction::default(),
        spec: FieldSpec {
            value: value.into(),
            rows: Some(Rows { min: 1, max: None }),
            ..FieldSpec::default()
        },
    })
}

impl TextArea {
    /// Shown while the field is empty.
    pub fn placeholder(mut self: Rc<Self>, text: impl IntoText) -> Rc<Self> {
        Rc::make_mut(&mut self).spec.placeholder = Some(text.into_text());
        self
    }

    /// Is at least as high as that many lines; one unless this says so.
    pub fn min_lines(mut self: Rc<Self>, lines: usize) -> Rc<Self> {
        if let Some(rows) = &mut Rc::make_mut(&mut self).spec.rows {
            rows.min = lines.max(1);
        }
        self
    }

    /// Does not grow higher than that many lines.
    pub fn max_lines(mut self: Rc<Self>, lines: usize) -> Rc<Self> {
        if let Some(rows) = &mut Rc::make_mut(&mut self).spec.rows {
            rows.max = Some(lines.max(1));
        }
        self
    }

    /// Runs with the whole text after each edit by the user, but not while an input method
    /// composes.
    pub fn on_change(
        mut self: Rc<Self>,
        handler: impl Fn(&str, &mut EventCx) + 'static,
    ) -> Rc<Self> {
        Rc::make_mut(&mut self).spec.on_change = Some(Rc::new(handler));
        self
    }

    /// Runs on [`Confirm`](crate::action::Confirm), which is `mod-enter`. Without it, that goes
    /// to what is around the field.
    pub fn on_submit(mut self: Rc<Self>, handler: impl Fn(&mut EventCx) + 'static) -> Rc<Self> {
        Rc::make_mut(&mut self).spec.on_submit = Some(Rc::new(handler));
        self
    }

    /// Runs on Escape. Without it, Escape goes to what is around the field.
    pub fn on_cancel(mut self: Rc<Self>, handler: impl Fn(&mut EventCx) + 'static) -> Rc<Self> {
        Rc::make_mut(&mut self).spec.on_cancel = Some(Rc::new(handler));
        self
    }
}

impl Widget for TextArea {
    fn common(&self) -> &Common {
        &self.common
    }

    fn common_mut(&mut self) -> &mut Common {
        &mut self.common
    }

    fn build(&self, _: &mut ViewCx) -> Built {
        let kind = Kind::Field(self.spec.clone());
        Built::spec(kind, self.look.clone(), self.interaction.clone())
    }
}
