/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

//! The boundary to the system: windows, their events, time and the clipboard. Everything above
//! it is the same everywhere. All of it runs on one thread.

#[cfg(feature = "automation")]
pub(crate) mod headless;
#[cfg(target_os = "macos")]
mod macos;
mod queue;
#[cfg(windows)]
mod windows;

#[cfg(target_os = "macos")]
pub(crate) use macos::run;
#[cfg(windows)]
pub(crate) use windows::run;

use std::any::Any;
use std::cell::Cell;
use std::fmt;
use std::ops::Range;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::Duration;

use lorius_gfx::gpu::Commands;
use lorius_gfx::{Area, Canvas, Color, Corners, Device, Point, Rect, Result, Size, Texture};

use crate::behavior::edit::EditCommand;
use crate::behavior::menu::FilledMenu;
use crate::core::action;
use crate::core::carry::DropEffect;
use crate::core::cursor::Cursor;
use crate::core::events::DragPhase;
use crate::core::geometry::{RectExt, SafeArea};
use crate::core::scrollbar::Scrollbars;
use crate::core::style::Icon;
use crate::core::transfer::{DataOffer, Format, Outgoing};
use crate::core::transform::Mapping;
use crate::files::picker::PickerOptions;
use crate::text::lines::{Lines, Spot};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub(crate) struct WindowId(pub(crate) u64);

/// Names a file picker, by the app, for as long as it runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub(crate) struct PickerId(pub(crate) u64);

/// How a window opens.
#[derive(Debug, Clone)]
pub(crate) struct WindowOptions {
    pub(crate) title: String,
    pub(crate) size: Size,
    pub(crate) min_size: Size,
    pub(crate) resizable: bool,
    /// The height of the band the system's buttons lie in where the content reaches under them.
    pub(crate) title_bar: Option<f32>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Appearance {
    #[default]
    Light,
    Dark,
}

/// How far the system's window buttons reach into a title bar from its start and its end, with
/// the room around them.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Controls {
    pub leading: f32,
    pub trailing: f32,
}

/// The buttons that scrollbars have at their ends.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct ScrollButtons {
    /// How far a press on one scrolls.
    pub(crate) step: f32,
    /// Back and forward, of a bar down and of one across.
    pub(crate) down: [Icon; 2],
    pub(crate) across: [Icon; 2],
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub(crate) struct Metrics {
    pub(crate) size: Size,
    /// Physical pixels per point.
    pub(crate) scale: f32,
    pub(crate) safe_area: SafeArea,
    pub(crate) controls: Controls,
    /// How far down the system lies over the content for now, for title bars to give way.
    pub(crate) covered_top: f32,
    pub(crate) appearance: Appearance,
    /// The user asked the system for less to move about.
    pub(crate) reduced_motion: bool,
    /// How the user has the system show scrollbars.
    pub(crate) scrollbars: Scrollbars,
    pub(crate) scroll_buttons: Option<ScrollButtons>,
    /// How round the system has the corners of the content.
    pub(crate) corners: Corners,
    /// The system has a place outside of windows for the menu bar of the app in front.
    pub(crate) has_system_menu_bar: bool,
}

/// What systems do by themselves to a window or an app, or in text fields of their own.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SystemAction {
    About,
    Hide,
    HideOthers,
    ShowAll,
    BringAllToFront,
    CloseWindow,
    Minimize,
    Zoom,
    ToggleFullScreen,
    Undo,
    Redo,
    Cut,
    Copy,
    Paste,
    SelectAll,
}

