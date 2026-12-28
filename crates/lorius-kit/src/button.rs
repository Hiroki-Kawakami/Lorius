/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

use std::rc::Rc;

use lorius_gfx::{Color, Point};
use lorius_ui::{
    Align, Appearance, Built, Common, Condition, Element, Icon, Interact, InteractExt, Interaction,
    IntoText, Justify, Look, Paint, PaintExt, SharedText, Style, TextStyle, ViewCx, Visual, Widget,
    icon, row, style, text,
};

use crate::made::{Part, made};
use crate::theme::{BLACK, Theme, WHITE, control, face, face_under, fainter, rim, soft, theme};

const NO_SHEEN: [f32; 3] = [0.0; 3];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum Kind {
    Plain,
    Primary,
    Danger,
    Quiet,
}

#[derive(Clone)]
pub struct Button {
    common: Common,
    look: Look,
    interaction: Interaction,
    label: SharedText,
    icon: Option<Icon>,
    kind: Kind,
    grouped: bool,
}

/// A button saying `label`, for [`on_press`](lorius_ui::PressExt::on_press). One that says
/// nothing is a square for an [`icon`](Button::icon), and needs a
/// [`label`](lorius_ui::ElementExt::label). While [`selected`](lorius_ui::InteractExt::selected),
/// it shows that what it stands for is on.
pub fn button(label: impl IntoText) -> Rc<Button> {
    Rc::new(Button {
        common: Common::default(),
        look: Look::default(),
        interaction: Interaction::default(),
        label: label.into_text(),
        icon: None,
        kind: Kind::Plain,
        grouped: false,
    })
}

impl Button {
    /// Shows `icon` before the label.
    pub fn icon(mut self: Rc<Self>, icon: Icon) -> Rc<Self> {
        Rc::make_mut(&mut self).icon = Some(icon);
        self
    }

    pub(crate) fn in_group(mut self: Rc<Self>) -> Rc<Self> {
        Rc::make_mut(&mut self).grouped = true;
        self
    }

    /// Stands out as what is most likely wanted. One in a view is enough. In a dialog, Enter
    /// presses it wherever the focus is.
    pub fn primary(mut self: Rc<Self>) -> Rc<Self> {
        Rc::make_mut(&mut self).kind = Kind::Primary;
        self
    }

    /// Warns of what cannot be undone.
    pub fn danger(mut self: Rc<Self>) -> Rc<Self> {
        Rc::make_mut(&mut self).kind = Kind::Danger;
        self
    }

    /// Shows no box until the pointer is on it.
    pub fn quiet(mut self: Rc<Self>) -> Rc<Self> {
        Rc::make_mut(&mut self).kind = Kind::Quiet;
        self
    }
}

impl Paint for Button {
    fn look_mut(&mut self) -> &mut Look {
        &mut self.look
    }
}

impl Interact for Button {
    fn interaction_mut(&mut self) -> &mut Interaction {
        &mut self.interaction
    }
}

impl Widget for Button {
    fn common(&self) -> &Common {
        &self.common
    }

    fn common_mut(&mut self) -> &mut Common {
        &mut self.common
    }

    fn build(&self, cx: &mut ViewCx) -> Built {
        let bare = self.label.as_str().is_empty();
        let (kind, grouped) = (self.kind, self.grouped);
        let condition = self.interaction.condition();
        let selected = condition.contains(Condition::SELECTED);
        let part = Part::Button {
            kind,
            grouped,
            selected,
            bare,
        };
        let look = made(&theme(cx), part, |theme| {
            let look = whole(theme, kind, grouped, selected);
            if bare {
                look.padding(0.0).aspect_ratio(1.0)
            } else {
                look
            }
        });
        let mut shown: Vec<Element> = Vec::new();
        if let Some(of) = self.icon {
            shown.push(icon(of));
        }
        if !bare {
            let label = text(self.label.clone()).max_lines(1);
            shown.push(label.without_colors(condition.contains(Condition::DISABLED)));
        }
        let mut element = row([]).children(shown).style(look).look(self.look.clone());
        *Rc::make_mut(&mut element).interaction_mut() = self.interaction.clone();
        if let Kind::Primary = self.kind {
            element = element.confirms();
        }
        element.into()
    }
}

fn whole(theme: &Theme, kind: Kind, grouped: bool, is_selected: bool) -> Style {
    let shape = control()
        .padding_xy(10.0, 0.0)
        .gap(5.0)
        .align(Align::Center)
        .justify(Justify::Center)
        .text_style(TextStyle {
            weight: 500,
            ..theme.text
        })
        .style(soft(theme));
    let all = |under: Style| {
        under
            .style(theme.control.clone())
            .style(theme.button.clone())
    };
    // What the theme sets for all buttons goes under the face of the kinds that stand out.
    let look = match kind {
        kind if grouped => {
            let mut look = all(shape).style(quiet(theme)).radius(3.0);
            look.layout.height = None;
            let look = look.style(theme.button_group.item.clone());
            match kind {
                Kind::Primary => look.foreground(theme.colors.accent),
                Kind::Danger => look.foreground(theme.colors.danger),
                Kind::Plain | Kind::Quiet => look,
            }
        }
        Kind::Plain => all(shape.style(plain(theme))),
        Kind::Primary => all(shape)
            .style(solid(theme, theme.colors.accent_solid))
            .style(theme.primary.clone()),
        Kind::Danger => all(shape)
            .style(solid(theme, theme.colors.danger_solid))
            .style(theme.danger.clone()),
        Kind::Quiet => all(shape).style(quiet(theme)).style(theme.quiet.clone()),
    };
    if is_selected && matches!(kind, Kind::Plain | Kind::Quiet) {
        look.style(selected(theme, !grouped))
            .style(theme.selected.clone())
    } else {
        look
    }
}

