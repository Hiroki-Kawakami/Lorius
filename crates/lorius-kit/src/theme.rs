/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

//! What all parts take their looks from. See `docs/kit.md`.

use lorius_gfx::{Color, Fill, LinearGradient};
use lorius_ui::{Appearance, Family, Style, TextStyle, ViewCx};

pub(crate) const SANS: Family = Family::Named("Inter Variable");
pub(crate) const MONO: Family = Family::Named("JetBrains Mono");

pub(crate) const WHITE: Color = Color::rgb(0xffffff);
pub(crate) const BLACK: Color = Color::rgb(0x000000);

/// Light falls from the top left.
const LIGHT_ANGLE: f32 = 135.0;

const ACCENT_HUE: f32 = 255.0;
const DANGER_HUE: f32 = 25.0;

/// What the parts look like in the component that [`provide`](ViewCx::provide)s it and below.
///
/// The [`Style`]s are empty at first: a part looks as the values before them make it, and what
/// a style sets wins over that. What is set on a single part wins over the theme.
#[derive(Debug, Clone, PartialEq)]
pub struct Theme {
    /// Which of the two the theme started from.
    pub appearance: Appearance,
    pub colors: Colors,
    pub gloss: Gloss,
    /// For most text.
    pub text: TextStyle,
    /// For what lines up by character, such as numbers and code.
    pub mono: TextStyle,
    /// Between parts that belong together.
    pub gap: f32,
    /// Of buttons and fields. Sliders take only its height.
    pub control: Style,
    /// Of all buttons, over `control`.
    pub button: Style,
    /// Of one kind of button, over `button`.
    pub primary: Style,
    pub danger: Style,
    pub quiet: Style,
    /// Over `control`.
    pub field: Style,
    pub slider: SliderStyles,
    pub divider: Style,
}

/// Colors by what they are for.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Colors {
    /// Behind everything.
    pub surface: Color,
    /// In fields and the tracks of sliders, over what is behind.
    pub well: Color,
    /// Between regions.
    pub line: Color,
    pub ink: Color,
    pub ink_secondary: Color,
    /// Of placeholders and what is disabled.
    pub ink_faint: Color,
    /// On the surface.
    pub accent: Color,
    /// Under white text.
    pub accent_solid: Color,
    /// On the surface.
    pub danger: Color,
    /// Under white text.
    pub danger_solid: Color,
}

/// How light shows on the parts.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Gloss {
    /// The width of the line around a part.
    pub rim: f32,
    /// The same with the focus.
    pub focus_rim: f32,
    /// The face of what can be pressed, over what is behind.
    pub face: Color,
    pub face_hovered: Color,
    pub face_pressed: Color,
    /// How strong the white over a face is, at the top left, the middle and the bottom right.
    pub sheen: [f32; 3],
    /// Along the inside of a face's edge.
    pub glow: Color,
    /// The line around what can be pressed.
    pub line: Color,
    /// That line where light catches it.
    pub glint: Color,
    /// The line around what is flat, such as a field.
    pub flat: Color,
    /// The face of what slides.
    pub thumb: Color,
}

/// Of what a slider is made of.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct SliderStyles {
    pub whole: Style,
    /// Its `height` is how thick the track is.
    pub track: Style,
    /// The part of the track up to the thumb.
    pub filled: Style,
    /// Its `width` and `height` are its size.
    pub thumb: Style,
}

/// The theme of the parts here: the nearest provided, or that of the system's appearance.
pub fn theme(cx: &mut ViewCx) -> Theme {
    cx.find::<Theme>().unwrap_or_else(|| {
        let system = cx.window().appearance;
        Theme::of(cx.read(&system))
    })
}

impl Theme {
    pub fn of(appearance: Appearance) -> Self {
        match appearance {
            Appearance::Light => Self::light(),
            Appearance::Dark => Self::dark(),
        }
    }