impl SystemAction {
    pub(crate) fn of(asked: &dyn Any) -> Option<Self> {
        Some(if asked.is::<action::About>() {
            Self::About
        } else if asked.is::<action::Hide>() {
            Self::Hide
        } else if asked.is::<action::HideOthers>() {
            Self::HideOthers
        } else if asked.is::<action::ShowAll>() {
            Self::ShowAll
        } else if asked.is::<action::BringAllToFront>() {
            Self::BringAllToFront
        } else if asked.is::<action::CloseWindow>() {
            Self::CloseWindow
        } else if asked.is::<action::Minimize>() {
            Self::Minimize
        } else if asked.is::<action::Zoom>() {
            Self::Zoom
        } else if asked.is::<action::ToggleFullScreen>() {
            Self::ToggleFullScreen
        } else if asked.is::<action::Undo>() {
            Self::Undo
        } else if asked.is::<action::Redo>() {
            Self::Redo
        } else if asked.is::<action::Cut>() {
            Self::Cut
        } else if asked.is::<action::Copy>() {
            Self::Copy
        } else if asked.is::<action::Paste>() {
            Self::Paste
        } else if asked.is::<action::SelectAll>() {
            Self::SelectAll
        } else {
            return None;
        })
    }
}

/// An item of the menu bar outside of windows.
#[derive(Debug, Clone, Default, PartialEq)]
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub(crate) struct MenuEntry {
    /// For [`WindowEvent::MenuChosen`].
    pub(crate) id: usize,
    pub(crate) text: String,
    pub(crate) separator: bool,
    pub(crate) shortcut: Option<KeyEvent>,
    /// The shortcut chooses the entry, rather than only show.
    pub(crate) bound: bool,
    pub(crate) checked: Option<bool>,
    pub(crate) enabled: bool,
    pub(crate) submenu: Vec<MenuEntry>,
    pub(crate) filled: Option<FilledMenu>,
    pub(crate) action: Option<SystemAction>,
    /// The system is to do `action`, as nothing in the window handles it.
    pub(crate) by_system: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Panel {
    /// Drawn by the app alone, never taking the keyboard, and just above `over`: the window or
    /// a dialog of it. Unless it `takes_pointer`, that reaches what is behind it.
    Popover { over: WindowId, takes_pointer: bool },
    /// In the system's frame, for the user to move and close.
    Dialog { title: String },
    /// In the system's frame, staying where it is and without a close button.
    Alert { title: String },
}

/// How a panel shows, with all the system draws of it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct PanelPose {
    pub(crate) offset: Point,
    pub(crate) scale: f32,
    pub(crate) opacity: f32,
}

impl PanelPose {
    pub(crate) const REST: Self = Self {
        offset: Point { x: 0.0, y: 0.0 },
        scale: 1.0,
        opacity: 1.0,
    };

