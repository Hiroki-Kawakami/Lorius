/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

//! What all parts take their looks from. See `docs/kit.md`.

use std::rc::Rc;
use std::time::Duration;

use lorius_gfx::{Color, Fill, LinearGradient};
use lorius_ui::{
    Animated, Appearance, Condition, Disappear, Easing, Family, Icon, Menus, Motion, Style,
    TextStyle, ViewCx, Visual, disappear, style, transition,
};

use crate::icons;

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
    /// The height of a row of a `table` and of a `list_row`, for the layout of the list that is
    /// in too.
    pub row: f32,
    pub icons: Icons,
    pub motion: Motions,
    /// Of buttons, fields and segmented choices. Sliders take only its height.
    pub control: Style,
    /// Of all buttons, over `control`.
    pub button: Style,
    /// Of one kind of button, over `button`.
    pub primary: Style,
    pub danger: Style,
    pub quiet: Style,
    /// Of plain and quiet buttons that are selected, over the rest.
    pub selected: Style,
    pub button_group: ButtonGroupStyles,
    /// Over `control`.
    pub field: Style,
    pub slider: SliderStyles,
    pub checkbox: CheckboxStyles,
    pub radio: RadioStyles,
    pub switch: SwitchStyles,
    pub segmented: SegmentedStyles,
    pub tabs: TabsStyles,
    pub meter: MeterStyles,
    pub badge: Style,
    pub divider: Style,
    /// Of the lines of a `split`, over `divider`.
    pub split: Style,
    pub list_row: Style,
    pub table: TableStyles,
    pub dialog: DialogStyles,
    /// Over `control`.
    pub select: Style,
    /// Of the surface of what is over the window.
    pub float: Style,
    /// Also of what a `select` opens.
    pub menu: MenuStyles,
    pub menu_bar: MenuBarStyles,
    pub title_bar: TitleBarStyles,
    pub tooltip: Style,
    /// What shows the menus that parts have by themselves, such as that of a text field.
    pub menus: Menus,
}

/// Colors by what they are for.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Colors {
    /// Behind everything.
    pub surface: Color,
    /// Of what is over the window, such as a menu.
    pub float: Color,
    /// In fields and the tracks of sliders, over what is behind.
    pub well: Color,
    /// Behind tabs that join what they stand for, over what is behind.
    pub strip: Color,
    /// Over the window while an alert shows.
    pub scrim: Color,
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
    /// Of what is well, on the surface.
    pub ok: Color,
    /// Of what wants attention, on the surface.
    pub warn: Color,
}

impl Colors {
    /// Behind selected text. Set on the root of a window with [`PaintExt::selection`], it is for
    /// all text there that is selectable.
    ///
    /// [`PaintExt::selection`]: lorius_ui::PaintExt::selection
    pub fn selection(&self) -> Color {
        self.accent.alpha(0.35)
    }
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
    /// Over the face, or over what has none, with the pointer on it.
    pub face_hovered: Color,
    /// In place of the face.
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
    /// The face of the item of a menu with the pointer or the focus on it.
    pub highlight: Color,
    /// The line around what is over the window, and where light catches it.
    pub float_line: Color,
    pub float_glint: Color,
    /// Under what is over the window.
    pub shadow: Color,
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

/// The icons that parts show by themselves.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Icons {
    pub check: Icon,
    /// In a checkbox for things of which only some are checked.
    pub mixed: Icon,
    /// In a select.
    pub open: Icon,
    /// In an item of a menu that opens another.
    pub submenu: Icon,
    /// In a tab that can be closed.
    pub close: Icon,
    /// In a title bar, for the menus of the window.
    pub menu: Icon,
    /// In the heading of the column that a table is sorted by.
    pub ascending: Icon,
    pub descending: Icon,
}

/// How parts go from one look to another. With [`Motion::NONE`], they do at once.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Motions {
    /// Of colors, but into what shows the pointer, a press or the focus, which is at once.
    pub color: Motion,
    /// Of the thumb of a switch, and of the line under what is chosen.
    pub slide: Motion,
    /// Of menus and the like as they close, and of tooltips.
    pub float: Motion,
    pub dialog: Motion,
    /// How long a meter takes from one end to the other while it does not know how far it is.
    pub meter: Motion,
}

/// Of what a checkbox is made of.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct CheckboxStyles {
    pub whole: Style,
    pub square: Style,
    /// Its `width` and `height` are the size of the icon.
    pub mark: Style,
}

/// Of what a group of radio buttons is made of.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct RadioStyles {
    pub whole: Style,
    /// Each button with its text.
    pub item: Style,
    pub circle: Style,
    pub dot: Style,
}

/// Of what a switch is made of.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct SwitchStyles {
    pub track: Style,
    pub thumb: Style,
}

/// Of what a group of buttons is made of.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ButtonGroupStyles {
    /// Over `control`, of which it does not take the padding.
    pub whole: Style,
    /// Each button, over `button`.
    pub item: Style,
}

