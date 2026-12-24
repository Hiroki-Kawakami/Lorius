/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

use std::ops::{BitAnd, BitOr};

use lorius_gfx::{Border, Color, Corners, Fill, Point, Shadow};

use crate::core::geometry::{Insets, SafeArea, Sides};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Direction {
    Row,
    #[default]
    Column,
}

/// Where children go across the main axis.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Align {
    Start,
    Center,
    End,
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
    ($(#[$meta:meta])* $name:ident { $($field:ident: $type:ty,)* }) => {
        $(#[$meta])*
        #[derive(Debug, Clone, Default, PartialEq)]
        pub struct $name {
            $(pub(crate) $field: Option<$type>,)*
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
    Layout {
        width: f32,
        height: f32,
        min_width: f32,
        min_height: f32,
        max_width: f32,
        max_height: f32,
        aspect_ratio: f32,
        padding: Insets,
        gap: f32,
        basis: f32,
        grow: f32,
        shrink: f32,
        align: Align,
        align_self: Align,
        justify: Justify,
        absolute: Edges,
        scroll_margin: f32,
        safe_area: Sides,
        cover: SafeArea,
    }
);

optional_fields!(
    /// How an element looks. Start from [`visual`].
    Visual {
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
    }
);

/// A [`Visual`] that sets nothing.
pub fn visual() -> Visual {
    Visual::default()
}

macro_rules! visual_methods {
    ($($(#[$meta:meta])* fn $name:ident($($arg:ident: $type:ty),*) => |$visual:ident| $set:expr;)*) => {
        impl Visual {
            $($(#[$meta])* pub fn $name(mut self, $($arg: $type),*) -> Self {
                let $visual = &mut self;
                $set;
                self
            })*
        }

        /// How an element looks. A later call wins.
        pub trait PaintExt: Sized {
            $($(#[$meta])* fn $name(self, $($arg: $type),*) -> Self;)*

            /// Changes the look while the element is in `condition`. Of the conditions that
            /// hold, a later call wins.
            fn when(self, condition: Condition, visual: Visual) -> Self;

            /// The style of the text on the element and inside it, where nothing closer sets one.
            fn text_style(self, style: TextStyle) -> Self;

            /// Everything `look` sets wins over what was set before.
            fn look(self, look: Look) -> Self;
        }

        impl<T: crate::core::element::Paint + ?Sized> PaintExt for Box<T> {
            $(fn $name(mut self, $($arg: $type),*) -> Self {
                let $visual = &mut self.look_mut().visual;
                $set;
                self
            })*

            fn when(mut self, condition: Condition, visual: Visual) -> Self {
                self.look_mut().when.push((condition, visual));
                self
            }

            fn text_style(mut self, style: TextStyle) -> Self {
                self.look_mut().text_style = Some(style);
                self
            }

            fn look(mut self, look: Look) -> Self {
                let own = self.look_mut();
                own.visual = look.visual.over(std::mem::take(&mut own.visual));
                own.when.extend(look.when);
                own.text_style = look.text_style.or(own.text_style);
                self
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

/// What was asked of an element's look.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Look {
    pub(crate) visual: Visual,
    pub(crate) when: Vec<(Condition, Visual)>,
    pub(crate) text_style: Option<TextStyle>,
}

impl Look {
    pub(crate) fn at(&self, condition: Condition) -> Visual {
        let mut visual = self.visual.clone();
        for (when, change) in &self.when {
            if condition.contains(*when) {
                visual = change.clone().over(visual);
            }
        }
        visual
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
/// moved the focus, and is the one to show a focus ring for.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Condition(u8);

impl Condition {
    pub const NONE: Self = Self(0);
    pub const HOVERED: Self = Self(1);
    pub const PRESSED: Self = Self(2);
    pub const SELECTED: Self = Self(4);
    pub const DISABLED: Self = Self(8);
    pub const FOCUSED: Self = Self(16);
    pub const FOCUS_VISIBLE: Self = Self(32);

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