    /// Where a panel at `frame` shows, scaled around its middle.
    pub(crate) fn of(&self, frame: Rect) -> Rect {
        let (width, height) = (frame.width * self.scale, frame.height * self.scale);
        Rect::new(
            frame.x + self.offset.x + (frame.width - width) / 2.0,
            frame.y + self.offset.y + (frame.height - height) / 2.0,
            width,
            height,
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(feature = "automation", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "automation", serde(rename_all = "snake_case"))]
pub enum Button {
    Primary,
    Secondary,
    Middle,
    Other(u8),
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Modifiers {
    pub shift: bool,
    pub control: bool,
    pub alt: bool,
    /// The key with the system's symbol on it, or Command.
    pub meta: bool,
}

impl Modifiers {
    /// The one shortcuts use on this system.
    pub(crate) const SHORTCUT: Self = Self {
        shift: false,
        control: !cfg!(target_os = "macos"),
        alt: false,
        meta: cfg!(target_os = "macos"),
    };

    /// Whether the one shortcuts use is held.
    pub(crate) fn is_shortcut(self) -> bool {
        let with = Self::SHORTCUT;
        self.control && with.control || self.meta && with.meta
    }
}

/// What points. Only a mouse and a pen can be over something without pressing it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum PointerKind {
    #[default]
    Mouse,
    Pen,
    Touch,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Pointer {
    pub(crate) kind: PointerKind,
    /// Tells fingers apart for as long as each is down.
    pub(crate) id: u64,
    pub(crate) position: Point,
}

impl Pointer {
    pub(crate) fn mouse(position: Point) -> Self {
        Self {
            kind: PointerKind::Mouse,
            id: 0,
            position,
        }
    }

    pub(crate) fn is_touch(&self) -> bool {
        self.kind == PointerKind::Touch
    }

    /// Whether both are the same pointer, wherever it is.
    pub(crate) fn is(&self, other: &Self) -> bool {
        (self.kind, self.id) == (other.kind, other.id)
    }
}

/// A button going down or up, or a finger, whose button is the primary one.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct PointerButton {
    pub(crate) pointer: Pointer,
    pub(crate) button: Button,
    pub(crate) modifiers: Modifiers,
    /// 2 for the second press of a double click, and so on.
    pub(crate) count: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Key {
    /// What the key types with Shift applied and other modifiers ignored, such as `a`, `A` or
    /// `!`, in the keyboard layout in use.
    Character(String),
    Enter,
    Escape,
    Tab,
    Backspace,
    /// Forward delete.
    Delete,
    Space,
    Up,
    Down,
    Left,
    Right,
    Home,
    End,
    PageUp,
    PageDown,
    /// The key for context menus, on keyboards that have one.
    Menu,
    /// F1 to F12.
    F(u8),
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct KeyEvent {
    pub(crate) key: Key,
    pub(crate) modifiers: Modifiers,
    /// What a keyboard for US English has in the same place, where that is known.
    pub(crate) place: Option<Key>,
    /// It is held rather than going down.
    pub(crate) repeat: bool,
}

impl KeyEvent {
    /// As from a keyboard for US English.
    pub(crate) fn new(key: Key, modifiers: Modifiers) -> Self {
        let place = match &key {
            Key::Character(typed) => Key::Character(typed.to_lowercase()),
            key => key.clone(),
        };
        Self {
            key,
            modifiers,
            place: Some(place),
            repeat: false,
        }
    }

    /// Whether both are of the same key, whatever it types with the modifiers held.
    pub(crate) fn is_of(&self, other: &Self) -> bool {
        match (&self.place, &other.place) {
            (Some(a), Some(b)) => a == b,
            _ => self.key == other.key,
        }
    }
}

/// Positions are in points from the top left of the window's content.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum WindowEvent {
    /// Sent when the window opens and whenever something of it changes. What is drawn before
    /// the handler returns shows together with the change.
    Changed(Metrics),
    /// Time to draw, once per refresh of the display.
    Frame,
    /// What the platform draws over the content is to look different.
    #[cfg_attr(not(windows), allow(dead_code))]
    Redraw,
    /// The user asked to close the window, which stays until the app closes it.
    CloseRequested,
    /// The window has the keyboard now.
    BecameKey,
    /// The window moved on the screen, by itself or with its parent.
    Moved,
    PointerMoved(Pointer),
    PointerDown(PointerButton),
    PointerUp(PointerButton),
    /// The system took the pointer for itself: what it pressed is not to happen.
    // Not every system sends it.
    #[cfg_attr(not(feature = "automation"), allow(dead_code))]
    PointerCancelled(Pointer),
    /// Of the finger that [`Platform::follow_finger`] follows. It comes after the move that
    /// makes it one, but before the finger lifts.
    #[cfg_attr(not(windows), allow(dead_code))]
    Gesture(Gesture),
    /// The system drags something over the window. It is told again while that stays there.
    DragOver(Dragged),
    DragLeft,
    Dropped(Dragged),
    /// What [`Platform::lend`] got from the window was let go of, somewhere that did this.
    DragEnded(DropEffect),
    /// The mouse is over neither the window nor any panel of it.
    PointerLeft,
    KeyDown(KeyEvent),
    /// A key that the system has a use for if the window has none, which it tells in the cell.
    /// [`KeyDown`](Self::KeyDown) follows where neither has.
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    KeyOffered(KeyEvent, Rc<Cell<bool>>),
    KeyUp(KeyEvent),
    /// Others are held than before. It comes before what else happens with them, and tells of
    /// none once the keyboard goes elsewhere.
    ModifiersChanged(Modifiers),
    /// Alt went down, or up again.
    #[cfg_attr(not(any(windows, feature = "automation")), allow(dead_code))]
    AltHeld(bool),
    /// Alt was pressed and released with nothing in between.
    #[cfg_attr(not(any(windows, feature = "automation")), allow(dead_code))]
    AltTapped,
    /// The menu bar outside of windows is about to open a menu. What the window then tells of
    /// its items shows in it.
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    MenuOpening,
    /// Whether a menu there is open, whose entries have to stay as they are.
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    MenusHeld(bool),
    /// The user chose the entry with this id in the menu bar outside of windows.
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    MenuChosen(usize),
    /// The same for the item of `bar` that `at` leads to, for what drives the app.
    #[cfg(feature = "automation")]
    MenuPicked {
        bar: usize,
        at: Vec<usize>,
    },
    /// The system's text input interpreted keys, after [`Platform::interpret_key`] or while an
    /// input method composes.
    Text(TextEvent),
    /// `delta` is how far the content should move, positive to the right and down.
    Scroll {
        position: Point,
        delta: Point,
        /// It comes in small steps, as from a touchpad.
        precise: bool,
        /// It goes on by itself after the fingers left the touchpad. Not every system tells.
        momentum: bool,
    },
    /// Two fingers pinch on a touchpad. Not every system tells.
    #[cfg_attr(
        not(any(target_os = "macos", feature = "automation")),
        allow(dead_code)
    )]
    Pinch {
        position: Point,
        phase: DragPhase,
        /// How many times as large things should be as before.
        scale: f32,
    },
}

/// What a finger turns out to do. Distances are in points, positive to the right and down.
#[derive(Debug, Clone, Copy, PartialEq)]
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) enum Gesture {
    /// It neither taps nor is held.
    SlideStart,
    Slide(Point),
    /// It lifts after sliding, with its speed in points per second for what slid to go on by
    /// itself, or `None` when [`Glide`](Self::Glide) tells of that.
    SlideEnd(Option<Point>),
    Glide(Point),
    GlideEnd,
    /// It stays where it went down for as long as a long press takes.
    Hold,
    /// What a long press is for is to happen: at once, or when the finger lifts.
    SecondaryTap,
}

