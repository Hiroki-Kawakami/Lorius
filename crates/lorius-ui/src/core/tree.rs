/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

//! The nodes and components a window keeps between views. A new view is matched against them,
//! and only what differs is laid out or painted again.

use std::any::{Any, TypeId};
use std::cell::{OnceCell, RefCell};
use std::collections::HashMap;
use std::ops::Range;
use std::rc::Rc;
use std::time::Duration;

use lorius_gfx::{Color, Point, Rect};

use crate::behavior::field::Field;
use crate::behavior::text_select::TextSelection;
use crate::core::animation::Moving;
use crate::core::app::Token;
use crate::core::arrange::Arrange;
use crate::core::carry::{Carried, Lent};
use crate::core::collection::CollectionNode;
use crate::core::component::{AnyComponent, EventCx, InitCx, ViewCx, WindowInfo};
use crate::core::dialogs::{Back, Bound, OpenDialog};
use crate::core::element::{
    BuiltKind, CloseHandler, Common, DrawFn, Element, Interaction, Kind, Placed, Spec,
};
use crate::core::events::CloseRequest;
use crate::core::flyout::Shown;
use crate::core::focus::{Focusable, NodeHandle, Requests, detach};
use crate::core::geometry::{Insets, RectExt};
use crate::core::grid::Tracks;
use crate::core::keymap::Keymap;
use crate::core::language::language;
use crate::core::layout::Measured;
use crate::core::menus::BarUse;
use crate::core::moving::Leaving;
use crate::core::pickers::OpenPicker;
use crate::core::popover::{Anchor, Form, PopoverNode};
use crate::core::redraw::Redraw;
use crate::core::scroll::{ScrollState, Way};
use crate::core::scrollbar::Bars;
use crate::core::scrolling::Scrolling;
use crate::core::sized::{Side, SizedNode};
use crate::core::state::{ComponentId, Dirty, State, Subscriber, Uses, state};
use crate::core::style::{Condition, Direction, Icon, Layout, Look, TextStyle, Visual};
use crate::core::transform::{Mapping, TransformedNode};
use crate::files::work::FileWork;
use crate::image::store::{Changes, Entry, Images, Progress, Showing};
use crate::image::{Image, Placing, Surroundings};
use crate::platform::{Appearance, Board, Controls, Metrics, PickerId, SystemAction};
use crate::surface::SurfaceNode;
use crate::text::content::{self, Ink, SharedText};
use crate::text::lines::Lines;

pub(crate) enum NodeKind {
    Empty,
    Flex {
        direction: Direction,
        wraps: bool,
        title_bar: bool,
    },
    Text(TextNode),
    Icon(Icon),
    Image(ImageNode),
    Canvas(DrawFn),
    Surface(SurfaceNode),
    Arranged(Rc<dyn Arrange>, Option<Rc<Tracks>>),
    /// Holds the root of the component's view as its only child, and lays out as that child.
    Component(ComponentId),
    Popover(PopoverNode),
    /// Holds its content as its only child, moved by the scroll offset.
    Scroll(Way),
    /// Holds its content as its only child, whose frame is where that would be if it were neither
    /// scaled nor turned.
    Transformed(TransformedNode),
    Sized(SizedNode),
    Collection(Box<CollectionNode>),
    Field(Box<Field>),
}

pub(crate) struct ImageNode {
    /// As the view gave it.
    image: Image,
    picked: Picked,
    /// What shows until the one picked is read.
    before: Option<Picked>,
    pub(crate) placing: Placing,
}

/// An image without variants.
#[derive(Clone)]
pub(crate) struct Picked {
    pub(crate) image: Image,
    pub(crate) entry: Rc<Entry>,
}

impl ImageNode {
    pub(crate) fn shown(&self) -> &Picked {
        self.before.as_ref().unwrap_or(&self.picked)
    }

    /// Has `picked` show once it is read, and what shows now until then.
    fn pick(&mut self, picked: Picked) {
        if picked.image != self.picked.image {
            let before = self.shown().clone();
            self.picked = picked;
            self.before = before.entry.size().map(|_| before);
            self.settle();
        }
    }

    fn settle(&mut self) {
        let is_read = self.picked.entry.progress().get() != Progress::Loading;
        self.before.take_if(|_| is_read);
    }
}

pub(crate) struct TextNode {
    pub(crate) text: SharedText,
    /// Parts have no colors of their own.
    pub(crate) plain: bool,
    pub(crate) max_lines: Option<usize>,
    pub(crate) trim: bool,
    /// Has a line under it while access keys show.
    pub(crate) access_key: Option<Range<usize>>,
    /// Laid out in lines for the widths asked for since the text last changed.
    pub(crate) laid: Vec<(Option<f32>, Rc<Lines>)>,
    /// For the width it is placed in.
    pub(crate) lines: Option<Rc<Lines>>,
}

impl TextNode {
    /// To draw it with, where text has `color`.
    pub(crate) fn ink(&self, color: Color) -> Ink<'_> {
        Ink {
            plain: self.plain,
            ..Ink::of(&*self.text, color)
        }
    }
}

/// Names a node for longer than its index does, which another node may get.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Place {
    node: usize,
    born: u64,
}

pub(crate) struct Node {
    /// Tells it apart from others that had its index.
    born: u64,
    pub(crate) kind: NodeKind,
    /// As of its [`Spec`].
    widget: Option<TypeId>,
    pub(crate) key: Option<u64>,
    pub(crate) parent: Option<usize>,
    pub(crate) children: Vec<usize>,
    /// Popovers placed with the node.
    pub(crate) attached: Vec<usize>,
    pub(crate) shown: Option<Shown>,
    /// Those its states show, and on a component's own node those a handler opened.
    pub(crate) dialogs: Vec<OpenDialog>,
    /// Set where the node is a whole item of a collection that takes presses on it: whether that
    /// is selected.
    pub(crate) item: Option<bool>,
    /// Whose view the node is of; `None` for a component's own node.
    pub(crate) owner: Option<ComponentId>,
    pub(crate) placed: Option<Placed>,
    pub(crate) layout: Layout,
    pub(crate) look: Look,
    pub(crate) text_style: TextStyle,
    pub(crate) on: Interaction,
    /// What its recognizer keeps.
    pub(crate) seat: Option<Box<dyn Any>>,
    /// From the view, the pointer and the focus.
    pub(crate) condition: Condition,
    pub(crate) role: Option<Rc<str>>,
    pub(crate) label: Option<Rc<str>>,
    pub(crate) value: Option<Rc<str>>,
    pub(crate) tracked: Vec<NodeHandle>,
    pub(crate) scroll: ScrollState,
    /// In the window, or as if what transforms it did not, set by layout.
    pub(crate) frame: Rect,
    /// With the safe area, set by layout.
    pub(crate) padding: Insets,
    pub(crate) measured: Measured,
    /// Layout found no place for it, so that it does not show for now.
    pub(crate) left_out: bool,
    /// For what has its content go across with a collection whose items stay: how far in from the
    /// left of the collection that content shows, set by layout.
    pub(crate) goes_across: Option<f32>,
    /// How much of a header, at its right, is above the bar beside the items and stays empty, set
    /// by layout.
    pub(crate) over_bar: f32,
    /// Among its siblings.
    pub(crate) place: usize,
    /// The sibling it lies over and has the conditions of.
    pub(crate) marks: Option<usize>,
    /// How much of it there was before it was made; `None` once it has shown.
    pub(crate) new_from: Option<f32>,
    pub(crate) moving: Option<Box<Moving>>,
    /// The images it was last drawn with, which stay for as long as it may show them.
    pub(crate) images: RefCell<Vec<Showing>>,
    /// Pictures of nodes that were in it.
    pub(crate) leaving: Vec<Leaving>,
    /// No view places it any more, and it is only a picture.
    pub(crate) gone: bool,
    /// The node that opened it, of a popover.
    pub(crate) opened_by: Option<usize>,
    pub(crate) redraw: Redraw,
}

impl Node {
    fn new(kind: NodeKind, key: Option<u64>, text_style: TextStyle) -> Self {
        Self {
            born: 0,
            kind,
            widget: None,
            key,
            place: 0,
            marks: None,
            new_from: Some(0.0),
            moving: None,
            images: RefCell::default(),
            leaving: Vec::new(),
            gone: false,
            opened_by: None,
            redraw: Redraw::NONE,
            parent: None,
            children: Vec::new(),
            attached: Vec::new(),
            shown: None,
            dialogs: Vec::new(),
            item: None,
            owner: None,
            placed: None,
            layout: Layout::default(),
            look: Look::default(),
            text_style,
            on: Interaction::default(),
            seat: None,
            condition: Condition::NONE,
            role: None,
            label: None,
            value: None,
            tracked: Vec::new(),
            scroll: ScrollState::default(),
            frame: Rect::default(),
            padding: Insets::ZERO,
            measured: Measured::default(),
            left_out: false,
            goes_across: None,
            over_bar: 0.0,
        }
    }

