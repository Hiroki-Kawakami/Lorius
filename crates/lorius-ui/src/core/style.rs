/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

use std::ops::{BitAnd, BitOr};
use std::rc::Rc;

use lorius_gfx::{Border, Color, Corners, Fill, Point, Rect, Shadow};

use crate::core::animation::{Animation, Entrance, Keyframes, Motion, StateAnimation};
use crate::core::geometry::{Insets, RectExt, SafeArea, Sides};
use crate::core::scrollbar::Scrollbars;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Direction {
    Row,
    #[default]
    Column,
}

impl Direction {
    /// The one that `way` goes further along.
    pub(crate) fn of(way: Point) -> Self {
        if way.x.abs() >= way.y.abs() {
            Self::Row
        } else {
            Self::Column
        }
    }
}

/// Where children go across the main axis.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Align {
    Start,
    Center,
    End,
    /// In a row or a row of a grid, with the baseline of the first line of text where the others
    /// have theirs; what has no text stands on it. Elsewhere as `Start`.
    Baseline,
    #[default]
    Stretch,
}

/// Where children go along the main axis when they leave room.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Justify {
    #[default]
    Start,
    Center,
    End,
    SpaceBetween,
}

/// Distances in from the edges of a parent's content box; an edge left `None` is free.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Edges {
    pub left: Option<f32>,
    pub top: Option<f32>,
    pub right: Option<f32>,
    pub bottom: Option<f32>,
}

