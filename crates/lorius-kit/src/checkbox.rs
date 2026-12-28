/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

use std::rc::Rc;

use lorius_gfx::Color;
use lorius_ui::{
    Align, Appear, Built, Common, Condition, Element, ElementExt, EventCx, Flex, Icon, Interact,
    InteractExt, Interaction, IntoText, Justify, Look, Paint, PaintExt, SharedText, Style, Toggle,
    ToggleExt, ViewCx, Widget, appear, icon, row, style, text,
};

use crate::made::{Part, made};
use crate::slider::part;
use crate::theme::{BLACK, Theme, WHITE, fainter, off, rim, soft, theme};

pub(crate) const SIDE: f32 = 15.0;

pub(crate) type ToggleHandler = Rc<dyn Fn(bool, &mut EventCx)>;

#[derive(Clone)]
pub struct Checkbox {
    common: Common,
    look: Look,
    interaction: Interaction,
    text: SharedText,
    checked: bool,
    mixed: bool,
    on_change: Option<ToggleHandler>,
}

/// A box to check, with `text` beside it, which can be pressed too. The view keeps `checked` up
/// to date from [`on_change`](Checkbox::on_change). Without text, it needs a
/// [`label`](lorius_ui::ElementExt::label).
pub fn checkbox(text: impl IntoText, checked: bool) -> Rc<Checkbox> {
    Rc::new(Checkbox {
        common: Common::default(),
        look: Look::default(),
        interaction: Interaction::default(),
        text: text.into_text(),
        checked,
        mixed: false,
        on_change: None,
    })
}

impl Checkbox {
    /// Whether it stands for several things of which only some are checked. It shows only while
    /// checked, and pressing it then asks for all, with `true`.
    pub fn mixed(mut self: Rc<Self>, mixed: bool) -> Rc<Self> {
        Rc::make_mut(&mut self).mixed = mixed;
        self
    }

    /// Runs with whether to check it when the user presses it.
    pub fn on_change(
        mut self: Rc<Self>,
        handler: impl Fn(bool, &mut EventCx) + 'static,
    ) -> Rc<Self> {
        Rc::make_mut(&mut self).on_change = Some(Rc::new(handler));
        self
    }
}

impl Paint for Checkbox {
    fn look_mut(&mut self) -> &mut Look {
        &mut self.look
    }
}

impl Interact for Checkbox {
    fn interaction_mut(&mut self) -> &mut Interaction {
        &mut self.interaction
    }
}

impl Widget for Checkbox {
    fn common(&self) -> &Common {
        &self.common
    }

    fn common_mut(&mut self) -> &mut Common {
        &mut self.common
    }

    fn build(&self, cx: &mut ViewCx) -> Built {
        let theme = theme(cx);
        let mixed = self.checked && self.mixed;
        let mark = if mixed {
            theme.icons.mixed
        } else {
            theme.icons.check
        };
        let square = made(&theme, Part::CheckboxSquare, |theme| {
            style()
                .size(SIDE, SIDE)
                .style(tick(theme, theme.colors.well).radius(4.0))
                .style(theme.checkbox.square.clone())
        });
        let mark = self.checked.then(|| {
            icon(mark).style(made(&theme, Part::CheckboxMark, |theme| {
                style()
                    .size(13.0, 13.0)
                    .animate(ticking(theme))
                    .style(theme.checkbox.mark.clone())
            }))
        });
        let line = made(&theme, Part::Checkbox, |theme| {
            line(theme).style(theme.checkbox.whole.clone())
        });
        let disabled = self.interaction.condition().contains(Condition::DISABLED);
        let square = square_with(square, mark);
        let mut element = beside(line, square, None, &self.text, disabled).look(self.look.clone());
        *Rc::make_mut(&mut element).interaction_mut() = self.interaction.clone();
        if mixed {
            element = element.value("mixed");
        }
        let toggle = Toggle {
            on: self.checked && !mixed,
            thumb: 0.0,
        };
        let on_change = self.on_change.clone();
        element
            .state_source()
            .on_toggle(toggle, move |on, cx| {
                if let Some(handler) = &on_change {
                    handler(on, cx);
                }
            })
            .selected(self.checked)
            .into()
    }
}

/// A box in the middle of which `mark` is, if there is one.
pub(crate) fn square_with<W: Widget>(square: Style, mark: Option<Rc<W>>) -> Rc<Flex> {
    part(square)
        .children(mark)
        .align(Align::Center)
        .justify(Justify::Center)
}

pub(crate) fn ticking(theme: &Theme) -> Appear {
    appear(theme.motion.color, |f| f.opacity(0.0))
}

/// `square` with an icon and text after it, if there are any. The text shows whether it is
/// `disabled`.
pub(crate) fn beside(
    look: Style,
    square: Element,
    shown: Option<Icon>,
    says: &SharedText,
    disabled: bool,
) -> Rc<Flex> {
    let mut children = vec![square];
    children.extend(shown.map(|shown| -> Element { icon(shown) }));
    if !says.as_str().is_empty() {
        children.push(text(says.clone()).without_colors(disabled));
    }
    row([]).children(children).style(look)
}

/// Of what is [`beside`] each other.
pub(crate) fn line(theme: &Theme) -> Style {
    style()
        .gap(6.0)
        .align(Align::Center)
        .text_style(theme.text)
        .foreground(theme.colors.ink)
        .when(Condition::DISABLED, |v| {
            v.foreground(theme.colors.ink_faint)
        })
}

/// What is `under` and flat until selected, and then the accent.
pub(crate) fn tick(theme: &Theme, under: Color) -> Style {
    let (colors, gloss) = (&theme.colors, theme.gloss);
    let faint = fainter(gloss.flat, 0.5);
    soft(theme)
        .foreground(WHITE)
        .background(under)
        .border(gloss.rim, rim(gloss.flat, gloss.flat))
        .when(Condition::SELECTED, |v| v.background(colors.accent_solid))
        .when(Condition::PRESSED, |v| {
            v.background(gloss.face_pressed.over(under))
        })
        .when(Condition::SELECTED | Condition::PRESSED, |v| {
            v.background(colors.accent_solid.mix(BLACK, 0.22))
        })
        .when(Condition::FOCUS_VISIBLE, |v| {
            v.border(gloss.focus_rim, rim(colors.accent, colors.accent))
        })
        .when(Condition::SELECTED | Condition::FOCUS_VISIBLE, |v| {
            v.border(gloss.focus_rim, rim(WHITE, WHITE))
                .outline(1.5, 0.0, colors.accent)
        })
        .when(Condition::DISABLED, |v| {
            v.border(gloss.rim, rim(faint, faint))
        })
        .when(Condition::SELECTED | Condition::DISABLED, |v| {
            v.background(off(theme)).foreground(colors.surface)
        })
}
