/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

use std::rc::Rc;

use crate::core::action::Activate;
use crate::core::component::EventCx;
use crate::core::element::{Interact, InteractExt, Unshare};
use crate::core::focus::Focusable;
use crate::platform::Button;

/// The behavior of a button.
pub trait PressExt: Sized {
    /// Runs when the element is clicked with the primary button, or with Space or Enter while
    /// it has the focus, which it takes from Tab. Its role is `button` unless given.
    fn on_press(self, handler: impl Fn(&mut EventCx) + 'static) -> Self;
}

impl<T: Interact + Unshare + ?Sized> PressExt for Rc<T> {
    fn on_press(mut self, handler: impl Fn(&mut EventCx) + 'static) -> Self {
        let handler = Rc::new(handler);
        let clicked = Rc::clone(&handler);
        T::unshare(&mut self)
            .common_mut()
            .role
            .get_or_insert_with(|| "button".into());
        self.focusable(Focusable::Tab)
            .key_context("Button")
            .on_click(move |click, cx| {
                if click.button == Button::Primary {
                    clicked(cx);
                }
            })
            .on_action(move |_: &Activate, cx| handler(cx))
    }
}
