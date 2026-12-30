/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

pub mod action;
pub(crate) mod animation;
pub(crate) mod app;
pub(crate) mod arrange;
pub(crate) mod assets;
pub(crate) mod carry;
pub(crate) mod collection;
pub(crate) mod component;
pub(crate) mod cursor;
pub(crate) mod dialogs;
pub(crate) mod element;
pub(crate) mod events;
pub(crate) mod extents;
pub(crate) mod flyout;
pub(crate) mod focus;
pub(crate) mod geometry;
mod gesture;
mod gestures;
pub(crate) mod grid;
pub(crate) mod items;
pub(crate) mod keymap;
pub(crate) mod language;
pub(crate) mod layout;
pub(crate) mod menus;
pub(crate) mod moving;
pub(crate) mod pickers;
pub(crate) mod popover;
pub(crate) mod recognizer;
pub(crate) mod redraw;
pub(crate) mod safe_area;
pub(crate) mod scroll;
pub(crate) mod scrollbar;
pub(crate) mod scrolling;
#[cfg(feature = "automation")]
pub(crate) mod semantics;
pub(crate) mod sized;
pub(crate) mod stack;
pub(crate) mod state;
pub(crate) mod style;
#[cfg(test)]
mod tests;
mod touch;
pub(crate) mod transfer;
pub(crate) mod transform;
pub(crate) mod tree;
pub(crate) mod window;