/// What a long press does where a finger is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Hold {
    Nothing,
    /// Something at [`Gesture::Hold`].
    AtOnce,
    /// Something at [`Gesture::SecondaryTap`].
    SecondaryTap,
}

/// What text input asks the field with the focus to do. Ranges are bytes.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum TextEvent {
    Insert(String),
    /// What an input method composes, with the part it marks as selected.
    #[cfg_attr(windows, allow(dead_code))]
    SetMarked {
        text: String,
        selected: Range<usize>,
    },
    /// Puts `text` in place of `range`: typed, or with `selected`, as what an input method
    /// composes.
    Replace {
        range: Range<usize>,
        text: String,
        selected: Option<Range<usize>>,
    },
    #[cfg_attr(not(windows), allow(dead_code))]
    Select(Range<usize>),
    #[cfg_attr(windows, allow(dead_code))]
    Unmark,
    Command(EditCommand),
}

#[cfg(feature = "automation")]
impl TextEvent {
    /// What `key` does to a field, for keys that did not come from the system.
    pub(crate) fn of(key: &KeyEvent) -> Option<Self> {
        let modifiers = key.modifiers;
        if let Some(command) = EditCommand::of(key) {
            return Some(Self::Command(command));
        }
        let types = !modifiers.control && !modifiers.meta;
        match &key.key {
            Key::Character(c) if types => Some(Self::Insert(c.clone())),
            Key::Space if types => Some(Self::Insert(" ".into())),
            _ => None,
        }
    }
}

/// What text input knows of the field with the focus. Ranges are bytes of `text`.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct TextState {
    pub(crate) text: Rc<str>,
    pub(crate) selection: Range<usize>,
    pub(crate) marked: Option<Range<usize>>,
    /// The caret, or the start of the composed text, in the window it is told for.
    pub(crate) caret: Rect,
    pub(crate) place: Option<TextPlace>,
}