    pub(crate) fn scrolls(&self) -> bool {
        match &self.kind {
            NodeKind::Scroll(_) | NodeKind::Collection(_) => true,
            NodeKind::Field(field) => field.is_area(),
            _ => false,
        }
    }

    /// The lines of its text as of the last layout, and where they start, as its frame is.
    pub(crate) fn lines(&self) -> Option<(&Rc<Lines>, Point)> {
        let view = self.frame.inset(self.padding);
        match &self.kind {
            NodeKind::Text(text) => {
                let lines = text.lines.as_ref()?;
                let above = if text.trim {
                    lines.above_capitals()
                } else {
                    0.0
                };
                let origin = Point {
                    x: view.x,
                    y: view.y - above,
                };
                Some((lines, origin))
            }
            NodeKind::Field(field) => {
                let lines = field.lines.as_ref()?;
                let origin = if field.is_area() {
                    Point {
                        x: view.x - self.scroll.offset.x,
                        y: view.y - self.scroll.offset.y,
                    }
                } else {
                    Point {
                        x: view.x - field.scroll,
                        y: view.y + (view.height - lines.height) / 2.0,
                    }
                };
                Some((lines, origin))
            }
            _ => None,
        }
    }

    pub(crate) fn is_disabled(&self) -> bool {
        self.condition.contains(Condition::DISABLED)
    }

    /// Whether the view said so, of the element or of the item it is.
    pub(crate) fn is_selected_by_view(&self) -> bool {
        self.on.condition.contains(Condition::SELECTED) || self.item == Some(true)
    }

    /// The conditions its look follows, `source` being those of the nearest state source.
    pub(crate) fn look_condition(&self, source: Condition) -> Condition {
        let inactive = self.item == Some(true) && !source.contains(Condition::FOCUS_WITHIN);
        (self.condition | (source & self.on.inherit)).with(Condition::INACTIVE, inactive)
    }

    pub(crate) fn is_like(&self, other: &Self) -> bool {
        self.widget == other.widget && same_kind(&self.kind, &other.kind)
    }

    /// The box and radius outside which what is inside the node, while its box is `frame`, does
    /// not show.
    pub(crate) fn clip_shape(
        &self,
        visual: &Visual,
        frame: Rect,
    ) -> Option<(Rect, lorius_gfx::Corners)> {
        let cuts = matches!(&self.kind, NodeKind::Transformed(node) if node.goes_beyond());
        let clips = visual.clip.unwrap_or(false) || self.scrolls() || cuts;
        clips.then(|| {
            // What is clipped would cover the border.
            let (rect, radius) = visual.inside_border(frame);
            if cuts {
                (rect.intersection(frame.inset(self.padding)), radius)
            } else {
                (rect, radius)
            }
        })
    }

    fn clips_out(&self, point: Point) -> bool {
        self.clip_shape(&self.look.at(self.condition), self.frame)
            .is_some_and(|(rect, radius)| {
                let radius = radius
                    .top_left
                    .min(radius.top_right)
                    .min(radius.bottom_right)
                    .min(radius.bottom_left);
                !rect.contains_rounded(point, radius)
            })
    }

    /// Whether it is there to be pressed, if only while it is not disabled.
    pub(crate) fn is_control(&self) -> bool {
        let gestures = self.on.gestures.as_ref();
        self.has_press_handler()
            || gestures.is_some_and(|gestures| gestures.wants().takes_presses())
    }

    fn has_press_handler(&self) -> bool {
        self.on.on_click.is_some()
            || self.on.on_down.is_some()
            || self.on.on_drag.is_some()
            || self.on.gives.is_some()
            || self.on.opens.is_some()
            || matches!(self.kind, NodeKind::Field(_))
    }

    /// Whether it takes presses now, by something else than a recognizer.
    pub(crate) fn takes_other_presses(&self) -> bool {
        (self.has_press_handler() || self.item.is_some()) && !self.is_disabled()
    }

    pub(crate) fn takes_presses(&self) -> bool {
        (self.is_control() || self.item.is_some()) && !self.is_disabled()
    }

    fn takes_pointer(&self) -> bool {
        // One that looks as what it is in leaves the pointer to that.
        let changes = self.look.has_conditions() && self.on.inherit == Condition::NONE;
        self.takes_presses() || (changes && !self.is_disabled())
    }
}

/// The least width and height, in points, a finger can aim at.
const TOUCH_TARGET: f32 = 40.0;

/// Where a finger reaches what is in `frame`, which shows `scale` times as large.
pub(crate) fn touch_area(frame: Rect, scale: f32) -> Rect {
    let least = TOUCH_TARGET / scale;
    let x = (least - frame.width).max(0.0) / 2.0;
    let y = (least - frame.height).max(0.0) / 2.0;
    frame.inset(Insets::xy(-x, -y))
}

struct Inbox {
    drain: Box<dyn FnMut()>,
    close: Option<Box<dyn FnOnce()>>,
}

impl Drop for Inbox {
    fn drop(&mut self) {
        if let Some(close) = self.close.take() {
            close();
        }
    }
}

struct Interval {
    period: Duration,
    next: Duration,
    run: Box<dyn FnMut()>,
}

/// What [`Common`] holds for a component's node, for the root of each of its views.
#[derive(Default, PartialEq)]
struct Given {
    layout: Layout,
    role: Option<Rc<str>>,
    label: Option<Rc<str>>,
    value: Option<Rc<str>>,
    tracked: Vec<NodeHandle>,
}

impl Given {
    fn common(&self) -> Common {
        Common {
            layout: self.layout.clone(),
            role: self.role.clone(),
            label: self.label.clone(),
            value: self.value.clone(),
            tracked: self.tracked.clone(),
            ..Common::default()
        }
    }
}

struct Provided {
    value: Rc<dyn Any>,
    by_view: bool,
    /// By the view before the one that runs.
    old: bool,
}

struct Slot {
    component: Rc<dyn AnyComponent>,
    /// `None` while `init` runs.
    state: Option<Rc<dyn Any>>,
    given: Given,
    node: usize,
    parent: Option<ComponentId>,
    depth: usize,
    text_style: TextStyle,
    /// Of the last view itself. The nodes it placed keep what was used to make them.
    uses: Option<Rc<Uses>>,
    provided: HashMap<TypeId, Provided>,
    inboxes: Vec<Inbox>,
    intervals: Vec<Interval>,
}

