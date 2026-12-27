/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

use std::rc::Rc;

use lorius_ui::{
    Align, Animated, Appearance, Built, Common, Condition, ElementExt, EventCx, Interact,
    InteractExt, Interaction, Justify, Look, Paint, PaintExt, Toggle, ToggleExt, ViewCx, Widget,
    row, style, transition,
};

use crate::checkbox::{ToggleHandler, tick};
use crate::made::{Part, made};
use crate::slider::thumb;
use crate::theme::{BLACK, off, theme};

const THUMB: f32 = 13.0;
const MARGIN: f32 = 2.0;

#[derive(Clone)]
pub struct Switch {
    common: Common,
    look: Look,
    interaction: Interaction,
    on: bool,
    on_change: Option<ToggleHandler>,
}

/// Something to turn on and off at once, with a thumb to press or slide. The view keeps `on` up
/// to date from [`on_change`](Switch::on_change). It says nothing, and so needs a
/// [`label`](lorius_ui::ElementExt::label).
pub fn switch(on: bool) -> Rc<Switch> {
    Rc::new(Switch {
        common: Common::default(),
        look: Look::default(),
        interaction: Interaction::default(),
        on,
        on_change: None,
    })
}

impl Switch {
    /// Runs with whether to turn it on when the user presses or slides it.
    pub fn on_change(
        mut self: Rc<Self>,
        handler: impl Fn(bool, &mut EventCx) + 'static,
    ) -> Rc<Self> {
        Rc::make_mut(&mut self).on_change = Some(Rc::new(handler));
        self
    }
}

impl Paint for Switch {
    fn look_mut(&mut self) -> &mut Look {
        &mut self.look
    }
}

impl Interact for Switch {
    fn interaction_mut(&mut self) -> &mut Interaction {
        &mut self.interaction
    }
}

impl Widget for Switch {
    fn common(&self) -> &Common {
        &self.common
    }

    fn common_mut(&mut self) -> &mut Common {
        &mut self.common
    }

    fn build(&self, cx: &mut ViewCx) -> Built {
        let theme = theme(cx);
        let track = made(&theme, Part::SwitchTrack, |theme| {
            let under = match theme.appearance {
                Appearance::Dark => theme.colors.well,
                Appearance::Light => BLACK.alpha(0.1),
            };
            let height = THUMB + 2.0 * MARGIN;
            style()
                .size(30.0, height)
                .padding(MARGIN)
                .align(Align::Center)
                .style(tick(theme, under).radius(height / 2.0))
                .style(theme.switch.track.clone())
        });
        let thumb = made(&theme, Part::SwitchThumb { on: self.on }, |theme| {
            // On, the track is of the color a disabled thumb has.
            let disabled = if self.on {
                theme.colors.surface
            } else {
                off(theme)
            };
            thumb(theme, disabled)
                .size(THUMB, THUMB)
                .radius(THUMB / 2.0)
                .animate(transition(Animated::POSITION, theme.motion.slide))
                .style(theme.switch.thumb.clone())
        });
        let toggle = Toggle {
            on: self.on,
            thumb: thumb.layout.width.unwrap_or(THUMB) + 2.0 * MARGIN,
        };
        let thumb = row([])
            .style(thumb)
            .inherit_state(Condition::HOVERED | Condition::DISABLED);
        let side = if self.on {
            Justify::End
        } else {
            Justify::Start
        };
        let mut element = row([thumb])
            .style(track)
            .justify(side)
            .look(self.look.clone());
        *Rc::make_mut(&mut element).interaction_mut() = self.interaction.clone();
        let on_change = self.on_change.clone();
        element
            .role("switch")
            .state_source()
            .on_toggle(toggle, move |on, cx| {
                if let Some(handler) = &on_change {
                    handler(on, cx);
                }
            })
            .into()
    }
}
