/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

//! What parts with several choices have in common.

use std::rc::Rc;

use lorius_ui::{Choose, EventCx, Icon, IntoText, SharedText};

/// One of the choices of a [`radio_group`](crate::radio_group), a
/// [`segmented`](crate::segmented) or a [`select`](crate::select).
#[derive(Debug, Clone)]
pub struct Choice<T> {
    pub(crate) value: T,
    pub(crate) text: SharedText,
    pub(crate) name: Option<String>,
    pub(crate) icon: Option<Icon>,
    pub(crate) disabled: bool,
}

// Deriving it would move the text out.
impl<T: PartialEq> PartialEq for Choice<T> {
    fn eq(&self, other: &Self) -> bool {
        self.value == other.value
            && *self.text == *other.text
            && self.name == other.name
            && self.icon == other.icon
            && self.disabled == other.disabled
    }
}

/// The choice of `value`, saying `text`.
pub fn choice<T>(value: T, text: impl IntoText) -> Choice<T> {
    Choice {
        value,
        text: text.into_text(),
        name: None,
        icon: None,
        disabled: false,
    }
}

impl<T> Choice<T> {
    /// Shows `icon` before the text.
    pub fn icon(mut self, icon: Icon) -> Self {
        self.icon = Some(icon);
        self
    }

    /// What the choice is called where its text does not say it, such as with only an icon.
    pub fn label(mut self, label: &str) -> Self {
        self.name = Some(label.into());
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    pub(crate) fn called(&self) -> &str {
        self.name.as_deref().unwrap_or(self.text.as_str())
    }
}

type ChangeHandler<T> = Rc<dyn Fn(T, &mut EventCx)>;

#[derive(Clone)]
pub(crate) struct Choices<T> {
    chosen: T,
    pub(crate) all: Vec<Choice<T>>,
    pub(crate) on_change: Option<ChangeHandler<T>>,
}

impl<T: Clone + PartialEq + 'static> Choices<T> {
    pub(crate) fn new(chosen: T, all: impl IntoIterator<Item = Choice<T>>) -> Self {
        Self {
            chosen,
            all: all.into_iter().collect(),
            on_change: None,
        }
    }

    pub(crate) fn choose(&self) -> Choose {
        Choose {
            chosen: self.all.iter().position(|c| c.value == self.chosen),
            enabled: self.all.iter().map(|c| !c.disabled).collect(),
        }
    }

    /// Tells of the choice at an index, unless it is chosen already.
    pub(crate) fn teller(&self) -> impl Fn(usize, &mut EventCx) + Clone + 'static {
        let values: Rc<[T]> = self.all.iter().map(|c| c.value.clone()).collect();
        let (chosen, on_change) = (self.chosen.clone(), self.on_change.clone());
        move |at, cx| {
            if let Some(handler) = on_change.as_ref().filter(|_| values[at] != chosen) {
                handler(values[at].clone(), cx);
            }
        }
    }
}