/// Where the text is in the window it is told for.
#[derive(Debug, Clone)]
pub(crate) struct TextPlace {
    pub(crate) lines: Rc<Lines>,
    /// Of the first line, before the mapping.
    pub(crate) origin: Point,
    pub(crate) mapping: Mapping,
    /// The part of the window the text shows in.
    pub(crate) shown: Rect,
}

impl PartialEq for TextPlace {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.lines, &other.lines)
            && self.origin == other.origin
            && self.mapping == other.mapping
            && self.shown == other.shown
    }
}

impl TextState {
    /// `None` while the text is not laid out as it is now.
    fn placed(&self) -> Option<&TextPlace> {
        let place = self.place.as_ref();
        place.filter(|place| place.lines.len() == self.text.len())
    }

    /// The boxes of `range`, one for each line, each with the end of what it holds; for an empty
    /// one that of a caret.
    pub(crate) fn boxes(&self, range: &Range<usize>) -> Vec<(Rect, usize)> {
        let Some(TextPlace {
            lines,
            origin,
            mapping,
            ..
        }) = self.placed()
        else {
            return vec![(self.caret, range.end)];
        };
        let placed = |rect: Rect| mapping.rect(rect.moved(*origin));
        if range.is_empty() {
            let caret = lines.caret(Spot::at(range.start));
            return vec![(placed(caret), range.end)];
        }
        let boxes = lines.boxes(range.clone());
        let boxes = boxes.map(|(rect, end)| (placed(rect), end));
        boxes.collect()
    }

    /// Whether all of `rect` shows.
    #[cfg(windows)]
    pub(crate) fn shows(&self, rect: Rect) -> bool {
        self.place.as_ref().is_none_or(|place| {
            let shown = place.shown.intersection(rect);
            shown.height >= rect.height && shown.width >= rect.width
        })
    }

    /// The offset nearest to `point`, `None` outside of what shows.
    pub(crate) fn offset_at(&self, point: Point) -> Option<usize> {
        let TextPlace {
            lines,
            origin,
            mapping,
            shown,
        } = self.placed()?;
        let at = mapping.inverse().point(point);
        let inside = Point {
            x: at.x - origin.x,
            y: at.y - origin.y,
        };
        shown.contains(point).then(|| lines.spot_at(inside).at)
    }
}

pub(crate) enum Event {
    /// The app has started and may open windows.
    Started,
    /// With `ask`, the windows may refuse.
    QuitRequested { ask: bool },
    /// A button went down in one of the app's windows but outside the content it draws.
    PressOutsideContent,
    /// The user asked for the app again while it runs.
    // Not every system sends it.
    #[cfg_attr(windows, allow(dead_code))]
    Reopen,
    /// A [`Waker`] was called.
    Woken,
    /// The user is done with a file picker, which is gone: they chose these, or nothing.
    Picked {
        picker: PickerId,
        chosen: Option<Vec<PathBuf>>,
    },
    Window {
        window: WindowId,
        event: WindowEvent,
    },
}

/// Has the handler get [`Event::Woken`] soon. Any thread may call it.
pub(crate) type Waker = std::sync::Arc<dyn Fn() + Send + Sync>;

/// How [`Platform::draw`] puts a picture on a window.
pub(crate) struct Frame<'a> {
    /// The picture must show together with the change of the window being handled.
    pub(crate) with_window: bool,
    /// Runs on any thread once the GPU is done with the picture.
    pub(crate) finished: Box<dyn FnOnce() + Send>,
    /// Tells the picture from others of the window. It is never 0.
    pub(crate) number: u64,
    /// Where it differs from the one last taken.
    #[cfg_attr(not(windows), allow(dead_code))]
    pub(crate) changed: &'a Area,
    /// Draws into a texture that holds the picture with a number, or with 0 anything.
    pub(crate) record: &'a mut dyn FnMut(&mut Commands, &Texture, u64) -> Result<()>,
}

