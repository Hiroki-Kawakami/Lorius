/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

use std::rc::Rc;

use crate::core::component::ViewCx;
use crate::core::element::{Interact, InteractExt, IntoElement, Unshare};
use crate::core::flyout::{Flyout, Opens, make, make_element};
use crate::core::focus::Focusable;

/// The behavior of what opens something, and shows it until the user is done with it. The
/// library keeps whether it shows. `content` runs when it opens, and with each view while it
/// shows.
pub trait OpenExt: Sized {
    /// Opens at the pointer on a click of the secondary button or a long press, in place of
    /// [`on_secondary_click`](InteractExt::on_secondary_click), and below what has the focus on
    /// [`OpenMenu`](crate::action::OpenMenu).
    fn context_menu<F: Into<Flyout>>(self, content: impl Fn(&mut ViewCx) -> F + 'static) -> Self;

    /// Opens below the element, at least as wide, when it is pressed, or with Space, Enter or an
    /// arrow up or down while it has the focus, which it takes from Tab. Its role is `button`
    /// unless given, and its context in the keymap `DropDown`.
    fn drop_down<F: Into<Flyout>>(self, content: impl Fn(&mut ViewCx) -> F + 'static) -> Self;

    /// Opens beside the element, an item of a menu, when the pointer rests on it, when it is
    /// pressed or on an arrow to the right. An arrow to the left closes it. Its role is
    /// `menu-item` unless given.
    fn submenu<E: IntoElement>(self, content: impl Fn(&mut ViewCx) -> E + 'static) -> Self;

    /// Shows near the element when a mouse rests on it. It takes no input.
    fn hint<E: IntoElement>(self, content: impl Fn(&mut ViewCx) -> E + 'static) -> Self;
}

impl<T: Interact + Unshare + ?Sized> OpenExt for Rc<T> {
    fn context_menu<F: Into<Flyout>>(
        mut self,
        content: impl Fn(&mut ViewCx) -> F + 'static,
    ) -> Self {
        let on = T::unshare(&mut self).interaction_mut();
        on.on_secondary_click = None;
        on.context_menu = Some(make(content));
        self
    }

    fn drop_down<F: Into<Flyout>>(mut self, content: impl Fn(&mut ViewCx) -> F + 'static) -> Self {
        let element = T::unshare(&mut self);
        element
            .common_mut()
            .role
            .get_or_insert_with(|| "button".into());
        element.interaction_mut().opens = Some((Opens::DropDown, make(content)));
        self.focusable(Focusable::Tab).key_context("DropDown")
    }

    fn submenu<E: IntoElement>(mut self, content: impl Fn(&mut ViewCx) -> E + 'static) -> Self {
        let element = T::unshare(&mut self);
        element
            .common_mut()
            .role
            .get_or_insert_with(|| "menu-item".into());
        element.interaction_mut().opens = Some((Opens::Submenu, make_element(content)));
        self.focusable(Focusable::TabAndHover).key_context("Button")
    }

    fn hint<E: IntoElement>(mut self, content: impl Fn(&mut ViewCx) -> E + 'static) -> Self {
        T::unshare(&mut self).interaction_mut().hint = Some(make_element(content));
        self
    }
}
