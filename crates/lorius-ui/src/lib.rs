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
mod files;
mod image;
#[doc(hidden)]
#[path = "generated/strings.rs"]
pub mod lorius_strings;
mod platform;
mod render;
mod surface;
mod text;

pub use behavior::choose::{Choose, ChooseExt};
pub use behavior::gesture;
pub use behavior::menu::{MenuItem, Menus, Shortcut, item, separator};
pub use behavior::menu_bar::{
    BarMenus, StandardMenus, SystemMenuBar, WindowMenuBar, standard_menus, system_menu_bar,
    window_menu_bar,
};
pub use behavior::open::OpenExt;
pub use behavior::press::PressExt;
pub use behavior::select::Selection;
pub use behavior::slide::{Slide, SlideExt};
pub use behavior::split::{Pane, PaneState, Split, pane, split};
pub use behavior::table::{
    ColumnState, Heading, Sort, SortOrder, Table, TableColumn, table, table_column,
};
pub use behavior::tabs::{StripTab, TabStrip, strip_tab, tab_strip};
pub use behavior::text_area::{TextArea, text_area};
pub use behavior::text_input::{TextInput, text_input};
pub use behavior::toggle::{Toggle, ToggleExt};
pub use core::action;
pub use core::animation::{
    Animated, Animation, Appear, Disappear, Easing, Keyframes, Motion, Pose, StateAnimation,
    Transition, appear, disappear, keyframes, transition,
};
pub use core::app::{App, NewWindow, WindowHandle, run, window};
pub use core::arrange::{Arrange, Arranged, Children, arranged};
pub use core::assets::{AssetFile, assets_dir};
pub use core::carry::{DropAt, DropEffect};
pub use core::collection::{
    Collection, CollectionLayout, GridLayout, ListLayout, Toward, collection,
};
pub use core::component::{
    Component, ComponentElement, EventCx, InitCx, Sender, ViewCx, WindowInfo, component,
};
pub use core::cursor::{Cursor, Grip};
pub use core::dialogs::{Alert, Dialog, Open, OpenFrom, alert, dialog};
pub use core::element::{
    Built, Canvas, Common, Element, ElementExt, Empty, Flex, IconElement, ImageElement, Interact,
    InteractExt, Interaction, IntoElement, Paint, Surface, Text, Unshare, Widget, canvas, column,
    empty, icon, image, row, spacer, surface, text, title_bar,
};
pub use core::events::{Click, CloseRequest, Drag, DragPhase};
pub use core::flyout::Flyout;
pub use core::focus::{Focusable, NodeHandle};
pub use core::geometry::{Insets, SafeArea, Sides};
pub use core::grid::{Grid, GridRow, GridTrack, grid, grid_row};
pub use core::items::{Items, Keyed, KeyedBy, KeyedItems, Position, keyed};
pub use core::keymap::{Action, Keymap, keymap};
pub use core::language::language;
pub use core::popover::{Placement, Popover, popover, popover_at};
pub use core::scroll::{Scroll, scroll};
pub use core::scrollbar::Scrollbars;
pub use core::scrolling::{ScrollAlign, ScrollPlace, ScrollPosition, ScrollTarget, ScrolledBy};
pub use core::sized::{SizedBy, SizedElement, sized};
pub use core::stack::{Stack, stack};
pub use core::state::{Source, State, Subscriber, Subscribers, state};
pub use core::style::{
    Align, Condition, Direction, Edges, Family, Icon, Justify, Layout, Look, Outline, PaintExt,
    Style, TextStyle, Visual, style,
};
pub use core::transfer::{DataOffer, DataReceived, Format};
pub use core::transform::{Transformed, transformed};
pub use files::picker::{
    FileFilter, FilePicker, SavePicker, any_file, extensions, file_picker, folders, save_picker,
};
pub use files::{FileHandle, FileKind, Stat};
pub use image::decode::{Decoder, Encoded, Picture};
pub use image::pixels::{PixelFormat, Pixels, Plane};
pub use image::{Fit, Image, ImageStatus, Variant};
pub use platform::{Appearance, Button, Controls, Key, Modifiers, PointerKind};
pub use render::Painter;
#[cfg(all(feature = "media-interposer", any(target_os = "macos", windows)))]
pub use surface::flow::{FlowSource, flow_source};
pub use surface::{SurfaceCx, SurfaceFrame, SurfaceSender, SurfaceSource, surface_sender};
pub use text::content::{
    IntoText, RichText, SharedText, Span, SpanStyle, TextContent, TextSpan, rich_text, span,
};