/// Something the system drags over a window, from another app or from this one.
#[derive(Clone)]
pub(crate) struct Dragged {
    pub(crate) position: Point,
    pub(crate) modifiers: Modifiers,
    pub(crate) board: Rc<dyn Board>,
    /// The window tells here what dropping it does, or did.
    pub(crate) effect: Rc<Cell<DropEffect>>,
}

impl PartialEq for Dragged {
    fn eq(&self, other: &Self) -> bool {
        self.position == other.position
            && self.modifiers == other.modifiers
            && Rc::ptr_eq(&self.effect, &other.effect)
    }
}

impl fmt::Debug for Dragged {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.debug_struct("Dragged")
            .field("position", &self.position)
            .field("modifiers", &self.modifiers)
            .field("effect", &self.effect)
            .finish_non_exhaustive()
    }
}

/// What an app hands to the system to drag. What is private is only for windows of the app.
pub(crate) struct Lending {
    pub(crate) outgoing: Outgoing,
    /// Whether other apps may move it, and not only copy it.
    pub(crate) moves: bool,
    /// How it looks, in pixels as BGRA, premultiplied, and their width and height.
    pub(crate) picture: Option<(u32, u32, Vec<u8>)>,
    /// Where the picture is, in the window.
    #[cfg_attr(windows, allow(dead_code))]
    pub(crate) frame: Rect,
    /// Where the pointer is from the top left of the picture, in pixels of that.
    #[cfg_attr(not(windows), allow(dead_code))]
    pub(crate) hold: Point,
}

/// Where the system keeps data on its way between apps. It tells what is there at the time it is
/// asked.
pub(crate) trait Board {
    /// What this app put there, if that is what is there.
    fn own(&self) -> Option<DataOffer>;

    fn has(&self, format: Format) -> bool;

    fn text(&self) -> Option<String>;

    fn url(&self) -> Option<String>;

    fn html(&self) -> Option<String>;

    fn files(&self) -> Option<Vec<PathBuf>>;

    /// As a file of any kind the system decodes.
    fn image(&self) -> Option<Vec<u8>>;

    fn custom(&self, name: &'static str) -> Option<Vec<u8>>;
}

/// What the system does for the app. Windows are named by the ids it hands out; one that is
/// closed does nothing.
pub(crate) trait Platform {
    /// Since some moment before the app started. It never goes back.
    fn now(&self) -> Duration;

    /// `None` where nothing is to happen but by what the handler is called for.
    fn waker(&self) -> Option<Waker>;

    fn open_window(&self, options: &WindowOptions) -> WindowId;

    fn set_title(&self, window: WindowId, title: &str);

    /// A window over `parent`, moving with it, at `frame` in the parent's coordinates. Its
    /// events come as its own, in its coordinates.
    fn open_panel(&self, parent: WindowId, frame: Rect, pose: PanelPose, panel: Panel) -> WindowId;

    /// Where it shows.
    fn panel_frame(&self, parent: WindowId, panel: WindowId) -> Option<Rect>;

    /// Puts `panel` at `frame`. Only a dialog has another pose than at rest. What is drawn of it
    /// is as large as `frame` all along.
    fn place_panel(&self, parent: WindowId, panel: WindowId, frame: Rect, pose: PanelPose);

    /// Has a dialog that is about to go take no input any more.
    fn retire_panel(&self, panel: WindowId);

    /// Keeps the keyboard from `window`, or a dialog of one, and the user from resizing or
    /// closing it, for as long as it is `blocked`. Where the user may still move it, pointer
    /// events on its content go on coming.
    fn set_blocked(&self, window: WindowId, blocked: bool);

    /// Moves the keyboard to `window`, or a dialog of one, from another of the same window.
    fn set_key(&self, window: WindowId);

    /// Puts a dialog over the others of its window, leaving the keyboard where it is.
    fn raise_panel(&self, panel: WindowId);

    /// The height of the title bar of a dialog, and its buttons.
    fn dialog_title_bar(&self) -> (f32, Controls);

    /// The part of the screen under `window` that windows may use, in its coordinates.
    fn screen_area(&self, window: WindowId) -> Option<Rect>;