macro_rules! optional_fields {
    ($(#[$meta:meta])* $access:vis $name:ident { $($field:ident: $type:ty,)* }) => {
        $(#[$meta])*
        #[derive(Debug, Clone, Default, PartialEq)]
        pub struct $name {
            $($access $field: Option<$type>,)*
        }

        impl $name {
            /// What `self` sets, and what `under` sets where `self` does not.
            pub fn over(self, under: Self) -> Self {
                Self { $($field: self.$field.or(under.$field),)* }
            }
        }
    };
}

optional_fields!(
    /// What was asked of an element's layout, set with the methods of
    /// [`ElementExt`](crate::ElementExt).
    pub Layout {
        width: f32,
        height: f32,
        min_width: f32,
        min_height: f32,
        max_width: f32,
        max_height: f32,
        aspect_ratio: f32,
        padding: Insets,
        gap_x: f32,
        gap_y: f32,
        basis: f32,
        grow: f32,
        shrink: f32,
        align_x: Align,
        align_y: Align,
        align_self_x: Align,
        align_self_y: Align,
        justify: Justify,
        column_span: usize,
        row_span: usize,
        absolute: Edges,
        scroll_margin: f32,
        scrollbars: Scrollbars,
        safe_area: Sides,
        cover: SafeArea,
    }
);

optional_fields!(
    /// How an element looks.
    pub(crate) Visual {
        background: Fill,
        border: Border,
        radius: Corners,
        foreground: Color,
        opacity: f32,
        outline: Outline,
        shadow: Shadow,
        inner_shadow: Shadow,
        clip: bool,
        scrollbar: Color,
        selection: Color,
        placeholder: Color,
        color_motion: Motion,
        position_motion: Motion,
        size_motion: Motion,
        keyframes: Rc<Keyframes>,
    }
);

macro_rules! visual_methods {
    ($($(#[$meta:meta])* fn $name:ident($($arg:ident: $type:ty),*) => |$visual:ident| $set:expr;)*) => {
        impl Visual {
            $($(#[$meta])* pub fn $name(mut self, $($arg: $type),*) -> Self {
                let $visual = &mut self;
                $set;
                self
            })*

            /// Moves the element for as long as the condition holds, or on the way into it.
            /// What the condition sets to appear or disappear with would be too late.
            pub fn animate(mut self, animation: impl StateAnimation) -> Self {
                animation.put_state(&mut self);
                self
            }
        }

        impl Style {
            $($(#[$meta])* pub fn $name(mut self, $($arg: $type),*) -> Self {
                let $visual = &mut self.look.own().visual;
                $set;
                self
            })*
        }

        /// How an element looks. Of two calls that set the same thing, the later wins.
        pub trait PaintExt: Sized {
            $($(#[$meta])* fn $name(self, $($arg: $type),*) -> Self;)*

            /// Changes the look while the element is in `condition`, to what `change` sets on a
            /// [`Visual`] that sets nothing. Where several that hold set the same thing, the
            /// order of [`Condition`]s decides, not that of the calls.
            fn when(
                self,
                condition: Condition,
                change: impl FnOnce(Visual) -> Visual,
            ) -> Self;

            /// Moves the element with a [`transition`](crate::transition()),
            /// [`appear`](crate::appear()), [`disappear`](crate::disappear()) or
            /// [`keyframes`](crate::keyframes()). Those of different kinds go together, as do
            /// transitions of different things.
            fn animate(self, animation: impl Animation) -> Self;

            /// The style of the text on the element and inside it, where nothing closer sets one.
            fn text_style(self, style: TextStyle) -> Self;

            /// Everything `look` sets wins over what was set before.
            fn look(self, look: Look) -> Self;

            /// Everything `style` sets wins over what was set before.
            fn style(self, style: Style) -> Self;
        }

        impl<T> PaintExt for Rc<T>
        where
            T: crate::core::element::Paint + crate::core::element::Unshare + ?Sized,
        {
            $(fn $name(mut self, $($arg: $type),*) -> Self {
                let $visual = &mut T::unshare(&mut self).look_mut().own().visual;
                $set;
                self
            })*

            fn when(
                mut self,
                condition: Condition,
                change: impl FnOnce(Visual) -> Visual,
            ) -> Self {
                let look = T::unshare(&mut self).look_mut().own();
                look.change(condition, change(Visual::default()));
                self
            }

            fn animate(mut self, animation: impl Animation) -> Self {
                animation.put(T::unshare(&mut self).look_mut());
                self
            }

            fn text_style(mut self, style: TextStyle) -> Self {
                T::unshare(&mut self).look_mut().own().text_style = Some(style);
                self
            }

            fn look(mut self, look: Look) -> Self {
                T::unshare(&mut self).look_mut().put(look);
                self
            }

            fn style(mut self, style: Style) -> Self {
                let layout = &mut T::unshare(&mut self).common_mut().layout;
                *layout = style.layout.over(std::mem::take(layout));
                self.look(style.look)
            }
        }
    };
}

visual_methods! {
    fn background(fill: impl Into<Fill>) => |v| v.background = Some(fill.into());
    /// A line of `width` points inside the element's edge.
    fn border(width: f32, fill: impl Into<Fill>) => |v| v.border = Some(Border { width, fill: fill.into() });
    fn radius(radius: f32) => |v| v.radius = Some(Corners::all(radius));
    fn corners(corners: Corners) => |v| v.radius = Some(corners);
    /// The color of the text on the element and inside it, where nothing closer sets one.
    fn foreground(color: Color) => |v| v.foreground = Some(color);
    /// Of the element and what is inside it, each part by itself.
    fn opacity(opacity: f32) => |v| v.opacity = Some(opacity);
    /// A ring of `width` points around the element, `offset` points away from its edge.
    fn outline(width: f32, offset: f32, color: Color) => |v| v.outline = Some(Outline { width, offset, color });
    fn shadow(offset: Point, blur: f32, color: Color) => |v| v.shadow = Some(Shadow { offset, blur, color });
    /// The shadow the element's edge casts into it.
    fn inner_shadow(offset: Point, blur: f32, color: Color) => |v| v.inner_shadow = Some(Shadow { offset, blur, color });
    /// Shows what is inside the element only within its rounded box, and lets the pointer
    /// reach it only there.
    fn clip() => |v| v.clip = Some(true);
    /// The color of the bars of a [`scroll`](crate::scroll) or [`collection`](crate::collection).
    fn scrollbar(color: Color) => |v| v.scrollbar = Some(color);
    /// The color behind the selected text of a [`text_input`](crate::text_input).
    fn selection(color: Color) => |v| v.selection = Some(color);
    /// The color of the placeholder of a [`text_input`](crate::text_input).
    fn placeholder_color(color: Color) => |v| v.placeholder = Some(color);
}

impl Visual {
    /// What of a box at `frame` is inside its border, and the radius there.
    pub(crate) fn inside_border(&self, frame: Rect) -> (Rect, Corners) {
        let border = self.border.map_or(0.0, |border| border.width);
        let radius = self.radius.unwrap_or_default();
        let inside = |radius: f32| (radius - border).max(0.0);
        let radius = Corners {
            top_left: inside(radius.top_left),
            top_right: inside(radius.top_right),
            bottom_right: inside(radius.bottom_right),
            bottom_left: inside(radius.bottom_left),
        };
        (frame.inset(Insets::all(border)), radius)
    }
}

/// What was asked of an element's look. Clones share it until one of them is changed.
#[derive(Debug, Clone, Default)]
pub struct Look(Option<Rc<LookParts>>);

#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct LookParts {
    pub(crate) visual: Visual,
    /// From the weakest condition to the strongest, each once.
    when: Vec<(Condition, Visual)>,
    pub(crate) text_style: Option<TextStyle>,
    pub(crate) appear: Option<Entrance>,
    pub(crate) disappear: Option<Entrance>,
}

impl PartialEq for Look {
    fn eq(&self, other: &Self) -> bool {
        match (&self.0, &other.0) {
            (None, None) => true,
            (Some(a), Some(b)) => Rc::ptr_eq(a, b) || a == b,
            (Some(parts), None) | (None, Some(parts)) => **parts == LookParts::default(),
        }
    }
}

impl Look {
    /// To change, apart from its clones.
    pub(crate) fn own(&mut self) -> &mut LookParts {
        Rc::make_mut(self.0.get_or_insert_default())
    }

    pub(crate) fn text_style(&self) -> Option<TextStyle> {
        self.0.as_ref()?.text_style
    }

    pub(crate) fn appear(&self) -> Option<Entrance> {
        self.0.as_ref()?.appear
    }

    pub(crate) fn disappear(&self) -> Option<Entrance> {
        self.0.as_ref()?.disappear
    }

    fn when(&self) -> &[(Condition, Visual)] {
        self.0.as_ref().map_or(&[], |parts| &parts.when)
    }

    pub(crate) fn has_conditions(&self) -> bool {
        !self.when().is_empty()
    }

    /// Whether anything but coming and going may move.
    pub(crate) fn moves(&self) -> bool {
        let moves = |visual: &Visual| {
            visual.color_motion.is_some()
                || visual.position_motion.is_some()
                || visual.size_motion.is_some()
                || visual.keyframes.is_some()
        };
        self.0.as_ref().is_some_and(|parts| {
            moves(&parts.visual) || parts.when.iter().any(|(_, visual)| moves(visual))
        })
    }

    /// The motion `of` says for going from `before` to `now`: that of the strongest condition
    /// that newly holds and sets one, or else what is set for all.
    pub(crate) fn motion(
        &self,
        before: Condition,
        now: Condition,
        of: impl Fn(&Visual) -> Option<Motion>,
    ) -> Motion {
        let new = |c: Condition| now.contains(c) && !before.contains(c);
        let mut when = self.when().iter().rev().filter(|(c, _)| new(*c));
        when.find_map(|(_, visual)| of(visual))
            .or_else(|| of(&self.at(Condition::NONE)))
            .unwrap_or(Motion::NONE)
    }

    fn put(&mut self, look: Look) {
        match (&self.0, look.0) {
            (_, None) => {}
            (None, parts) => self.0 = parts,
            (Some(_), Some(parts)) => self.own().put(Rc::unwrap_or_clone(parts)),
        }
    }

    pub(crate) fn at(&self, condition: Condition) -> Visual {
        let Some(parts) = &self.0 else {
            return Visual::default();
        };
        let mut visual = parts.visual.clone();
        for (when, change) in &parts.when {
            if condition.contains(*when) {
                visual = change.clone().over(visual);
            }
        }
        visual
    }
}

impl LookParts {
    fn change(&mut self, condition: Condition, change: Visual) {
        match self.when.binary_search_by_key(&condition.0, |(c, _)| c.0) {
            Ok(at) => {
                let own = &mut self.when[at].1;
                *own = change.over(std::mem::take(own));
            }
            Err(at) => self.when.insert(at, (condition, change)),
        }
    }

    fn put(&mut self, look: Self) {
        self.visual = look.visual.over(std::mem::take(&mut self.visual));
        for (condition, change) in look.when {
            self.change(condition, change);
        }
        self.text_style = look.text_style.or(self.text_style);
        self.appear = look.appear.or(self.appear);
        self.disappear = look.disappear.or(self.disappear);
    }
}

/// How elements are laid out and look, to give to any of them with [`PaintExt::style`]. It is
/// made with the methods that set the same on an element. What it does not set, it leaves alone.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Style {
    pub layout: Layout,
    pub(crate) look: Look,
}

/// A [`Style`] that sets nothing.
pub fn style() -> Style {
    Style::default()
}

impl Style {
    /// See [`PaintExt::when`].
    pub fn when(mut self, condition: Condition, change: impl FnOnce(Visual) -> Visual) -> Self {
        let change = change(Visual::default());
        self.look.own().change(condition, change);
        self
    }

    /// See [`PaintExt::animate`].
    pub fn animate(mut self, animation: impl Animation) -> Self {
        animation.put(&mut self.look);
        self
    }

    /// The style of the text on the element and inside it, where nothing closer sets one.
    pub fn text_style(mut self, style: TextStyle) -> Self {
        self.look.own().text_style = Some(style);
        self
    }

    /// Everything `style` sets wins over what was set before.
    pub fn style(mut self, style: Style) -> Self {
        self.layout = style.layout.over(self.layout);
        self.look.put(style.look);
        self
    }
}

/// A ring around an element, outside its box, taking no room.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Outline {
    pub width: f32,
    pub offset: f32,
    pub color: Color,
}

/// What an element is going through. `HOVERED` and `PRESSED` come from the pointer, `SELECTED`
/// and `DISABLED` from the view. `FOCUS_VISIBLE` holds along with `FOCUSED` when the keyboard
/// moved the focus, and is the one to show a focus ring for. `HOVER_WITHIN` holds for the element
/// that is `HOVERED` and those around it, and `FOCUS_WITHIN` for the one with the focus and those
/// around it. `OPEN` holds while a menu or something else that the element
/// [opened](crate::OpenExt) shows, but not for a hint. `INACTIVE` holds along with `SELECTED`
/// for an item [selected in a collection](crate::Collection::on_select) while the focus is
/// neither in that nor in a menu opened there.
///
/// Where the looks of several set the same thing, the strongest wins: from the weakest,
/// `HOVER_WITHIN`, `HOVERED`, `SELECTED`, `INACTIVE`, `OPEN`, `PRESSED`, `FOCUS_WITHIN`,
/// `FOCUSED`, `FOCUS_VISIBLE`, `DISABLED`. Several joined with `|` hold when all do, and win over
/// each of them alone.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Condition(u16);

impl Condition {
    // Looks are laid over each other in the order of these numbers.
    pub const NONE: Self = Self(0);
    pub const HOVER_WITHIN: Self = Self(1);
    pub const HOVERED: Self = Self(2);
    pub const SELECTED: Self = Self(4);
    pub const INACTIVE: Self = Self(8);
    pub const OPEN: Self = Self(16);
    pub const PRESSED: Self = Self(32);
    pub const FOCUS_WITHIN: Self = Self(64);
    pub const FOCUSED: Self = Self(128);
    pub const FOCUS_VISIBLE: Self = Self(256);
    pub const DISABLED: Self = Self(512);

    pub const fn contains(self, other: Self) -> bool {
        self.0 & other.0 == other.0
    }

    pub(crate) fn with(self, other: Self, on: bool) -> Self {
        if on {
            Self(self.0 | other.0)
        } else {
            Self(self.0 & !other.0)
        }
    }
}

impl BitOr for Condition {
    type Output = Self;

    fn bitor(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }
}

impl BitAnd for Condition {
    type Output = Self;

    fn bitand(self, other: Self) -> Self {
        Self(self.0 & other.0)
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum Family {
    #[default]
    System,
    SystemMono,
    /// A family registered with [`App::register_font`](crate::App::register_font). Until it is,
    /// the system font stands in.
    Named(&'static str),
}

/// A picture in the color of text, one of those in a font made of them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Icon {
    pub(crate) family: &'static str,
    pub(crate) character: char,
}

impl Icon {
    /// What `character` shows in `family`, which is as in [`Family::Named`].
    pub const fn new(family: &'static str, character: char) -> Self {
        Self { family, character }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TextStyle {
    pub family: Family,
    pub size: f32,
    /// 100 to 900, as in CSS.
    pub weight: u16,
    pub line_height: f32,
    /// Extra space after each character, in points.
    pub letter_spacing: f32,
}

impl Default for TextStyle {
    fn default() -> Self {
        Self {
            family: Family::System,
            size: 13.0,
            weight: 400,
            line_height: 18.0,
            letter_spacing: 0.0,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RED: Color = Color::rgb(0xff0000);
    const BLUE: Color = Color::rgb(0x0000ff);

    #[test]
    fn the_order_of_calls_matters_only_for_the_same_thing() {
        let pressed = |s: Style| s.when(Condition::PRESSED, |v| v.background(RED).radius(1.0));
        let hovered = |s: Style| s.when(Condition::HOVERED, |v| v.background(BLUE).opacity(0.5));
        let rest = |s: Style| s.radius(4.0).height(10.0);
        let one = pressed(hovered(rest(style())));
        assert_eq!(one, rest(pressed(hovered(style()))));
        assert_eq!(one, hovered(rest(pressed(style()))));
        assert_eq!(one, pressed(style()).style(hovered(rest(style()))));

        let both = one.look.at(Condition::HOVERED | Condition::PRESSED);
        let expected = Visual::default().background(RED).radius(1.0).opacity(0.5);
        assert_eq!(both, expected);

        let twice = rest(style()).style(style().radius(8.0));
        assert_eq!(twice, style().height(10.0).radius(8.0));
    }

    #[test]
    fn changing_a_clone_leaves_the_others() {
        let one = style().when(Condition::HOVERED, |v| v.background(RED));
        let other = one.clone().when(Condition::HOVERED, |v| v.background(BLUE));
        let under = style().radius(1.0).style(one.clone());
        assert_eq!(one, style().when(Condition::HOVERED, |v| v.background(RED)));
        let hovered = |style: &Style| style.look.at(Condition::HOVERED);
        assert_eq!(hovered(&other), Visual::default().background(BLUE));
        assert_eq!(
            hovered(&under),
            Visual::default().background(RED).radius(1.0)
        );
    }

    #[test]
    fn conditions_together_win_over_each_alone() {
        let (pressed, focused) = (Condition::PRESSED, Condition::FOCUSED);
        let look = style()
            .when(pressed | focused, |v| v.radius(3.0))
            .when(pressed, |v| v.radius(1.0))
            .when(focused, |v| v.radius(2.0))
            .look;
        let radius = |condition| look.at(condition).radius.unwrap().top_left;
        assert_eq!(
            [pressed, focused, pressed | focused].map(radius),
            [1.0, 2.0, 3.0]
        );
    }
}
