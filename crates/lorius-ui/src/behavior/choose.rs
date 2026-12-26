/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

use std::rc::Rc;

use crate::core::action::{Activate, ChooseFirst, ChooseLast, ChooseNext, ChoosePrevious};
use crate::core::component::EventCx;
use crate::core::element::{Interact, InteractExt, Unshare};
use crate::core::focus::Focusable;

/// Choices in a line, of which one is chosen.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Choose {
    pub chosen: Option<usize>,
    /// For each choice, whether it can be chosen.
    pub enabled: Vec<bool>,
}

impl Choose {
    /// The choice the keys start from, which is the one to show the focus on: the one chosen,
    /// or else the first that can be.
    pub fn current(&self) -> Option<usize> {
        self.chosen.or_else(|| self.first())
    }

    fn first(&self) -> Option<usize> {
        self.enabled.iter().position(|&enabled| enabled)
    }

    fn last(&self) -> Option<usize> {
        self.enabled.iter().rposition(|&enabled| enabled)
    }

    fn next(&self) -> Option<usize> {
        let from = self.current()? + 1;
        let mut after = self.enabled.iter().skip(from);
        after.position(|&enabled| enabled).map(|at| from + at)
    }

    fn previous(&self) -> Option<usize> {
        let mut before = self.enabled.iter().take(self.current()?);
        before.rposition(|&enabled| enabled)
    }
}

/// The behavior of what holds choices, such as radio buttons.
pub trait ChooseExt: Sized {
    /// Runs with the index of the choice to take when the arrow keys, Home or End lead to
    /// another while the element has the focus, which it takes from Tab, or when Space takes the
    /// [current](Choose::current) one. For the pointer, give each choice an
    /// [`on_click`](InteractExt::on_click). The role is `radio-group` unless given, and the
    /// context in the keymap `Choice`.
    fn on_choose(self, choose: Choose, handler: impl Fn(usize, &mut EventCx) + 'static) -> Self;
}

impl<T: Interact + Unshare + ?Sized> ChooseExt for Rc<T> {
    fn on_choose(
        mut self,
        choose: Choose,
        handler: impl Fn(usize, &mut EventCx) + 'static,
    ) -> Self {
        T::unshare(&mut self)
            .common_mut()
            .role
            .get_or_insert_with(|| "radio-group".into());
        let handler = Rc::new(handler);
        let take = |to: Option<usize>| {
            let to = to.filter(|_| to != choose.chosen);
            let handler = Rc::clone(&handler);
            move |cx: &mut EventCx| {
                if let Some(to) = to {
                    handler(to, cx);
                }
            }
        };
        let (current, next) = (take(choose.current()), take(choose.next()));
        let previous = take(choose.previous());
        let (first, last) = (take(choose.first()), take(choose.last()));
        self.focusable(Focusable::Tab)
            .key_context("Choice")
            .on_action(move |_: &Activate, cx| current(cx))
            .on_action(move |_: &ChooseNext, cx| next(cx))
            .on_action(move |_: &ChoosePrevious, cx| previous(cx))
            .on_action(move |_: &ChooseFirst, cx| first(cx))
            .on_action(move |_: &ChooseLast, cx| last(cx))
    }
}