    /// Whether what is drawn goes anywhere; without a screen, nothing needs drawing.
    fn has_screen(&self) -> bool;

    /// How long it takes until what is drawn now of `window` is on the screen, as far as the
    /// system tells.
    fn until_shown(&self, _window: WindowId) -> Duration {
        Duration::ZERO
    }

    /// Draws the content of `window`. Returns false when it cannot take a picture now; try
    /// again at the next frame.
    fn draw(&self, window: WindowId, device: &Device, frame: Frame) -> Result<bool>;

    /// Draws what the system would have over the content of `window`, in points, with `ink` for
    /// the color of text in the title bar. [`WindowEvent::Redraw`] tells when that changes.
    fn draw_over(&self, _window: WindowId, _device: &Device, _canvas: &mut Canvas, _ink: Color) {}

    /// Lets the system's text input interpret `key`, which just went down in `window`, once the
    /// handler returns.
    fn interpret_key(&self, window: WindowId, key: &KeyEvent);

    /// Tells text input what the field with the focus in `window` holds, or that none has it.
    fn set_text_state(&self, window: WindowId, state: Option<TextState>);

    /// Gives the mouse pointer a shape over the content of `window`, from now on.
    fn set_cursor(&self, window: WindowId, cursor: Cursor);

    /// Shows the on-screen keyboard, where there is one, for the field with the focus in
    /// `window`, which a finger pointed at. What it hides counts to the safe area.
    fn show_keyboard(&self, window: WindowId);

    /// Has [`WindowEvent::Gesture`] tell what the finger going down in `window` turns out to do.
    /// Returns false when the app has to find out by itself.
    fn follow_finger(&self, window: WindowId, hold: Hold) -> bool;

    /// Ends [`Gesture::Glide`], as what glided cannot go on.
    fn stop_gliding(&self);

    /// Whether `window` has the keyboard.
    fn is_key(&self, window: WindowId) -> bool;

    fn close_window(&self, window: WindowId);

    /// Brings `window`, or a dialog with its window, to the front with the keyboard, and the app
    /// with it.
    fn activate_window(&self, window: WindowId);

    /// Has the user pick files with the system's dialog for that, over `window` or a dialog of
    /// one, which takes no input until then. [`Event::Picked`] tells what they picked. While
    /// something else drives the app, nothing shows.
    fn open_picker(&self, picker: PickerId, over: WindowId, options: &PickerOptions);

    /// Brings `picker` to the front with the keyboard.
    fn activate_picker(&self, picker: PickerId);

    /// Takes `picker` away. If [`Event::Picked`] still comes of it, it means nothing.
    fn close_picker(&self, picker: PickerId);

    /// Moves the window with the pointer, for a button that just went down on it.
    fn drag_window(&self, window: WindowId);

    /// Does what a double click on a title bar does on this system.
    fn title_bar_double_click(&self, window: WindowId);

    /// The languages the user has the system in, the most preferred first, as BCP 47 has them.
    fn languages(&self) -> Vec<String>;

    /// What the user calls the app.
    fn app_name(&self) -> String;

    /// What [`perform`](Self::perform) can do.
    fn performs(&self, action: SystemAction) -> bool;

    /// Does `action` once the handler returns, to `window` or the app.
    fn perform(&self, window: WindowId, action: SystemAction);

    /// Shows `menus` outside of windows while `window` has the keyboard, where the system has a
    /// place for them.
    fn set_menu_bar(&self, window: WindowId, menus: &[MenuEntry]);

    fn clipboard(&self) -> Rc<dyn Board>;

    /// Puts `outgoing` in the clipboard, in place of what is there.
    fn write_clipboard(&self, outgoing: Outgoing);

    /// Has the system go on with a drag of the mouse that `window` began. No event of the mouse
    /// comes from then on until [`WindowEvent::DragEnded`].
    fn lend(&self, window: WindowId, lending: Lending);

    /// Ends the app once the handler returns.
    fn quit(&self);
}