    pub fn dark() -> Self {
        let colors = Colors {
            surface: Color::rgb(0x1b1d1f),
            well: BLACK.alpha(0.28),
            line: WHITE.alpha(0.07),
            ink: Color::rgb(0xe6e8ea),
            ink_secondary: Color::rgb(0xa5aab0),
            ink_faint: Color::rgb(0x757b82),
            accent: WHITE,
            accent_solid: WHITE,
            danger: Color::oklch(0.72, 0.16, DANGER_HUE),
            danger_solid: Color::oklch(0.52, 0.17, DANGER_HUE),
        };
        let gloss = Gloss {
            rim: 0.5,
            focus_rim: 1.0,
            face: WHITE.alpha(0.06),
            face_hovered: WHITE.alpha(0.11),
            face_pressed: WHITE.alpha(0.17),
            sheen: [0.042, 0.02, 0.03],
            glow: WHITE.alpha(0.05),
            line: WHITE.alpha(0.2875),
            glint: WHITE.alpha(0.425),
            flat: WHITE.alpha(0.4),
            thumb: WHITE,
        };
        Self::new(Appearance::Dark, colors, gloss)
    }

    pub fn light() -> Self {
        let colors = Colors {
            surface: Color::rgb(0xeaecee),
            well: WHITE,
            line: BLACK.alpha(0.11),
            ink: Color::rgb(0x1b1e21),
            ink_secondary: Color::rgb(0x50565d),
            ink_faint: Color::rgb(0x747b83),
            accent: BLACK,
            accent_solid: BLACK,
            danger: Color::oklch(0.55, 0.19, DANGER_HUE),
            danger_solid: Color::oklch(0.54, 0.18, DANGER_HUE),
        };
        let gloss = Gloss {
            rim: 0.5,
            focus_rim: 1.0,
            face: WHITE.alpha(0.3),
            face_hovered: WHITE.alpha(0.85),
            face_pressed: BLACK.alpha(0.09),
            sheen: [0.67, 0.45, 0.55],
            glow: WHITE.alpha(0.9),
            line: BLACK.alpha(0.45),
            glint: BLACK.alpha(0.3125),
            flat: BLACK.alpha(0.475),
            thumb: Color::rgb(0xf6f7f8),
        };
        Self::new(Appearance::Light, colors, gloss)
    }

    /// Its accent and text sizes are for the setters to fill in.
    fn new(appearance: Appearance, colors: Colors, gloss: Gloss) -> Self {
        let text = |family| TextStyle {
            family,
            ..TextStyle::default()
        };
        let mut theme = Self {
            appearance,
            colors,
            gloss,
            text: text(SANS),
            mono: text(MONO),
            gap: 6.0,
            control: Style::default(),
            button: Style::default(),
            primary: Style::default(),
            danger: Style::default(),
            quiet: Style::default(),
            field: Style::default(),
            slider: SliderStyles::default(),
            divider: Style::default(),
        };
        theme.set_accent(ACCENT_HUE);
        theme.set_text_size(12.0);
        theme
    }

    /// Sets both accent colors from a hue in degrees of OKLCH: about 25 is red, 145 green, 255
    /// blue. White text on them can be read at any.
    pub fn set_accent(&mut self, hue: f32) {
        let (on_surface, solid) = match self.appearance {
            Appearance::Dark => ((0.78, 0.12), (0.53, 0.11)),
            Appearance::Light => ((0.6, 0.13), (0.53, 0.12)),
        };
        self.colors.accent = Color::oklch(on_surface.0, on_surface.1, hue);
        self.colors.accent_solid = Color::oklch(solid.0, solid.1, hue);
    }

    /// Sets the size and line height of `text`, and of `mono` to match it.
    pub fn set_text_size(&mut self, size: f32) {
        let line_height = (size * 1.4).round();
        self.text.size = size;
        self.text.line_height = line_height;
        self.mono.size = size * 0.94;
        self.mono.line_height = line_height;
    }
}

/// What buttons and fields have in common.
pub(crate) fn control() -> Style {
    Style::default().height(24.0).radius(5.0)
}

/// `color` under white of the strengths in `sheen`, from the top left to the bottom right.
pub(crate) fn face(color: Color, sheen: [f32; 3]) -> Fill {
    let [from, middle, to] = sheen.map(|strength| WHITE.alpha(strength).over(color));
    LinearGradient::new(LIGHT_ANGLE, &[(0.0, from), (0.5, middle), (1.0, to)]).into()
}

/// A line that is `glint` at the top left and the bottom right, and `rest` between.
pub(crate) fn rim(glint: Color, rest: Color) -> Fill {
    let stops = [(0.0, glint), (0.48, rest), (0.52, rest), (1.0, glint)];
    LinearGradient::new(LIGHT_ANGLE, &stops)
        .ends_within(64.0)
        .into()
}

pub(crate) fn fainter(color: Color, by: f32) -> Color {
    color.alpha((color.a * by).min(1.0))
}
