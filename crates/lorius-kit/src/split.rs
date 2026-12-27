/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

use std::rc::Rc;

use lorius_ui::{
    Built, Common, Condition, Direction, EventCx, Interact, Interaction, Look, Paint, PaintExt,
    Pane, PaneState, ViewCx, Widget,
};

use crate::made::{Part, made};
use crate::slider::part;
use crate::theme::{soft, theme};

const LINE: f32 = 1.0;

type ChangeHandler = Rc<dyn Fn(&[PaneState], &mut EventCx)>;

#[derive(Clone)]
pub struct Split {
    common: Common,
    look: Look,
    interaction: Interaction,
    direction: Direction,
    states: Vec<PaneState>,
    panes: Vec<Pane>,
    on_change: Option<ChangeHandler>,
}

/// Regions made with [`pane`](lorius_ui::pane) along `direction`, with lines between them that
/// the user can move, as [`split`](lorius_ui::split()) of lorius-ui lays them out.
pub fn split(
    direction: Direction,
    states: impl Into<Vec<PaneState>>,
    panes: impl IntoIterator<Item = Pane>,
) -> Rc<Split> {
    Rc::new(Split {
        common: Common::default(),
        look: Look::default(),
        interaction: Interaction::default(),
        direction,
        states: states.into(),
        panes: panes.into_iter().collect(),
        on_change: None,
    })
}

impl Split {
    /// Lets the user move the lines, and runs with the states of all panes when that or a double
    /// click changes any.
    pub fn on_change(
        mut self: Rc<Self>,
        handler: impl Fn(&[PaneState], &mut EventCx) + 'static,
    ) -> Rc<Self> {
        Rc::make_mut(&mut self).on_change = Some(Rc::new(handler));
        self
    }
}

impl Paint for Split {
    fn look_mut(&mut self) -> &mut Look {
        &mut self.look
    }
}

impl Interact for Split {
    fn interaction_mut(&mut self) -> &mut Interaction {
        &mut self.interaction
    }
}

impl Widget for Split {
    fn common(&self) -> &Common {
        &self.common
    }

    fn common_mut(&mut self) -> &mut Common {
        &mut self.common
    }

    fn build(&self, cx: &mut ViewCx) -> Built {
        let line = made(&theme(cx), Part::SplitLine, |theme| {
            let colors = &theme.colors;
            soft(theme)
                .basis(LINE)
                .background(colors.line)
                .style(theme.divider.clone())
                .when(Condition::HOVERED, |v| v.background(colors.ink_faint))
                .when(Condition::PRESSED, |v| v.background(colors.accent))
                .style(theme.split.clone())
        });
        let width = line.layout.basis.unwrap_or(LINE);
        let mut element = lorius_ui::split(self.direction, self.states.clone(), self.panes.clone())
            .line(width, part(line))
            .look(self.look.clone());
        *Rc::make_mut(&mut element).interaction_mut() = self.interaction.clone();
        if let Some(on_change) = self.on_change.clone() {
            element = element.on_change(move |states, cx| on_change(states, cx));
        }
        element.into()
    }
}