pub(crate) struct Tree {
    pub(crate) nodes: Vec<Option<Node>>,
    free: Vec<usize>,
    next_born: u64,
    pub(crate) root: Option<usize>,
    pub(crate) layout_dirty: bool,
    /// Any node may look different.
    pub(crate) paint_dirty: bool,
    /// Some nodes do: those that say so by their [`redraw`](Node::redraw).
    pub(crate) touched: bool,
    /// Those that say anything there.
    pub(crate) redrawn: Vec<usize>,
    components: HashMap<ComponentId, Slot>,
    next_component: ComponentId,
    /// What components provide otherwise than before, until those that found it know.
    provided_anew: Vec<(ComponentId, TypeId)>,
    pub(crate) next_popover: u64,
    pub(crate) dirty: Rc<Dirty>,
    pub(crate) requests: Rc<Requests>,
    pub(crate) window: WindowInfo,
    pub(crate) metrics: Metrics,
    pub(crate) dialog_title_bar: (f32, Controls),
    /// Title bars that gave way to the system, over what is where they are now.
    pub(crate) lowered: Vec<usize>,
    /// The nodes that show frames of others.
    pub(crate) surfaces: Vec<usize>,
    /// The title bar under the window buttons at the end.
    pub(crate) under_controls: Option<usize>,
    /// Where popovers may go, in the window. Without it, the window.
    pub(crate) screen: Option<Rect>,
    pub(crate) now: Duration,
    /// Counts layouts, for what nodes remember of one.
    pub(crate) layouts: u64,
    /// Whether any node was ever there whose content is made for its width alone.
    pub(crate) sizes_by_width: bool,
    /// As [`sizes_by_width`](Self::sizes_by_width), for the height.
    pub(crate) sizes_by_height: bool,
    /// Nodes made and taken away now neither appear nor disappear slowly.
    pub(crate) at_once: bool,
    pub(crate) focus: Option<usize>,
    /// The nodes in [`Condition::FOCUS_WITHIN`].
    pub(crate) focus_within: Vec<usize>,
    /// Whether the keyboard came last of the keyboard and the pointer, which decides whether a
    /// focus moved by code shows.
    pub(crate) keyboard_last: bool,
    /// A popover that appeared, to move the focus into.
    pub(crate) popover_opened: Option<usize>,
    /// The anchor of a popover that went away, to give the focus back to.
    pub(crate) focus_return: Option<NodeHandle>,
    /// Where the focus was as a context menu opened, to give it back.
    pub(crate) menu_return: Option<usize>,
    /// The same for each dialog.
    pub(crate) dialog_returns: HashMap<usize, Back>,
    /// Of a dialog that had the keyboard as it closed.
    pub(crate) dialog_left: Option<Back>,
    /// The dialog the focus was in last, unless that was the window itself. See
    /// [`key_dialog`](Self::key_dialog).
    pub(crate) keyed: Option<usize>,
    /// By dialog, and without one for the window itself, where in it the focus was last.
    pub(crate) kept_focus: HashMap<Option<usize>, usize>,
    pub(crate) token: Token,
    /// The node something is being made for to open.
    pub(crate) opening: Option<usize>,
    /// What was typed to find an item of a menu, and when the last of it was.
    pub(crate) typed: (String, Duration),
    /// A collection and the index of its item to focus once layout has built it.
    pub(crate) focus_item: Option<(usize, usize)>,
    /// What handlers asked for as the focus moved, to do once it has.
    pub(crate) asked: Vec<EventCx>,
    /// A node the scrollers around it move to show, such as one the focus moved to.
    pub(crate) reveal: Option<usize>,
    /// The caret moved in a field of many lines, for scrollers to show it.
    pub(crate) reveal_caret: bool,
    /// The field or text the pointer selects in, where that is, and when it came there or the
    /// text last scrolled under it.
    pub(crate) selecting: Option<(usize, Point, Duration)>,
    pub(crate) text_selection: Option<TextSelection>,
    /// Nodes that became selected, for the scroller around each to show.
    pub(crate) newly_selected: Vec<usize>,
    /// Those on their way to where the app asked for.
    pub(crate) scrolling: Vec<Scrolling>,
    /// Those with an `on_scroll` that may have to be told where they are.
    pub(crate) placed_scrollers: Vec<usize>,
    pub(crate) carried: Option<Carried>,
    /// What was picked up here and is with the system.
    pub(crate) lent: Option<Lent>,
    pub(crate) clipboard: Option<Rc<dyn Board>>,
    pub(crate) bars: Bars,
    /// When the caret last moved, which its blinking starts from.
    pub(crate) caret_since: Duration,
    /// Whether a finger came last of all that gives input.
    pub(crate) touch_last: bool,
    /// Whether anything goes on that has an end.
    pub(crate) moving: bool,
    /// Whether anything repeats keyframes where it shows.
    pub(crate) cycling: bool,
    /// Popovers that are gone but for their pictures.
    pub(crate) leaving: Vec<usize>,
    /// Looks are to be as they are at once.
    pub(crate) settling: bool,
    /// Nothing was animated yet.
    pub(crate) unshown: bool,
    pub(crate) keymap: Rc<Keymap>,
    pub(crate) app_name: Rc<str>,
    /// What a view titled the window, until the window has it.
    pub(crate) title: Option<String>,
    /// What the system does when asked.
    pub(crate) performs: Vec<SystemAction>,
    /// The menu bar in the window, and what holds the menus of the one outside.
    pub(crate) window_bar: Option<usize>,
    pub(crate) system_bar: Option<usize>,
    /// The menus outside the window may say something else.
    pub(crate) menus_dirty: bool,
    pub(crate) bar: Option<BarUse>,
    pub(crate) alt_held: bool,
    pub(crate) pickers: Vec<OpenPicker>,
    /// Those the system still has.
    pub(crate) closed_pickers: Vec<PickerId>,
    pub(crate) files: FileWork,
    pub(crate) images: Images,
    /// As of the last frame.
    images_seen: Changes,
    pub(crate) surroundings: State<Surroundings>,
}

impl Tree {
    pub(crate) fn new() -> Self {
        Self {
            nodes: Vec::new(),
            free: Vec::new(),
            next_born: 0,
            root: None,
            layout_dirty: true,
            paint_dirty: true,
            touched: false,
            redrawn: Vec::new(),
            components: HashMap::new(),
            next_component: 0,
            provided_anew: Vec::new(),
            next_popover: 0,
            dirty: Rc::default(),
            requests: Rc::default(),
            window: WindowInfo {
                size: state(Default::default()),
                scale: state(1.0),
                appearance: state(Default::default()),
                reduced_motion: state(false),
                safe_area: state(Default::default()),
                controls: state(Default::default()),
                has_system_menu_bar: state(false),
            },
            metrics: Metrics::default(),
            dialog_title_bar: Default::default(),
            lowered: Vec::new(),
            surfaces: Vec::new(),
            under_controls: None,
            screen: None,
            now: Duration::ZERO,
            layouts: 0,
            sizes_by_width: false,
            sizes_by_height: false,
            at_once: false,
            focus: None,
            focus_within: Vec::new(),
            keyboard_last: false,
            popover_opened: None,
            focus_return: None,
            menu_return: None,
            dialog_returns: HashMap::new(),
            dialog_left: None,
            keyed: None,
            kept_focus: HashMap::new(),
            token: Token::default(),
            opening: None,
            typed: Default::default(),
            focus_item: None,
            asked: Vec::new(),
            reveal: None,
            reveal_caret: false,
            selecting: None,
            text_selection: None,
            newly_selected: Vec::new(),
            scrolling: Vec::new(),
            placed_scrollers: Vec::new(),
            carried: None,
            lent: None,
            clipboard: None,
            bars: Bars::default(),
            caret_since: Duration::ZERO,
            touch_last: false,
            moving: false,
            cycling: false,
            leaving: Vec::new(),
            settling: false,
            unshown: true,
            keymap: Rc::default(),
            app_name: "".into(),
            title: None,
            performs: Vec::new(),
            window_bar: None,
            system_bar: None,
            menus_dirty: true,
            bar: None,
            alt_held: false,
            pickers: Vec::new(),
            closed_pickers: Vec::new(),
            files: FileWork::default(),
            images: Images::default(),
            images_seen: Changes::default(),
            surroundings: state(Surroundings {
                scale: 1.0,
                appearance: Appearance::default(),
                language: language(),
            }),
        }
    }

    pub(crate) fn node(&self, index: usize) -> &Node {
        self.nodes[index].as_ref().expect("live node")
    }

    pub(crate) fn node_mut(&mut self, index: usize) -> &mut Node {
        self.nodes[index].as_mut().expect("live node")
    }

    /// Whether a view places node `index`.
    pub(crate) fn is_live(&self, index: usize) -> bool {
        let node = self.nodes.get(index).and_then(Option::as_ref);
        node.is_some_and(|node| !node.gone)
    }

    pub(crate) fn place(&self, node: usize) -> Place {
        let born = self.node(node).born;
        Place { node, born }
    }

    /// The node `place` names, while a view places it.
    pub(crate) fn at(&self, place: Place) -> Option<usize> {
        let live = self.is_live(place.node) && self.node(place.node).born == place.born;
        live.then_some(place.node)
    }

    /// The node `place` names, also while it is only a picture.
    pub(crate) fn placed_at(&self, place: Place) -> Option<usize> {
        let node = self.nodes.get(place.node)?.as_ref()?;
        (node.born == place.born).then_some(place.node)
    }

    /// Shows `component` as the whole window.
    pub(crate) fn show(&mut self, component: Rc<dyn AnyComponent>, key: Option<u64>) {
        let spec = Spec {
            kind: Kind::Component(component),
            common: Common {
                key,
                ..Common::default()
            },
            look: Look::default(),
            interaction: Interaction::default(),
            widget: None,
            placed: None,
        };
        let root = self.reconcile_spec(spec, self.root, TextStyle::default(), None);
        self.root = Some(root);
        self.check_focus();
    }

    /// Has what changed about pictures show.
    pub(crate) fn see_images(&mut self) {
        let now = self.images.changes();
        let before = std::mem::replace(&mut self.images_seen, now);
        if before.sizes != now.sizes {
            self.layout_dirty = true;
            for node in self.nodes.iter_mut().flatten() {
                if let NodeKind::Image(image) = &mut node.kind {
                    image.settle();
                }
            }
        }
        if before != now {
            for index in 0..self.nodes.len() {
                let node = self.nodes[index].as_ref();
                if node.is_some_and(|node| !node.images.borrow().is_empty()) {
                    self.redraw(index, Redraw::CHANGED);
                }
            }
        }
        self.paint_dirty |= before.looks != now.looks;
    }

    fn picked(&self, image: &Image) -> Picked {
        let image = image.pick(self.surroundings.get());
        Picked {
            entry: self.images.entry(&image),
            image,
        }
    }

    /// Has images show the variants for `surroundings`.
    pub(crate) fn surround(&mut self, surroundings: Surroundings) {
        if self.surroundings.get() == surroundings {
            return;
        }
        self.surroundings.set(surroundings);
        for index in 0..self.nodes.len() {
            let Some(node) = &self.nodes[index] else {
                continue;
            };
            if let NodeKind::Image(image) = &node.kind
                && image.image.has_variants()
            {
                let picked = self.picked(&image.image);
                if let NodeKind::Image(image) = &mut self.node_mut(index).kind {
                    image.pick(picked);
                }
                self.layout_dirty = true;
            }
        }
        self.redraw_canvases();
        self.paint_dirty = true;
    }

    /// Has everything say what it does in the language the app is in now.
    pub(crate) fn translate(&mut self) {
        self.surround(Surroundings {
            language: language(),
            ..self.surroundings.get()
        });
        for &id in self.components.keys() {
            self.dirty.add(id);
        }
        let nodes = self.nodes.iter_mut().flatten();
        for placed in nodes.filter_map(|node| node.placed.as_mut()) {
            placed.stale = true;
        }
        self.menus_dirty = true;
    }