pub(crate) fn plain(theme: &Theme) -> Style {
    let (colors, gloss) = (&theme.colors, theme.gloss);
    let hovered = |color| fainter(color, 1.25);
    let pressed = |v: Visual| {
        v.background(face(gloss.face_pressed, NO_SHEEN))
            .border(gloss.rim, rim(gloss.line, gloss.line))
            .inner_shadow(Point::default(), 3.0, gloss.glow.alpha(0.0))
    };
    style()
        .foreground(colors.ink)
        .background(face(gloss.face, gloss.sheen))
        .border(gloss.rim, rim(gloss.glint, gloss.line))
        .inner_shadow(Point::default(), 3.0, gloss.glow)
        .when(Condition::HOVERED, |v| {
            v.background(face_under(gloss.face_hovered, gloss.face, gloss.sheen))
                .border(gloss.rim, rim(hovered(gloss.glint), hovered(gloss.line)))
        })
        .when(Condition::OPEN, pressed)
        .when(Condition::PRESSED, pressed)
        .when(Condition::FOCUS_VISIBLE, |v| {
            v.border(gloss.focus_rim, rim(colors.accent, colors.accent))
        })
        .style(disabled(theme))
}

fn solid(theme: &Theme, color: Color) -> Style {
    let (accent, gloss) = (theme.colors.accent, theme.gloss);
    style()
        .foreground(WHITE)
        .background(face(color, [0.055, 0.0, 0.025]))
        .border(gloss.rim, rim(WHITE.alpha(0.375), WHITE.alpha(0.225)))
        .when(Condition::HOVERED, |v| {
            v.background(face(color, [0.135, 0.08, 0.105]))
        })
        .when(Condition::PRESSED, |v| {
            v.background(face(color.mix(BLACK, 0.22), NO_SHEEN))
        })
        .when(Condition::FOCUS_VISIBLE, |v| {
            v.border(gloss.focus_rim, rim(WHITE, WHITE))
                .outline(1.5, 0.0, accent)
        })
        .style(disabled(theme))
}

fn selected(theme: &Theme, boxed: bool) -> Style {
    let (colors, gloss) = (&theme.colors, theme.gloss);
    let accent = colors.accent;
    let (glint, line) = match theme.appearance {
        Appearance::Dark => (accent, accent.alpha(0.45)),
        Appearance::Light => (accent.alpha(0.28), accent.alpha(0.75)),
    };
    let tint = |strength| face(accent.alpha(strength), NO_SHEEN);
    let (hovered, pressed) = if boxed { (0.3, 0.38) } else { (0.32, 0.4) };
    let tinted = style()
        .foreground(accent.mix(colors.ink, 0.35))
        .background(tint(0.22))
        .when(Condition::HOVERED, |v| v.background(tint(hovered)))
        .when(Condition::PRESSED, |v| v.background(tint(pressed)));
    if !boxed {
        return tinted;
    }
    tinted
        .border(gloss.rim, rim(glint, line))
        .inner_shadow(Point::default(), 3.0, gloss.glow.alpha(0.0))
        .when(Condition::HOVERED, |v| {
            v.border(gloss.rim, rim(glint, line))
        })
        .when(Condition::PRESSED, |v| v.border(gloss.rim, rim(line, line)))
}

/// Only an outline, whatever the button is.
fn disabled(theme: &Theme) -> Style {
    let line = fainter(theme.gloss.line, 0.5);
    style().when(Condition::DISABLED, |v| {
        v.foreground(theme.colors.ink_faint)
            .background(face(Color::TRANSPARENT, NO_SHEEN))
            .border(theme.gloss.rim, rim(line, line))
            .inner_shadow(Point::default(), 3.0, Color::TRANSPARENT)
    })
}

fn quiet(theme: &Theme) -> Style {
    let (colors, gloss) = (&theme.colors, theme.gloss);
    style()
        .foreground(colors.ink)
        .background(face(Color::TRANSPARENT, NO_SHEEN))
        .when(Condition::HOVERED, |v| {
            v.background(face(gloss.face_hovered, NO_SHEEN))
        })
        .when(Condition::OPEN, |v| {
            v.background(face(gloss.face_pressed, NO_SHEEN))
        })
        .when(Condition::PRESSED, |v| {
            v.background(face(gloss.face_pressed, NO_SHEEN))
        })
        .when(Condition::FOCUS_VISIBLE, |v| {
            v.border(gloss.focus_rim, rim(colors.accent, colors.accent))
        })
        .when(Condition::DISABLED, |v| v.foreground(colors.ink_faint))
}
