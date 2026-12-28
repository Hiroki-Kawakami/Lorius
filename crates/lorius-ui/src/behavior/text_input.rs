/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

use std::rc::Rc;

use crate::behavior::field::FieldSpec;
use crate::core::component::{EventCx, ViewCx};
use crate::core::element::{Built, Common, Element, Interaction, Kind, Widget, impl_widget};
use crate::core::style::Look;
use crate::text::content::IntoText;

#[derive(Clone)]
pub struct TextInput {
    common: Common,
    look: Look,
    interaction: Interaction,
    spec: FieldSpec,
}

impl_widget!(TextInput);

/// A one-line text field showing `value`, which the view keeps:
/// [`on_change`](TextInput::on_change) tells each edit, and the view gives the new text back.
/// Its context in the keymap is `TextInput`. It is as high as a line of its text style.
pub fn text_input(value: impl Into<String>) -> Rc<TextInput> {
    Rc::new(TextInput {
        common: Common {
            role: Some("text-input".into()),
            ..Common::default()
        },
        look: Look::default(),
        interaction: Interaction::default(),
        spec: FieldSpec {
            value: value.into(),
            ..FieldSpec::default()
        },
    })
}

impl TextInput {
    /// Shown while the field is empty.
    pub fn placeholder(mut self: Rc<Self>, text: impl IntoText) -> Rc<Self> {
        Rc::make_mut(&mut self).spec.placeholder = Some(text.into_text());
        self
    }

    /// Shows `element` before the text, a [`gap`](crate::ElementExt::gap) away. A press on it
    /// goes to the field unless it takes presses itself.
    pub fn leading(mut self: Rc<Self>, element: Element) -> Rc<Self> {
        Rc::make_mut(&mut self).spec.leading = Some(element);
        self
    }

    /// Shows `element` at the end of the field, as [`leading`](Self::leading) does before the
    /// text.
    pub fn trailing(mut self: Rc<Self>, element: Element) -> Rc<Self> {
        Rc::make_mut(&mut self).spec.trailing = Some(element);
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

    /// Runs on Enter. Without it, Enter goes to what is around the field.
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

impl Widget for TextInput {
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