    pub(crate) fn drain_inboxes(&mut self) {
        for inbox in self.components.values_mut().flat_map(|s| &mut s.inboxes) {
            (inbox.drain)();
        }
    }

    /// Runs the intervals whose time has come.
    pub(crate) fn run_intervals(&mut self) {
        let now = self.now;
        for interval in self.components.values_mut().flat_map(|s| &mut s.intervals) {
            if now >= interval.next {
                interval.next = now + interval.period;
                (interval.run)();
            }
        }
    }

    /// Runs again the views of components whose read state changed, parents first, each at most
    /// once.
    pub(crate) fn rebuild_dirty(&mut self) {
        if self.dirty.is_empty() {
            return;
        }
        let mut ids = self.dirty.ids();
        ids.sort_by_key(|id| self.components.get(id).map(|slot| slot.depth));
        for id in ids {
            if !self.components.contains_key(&id) {
                self.dirty.remove(id);
            } else if self.dirty.contains(id) {
                self.rebuild(id, true);
            }
        }
        self.check_focus();
    }

    /// What component `id` finds, and the component that provides it.
    pub(crate) fn find<T: 'static>(&self, id: ComponentId) -> Option<(ComponentId, Rc<T>)> {
        let mut current = Some(id);
        while let Some(at) = current {
            let slot = self.components.get(&at)?;
            let provided = slot.provided.get(&TypeId::of::<T>());
            if let Some(provided) = provided.filter(|provided| !provided.old) {
                let value = Rc::clone(&provided.value).downcast().ok()?;
                return Some((at, value));
            }
            current = slot.parent;
        }
        None
    }

    pub(crate) fn provide<T: PartialEq + 'static>(&mut self, id: ComponentId, value: T) {
        if let Some(slot) = self.components.get_mut(&id) {
            let before = slot.provided.get(&TypeId::of::<T>());
            let before = before.and_then(|p| Rc::clone(&p.value).downcast::<T>().ok());
            let differs = before.as_ref().is_some_and(|before| **before != value);
            if differs || before.is_none() {
                self.provided_anew.push((id, TypeId::of::<T>()));
            }
            // What finds an equal one may tell by the `Rc` that nothing changed.
            let kept = before.filter(|_| !differs);
            let provided = Provided {
                value: kept.unwrap_or_else(|| Rc::new(value)),
                by_view: slot.state.is_some(),
                old: false,
            };
            slot.provided.insert(TypeId::of::<T>(), provided);
            if differs {
                self.settle_looks();
            }
        }
    }

    /// Has what found something that is provided anew be made again: marks the nodes, and returns
    /// the components whose views are to run, parents first.
    fn tell_finders(&mut self) -> Vec<ComponentId> {
        let mut anew = std::mem::take(&mut self.provided_anew);
        // Nothing is below a component that just appears.
        anew.retain(|(id, _)| {
            let slot = self.components.get(id);
            slot.is_some_and(|slot| !self.node(slot.node).children.is_empty())
        });
        if anew.is_empty() {
            return Vec::new();
        }
        let is_told = |uses: &Uses, id: ComponentId, but: Option<ComponentId>| {
            uses.found_any(|kind, from| {
                let mut told = anew.iter().filter(|(_, anew)| *anew == kind);
                told.any(|&(by, _)| but != Some(by) && self.finds_from(id, by, from))
            })
        };
        let slots = self.components.iter();
        // What a view provides itself is no reason to run it again.
        let views = slots.filter(|&(&id, slot)| {
            let uses = slot.uses.as_deref();
            uses.is_some_and(|uses| is_told(uses, id, Some(id)))
        });
        let mut told: Vec<_> = views.map(|(&id, _)| id).collect();
        let mut stale = Vec::new();
        for (index, node) in self.nodes.iter().enumerate() {
            let placed = node.as_ref().and_then(|node| node.placed.as_ref());
            if let Some(placed) = placed
                && let Some(uses) = placed.uses.get()
                && is_told(uses, placed.owner, None)
            {
                stale.push(index);
                // The view that provides it just ran, and is yet to be matched.
                if !anew.iter().any(|&(by, _)| by == placed.owner) {
                    told.push(placed.owner);
                }
            }
        }
        for index in stale {
            self.mark_stale(index);
        }
        told.sort_unstable();
        told.dedup();
        told.sort_by_key(|id| self.components[id].depth);
        for &id in &told {
            self.dirty.add(id);
        }
        told
    }

    /// Whether what `by` provides comes before what component `id` found at `from`, or is that.
    fn finds_from(&self, id: ComponentId, by: ComponentId, from: Option<ComponentId>) -> bool {
        let mut current = Some(id);
        while let Some(at) = current {
            if at == by {
                return true;
            }
            if Some(at) == from {
                return false;
            }
            current = self.components.get(&at).and_then(|slot| slot.parent);
        }
        false
    }

    /// Has node `index` be made again when the view it is of places it, and so what it is in.
    fn mark_stale(&mut self, index: usize) {
        let mut current = Some(index);
        while let Some(index) = current
            && let Some(node) = self.nodes[index].as_mut()
            && let Some(placed) = &mut node.placed
        {
            placed.stale = true;
            current = node.parent.filter(|&parent| {
                let owner = self.components.get(&placed.owner);
                owner.is_some_and(|owner| owner.node != parent)
            });
        }
    }

    /// Whether node `index` is what placing `element` there would make of it.
    fn is_unchanged(
        &self,
        index: usize,
        element: &Element,
        inherited: TextStyle,
        owner: ComponentId,
    ) -> bool {
        // Placing an element that is held elsewhere leaves a weak reference.
        if Rc::weak_count(element) == 0 {
            return false;
        }
        self.node(index).placed.as_ref().is_some_and(|placed| {
            let before = placed.element.as_ref();
            before.is_some_and(|before| std::ptr::addr_eq(before.as_ptr(), Rc::as_ptr(element)))
                && !placed.stale
                && placed.inherited == inherited
                && placed.owner == owner
        })
    }

    /// To keep more of what is used for node `index` with.
    pub(crate) fn uses_of(&mut self, index: usize) -> OnceCell<Rc<Uses>> {
        let placed = self.node_mut(index).placed.as_mut();
        placed.map_or_else(OnceCell::new, |placed| {
            let uses = placed.uses.get_or_init(Rc::default);
            uses.node.set(Some(index));
            OnceCell::from(Rc::clone(uses))
        })
    }

    fn put(&mut self, index: usize, placed: Option<Placed>) {
        if let Some(uses) = placed.as_ref().and_then(|placed| placed.uses.get()) {
            uses.node.set(Some(index));
        }
        self.node_mut(index).placed = placed;
    }

    pub(crate) fn add_interval(
        &mut self,
        id: ComponentId,
        period: Duration,
        run: Box<dyn FnMut()>,
    ) {
        let next = self.now + period;
        if let Some(slot) = self.components.get_mut(&id) {
            slot.intervals.push(Interval { period, next, run });
        }
    }

    pub(crate) fn add_inbox(
        &mut self,
        id: ComponentId,
        drain: Box<dyn FnMut()>,
        close: Box<dyn FnOnce()>,
    ) {
        if let Some(slot) = self.components.get_mut(&id) {
            slot.inboxes.push(Inbox {
                drain,
                close: Some(close),
            });
        }
    }

    fn insert(&mut self, mut node: Node) -> usize {
        if self.at_once {
            node.new_from = None;
        }
        node.born = self.next_born;
        self.next_born += 1;
        let is_surface = matches!(node.kind, NodeKind::Surface(_));
        let index = match self.free.pop() {
            Some(index) => {
                self.nodes[index] = Some(node);
                index
            }
            None => {
                self.nodes.push(Some(node));
                self.nodes.len() - 1
            }
        };
        if is_surface {
            self.surfaces.push(index);
        }
        index
    }

    pub(crate) fn free_node(&mut self, index: usize) -> Node {
        self.free.push(index);
        self.surfaces.retain(|&surface| surface != index);
        self.nodes[index].take().expect("live node")
    }

    /// Takes away node `index` with all that is in it, at once.
    pub(crate) fn remove(&mut self, index: usize) {
        self.let_go(index);
        self.discard(index);
    }

    /// Ends all of node `index` and what is in it but the picture. Popovers in there go by
    /// themselves.
    pub(crate) fn let_go(&mut self, index: usize) {
        let node = self.node_mut(index);
        if std::mem::replace(&mut node.gone, true) {
            return;
        }
        let on = std::mem::take(&mut node.on);
        node.on.state_source = on.state_source;
        node.on.inherit = on.inherit;
        node.placed = None;
        let tracked = std::mem::take(&mut node.tracked);
        let children = std::mem::take(&mut node.children);
        let attached = std::mem::take(&mut node.attached);
        let shown = node.shown.take().map(|shown| shown.popover);
        let dialogs = std::mem::take(&mut node.dialogs);
        let component = match node.kind {
            NodeKind::Component(id) => Some(id),
            _ => None,
        };
        let anchor = match &node.kind {
            NodeKind::Popover(PopoverNode {
                form:
                    Form::Popover {
                        anchor: Anchor::Node(anchor),
                        ..
                    },
                ..
            }) => Some(anchor.clone()),
            _ => None,
        };
        self.layout_dirty = true;
        if self.focus == Some(index) {
            self.focus = None;
            self.mark_focus_path();
        }
        self.text_selection.take_if(|s| s.involves(index));
        self.reveal.take_if(|shown| *shown == index);
        self.newly_selected.retain(|&selected| selected != index);
        self.drop_from(index);
        self.menu_return.take_if(|back| *back == index);
        self.window_bar.take_if(|bar| *bar == index);
        self.lowered.retain(|&bar| bar != index);
        self.under_controls.take_if(|bar| *bar == index);
        self.menus_dirty |= self.system_bar.take_if(|bar| *bar == index).is_some();
        if let Some(bar) = &mut self.bar {
            bar.back.take_if(|back| *back == index);
        }
        self.keyed.take_if(|dialog| *dialog == index);
        self.kept_focus
            .retain(|&dialog, focus| dialog != Some(index) && *focus != index);
        self.dialog_returns
            .retain(|&dialog, back| dialog != index && back.stays_without(index));
        self.dialog_left.take_if(|back| !back.stays_without(index));
        for handle in &tracked {
            detach(handle, index);
        }
        if let Some(id) = component {
            self.components.remove(&id);
            self.dirty.remove(id);
        }
        self.popover_opened.take_if(|opened| *opened == index);
        self.focus_return = anchor.or(self.focus_return.take());

        let (mut apart, children): (Vec<_>, Vec<_>) = children
            .into_iter()
            .partition(|&child| self.is_popover(child));
        for &child in &children {
            self.let_go(child);
        }
        self.node_mut(index).children = children;
        apart.extend(attached);
        apart.extend(shown);
        apart.extend(dialogs.into_iter().map(|dialog| dialog.popover));
        for popover in apart {
            self.take_away(popover);
        }
    }

    /// Has widgets made of others say what they are made of, down to a node. `uses` has what was
    /// used to come to `element`.
    fn expand(
        &mut self,
        mut element: Element,
        inherited: TextStyle,
        owner: ComponentId,
        uses: OnceCell<Rc<Uses>>,
    ) -> Spec {
        let placed = (Rc::strong_count(&element) > 1).then(|| Rc::downgrade(&element));
        let widget = element.widget_type();
        let mut common = Common::default();
        loop {
            common = common.over(element.common().clone());
            let mut cx = ViewCx {
                tree: self,
                id: owner,
                uses: &uses,
            };
            match element.build(&mut cx).0 {
                BuiltKind::Element(inner) => element = inner,
                BuiltKind::Node(mut spec) => {
                    spec.common = common;
                    spec.widget = Some(widget);
                    spec.placed = Some(Placed {
                        element: placed,
                        inherited,
                        owner,
                        uses,
                        stale: false,
                    });
                    return *spec;
                }
            }
        }
    }

    /// Makes node `existing` what `element` says, or replaces it. Returns the node. `uses` has
    /// what was used to come to `element`.
    pub(crate) fn reconcile(
        &mut self,
        element: Element,
        existing: Option<usize>,
        inherited: TextStyle,
        owner: ComponentId,
        uses: OnceCell<Rc<Uses>>,
    ) -> usize {
        if let Some(existing) = existing
            && uses.get().is_none()
            && self.is_unchanged(existing, &element, inherited, owner)
        {
            return existing;
        }
        let spec = self.expand(element, inherited, owner, uses);
        self.reconcile_spec(spec, existing, inherited, Some(owner))
    }

    pub(crate) fn reconcile_spec(
        &mut self,
        spec: Spec,
        existing: Option<usize>,
        inherited: TextStyle,
        owner: Option<ComponentId>,
    ) -> usize {
        let Spec {
            kind,
            common,
            look,
            interaction,
            widget,
            placed,
        } = spec;
        let existing = existing.and_then(|index| {
            if self.node(index).widget != widget {
                self.take_away(index);
                return None;
            }
            Some(index)
        });
        if let Kind::Component(component) = kind {
            let index =
                self.reconcile_component(component, common, placed, existing, inherited, owner);
            self.node_mut(index).widget = widget;
            return index;
        }
        let owner = owner.expect("only the root component has no owner");
        let text_style = look.text_style().unwrap_or(inherited);
        let mut marked = None;
        let (kind, child_elements) = match kind {
            Kind::Empty => (NodeKind::Empty, Vec::new()),
            Kind::Flex {
                direction,
                wraps,
                title_bar,
                mut children,
                mark,
            } => {
                if let Some((at, mark)) = mark.filter(|(at, _)| *at < children.len()) {
                    marked = Some(at);
                    children.push(mark);
                }
                let kind = NodeKind::Flex {
                    direction,
                    wraps,
                    title_bar,
                };
                (kind, children)
            }
            Kind::Text {
                text,
                plain,
                max_lines,
                trim,
                access_key,
            } => {
                let node = TextNode {
                    text,
                    plain,
                    max_lines,
                    trim,
                    access_key,
                    laid: Vec::new(),
                    lines: None,
                };
                (NodeKind::Text(node), Vec::new())
            }
            Kind::Icon(icon) => (NodeKind::Icon(icon), Vec::new()),
            Kind::Image(image, placing) => {
                let node = ImageNode {
                    picked: self.picked(&image),
                    image,
                    before: None,
                    placing,
                };
                (NodeKind::Image(node), Vec::new())
            }
            Kind::Canvas(draw) => (NodeKind::Canvas(draw), Vec::new()),
            Kind::Surface(source, placing) => {
                let node = SurfaceNode::new(source, placing);
                (NodeKind::Surface(node), Vec::new())
            }
            Kind::Arranged {
                arrange,
                tracks,
                children,
            } => (NodeKind::Arranged(arrange, tracks), children),
            Kind::Popover(spec) => {
                self.next_popover += 1;
                let node = PopoverNode {
                    serial: self.next_popover,
                    order: self.next_popover,
                    form: spec.form,
                    on_dismiss: spec.on_dismiss,
                    placed: false,
                    moved: Point::default(),
                };
                (NodeKind::Popover(node), vec![spec.content])
            }
            Kind::Scroll { way, content } => (NodeKind::Scroll(way), vec![content]),
            Kind::Transformed {
                transform,
                fitting,
                content,
            } => {
                let node = TransformedNode::new(transform, fitting);
                (NodeKind::Transformed(node), vec![content])
            }
            Kind::Sized(spec) => {
                let node = SizedNode::new(spec, owner);
                self.sizes_by_width |= node.side == Side::Width;
                self.sizes_by_height |= node.side == Side::Height;
                (NodeKind::Sized(node), Vec::new())
            }
            Kind::Collection(mut spec) => {
                let header = spec.header.take();
                let node = CollectionNode::new(spec, owner);
                let node = NodeKind::Collection(Box::new(node));
                (node, header.into_iter().collect())
            }
            Kind::Field(mut spec) => {
                let sides = spec.take_sides();
                (NodeKind::Field(Box::new(Field::new(spec))), sides)
            }
            Kind::Component(_) => unreachable!("handled above"),
        };

        let kept = existing.filter(|&index| {
            let node = self.node(index);
            node.key == common.key && same_kind(&node.kind, &kind)
        });
        let is_collection = matches!(kind, NodeKind::Collection(_));
        let is_sized = matches!(kind, NodeKind::Sized(_));
        let index = match kept {
            Some(index) => {
                let node = self.node_mut(index);
                let restyled = std::mem::replace(&mut node.text_style, text_style) != text_style;
                // Laying out paints too.
                let repaint = match (&node.kind, &kind) {
                    (NodeKind::Icon(old), NodeKind::Icon(new)) => old != new,
                    (NodeKind::Image(old), NodeKind::Image(new)) => old.placing != new.placing,
                    (NodeKind::Surface(old), NodeKind::Surface(new)) => old.differs(new),
                    (NodeKind::Text(old), NodeKind::Text(new)) => {
                        old.plain != new.plain || !content::same(&old.text, &new.text)
                    }
                    (NodeKind::Field(old), NodeKind::Field(new)) => {
                        !content::same(&old.placeholder, &new.placeholder)
                    }
                    _ => false,
                };
                // It may draw anything new.
                let redraws = matches!(kind, NodeKind::Canvas(_));
                let reworded = match (&node.kind, &kind) {
                    (NodeKind::Text(old), NodeKind::Text(new)) => {
                        old.text.as_str() != new.text.as_str()
                    }
                    _ => false,
                };
                let relayout = update_kind(&mut node.kind, kind, restyled);
                self.text_selection
                    .take_if(|s| reworded && s.involves(index));
                self.layout_dirty |= relayout || restyled;
                self.paint_dirty |= repaint;
                if redraws {
                    self.redraw(index, Redraw::RENEWED);
                }
                index
            }
            None => {
                if let Some(old) = existing {
                    self.take_away(old);
                }
                let is_popover = matches!(kind, NodeKind::Popover(_));
                let index = self.insert(Node::new(kind, common.key, text_style));
                self.layout_dirty = true;
                if is_popover {
                    self.popover_opened = Some(index);
                }
                index
            }
        };
        self.node_mut(index).widget = widget;
        self.put(index, placed);
        let (attached, bound) = self.dress(index, common, look, interaction);
        self.reconcile_attached(index, attached, text_style, owner);
        self.reconcile_bound(index, bound, owner);
        if is_collection {
            let header = child_elements.into_iter().next();
            self.reconcile_header(index, header, text_style, owner);
        } else if !is_sized {
            self.reconcile_children(index, child_elements, text_style, owner);
            self.set_mark(index, marked);
        }
        self.node_mut(index).owner = Some(owner);
        self.refresh_flyout(index);
        index
    }

    /// Has the last child of node `index` lie over child `at`.
    fn set_mark(&mut self, index: usize, at: Option<usize>) {
        let children = &self.node(index).children;
        if let (Some(at), Some(&mark)) = (at, children.last()) {
            let marks = Some(children[at]);
            let before = std::mem::replace(&mut self.node_mut(mark).marks, marks);
            self.layout_dirty |= before != marks;
        }
    }

    /// Gives node `index` what a view set. Returns what the view attached to it.
    fn dress(
        &mut self,
        index: usize,
        common: Common,
        look: Look,
        mut on: Interaction,
    ) -> (Vec<Element>, Vec<Bound>) {
        if on.window_menu_bar {
            self.window_bar = Some(index);
        } else if on.menus.is_some() && matches!(self.node(index).kind, NodeKind::Empty) {
            self.system_bar = Some(index);
            self.menus_dirty = true;
        }
        let node = self.node_mut(index);
        let context = match &node.kind {
            NodeKind::Popover(PopoverNode {
                form: Form::Dialog { .. },
                ..
            }) => Some("Popover Dialog"),
            NodeKind::Popover(_) => Some("Popover"),
            NodeKind::Collection(_) => Some("Collection"),
            NodeKind::Field(field) if field.is_area() => Some("TextInput TextArea"),
            NodeKind::Field(_) => Some("TextInput"),
            _ => None,
        };
        if let Some(context) = context {
            on.key_context = Some(context.into());
        }
        if let NodeKind::Field(_) = node.kind {
            on.focusable = Focusable::TabAndClick;
        }
        let relayout = node.layout != common.layout;
        let mut repaint = node.look != look
            || node.on.state_source != on.state_source
            || node.on.inherit != on.inherit
            || node.on.cursor != on.cursor;
        node.layout = common.layout;
        node.look = look;
        node.on = on;
        if node.on.gestures.is_none() {
            node.seat = None;
        }
        let disabled = node.on.condition.contains(Condition::DISABLED);
        let mut condition = node
            .condition
            .with(Condition::SELECTED, node.is_selected_by_view())
            .with(Condition::DISABLED, disabled);
        if disabled {
            let pointed = Condition::HOVER_WITHIN | Condition::HOVERED | Condition::PRESSED;
            condition = condition.with(pointed, false);
        }
        let before = std::mem::replace(&mut node.condition, condition);
        repaint |= before != condition;
        let is_new = |c| condition.contains(c) && !before.contains(c);
        let shows = node.on.shows_selected && is_new(Condition::SELECTED);
        node.role = common.role;
        node.label = common.label;
        node.value = common.value;
        if shows {
            self.newly_selected.push(index);
        }
        self.layout_dirty |= relayout || shows;
        self.paint_dirty |= repaint;
        self.track(index, common.tracked);
        (common.attached, common.bound)
    }

    fn reconcile_attached(
        &mut self,
        index: usize,
        elements: Vec<Element>,
        text_style: TextStyle,
        owner: ComponentId,
    ) {
        let mut previous = std::mem::take(&mut self.node_mut(index).attached).into_iter();
        let mut attached = Vec::with_capacity(elements.len());
        for element in elements {
            let uses = OnceCell::new();
            let node = self.reconcile(element, previous.next(), text_style, owner, uses);
            self.node_mut(node).parent = Some(index);
            attached.push(node);
        }
        for old in previous {
            self.take_away(old);
        }
        self.node_mut(index).attached = attached;
    }

    /// Matches children by key, or by position among those without.
    fn reconcile_children(
        &mut self,
        index: usize,
        elements: Vec<Element>,
        text_style: TextStyle,
        owner: ComponentId,
    ) {
        let previous = std::mem::take(&mut self.node_mut(index).children);
        let mut left: Vec<Option<usize>> = previous.iter().copied().map(Some).collect();
        let mut children = Vec::with_capacity(elements.len());
        for (position, element) in elements.into_iter().enumerate() {
            let unchanged = |slot: &&mut Option<usize>| {
                slot.is_some_and(|child| self.is_unchanged(child, &element, text_style, owner))
            };
            let unchanged = match element.common().key {
                Some(_) => left.iter_mut().find(unchanged),
                None => left.get_mut(position).filter(unchanged),
            };
            let child = match unchanged.and_then(Option::take) {
                Some(child) => child,
                None => {
                    let spec = self.expand(element, text_style, owner, OnceCell::new());
                    let matches = |slot: &&mut Option<usize>| {
                        slot.is_some_and(|child| self.node(child).key == spec.common.key)
                    };
                    let matched = match spec.common.key {
                        Some(_) => left.iter_mut().find(matches),
                        None => left.get_mut(position).filter(matches),
                    };
                    let matched = matched.and_then(Option::take);
                    self.reconcile_spec(spec, matched, text_style, Some(owner))
                }
            };
            let key = self.node(child).key;
            let node = self.node_mut(child);
            node.parent = Some(index);
            node.place = position;
            self.come_back(index, child, key);
            children.push(child);
        }
        for old in left.into_iter().flatten() {
            self.take_away(old);
        }
        self.layout_dirty |= children != previous;
        self.node_mut(index).children = children;
    }

    fn reconcile_component(
        &mut self,
        component: Rc<dyn AnyComponent>,
        mut common: Common,
        placed: Option<Placed>,
        existing: Option<usize>,
        inherited: TextStyle,
        owner: Option<ComponentId>,
    ) -> usize {
        let attached = std::mem::take(&mut common.attached);
        let bound = std::mem::take(&mut common.bound);
        let given = Given {
            layout: common.layout,
            role: common.role,
            label: common.label,
            value: common.value,
            tracked: common.tracked,
        };
        let kept = existing.and_then(|index| {
            let node = self.node(index);
            let NodeKind::Component(id) = node.kind else {
                return None;
            };
            let same_type =
                self.components[&id].component.component_type() == component.component_type();
            (node.key == common.key && same_type).then_some((index, id))
        });
        let depth = owner.map_or(0, |owner| self.components[&owner].depth + 1);
        let index = match kept {
            Some((index, id)) => {
                let dirty = self.dirty.contains(id);
                let slot = self.components.get_mut(&id).expect("live component");
                // A dialog may have gone over to another component.
                (slot.parent, slot.depth) = (owner, depth);
                let same_given = slot.given == given;
                let rebuild = dirty
                    || slot.text_style != inherited
                    || !same_given
                    || !component.same(&*slot.component);
                slot.component = component;
                slot.given = given;
                slot.text_style = inherited;
                if rebuild {
                    self.rebuild(id, same_given);
                }
                index
            }
            None => {
                if let Some(old) = existing {
                    self.take_away(old);
                }
                self.layout_dirty = true;
                let id = self.next_component;
                self.next_component += 1;
                let node = Node::new(NodeKind::Component(id), common.key, inherited);
                let index = self.insert(node);
                let slot = Slot {
                    component: Rc::clone(&component),
                    state: None,
                    given,
                    node: index,
                    parent: owner,
                    depth,
                    text_style: inherited,
                    uses: None,
                    provided: HashMap::new(),
                    inboxes: Vec::new(),
                    intervals: Vec::new(),
                };
                self.components.insert(id, slot);
                let state = component.init(&mut InitCx { tree: self, id });
                if let Some(slot) = self.components.get_mut(&id) {
                    slot.state = Some(state);
                }
                self.rebuild(id, false);
                index
            }
        };
        self.put(index, placed);
        if let Some(owner) = owner {
            self.reconcile_attached(index, attached, inherited, owner);
            self.reconcile_bound(index, bound, owner);
        }
        index
    }

    /// The component whose own node `index` is.
    pub(crate) fn component_of(&self, index: usize) -> Option<ComponentId> {
        match self.node(index).kind {
            NodeKind::Component(id) => Some(id),
            _ => None,
        }
    }

    /// Of text in what component `id` is in.
    pub(crate) fn text_style_of(&self, id: ComponentId) -> TextStyle {
        self.components[&id].text_style
    }

    /// Runs the component's view and matches it against what its last view left. `same_given` is
    /// whether what is set on the component is what it was then.
    fn rebuild(&mut self, id: ComponentId, same_given: bool) {
        for index in self.dirty.take_changed() {
            self.mark_stale(index);
        }
        let slot = self.components.get_mut(&id).expect("live component");
        for provided in slot.provided.values_mut() {
            provided.old = provided.by_view;
        }
        let component = Rc::clone(&slot.component);
        let state = slot.state.clone().expect("component made");
        let (node, text_style, given) = (slot.node, slot.text_style, slot.given.common());
        // Before the view runs, as it may set what it reads.
        drop(slot.uses.take());
        self.dirty.remove(id);
        let uses = OnceCell::new();
        let element = component.view(
            &*state,
            &mut ViewCx {
                tree: self,
                id,
                uses: &uses,
            },
        );
        if let Some(slot) = self.components.get_mut(&id) {
            slot.uses = uses.into_inner();
            let gone = slot.provided.extract_if(|_, provided| provided.old);
            self.provided_anew.extend(gone.map(|(kind, _)| (id, kind)));
        }
        let told = self.tell_finders();

        let existing = self.node(node).children.first().copied();
        let unchanged = existing
            .filter(|&child| same_given && self.is_unchanged(child, &element, text_style, id));
        let child = match unchanged {
            Some(child) => child,
            None => {
                let mut spec = self.expand(element, text_style, id, OnceCell::new());
                spec.common = given.over(spec.common);
                self.reconcile_spec(spec, existing, text_style, Some(id))
            }
        };
        let key = self.node(child).key;
        self.node_mut(child).parent = Some(node);
        self.come_back(node, child, key);
        self.layout_dirty |= Some(child) != existing;
        self.node_mut(node).children = vec![child];
        // A component around this one lays out as what this one lays out as.
        let layout = self.node(child).layout.clone();
        let mut around = Some(node);
        while let Some(index) = around
            && let NodeKind::Component(_) = self.node(index).kind
        {
            let node = self.node_mut(index);
            node.layout = layout.clone();
            around = node.parent;
        }
        self.refresh_dialogs(node);
        // Those that were not placed again.
        for id in told {
            if self.dirty.contains(id) && self.components.contains_key(&id) {
                self.rebuild(id, true);
            }
        }
    }

    /// The node of the component whose view node `index` is of, or of the component it is.
    pub(crate) fn component_around(&self, index: usize) -> Option<usize> {
        match self.node(index).owner {
            Some(owner) => self.components.get(&owner).map(|slot| slot.node),
            None => Some(index),
        }
    }

    pub(crate) fn subscriber(&self, id: ComponentId, uses: &Rc<Uses>) -> Subscriber {
        Subscriber {
            dirty: Rc::downgrade(&self.dirty),
            id,
            uses: Rc::downgrade(uses),
        }
    }

    /// Whether node `index` takes no part in its parent's flow.
    pub(crate) fn out_of_flow(&self, index: usize) -> bool {
        let node = self.node(index);
        if node.marks.is_some() || self.is_unused(index) {
            return true;
        }
        match node.kind {
            NodeKind::Empty | NodeKind::Popover(_) => true,
            NodeKind::Component(_) => node.children.first().is_none_or(|&c| self.out_of_flow(c)),
            _ => node.layout.absolute.is_some(),
        }
    }

    /// What the pointer at `point` reaches into: the popover there, else the dialog that blocks
    /// the rest, else the root.
    pub(crate) fn pointer_root(&self, point: Point) -> Option<usize> {
        let popover = self
            .active_popovers()
            .into_iter()
            .rfind(|&p| self.node(p).frame.contains(point));
        popover.or_else(|| self.modal()).or(self.root)
    }

    /// The nodes at `point`, each inside the one before, the topmost where siblings overlap. A
    /// child in front that takes no input does not hide the one behind it that does.
    pub(crate) fn path_at(&self, point: Point) -> Vec<usize> {
        let root = self.pointer_root(point);
        root.map_or(Vec::new(), |root| self.path_in(root, point))
    }

    /// As [`path_at`](Self::path_at), in `root` whether or not that takes input.
    fn path_in(&self, root: usize, point: Point) -> Vec<usize> {
        fn visit(tree: &Tree, index: usize, point: Point, path: &mut Vec<usize>) -> bool {
            let node = tree.node(index);
            if let NodeKind::Empty = node.kind {
                return false;
            }
            if !node.frame.contains(point) {
                return false;
            }
            path.push(index);
            let mut taken = node.takes_pointer()
                || node.on.window_drag
                || node.scrolls()
                || node.on.gestures.is_some();
            if node.clips_out(point) {
                return taken;
            }
            let Some(point) = node.point_inside(point) else {
                return taken;
            };
            let depth = path.len();
            let mut fallback = None;
            for &child in node.children.iter().rev() {
                if tree.is_popover(child) || tree.is_hidden(child) || tree.is_lowered(child) {
                    continue;
                }
                if tree.is_under_header(index, child, point) {
                    continue;
                }
                if visit(tree, child, point, path) {
                    taken = true;
                    fallback = None;
                    break;
                }
                if path.len() > depth {
                    let passed = path.split_off(depth);
                    fallback.get_or_insert(passed);
                }
            }
            path.extend(fallback.into_iter().flatten());
            taken
        }
        let lowered = self.lowered.iter().copied().rfind(|&bar| {
            self.root == Some(root) && self.is_live(bar) && self.node(bar).frame.contains(point)
        });
        let mut path = Vec::new();
        if let Some(bar) = lowered {
            path = self.path_to(bar);
            path.pop();
        }
        visit(self, lowered.unwrap_or(root), point, &mut path);
        path
    }

    /// Whether node `index` is a title bar that gave way to the system.
    pub(crate) fn is_lowered(&self, index: usize) -> bool {
        self.lowered.contains(&index)
    }

    /// The innermost node at `point` that takes clicks or changes with the pointer.
    pub(crate) fn hit(&self, point: Point) -> Option<usize> {
        self.hit_on(&self.path_at(point))
    }

    /// [`hit`](Self::hit) where the nodes at the point are `path`.
    pub(crate) fn hit_on(&self, path: &[usize]) -> Option<usize> {
        let taker = path.iter().rfind(|&&i| self.node(i).takes_pointer());
        taker.copied()
    }

    /// The text node `index` is, if it is one.
    pub(crate) fn text_of(&self, index: usize) -> Option<&str> {
        match &self.node(index).kind {
            NodeKind::Text(text) => Some(text.text.as_str()),
            _ => None,
        }
    }

    /// What a finger at `point` presses. Small elements are reached from a little outside, the
    /// nearest first, but not where another one is that does not hold them.
    pub(crate) fn touch_hit(&self, point: Point) -> Option<usize> {
        /// `point` is as the frame of node `index` is, which shows `scale` times as large.
        fn visit(
            tree: &Tree,
            index: usize,
            point: Point,
            scale: f32,
            nearest: &mut Option<(f32, usize)>,
        ) {
            let node = tree.node(index);
            let Some(point) = node.point_inside(point) else {
                return;
            };
            let scale = scale * node.mapping().scale();
            for &child in &node.children {
                if tree.is_popover(child)
                    || tree.is_hidden(child)
                    || tree.is_under_header(index, child, point)
                {
                    continue;
                }
                let node = tree.node(child);
                let frame = node.frame;
                if node.takes_presses() && touch_area(frame, scale).contains(point) {
                    let x = (frame.x - point.x).max(point.x - frame.x - frame.width);
                    let y = (frame.y - point.y).max(point.y - frame.y - frame.height);
                    let away = x.max(0.0).hypot(y.max(0.0)) * scale;
                    if nearest.is_none_or(|(least, _)| away <= least) {
                        *nearest = Some((away, child));
                    }
                }
                if !node.clips_out(point) {
                    visit(tree, child, point, scale, nearest);
                }
            }
        }
        let hit = self.hit(point);
        let mut nearest = None;
        if let Some(from) = hit.or_else(|| self.pointer_root(point)) {
            let mapping = self.mapping_of(from);
            let point = mapping.inverse().point(point);
            visit(self, from, point, mapping.scale(), &mut nearest);
        }
        nearest.map(|(_, index)| index).or(hit)
    }

    /// Whether a finger at `point` is still on node `index`.
    pub(crate) fn touch_reaches(&self, index: usize, point: Point) -> bool {
        let mapping = self.mapping_of(index);
        let point = mapping.inverse().point(point);
        touch_area(self.node(index).frame, mapping.scale()).contains(point)
    }

    /// The scroller at or around node `index` to move by `delta` in the window, along the
    /// direction that goes further: the innermost that can, else the innermost with more to show
    /// that way.
    pub(crate) fn scroller_along(&self, index: usize, delta: Point) -> Option<usize> {
        let in_window = delta;
        let mut first = None;
        let mut around = Some(index);
        while let Some(at) = around {
            let node = self.node(at);
            let delta = self.way_at(at, in_window);
            let direction = Direction::of(delta);
            let along = match node.kind {
                NodeKind::Scroll(way) => way.direction == direction,
                _ => node.scrolls(),
            };
            let (content, view) = match direction {
                Direction::Row => (node.scroll.content.width, node.frame.width),
                Direction::Column => (node.scroll.content.height, node.frame.height),
            };
            if along && content > view {
                let from = node.scroll.offset;
                let to = self.scrolled(at, delta);
                let moves = match direction {
                    Direction::Row => to.x != from.x,
                    Direction::Column => to.y != from.y,
                };
                if moves {
                    return Some(at);
                }
                first.get_or_insert(at);
            }
            around = node.parent.filter(|_| !self.is_popover(at));
        }
        first
    }

    /// The part of node `index` not clipped away by those around it, as its frame is.
    pub(crate) fn shown_part(&self, index: usize) -> Rect {
        let mut shown = self.node(index).frame;
        // From the coordinates of what it is in at that point.
        let mut inside = Mapping::IDENTITY;
        let mut around = self.node(index).parent;
        let mut from = index;
        let mut over_window = self.is_popover(index);
        let mut over_all = self.is_lowered(index);
        while let Some(at) = around.filter(|_| !over_window && !over_all) {
            let node = self.node(at);
            let visual = node.look.at(node.condition);
            if node.transform().is_some() {
                inside = node.mapping().inverse().then(&inside);
            }
            if let Some((clip, _)) = node.clip_shape(&visual, node.frame) {
                shown = shown.intersection(inside.rect(clip));
            }
            if let Some(below) = self.below_header(at)
                && self.header_of(at) != Some(from)
            {
                shown = shown.intersection(inside.rect(below));
            }
            from = at;
            over_window = self.is_popover(at);
            over_all = self.is_lowered(at);
            around = node.parent;
        }
        if !over_window {
            let size = self.metrics.size;
            let window = Rect::new(0.0, 0.0, size.width, size.height);
            shown = shown.intersection(inside.rect(window));
        }
        shown
    }

    /// Whether node `index` stays as large as it is where others stretch: a picture has a shape.
    pub(crate) fn keeps_size(&self, index: usize) -> bool {
        let node = self.node(index);
        let has_shape = match &node.kind {
            NodeKind::Image(_) => true,
            NodeKind::Transformed(transformed) if transformed.fits() => false,
            NodeKind::Transformed(_) => node.children.iter().any(|&child| self.keeps_size(child)),
            _ => false,
        };
        has_shape && node.layout.align_self_x.is_none() && node.layout.align_self_y.is_none()
    }

    /// Whether node `index` is [`empty`](crate::empty), or a component that shows that.
    pub(crate) fn is_blank(&self, index: usize) -> bool {
        let node = self.node(index);
        match node.kind {
            NodeKind::Empty => true,
            NodeKind::Component(_) => node.children.first().is_some_and(|&c| self.is_blank(c)),
            _ => false,
        }
    }

    pub(crate) fn secondary_at(&self, point: Point) -> Option<usize> {
        self.path_at(point).into_iter().rfind(|&i| {
            let node = self.node(i);
            node.on.takes_secondary() && !node.is_disabled()
        })
    }

    /// Whether a press at `point` moves the window it is in.
    pub(crate) fn drags_window(&self, point: Point) -> bool {
        let root = self.pointer_root(point);
        root.is_some_and(|root| self.drags_from(root, point))
    }

    /// Whether a press at `point` of `root`, the window's own or a dialog, moves that. It does
    /// so under a dialog that blocks it as well.
    pub(crate) fn drags_from(&self, root: usize, point: Point) -> bool {
        let path = self.path_in(root, point);
        if path.first().is_some_and(|&root| self.is_alert(root)) {
            return false;
        }
        path.into_iter()
            .rfind(|&i| self.node(i).takes_pointer() || self.node(i).on.window_drag)
            .is_some_and(|i| !self.node(i).takes_pointer())
    }

    pub(crate) fn set_condition(&mut self, index: usize, condition: Condition, on: bool) {
        let Some(node) = self.nodes.get_mut(index).and_then(Option::as_mut) else {
            return;
        };
        if node.gone || on && node.is_disabled() {
            return;
        }
        let new = node.condition.with(condition, on);
        if new == node.condition {
            return;
        }
        node.condition = new;
        let parent = node.parent;
        self.redraw(index, Redraw::CHANGED);
        // What lies over it has its conditions.
        let last = parent.and_then(|parent| self.nodes[parent].as_ref()?.children.last().copied());
        if let Some(mark) = last.filter(|&mark| self.node(mark).marks == Some(index)) {
            self.redraw(mark, Redraw::CHANGED);
        }
    }

    /// Asks every [`on_close_request`](crate::InteractExt::on_close_request) in the window, or in
    /// `dialog`, whether that may close; any can refuse.
    pub(crate) fn may_close(&mut self, request: CloseRequest, dialog: Option<usize>) -> bool {
        let handlers: Vec<(usize, CloseHandler)> = self
            .nodes
            .iter()
            .enumerate()
            .filter_map(|(index, node)| Some((index, node.as_ref()?.on.on_close_request.clone()?)))
            .filter(|(index, _)| dialog.is_none_or(|dialog| self.path_to(*index).contains(&dialog)))
            .collect();
        let mut cx = self.event_cx(None);
        let mut allowed = true;
        for (index, handler) in handlers {
            if self.is_live(index) {
                cx.from = Some(index);
                allowed &= handler(request, &mut cx);
                self.follow(&mut cx);
            }
        }
        self.apply_focus_request(true);
        allowed || cx.close_window
    }

    /// Runs a handler of node `from` that nothing the user does in the window brings about, or
    /// without one of a node that is gone. Returns false when it asked to close the window.
    pub(crate) fn tell(&mut self, from: Option<usize>, run: impl FnOnce(&mut EventCx)) -> bool {
        let mut cx = self.event_cx(from);
        run(&mut cx);
        // What it was in is gone already.
        cx.closes &= from.is_some();
        self.follow(&mut cx);
        self.apply_focus_request(true);
        !cx.close_window
    }

    /// For a handler of node `from`, or without one of where the focus is.
    pub(crate) fn event_cx(&self, from: Option<usize>) -> EventCx {
        EventCx::new(from, &self.token)
    }
}

