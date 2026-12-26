/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

//! Desktop UIs from components: a [`Component`] keeps state and describes with elements what a
//! window shows, and runs again where the state it read changed.

#[cfg(feature = "automation")]
pub mod automation;
mod behavior;
mod core;
mod image;
#[doc(hidden)]
#[path = "generated/strings.rs"]
pub mod lorius_strings;
mod platform;
mod render;
mod text;

pub use behavior::choose::{Choose, ChooseExt};
pub use behavior::menu::{MenuItem, Menus, Shortcut, item, separator};
pub use behavior::menu_bar::{
    BarMenus, StandardMenus, SystemMenuBar, WindowMenuBar, standard_menus, system_menu_bar,
    window_menu_bar,
};
pub use behavior::open::OpenExt;
pub use behavior::press::PressExt;
pub use behavior::select::Selection;
pub use behavior::slide::{Slide, SlideExt};
pub use behavior::tabs::{StripTab, TabStrip, strip_tab, tab_strip};
pub use behavior::text_area::{TextArea, text_area};
pub use behavior::text_input::{TextInput, text_input};
pub use behavior::toggle::{Toggle, ToggleExt};
pub use core::animation::{
    Animated, Animation, Appear, Disappear, Easing, Keyframes, Motion, Pose, StateAnimation,
    Transition, appear, disappear, keyframes, transition,
};
pub use core::app::{App, WindowHandle, run};
pub use core::arrange::{Arrange, Arranged, Children, arranged};
pub use core::assets::{AssetFile, assets_dir};
pub use core::collection::{
    Collection, CollectionLayout, GridLayout, ListLayout, Toward, collection,
};
pub use core::component::{
    Component, ComponentElement, EventCx, InitCx, Sender, ViewCx, WindowInfo, component,
};
pub use core::cursor::{Cursor, Grip};
pub use core::element::{
    Built, Canvas, Common, Element, ElementExt, Empty, Flex, IconElement, ImageElement, Interact,
    InteractExt, Interaction, IntoElement, Paint, Text, Widget, canvas, column, empty, icon, image,
    row, spacer, text, title_bar,
};
pub use core::events::{Click, CloseRequest, Drag, DragPhase};
pub use core::flyout::Flyout;
pub use core::focus::{Focusable, ItemHash, NodeHandle, ScrollTarget};
pub use core::geometry::{Insets, SafeArea, Sides};
pub use core::items::{Items, Keyed, KeyedBy, KeyedItems, Position, keyed};
pub use core::keymap::{
    About, Action, Activate, Blur, BringAllToFront, Cancel, ChooseFirst, ChooseLast, ChooseNext,
    ChoosePrevious, CloseSubmenu, CloseWindow, Confirm, Copy, Cut, Decrease, Dismiss, ExtendDown,
    ExtendLeft, ExtendRight, ExtendUp, Find, FocusDown, FocusFirst, FocusLast, FocusLeft,
    FocusMenuBar, FocusNext, FocusPageDown, FocusPageUp, FocusPrevious, FocusRight, FocusUp, Hide,
    HideOthers, Increase, Keymap, Minimize, New, NewLine, NextMenu, NextTab, Open, OpenItem,
    OpenMenu, OpenSubmenu, Paste, PreviousMenu, PreviousTab, Print, Quit, Redo, Save, SaveAs,
    SelectAll, Settings, ShowAll, ToMaximum, ToMinimum, ToggleFullScreen, Undo, Zoom, keymap,
};
pub use core::language::language;
pub use core::popover::{Dialog, Placement, Popover, dialog, popover, popover_at};
pub use core::scroll::{Scroll, scroll};
pub use core::scrollbar::Scrollbars;
pub use core::state::{Source, State, Subscriber, Subscribers, state};
pub use core::style::{
    Align, Condition, Direction, Edges, Family, Icon, Justify, Layout, Look, Outline, PaintExt,
    Style, TextStyle, Visual, style,
};
pub use image::decode::{Decoder, Encoded, Picture};
pub use image::pixels::{PixelFormat, Pixels, Plane};
pub use image::{Fit, Image, ImageStatus, Variant};
pub use platform::{
    Appearance, Button, Controls, Key, Modifiers, PointerKind, WindowOptions, window,
};
pub use render::Painter;