/// Of what segmented choices are made of.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct SegmentedStyles {
    /// Over `control`, of which it does not take the padding.
    pub whole: Style,
    pub item: Style,
    /// In place of the two for underlined ones, of which each choice is a `tab`.
    pub underlined: TabStyles,
}

/// Of the kinds of tabs.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct TabsStyles {
    /// Of all, under those of each kind.
    pub all: TabStyles,
    pub joined: TabStyles,
    pub underlined: TabStyles,
    pub filled: TabStyles,
    /// Of the boxes around what is before the tabs, after them and at the end.
    pub placed: Style,
}

/// Of what tabs are made of.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct TabStyles {
    pub whole: Style,
    /// Its padding is that of a tab without marks, which take room besides.
    pub tab: Style,
    /// What shows behind a tab that is hovered, pressed or selected.
    pub fill: Style,
    /// The line at the edge of the tab that is selected.
    pub mark: Style,
    /// The dot of a tab for what is not saved.
    pub unsaved: Style,
}

/// Of what a table is made of. For headings and cells to be in line, neither `header` nor `row`
/// has padding.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct TableStyles {
    /// Behind all headings.
    pub header: Style,
    pub heading: Style,
    pub row: Style,
    pub cell: Style,
    /// Of the lines between headings, which size the columns.
    pub handle: Style,
    /// Of the line beside pinned columns while others are scrolled below them.
    pub pinned_line: Style,
}

/// Of what a meter is made of.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct MeterStyles {
    pub track: Style,
    pub filled: Style,
}

/// Of what a menu is made of.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct MenuStyles {
    /// Over `float`, of which it does not take the padding.
    pub whole: Style,
    pub item: Style,
    /// Of the box around the line, over `item`, but for its height and background.
    pub separator: Style,
}

/// Of what a menu bar in the window is made of.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct MenuBarStyles {
    pub whole: Style,
    /// The title of each menu, and the button that shows them in a title bar.
    pub item: Style,
}

/// Of what a title bar is made of.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct TitleBarStyles {
    pub whole: Style,
    pub title: Style,
}

/// Of what a dialog or an alert is made of.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct DialogStyles {
    pub whole: Style,
    /// Also of a `heading`.
    pub title: Style,
    /// Of the line of buttons. Its padding keeps it off what is above.
    pub actions: Style,
}

thread_local! {
    static LIGHT: Rc<Theme> = Rc::new(Theme::light());
    static DARK: Rc<Theme> = Rc::new(Theme::dark());
}