fn same_kind(a: &NodeKind, b: &NodeKind) -> bool {
    match (a, b) {
        (NodeKind::Scroll(a), NodeKind::Scroll(b)) => a == b,
        (NodeKind::Field(a), NodeKind::Field(b)) => a.is_area() == b.is_area(),
        (NodeKind::Popover(a), NodeKind::Popover(b)) => {
            std::mem::discriminant(&a.form) == std::mem::discriminant(&b.form)
        }
        _ => std::mem::discriminant(a) == std::mem::discriminant(b),
    }
}

/// Makes `old` what `new` says, keeping what the user did to it. Returns whether layout changes.
fn update_kind(old: &mut NodeKind, new: NodeKind, restyled: bool) -> bool {
    match (old, new) {
        (NodeKind::Text(old), NodeKind::Text(new)) => {
            let same = content::lays_out_as(&old.text, &new.text)
                && old.max_lines == new.max_lines
                && old.trim == new.trim
                && old.access_key == new.access_key
                && !restyled;
            if same {
                old.text = new.text;
                old.plain = new.plain;
            } else {
                *old = new;
            }
            !same
        }
        (NodeKind::Image(old), NodeKind::Image(new)) => {
            let same = old.image == new.image;
            if same {
                old.pick(new.picked);
                old.placing = new.placing;
            } else {
                *old = new;
            }
            !same
        }
        (NodeKind::Surface(old), NodeKind::Surface(new)) => {
            old.update(new);
            false
        }
        (NodeKind::Popover(old), NodeKind::Popover(new)) => {
            let changed = old.form != new.form;
            *old = PopoverNode {
                serial: old.serial,
                order: old.order,
                placed: old.placed,
                moved: old.moved,
                ..new
            };
            changed
        }
        (NodeKind::Collection(old), NodeKind::Collection(mut new)) => {
            new.replace(old);
            *old = new;
            true
        }
        (NodeKind::Sized(old), NodeKind::Sized(new)) => {
            *old = new;
            true
        }
        (NodeKind::Field(old), NodeKind::Field(new)) => old.update(*new, restyled),
        (old @ NodeKind::Flex { .. }, new) => {
            let same = matches!(
                (&*old, &new),
                (
                    NodeKind::Flex { direction: a, wraps: b, title_bar: c },
                    NodeKind::Flex { direction: d, wraps: e, title_bar: f },
                ) if a == d && b == e && c == f
            );
            *old = new;
            !same
        }
        (NodeKind::Transformed(old), NodeKind::Transformed(new)) => {
            let same = old.is_asked_as(&new);
            if !same {
                *old = new;
            }
            !same
        }
        (NodeKind::Arranged(old, known), NodeKind::Arranged(new, tracks)) => {
            let same = tracks.is_some() && *known == tracks;
            (*old, *known) = (new, tracks);
            !same
        }
        (old, new) => {
            *old = new;
            false
        }
    }
}
