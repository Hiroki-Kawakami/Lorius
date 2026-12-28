/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

use std::rc::Rc;

use lorius_ui::{
    Align, Built, Common, Condition, Element, ElementExt, EventCx, Focusable, Interact,
    InteractExt, Interaction, IntoText, Look, OpenExt, Paint, PaintExt, PressExt, SharedText,
    ViewCx, Widget, icon, row, text,
};

use crate::button::plain;
use crate::choice::{Choice, Choices};
use crate::made::{Part, made};
use crate::menu::{check, line, list};
use crate::theme::{control, soft, theme};

#[derive(Clone)]
pub struct Select<T> {
    common: Common,
    look: Look,
    interaction: Interaction,
    choices: Choices<T>,
    placeholder: SharedText,
}

/// Shows which of `choices` is `chosen`, and all of them when pressed. The view keeps it up to
/// date from [`on_change`](Select::on_change). It is as wide as what it shows unless something
/// else says.
pub fn select<T: Clone + PartialEq + 'static>(
    chosen: T,
    choices: impl IntoIterator<Item = Choice<T>>,
) -> Rc<Select<T>> {
    Rc::new(Select {
        common: Common::default(),
        look: Look::default(),
        interaction: Interaction::default(),
        choices: Choices::new(chosen, choices),
        placeholder: "".into_text(),
    })
}

impl<T: Clone> Select<T> {
    /// Runs with the value of another choice when the user takes it.
    pub fn on_change(mut self: Rc<Self>, handler: impl Fn(T, &mut EventCx) + 'static) -> Rc<Self> {
        Rc::make_mut(&mut self).choices.on_change = Some(Rc::new(handler));
        self
    }

    /// Shown while what is chosen is the value of none.
    pub fn placeholder(mut self: Rc<Self>, text: impl IntoText) -> Rc<Self> {
        Rc::make_mut(&mut self).placeholder = text.into_text();
        self
    }
}

impl<T: Clone + PartialEq + 'static> Paint for Select<T> {
    fn look_mut(&mut self) -> &mut Look {
        &mut self.look
    }
}

impl<T: Clone + PartialEq + 'static> Interact for Select<T> {
    fn interaction_mut(&mut self) -> &mut Interaction {
        &mut self.interaction
    }
}

impl<T: Clone + PartialEq + 'static> Widget for Select<T> {
    fn common(&self) -> &Common {
        &self.common
    }

    fn common_mut(&mut self) -> &mut Common {
        &mut self.common
    }

    fn build(&self, cx: &mut ViewCx) -> Built {
        let theme = theme(cx);
        let (at, tell) = (self.choices.choose().chosen, self.choices.teller());
        let choices = self.choices.all.clone();
        let mut shown: Vec<Element> = Vec::new();
        let disabled = self.interaction.condition().contains(Condition::DISABLED);
        let mut value = "";
        let says = if let Some(chosen) = at.map(|at| &choices[at]) {
            value = chosen.called();
            shown.extend(chosen.icon.map(|shown| -> Element { icon(shown) }));
            text(chosen.text.clone())
        } else {
            text(self.placeholder.clone()).foreground(theme.colors.ink_faint)
        };
        shown.push(says.without_colors(disabled).max_lines(1).grow(1.0));
        shown.push(icon(theme.icons.open));
        let look = made(&theme, Part::Select, |theme| {
            control()
                .padding_xy(8.0, 0.0)
                .gap(5.0)
                .align(Align::Center)
                .text_style(theme.text)
                .style(soft(theme))
                .style(plain(theme))
                .style(theme.control.clone())
                .style(theme.select.clone())
        });
        let mut element = row([]).children(shown).style(look).look(self.look.clone());
        *Rc::make_mut(&mut element).interaction_mut() = self.interaction.clone();
        element
            .role("select")
            .value(value)
            .drop_down(move |cx| {
                let theme = crate::theme::theme(cx);
                let lines = choices.iter().enumerate().map(|(i, choice)| -> Element {
                    let chosen = at == Some(i);
                    let mut shown = vec![check(chosen, &theme)];
                    shown.extend(choice.icon.map(|shown| -> Element { icon(shown) }));
                    let says = text(choice.text.clone()).without_colors(choice.disabled);
                    shown.push(says.max_lines(1).grow(1.0));
                    let tell = tell.clone();
                    line(shown, &theme)
                        .role("option")
                        .label(choice.called())
                        .selected(chosen)
                        .disabled(choice.disabled)
                        .on_press(move |cx| {
                            cx.close();
                            tell(i, cx);
                        })
                        .focusable(Focusable::TabAndHover)
                });
                list(lines, &theme).role("options").max_height(320.0)
            })
            .into()
    }
}
