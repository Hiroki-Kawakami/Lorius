/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

use std::rc::Rc;

use lorius_gfx::{Color, Point};
use lorius_ui::{
    Align, Built, Button, ChooseExt, Common, Condition, Element, ElementExt, EventCx, Flex,
    Interact, InteractExt, Interaction, Justify, Look, Paint, PaintExt, Style, TextStyle, ViewCx,
    Visual, Widget, icon, row, style, text,
};

use crate::choice::{Choice, Choices};
use crate::made::{Part, made};
use crate::tabs::{Dress, Kind, edges};
use crate::theme::{TabStyles, Theme, WHITE, control, face, fainter, off, rim, soft, theme};

#[derive(Clone)]
pub struct Segmented<T> {
    common: Common,
    look: Look,
    interaction: Interaction,
    choices: Choices<T>,
    underlined: bool,
}

/// `choices` side by side in one box, of which `chosen` is chosen. The view keeps it up to date
/// from [`on_change`](Segmented::on_change). None is while `chosen` is the value of none.
pub fn segmented<T: Clone + PartialEq + 'static>(
    chosen: T,
    choices: impl IntoIterator<Item = Choice<T>>,
) -> Rc<Segmented<T>> {
    Rc::new(Segmented {
        common: Common::default(),
        look: Look::default(),
        interaction: Interaction::default(),
        choices: Choices::new(chosen, choices),
        underlined: false,
    })
}

impl<T: Clone> Segmented<T> {
    /// Has a line under the one chosen in place of the box, as for what fills the room below. For
    /// what opens and closes, see [`tabs`](crate::tabs).
    pub fn underlined(mut self: Rc<Self>) -> Rc<Self> {
        Rc::make_mut(&mut self).underlined = true;
        self
    }

    /// Runs with the value of another choice when the user takes it.
    pub fn on_change(mut self: Rc<Self>, handler: impl Fn(T, &mut EventCx) + 'static) -> Rc<Self> {
        Rc::make_mut(&mut self).choices.on_change = Some(Rc::new(handler));
        self
    }
}

impl<T: Clone + PartialEq + 'static> Paint for Segmented<T> {
    fn look_mut(&mut self) -> &mut Look {
        &mut self.look
    }
}

impl<T: Clone + PartialEq + 'static> Interact for Segmented<T> {
    fn interaction_mut(&mut self) -> &mut Interaction {
        &mut self.interaction
    }
}

impl<T: Clone + PartialEq + 'static> Widget for Segmented<T> {
    fn common(&self) -> &Common {
        &self.common
    }

    fn common_mut(&mut self) -> &mut Common {
        &mut self.common
    }

    fn build(&self, cx: &mut ViewCx) -> Built {
        let theme = theme(cx);
        let dress = self
            .underlined
            .then(|| made(&theme, Part::SegmentedDress, |theme| Rc::new(dress(theme))));
        let disabled = self.interaction.condition().contains(Condition::DISABLED);
        let (choose, tell) = (self.choices.choose(), self.choices.teller());
        let mut value = String::new();
        let mut items = Vec::new();
        for (at, choice) in self.choices.all.iter().enumerate() {
            let chosen = choose.chosen == Some(at);
            let name = choice.called().to_owned();
            let mut shown: Vec<Element> = Vec::new();
            shown.extend(choice.icon.map(|shown| -> Element { icon(shown) }));
            let disabled = disabled || choice.disabled;
            if !choice.text.as_str().is_empty() {
                let text = text(choice.text.clone()).max_lines(1);
                shown.push(text.without_colors(disabled));
            }
            let shown = row([]).children(shown).style(line_up());
            let item = match &dress {
                Some(dress) => underlined(dress, shown),
                None => shown.style(made(&theme, Part::Segment, segment)),
            };
            let tell = tell.clone();
            let mut item = item
                .role("radio")
                .selected(chosen)
                .disabled(disabled)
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
        let mut element = row([]).children(items);
        if let Some((dress, chosen)) = dress.as_ref().zip(choose.chosen) {
            element = element.mark(chosen, dress.mark());
        }
        let whole = match dress {
            Some(dress) => dress.whole.clone(),
            None => made(&theme, Part::Segmented, |theme| {
                control()
                    .style(around(theme))
                    .style(theme.control.clone())
                    // Of the control, only the outside is for the box around the segments.
                    .style(style().padding(2.0).gap(1.0))
                    .style(theme.segmented.whole.clone())
            }),
        };
        element = element.style(whole).look(self.look.clone());
        *Rc::make_mut(&mut element).interaction_mut() = self.interaction.clone();
        element
            .value(&value)
            .state_source()
            .on_choose(choose, tell)
            .into()
    }
}

