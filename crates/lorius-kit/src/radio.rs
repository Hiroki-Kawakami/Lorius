/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

use std::rc::Rc;

use lorius_ui::{
    Align, Built, Button, ChooseExt, Common, Condition, ElementExt, EventCx, Interact, InteractExt,
    Interaction, Look, Paint, PaintExt, ViewCx, Widget, column, row, style,
};

use crate::checkbox::{SIDE, beside, line, square_with, tick, ticking};
use crate::choice::{Choice, Choices};
use crate::made::{Part, made};
use crate::theme::{WHITE, theme};

#[derive(Clone)]
pub struct RadioGroup<T> {
    common: Common,
    look: Look,
    interaction: Interaction,
    choices: Choices<T>,
}

/// Radio buttons below each other, one for each of `choices`, of which `chosen` is chosen. The
/// view keeps it up to date from [`on_change`](RadioGroup::on_change). None is while `chosen` is
/// the value of none.
pub fn radio_group<T: Clone + PartialEq + 'static>(
    chosen: T,
    choices: impl IntoIterator<Item = Choice<T>>,
) -> Rc<RadioGroup<T>> {
    Rc::new(RadioGroup {
        common: Common::default(),
        look: Look::default(),
        interaction: Interaction::default(),
        choices: Choices::new(chosen, choices),
    })
}

impl<T: Clone> RadioGroup<T> {
    /// Runs with the value of another choice when the user takes it.
    pub fn on_change(mut self: Rc<Self>, handler: impl Fn(T, &mut EventCx) + 'static) -> Rc<Self> {
        Rc::make_mut(&mut self).choices.on_change = Some(Rc::new(handler));
        self
    }
}

impl<T: Clone + PartialEq + 'static> Paint for RadioGroup<T> {
    fn look_mut(&mut self) -> &mut Look {
        &mut self.look
    }
}

impl<T: Clone + PartialEq + 'static> Interact for RadioGroup<T> {
    fn interaction_mut(&mut self) -> &mut Interaction {
        &mut self.interaction
    }
}

impl<T: Clone + PartialEq + 'static> Widget for RadioGroup<T> {
    fn common(&self) -> &Common {
        &self.common
    }

    fn common_mut(&mut self) -> &mut Common {
        &mut self.common
    }

    fn build(&self, cx: &mut ViewCx) -> Built {
        let theme = theme(cx);
        let circle = made(&theme, Part::RadioCircle, |theme| {
            style()
                .size(SIDE, SIDE)
                .style(tick(theme, theme.colors.well).radius(SIDE / 2.0))
                .style(theme.radio.circle.clone())
        });
        let dot = made(&theme, Part::RadioDot, |theme| {
            let faint = theme.colors.surface;
            style()
                .size(5.0, 5.0)
                .radius(2.5)
                .background(WHITE)
                .when(Condition::DISABLED, |v| v.background(faint))
                .animate(ticking(theme))
                .style(theme.radio.dot.clone())
        });
        let line = made(&theme, Part::Radio, |theme| {
            line(theme).style(theme.radio.item.clone())
        });
        let disabled = self.interaction.condition().contains(Condition::DISABLED);
        let (choose, tell) = (self.choices.choose(), self.choices.teller());
        let mut value = String::new();
        let mut items = Vec::new();
        for (at, choice) in self.choices.all.iter().enumerate() {
            let chosen = choose.chosen == Some(at);
            let dot = chosen.then(|| {
                row([])
                    .style(dot.clone())
                    .inherit_state(Condition::DISABLED)
            });
            let circle = square_with(circle.clone(), dot);
            let name = choice.called().to_owned();
            let tell = tell.clone();
            let disabled = disabled || choice.disabled;
            let mut item = beside(line.clone(), circle, choice.icon, &choice.text, disabled)
                .role("radio")
                .selected(chosen)
                .disabled(disabled)
                .state_source()
                .on_click(move |click, cx| {
                    if click.button == Button::Primary {
                        tell(at, cx);
                    }
                });
            if let Some(label) = &choice.name {
                item = item.label(label);
            }
            if choose.current() == Some(at) {
                item = item.inherit_state(Condition::FOCUS_VISIBLE);
            }
            if chosen {
                value = name;
            }
            items.push(item);
        }
        let whole = style().gap(theme.gap).align(Align::Start);
        let mut element = column([])
            .children(items)
            .style(whole)
            .style(theme.radio.whole.clone())
            .look(self.look.clone());
        *Rc::make_mut(&mut element).interaction_mut() = self.interaction.clone();
        element
            .value(&value)
            .state_source()
            .on_choose(choose, tell)
            .into()
    }
}