/// The theme of the parts here: the nearest provided, or that of the system's appearance. To
/// provide a changed one, change a clone of the [`Theme`] in it.
pub fn theme(cx: &mut ViewCx) -> Rc<Theme> {
    cx.find::<Theme>().unwrap_or_else(|| {
        let system = cx.window().appearance;
        match cx.read(&system) {
            Appearance::Light => LIGHT.with(Rc::clone),
            Appearance::Dark => DARK.with(Rc::clone),
        }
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
            float: Color::rgb(0x232629),
            well: BLACK.alpha(0.28),
            strip: BLACK.alpha(0.24),
            scrim: BLACK.alpha(0.3),
            line: WHITE.alpha(0.07),
            ink: Color::rgb(0xe6e8ea),
            ink_secondary: Color::rgb(0xa5aab0),
            ink_faint: Color::rgb(0x757b82),
            accent: WHITE,
            accent_solid: WHITE,
            danger: Color::oklch(0.72, 0.16, DANGER_HUE),
            danger_solid: Color::oklch(0.52, 0.17, DANGER_HUE),
            ok: Color::oklch(0.8, 0.15, 150.0),
            warn: Color::oklch(0.83, 0.13, 85.0),
        };
        let gloss = Gloss {
            rim: 0.5,
            focus_rim: 1.0,
            face: WHITE.alpha(0.06),
            face_hovered: WHITE.alpha(0.1),
            face_pressed: WHITE.alpha(0.17),
            sheen: [0.042, 0.02, 0.03],
            glow: WHITE.alpha(0.05),
            line: WHITE.alpha(0.2875),
            glint: WHITE.alpha(0.425),
            flat: WHITE.alpha(0.4),
            thumb: WHITE,
            highlight: WHITE.alpha(0.11),
            float_line: WHITE.alpha(0.2875),
            float_glint: WHITE.alpha(0.425),
            shadow: BLACK.alpha(0.45),
        };
        Self::new(Appearance::Dark, colors, gloss)
    }

    pub fn light() -> Self {
        let colors = Colors {
            surface: Color::rgb(0xeaecee),
            float: Color::rgb(0xf7f8f9),
            well: WHITE,
            strip: BLACK.alpha(0.055),
            scrim: Color::rgb(0x3c4248).alpha(0.24),
            line: BLACK.alpha(0.11),
            ink: Color::rgb(0x1b1e21),
            ink_secondary: Color::rgb(0x50565d),
            ink_faint: Color::rgb(0x747b83),
            accent: BLACK,
            accent_solid: BLACK,
            danger: Color::oklch(0.55, 0.19, DANGER_HUE),
            danger_solid: Color::oklch(0.54, 0.18, DANGER_HUE),
            ok: Color::oklch(0.52, 0.13, 150.0),
            warn: Color::oklch(0.56, 0.12, 70.0),
        };
        let gloss = Gloss {
            rim: 0.5,
            focus_rim: 1.0,
            face: WHITE.alpha(0.3),
            face_hovered: BLACK.alpha(0.065),
            face_pressed: BLACK.alpha(0.13),
            sheen: [0.67, 0.45, 0.55],
            glow: WHITE.alpha(0.9),
            line: BLACK.alpha(0.45),
            glint: BLACK.alpha(0.3125),
            flat: BLACK.alpha(0.475),
            thumb: Color::rgb(0xf6f7f8),
            highlight: BLACK.alpha(0.08),
            float_line: BLACK.alpha(0.11),
            float_glint: BLACK.alpha(0.08),
            shadow: BLACK.alpha(0.18),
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
            row: 22.0,
            icons: Icons {
                check: icons::CHECK,
                mixed: icons::MINUS,
                open: icons::SELECTOR,
                submenu: icons::CHEVRON_RIGHT,
                close: icons::X,
                menu: icons::MENU_2,
                ascending: icons::CHEVRON_UP,
                descending: icons::CHEVRON_DOWN,
            },
            motion: Motions {
                color: lasting(100),
                slide: lasting(150),
                float: lasting(120),
                dialog: lasting(160),
                meter: lasting(1100).easing(Easing::InOut),
            },
            control: Style::default(),
            button: Style::default(),
            primary: Style::default(),
            danger: Style::default(),
            quiet: Style::default(),
            selected: Style::default(),
            button_group: ButtonGroupStyles::default(),
            field: Style::default(),
            slider: SliderStyles::default(),
            checkbox: CheckboxStyles::default(),
            radio: RadioStyles::default(),
            switch: SwitchStyles::default(),
            segmented: SegmentedStyles::default(),
            tabs: TabsStyles::default(),
            meter: MeterStyles::default(),
            badge: Style::default(),
            divider: Style::default(),
            split: Style::default(),
            list_row: Style::default(),
            table: TableStyles::default(),
            dialog: DialogStyles::default(),
            select: Style::default(),
            float: Style::default(),
            menu: MenuStyles::default(),
            menu_bar: MenuBarStyles::default(),
            title_bar: TitleBarStyles::default(),
            tooltip: Style::default(),
            menus: Menus::default(),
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

const fn lasting(ms: u64) -> Motion {
    Motion::new(Duration::from_millis(ms))
}

/// Has colors change slowly, but at once into what the user does.
pub(crate) fn soft(theme: &Theme) -> Style {
    let at_once = |v: Visual| v.animate(transition(Animated::COLOR, Motion::NONE));
    style()
        .animate(transition(Animated::COLOR, theme.motion.color))
        .when(Condition::HOVER_WITHIN, at_once)
        .when(Condition::HOVERED, at_once)
        .when(Condition::OPEN, at_once)
        .when(Condition::PRESSED, at_once)
        .when(Condition::FOCUSED, at_once)
        .when(Condition::FOCUS_VISIBLE, at_once)
}

pub(crate) fn closing(theme: &Theme) -> Disappear {
    disappear(theme.motion.float, |f| f.opacity(0.0))
}

/// What buttons and fields have in common.
pub(crate) fn control() -> Style {
    Style::default().height(24.0).radius(5.0)
}

/// `color` under white of the strengths in `sheen`, from the top left to the bottom right.
pub(crate) fn face(color: Color, sheen: [f32; 3]) -> Fill {
    face_under(Color::TRANSPARENT, color, sheen)
}

/// [`face`] with `over` on it.
pub(crate) fn face_under(over: Color, color: Color, sheen: [f32; 3]) -> Fill {
    let [from, middle, to] = sheen.map(|strength| over.over(WHITE.alpha(strength).over(color)));
    LinearGradient::new(LIGHT_ANGLE, &[(0.0, from), (0.5, middle), (1.0, to)]).into()
}

/// A line that is `glint` at the top left and the bottom right, and `rest` between.
pub(crate) fn rim(glint: Color, rest: Color) -> Fill {
    let stops = [(0.0, glint), (0.48, rest), (0.52, rest), (1.0, glint)];
    LinearGradient::new(LIGHT_ANGLE, &stops)
        .ends_within(64.0)
        .into()
}

/// Of what is filled and disabled. Opaque, so that what is under a thumb does not show through.
pub(crate) fn off(theme: &Theme) -> Color {
    theme.colors.ink_faint.mix(theme.colors.surface, 0.5)
}

pub(crate) fn fainter(color: Color, by: f32) -> Color {
    color.alpha((color.a * by).min(1.0))
}