/// Of underlined ones.
fn dress(theme: &Theme) -> Dress {
    // As high as other controls, with the line closer to the text than that of tabs.
    let low = TabStyles {
        whole: style().height(theme.control.layout.height.unwrap_or(24.0)),
        fill: style().absolute(edges(2.0, 3.0)),
        ..TabStyles::default()
    };
    let over = [&low, &theme.segmented.underlined];
    Dress::new(theme, Kind::Underlined, &over)
}

fn around(theme: &Theme) -> Style {
    let gloss = theme.gloss;
    let faint = fainter(gloss.flat, 0.5);
    style()
        .background(face(gloss.face, gloss.sheen))
        .border(gloss.rim, rim(gloss.flat, gloss.flat))
        .inner_shadow(Point::default(), 3.0, gloss.glow)
        .when(Condition::DISABLED, |v| {
            v.background(face(Color::TRANSPARENT, [0.0; 3]))
                .border(gloss.rim, rim(faint, faint))
                .inner_shadow(Point::default(), 3.0, Color::TRANSPARENT)
        })
}

fn line_up() -> Style {
    style()
        .grow(1.0)
        .gap(5.0)
        .align(Align::Center)
        .justify(Justify::Center)
}

/// `shown` with what is behind it.
fn underlined(dress: &Dress, mut shown: Rc<Flex>) -> Rc<Flex> {
    let mut tab = dress.tab.clone();
    if let Some(padding) = tab.layout.padding.take() {
        shown = shown.padding_insets(padding);
    }
    row([dress.fill(), shown])
        .grow(1.0)
        .style(tab)
        .state_source()
}

fn segment(theme: &Theme) -> Style {
    let (colors, gloss) = (&theme.colors, theme.gloss);
    let chosen = |v: Visual| v.foreground(WHITE).background(colors.accent_solid);
    soft(theme)
        .padding_xy(8.0, 0.0)
        .radius(3.0)
        .text_style(TextStyle {
            weight: 500,
            ..theme.text
        })
        .foreground(colors.ink_secondary)
        .when(Condition::HOVERED, |v| {
            v.foreground(colors.ink).background(gloss.face_hovered)
        })
        .when(Condition::SELECTED, chosen)
        .when(Condition::SELECTED | Condition::HOVERED, |v| {
            v.background(colors.accent_solid.mix(WHITE, 0.09))
        })
        .when(Condition::PRESSED, |v| {
            v.foreground(colors.ink).background(gloss.face_pressed)
        })
        // Pressing the one chosen does nothing.
        .when(Condition::SELECTED | Condition::PRESSED, chosen)
        .when(Condition::FOCUS_VISIBLE, |v| {
            v.border(gloss.focus_rim, rim(colors.accent, colors.accent))
        })
        .when(Condition::SELECTED | Condition::FOCUS_VISIBLE, |v| {
            v.border(gloss.focus_rim, rim(WHITE, WHITE))
                .outline(1.5, 0.0, colors.accent)
        })
        .when(Condition::DISABLED, |v| v.foreground(colors.ink_faint))
        .when(Condition::SELECTED | Condition::DISABLED, |v| {
            v.background(off(theme)).foreground(colors.surface)
        })
        .style(theme.segmented.item.clone())
}
