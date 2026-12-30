/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

//! What views build: elements describe nodes, and the tree keeps the nodes and changes only
//! what differs.

use std::any::{Any, TypeId};
use std::cell::OnceCell;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::ops::Range;
use std::rc::{Rc, Weak};

use lorius_gfx::{Point, Size};

use crate::behavior::field::FieldSpec;
use crate::behavior::menu::MenuItem;
use crate::core::arrange::Arrange;
use crate::core::carry::{DropAt, DropEffect, DropHandler, EffectHandler, GiveHandler};
use crate::core::collection::CollectionSpec;
use crate::core::component::{AnyComponent, EventCx, ViewCx};
use crate::core::cursor::Cursor;
use crate::core::dialogs::{Bound, OpenFrom};
use crate::core::events::{Click, CloseRequest, Drag};
use crate::core::flyout::{Make, Opens};
use crate::core::focus::{Focusable, NodeHandle};
use crate::core::geometry::{Insets, SafeArea, Sides};
use crate::core::grid::Tracks;
use crate::core::keymap::Action;
use crate::core::menus::ShownWhile;
use crate::core::popover::PopoverSpec;
use crate::core::recognizer::{AnyRecognizer, GestureRecognizer};
use crate::core::scroll::Way;
use crate::core::scrollbar::Scrollbars;
use crate::core::scrolling::ScrollPosition;
use crate::core::sized::SizedSpec;
use crate::core::state::{ComponentId, State, Uses};
use crate::core::style::{
    Align, Condition, Direction, Edges, Icon, Justify, Layout, Look, Style, TextStyle,
};
use crate::core::transfer::{DataOffer, DataReceived, Format, PasteHandler};
use crate::core::transform::{Fitting, Transform};
use crate::image::{Fit, Image, Placing};
use crate::render::Painter;
use crate::surface::SurfaceSource;
use crate::text::content::{IntoText, RichText, SharedText};

/// What a view places. It only says what is to be there, so it can be kept and placed again, in
/// several places too, each with a state of its own. Clones are cheap, and setting something on
/// one leaves the others as they are.
pub type Element = Rc<dyn Widget>;

/// Something a view can place. Implement it for a part of a component library, which is to be
/// [`Clone`]: keep what the view asked for in a [`Common`], and build the part out of other
/// elements.
pub trait Widget: CopyWidget + WidgetType + 'static {
    fn common(&self) -> &Common;

    fn common_mut(&mut self) -> &mut Common;

    /// What the element is made of. What the view set in [`Common`] goes to the element
    /// returned, over what that one sets itself, so there is no need to pass it on. It runs each
    /// time the element is placed.
    fn build(&self, cx: &mut ViewCx) -> Built;
}

#[doc(hidden)]
pub trait WidgetType {
    fn widget_type(&self) -> TypeId;
}

impl<W: Widget> WidgetType for W {
    fn widget_type(&self) -> TypeId {
        TypeId::of::<W>()
    }
}

/// An element that looks as [`PaintExt`](crate::PaintExt) says. A widget made of others passes
/// its [`Look`] on with [`PaintExt::look`](crate::PaintExt::look).
pub trait Paint: Widget {
    fn look_mut(&mut self) -> &mut Look;
}

/// An element that responds as [`InteractExt`] says.
pub trait Interact: Widget + CopyInteract {
    fn interaction_mut(&mut self) -> &mut Interaction;
}

/// What can be changed behind an [`Rc`] without its clones changing too: all that is [`Clone`],
/// and [`Element`]s.
pub trait Unshare {
    /// Copies what `this` holds if others hold it too.
    fn unshare(this: &mut Rc<Self>) -> &mut Self;
}

impl<W: Widget + Clone> Unshare for W {
    fn unshare(this: &mut Rc<Self>) -> &mut Self {
        Rc::make_mut(this)
    }
}

macro_rules! unshare_dyn {
    ($trait:ident, $copy:ident) => {
        #[doc(hidden)]
        pub trait $copy {
            fn copy(&self) -> Rc<dyn $trait>;
        }

        impl<W: $trait + Clone> $copy for W {
            fn copy(&self) -> Rc<dyn $trait> {
                Rc::new(self.clone())
            }
        }

        impl Unshare for dyn $trait {
            fn unshare(this: &mut Rc<Self>) -> &mut Self {
                if Rc::get_mut(this).is_none() {
                    *this = $copy::copy(&**this);
                }
                Rc::get_mut(this).expect("a copy of its own")
            }
        }
    };
}

unshare_dyn!(Widget, CopyWidget);
unshare_dyn!(Interact, CopyInteract);

/// What a view can set on any element, with [`ElementExt`].
#[derive(Clone, Default)]
pub struct Common {
    pub(crate) key: Option<u64>,
    pub(crate) layout: Layout,
    pub(crate) role: Option<Rc<str>>,
    pub(crate) label: Option<Rc<str>>,
    pub(crate) value: Option<Rc<str>>,
    pub(crate) tracked: Vec<NodeHandle>,
    pub(crate) attached: Vec<Element>,
    pub(crate) bound: Vec<Bound>,
}

impl Common {
    pub(crate) fn over(mut self, under: Self) -> Self {
        self.tracked.extend(under.tracked);
        self.attached.extend(under.attached);
        self.bound.extend(under.bound);
        Self {
            key: self.key.or(under.key),
            layout: self.layout.over(under.layout),
            role: self.role.or(under.role),
            label: self.label.or(under.label),
            value: self.value.or(under.value),
            tracked: self.tracked,
            attached: self.attached,
            bound: self.bound,
        }
    }
}

/// What [`Widget::build`] returns: `row([…]).into()`.
pub struct Built(pub(crate) BuiltKind);

pub(crate) enum BuiltKind {
    Element(Element),
    Node(Box<Spec>),
}

impl Built {
    pub(crate) fn node(kind: Kind) -> Self {
        Self::spec(kind, Look::default(), Interaction::default())
    }

    pub(crate) fn spec(kind: Kind, look: Look, interaction: Interaction) -> Self {
        Self(BuiltKind::Node(Box::new(Spec {
            kind,
            common: Common::default(),
            look,
            interaction,
            widget: None,
            placed: None,
        })))
    }
}

impl From<Element> for Built {
    fn from(element: Element) -> Self {
        Self(BuiltKind::Element(element))
    }
}

impl<W: Widget> From<Rc<W>> for Built {
    fn from(element: Rc<W>) -> Self {
        Self(BuiltKind::Element(element))
    }
}

/// A node as a view describes it.
pub(crate) struct Spec {
    pub(crate) kind: Kind,
    pub(crate) common: Common,
    pub(crate) look: Look,
    pub(crate) interaction: Interaction,
    /// The type of the element the view placed, whatever that is made of; `None` where it was not
    /// of an element.
    pub(crate) widget: Option<TypeId>,
    pub(crate) placed: Option<Placed>,
}

/// What a node was made of.
pub(crate) struct Placed {
    /// `None` where it was not of an element, or of one that nothing else held, which cannot be
    /// placed again. A weak reference would keep the memory of that one.
    pub(crate) element: Option<Weak<dyn Widget>>,
    /// The style of the text around it.
    pub(crate) inherited: TextStyle,
    pub(crate) owner: ComponentId,
    pub(crate) uses: OnceCell<Rc<Uses>>,
    /// Something used for it, or for what is in it, changed.
    pub(crate) stale: bool,
}

pub(crate) type DrawFn = Rc<dyn Fn(&mut Painter, Size)>;

pub(crate) enum Kind {
    Empty,
    Flex {
        direction: Direction,
        wraps: bool,
        title_bar: bool,
        children: Vec<Element>,
        /// With the index of the child it lies over.
        mark: Option<(usize, Element)>,
    },
    Text {
        text: SharedText,
        /// Parts have no colors of their own.
        plain: bool,
        max_lines: Option<usize>,
        trim: bool,
        access_key: Option<Range<usize>>,
    },
    Icon(Icon),
    Image(Image, Placing),
    Canvas(DrawFn),
    Surface(Rc<dyn SurfaceSource>, Placing),
    Arranged {
        arrange: Rc<dyn Arrange>,
        /// All that tells `arrange` from another of its type; `None` where that is not known.
        tracks: Option<Rc<Tracks>>,
        children: Vec<Element>,
    },
    Component(Rc<dyn AnyComponent>),
    Popover(PopoverSpec),
    Scroll {
        way: Way,
        content: Element,
    },
    Transformed {
        transform: Transform,
        fitting: Fitting,
        content: Element,
    },
    Sized(SizedSpec),
    Collection(CollectionSpec),
    Field(FieldSpec),
}

pub(crate) type ClickHandler = Rc<dyn Fn(&Click, &mut EventCx)>;
pub(crate) type DragHandler = Rc<dyn Fn(&Drag, &mut EventCx)>;
pub(crate) type EventHandler = Rc<dyn Fn(&mut EventCx)>;
pub(crate) type ScrollHandler = Rc<dyn Fn(&ScrollPosition, &mut EventCx)>;
pub(crate) type ActionHandler = Rc<dyn Fn(&dyn Any, &mut EventCx)>;
pub(crate) type CloseHandler = Rc<dyn Fn(CloseRequest, &mut EventCx) -> bool>;

/// What an element responds to.
#[derive(Clone, Default)]
pub struct Interaction {
    /// Of `SELECTED` and `DISABLED`.
    pub(crate) condition: Condition,
    /// For the primary button as it goes down, or a finger once it turns out to tap or hold.
    pub(crate) on_down: Option<ClickHandler>,
    pub(crate) on_click: Option<ClickHandler>,
    pub(crate) on_secondary_click: Option<ClickHandler>,
    /// In place of `on_secondary_click`.
    pub(crate) context_menu: Option<Make>,
    pub(crate) opens: Option<(Opens, Make)>,
    pub(crate) hint: Option<Make>,
    pub(crate) on_drag: Option<DragHandler>,
    pub(crate) drag_along: Option<Direction>,
    pub(crate) gestures: Option<Rc<dyn AnyRecognizer>>,
    /// Makes what the pointer carries once it moves away with the element pressed.
    pub(crate) gives: Option<GiveHandler>,
    pub(crate) copyable: bool,
    pub(crate) moves_out: bool,
    pub(crate) on_taken: Option<EventHandler>,
    pub(crate) drop_effect: Option<EffectHandler>,
    pub(crate) on_drop: Option<DropHandler>,
    /// The way the elements right in it follow each other, between which something can be put.
    pub(crate) slots: Option<Direction>,
    /// It is none of those, though it is among them.
    pub(crate) no_slot: bool,
    pub(crate) on_paste: Option<(Rc<[Format]>, PasteHandler)>,
    pub(crate) on_focus: Option<EventHandler>,
    pub(crate) on_blur: Option<EventHandler>,
    pub(crate) on_scroll: Option<ScrollHandler>,
    pub(crate) on_close_request: Option<CloseHandler>,
    pub(crate) key_context: Option<Rc<str>>,
    pub(crate) actions: Vec<(TypeId, ActionHandler)>,
    pub(crate) focusable: Focusable,
    pub(crate) window_drag: bool,
    /// Text in the element can be selected.
    pub(crate) selectable: bool,
    pub(crate) cursor: Option<Cursor>,
    pub(crate) confirms: bool,
    /// Has the scroller around the element show it when it becomes `SELECTED`.
    pub(crate) shows_selected: bool,
    pub(crate) state_source: bool,
    pub(crate) inherit: Condition,
    pub(crate) access_key: Option<char>,
    /// It is a menu bar, with a title in it for each menu.
    pub(crate) window_menu_bar: bool,
    /// In a menu bar that shows its titles only while it is used.
    pub(crate) shown_while: Option<ShownWhile>,
    /// The items of the menu a title is for, or the menus of the bar outside the window.
    pub(crate) menus: Option<Rc<[MenuItem]>>,
}

impl Interaction {
    /// Which of [`SELECTED`](Condition::SELECTED) and [`DISABLED`](Condition::DISABLED) the
    /// view asked for.
    pub fn condition(&self) -> Condition {
        self.condition
    }

    pub(crate) fn takes_secondary(&self) -> bool {
        self.on_secondary_click.is_some() || self.context_menu.is_some()
    }
}

pub(crate) fn hash_of(key: impl Hash) -> u64 {
    let mut hasher = DefaultHasher::new();
    key.hash(&mut hasher);
    hasher.finish()
}

macro_rules! common_methods {
    (
        $($(#[$meta:meta])* fn $name:ident($($arg:ident: $type:ty),*) => |$common:ident| $set:expr;)*
        layout:
        $($(#[$l_meta:meta])* fn $l_name:ident($($l_arg:ident: $l_type:ty),*) => |$layout:ident| $l_set:expr;)*
    ) => {
        /// What can be set on any element. A later call wins.
        pub trait ElementExt: Sized {
            $($(#[$meta])* fn $name(self, $($arg: $type),*) -> Self;)*
            $($(#[$l_meta])* fn $l_name(self, $($l_arg: $l_type),*) -> Self;)*

            fn size(self, width: f32, height: f32) -> Self {
                self.width(width).height(height)
            }
        }

        impl<W: Widget + Unshare + ?Sized> ElementExt for Rc<W> {
            $(fn $name(mut self, $($arg: $type),*) -> Self {
                let $common = W::unshare(&mut self).common_mut();
                $set;
                self
            })*
            $(fn $l_name(mut self, $($l_arg: $l_type),*) -> Self {
                let $layout = &mut W::unshare(&mut self).common_mut().layout;
                $l_set;
                self
            })*
        }

        impl Style {
            $($(#[$l_meta])* pub fn $l_name(mut self, $($l_arg: $l_type),*) -> Self {
                let $layout = &mut self.layout;
                $l_set;
                self
            })*

            pub fn size(self, width: f32, height: f32) -> Self {
                self.width(width).height(height)
            }
        }
    };
}

common_methods! {
    /// Among its siblings, the element of the last view with the same key is kept, and one with
    /// another key is made anew.
    fn key(key: impl Hash) => |c| c.key = Some(hash_of(key));
    /// What the element is, in a word, such as `button`: for finding it in tests.
    fn role(role: &str) => |c| c.role = Some(role.into());
    /// What the element is called where its text does not say it, such as for a button with
    /// only an icon.
    fn label(label: &str) => |c| c.label = Some(label.into());
    /// What the element is set to, in words.
    fn value(value: &str) => |c| c.value = Some(value.into());
    /// Makes `handle` name the element.
    fn track(handle: &NodeHandle) => |c| c.tracked.push(handle.clone());
    /// Places a [`popover`](crate::popover) with the element, for one that has no children.
    fn attach(popover: Element) => |c| c.attached.push(popover);
    /// Has `dialog`, a [`dialog`](crate::dialog()) or an [`alert`](crate::alert()), be open for
    /// as long as `shown` is true and the element is there. It takes no room. When the user or a
    /// handler closes it, `shown` turns false.
    fn opens(shown: &State<bool>, dialog: impl OpenFrom) => |c| c.bound.push(Bound::when(shown, dialog));

    layout:

    fn width(width: f32) => |l| l.width = Some(width);
    fn height(height: f32) => |l| l.height = Some(height);
    fn min_width(width: f32) => |l| l.min_width = Some(width);
    fn min_height(height: f32) => |l| l.min_height = Some(height);
    fn max_width(width: f32) => |l| l.max_width = Some(width);
    fn max_height(height: f32) => |l| l.max_height = Some(height);
    /// Width over height, for the side nothing else sizes.
    fn aspect_ratio(ratio: f32) => |l| l.aspect_ratio = Some(ratio);
    fn padding(padding: f32) => |l| l.padding = Some(Insets::all(padding));
    fn padding_xy(x: f32, y: f32) => |l| l.padding = Some(Insets::xy(x, y));
    fn padding_insets(insets: Insets) => |l| l.padding = Some(insets);
    /// Between children.
    fn gap(gap: f32) => |l| (l.gap_x, l.gap_y) = (Some(gap), Some(gap));
    /// Between children side by side, and between those one above another.
    fn gap_xy(x: f32, y: f32) => |l| (l.gap_x, l.gap_y) = (Some(x), Some(y));
    /// What `grow` and `shrink` start from along the parent's main axis, in place of the size
    /// the element wants; 0 shares the room by weight alone.
    fn basis(basis: f32) => |l| l.basis = Some(basis);
    /// The element's share of the room left along the parent's main axis.
    fn grow(weight: f32) => |l| l.grow = Some(weight);
    /// The element's share of the room missing along the parent's main axis.
    fn shrink(weight: f32) => |l| l.shrink = Some(weight);
    /// Where children go across the main axis, or in both directions in a
    /// [`stack`](crate::stack) or a [`grid`](crate::grid).
    fn align(align: Align) => |l| (l.align_x, l.align_y) = (Some(align), Some(align));
    /// [`align`](Self::align) with one of its own for each direction.
    fn align_xy(x: Align, y: Align) => |l| (l.align_x, l.align_y) = (Some(x), Some(y));
    /// Where the element goes, in place of what `align` of its parent says.
    fn align_self(align: Align) => |l| (l.align_self_x, l.align_self_y) = (Some(align), Some(align));
    /// [`align_self`](Self::align_self) with one of its own for each direction.
    fn align_self_xy(x: Align, y: Align) => |l| (l.align_self_x, l.align_self_y) = (Some(x), Some(y));
    /// Where children go along the main axis.
    fn justify(justify: Justify) => |l| l.justify = Some(justify);
    /// How many columns of a [`grid`](crate::grid) the element goes across.
    fn column_span(columns: usize) => |l| l.column_span = Some(columns);
    /// How many rows of a [`grid`](crate::grid) the element goes across, from its own down.
    fn row_span(rows: usize) => |l| l.row_span = Some(rows);
    /// Takes the element out of its parent's flow and places it over the parent's content box,
    /// in from its edges. Between two edges the element spans; at one it keeps its size; at
    /// neither it is centered.
    fn absolute(edges: Edges) => |l| l.absolute = Some(edges);
    /// Room kept around the element when a scroller moves to show it, as for a focus ring.
    fn scroll_margin(margin: f32) => |l| l.scroll_margin = Some(margin);
    /// When the bars of an element that scrolls show, in place of how the user has the system
    /// do that.
    fn scrollbars(scrollbars: Scrollbars) => |l| l.scrollbars = Some(scrollbars);
    /// Keeps what is in the element clear of what lies over the edges of the region it is in,
    /// on the sides where it reaches them: adds what is hidden to its padding, which is at
    /// least the margin asked for there. Elsewhere it changes nothing.
    fn safe_area() => |l| l.safe_area = Some(Sides::ALL);
    /// [`safe_area`](Self::safe_area) for `sides` only.
    fn safe_area_edges(sides: Sides) => |l| l.safe_area = Some(sides);
    /// Tells what is in the element that `area` lies over its edges, on top of what already
    /// does.
    fn covered_by(area: SafeArea) => |l| l.cover = Some(area);
}

macro_rules! interact_methods {
    ($($(#[$meta:meta])* fn $name:ident($($arg:ident: $type:ty),*) => |$on:ident| $set:expr;)*) => {
        /// How an element responds to the user.
        pub trait InteractExt: Sized {
            $($(#[$meta])* fn $name(self, $($arg: $type),*) -> Self;)*

            /// Handles action `A` while the focus is on the element or inside it, unless one
            /// closer to the focus handles it.
            fn on_action<A: Action>(self, handler: impl Fn(&A, &mut EventCx) + 'static) -> Self;
        }

        impl<T: Interact + Unshare + ?Sized> InteractExt for Rc<T> {
            $(fn $name(mut self, $($arg: $type),*) -> Self {
                let $on = T::unshare(&mut self).interaction_mut();
                $set;
                self
            })*

            fn on_action<A: Action>(
                mut self,
                handler: impl Fn(&A, &mut EventCx) + 'static,
            ) -> Self {
                let handler: ActionHandler = Rc::new(move |action, cx| {
                    if let Some(action) = action.downcast_ref() {
                        handler(action, cx);
                    }
                });
                let on = T::unshare(&mut self).interaction_mut();
                on.actions.push((TypeId::of::<A>(), handler));
                self
            }        }
    };
}

interact_methods! {
    fn selected(selected: bool) => |on| on.condition = on.condition.with(Condition::SELECTED, selected);
    /// A disabled element takes neither the pointer nor the focus.
    fn disabled(disabled: bool) => |on| on.condition = on.condition.with(Condition::DISABLED, disabled);
    /// Runs when a button is pressed and released with the pointer on the element. For what the
    /// keyboard should press too, see [`on_press`](crate::PressExt::on_press).
    fn on_click(handler: impl Fn(&Click, &mut EventCx) + 'static) => |on| on.on_click = Some(Rc::new(handler));
    /// Runs when the secondary button goes down on the element or inside it, where nothing
    /// closer handles it. To show something there, see
    /// [`context_menu`](crate::OpenExt::context_menu), which this replaces.
    fn on_secondary_click(handler: impl Fn(&Click, &mut EventCx) + 'static) => |on| {
        on.context_menu = None;
        on.on_secondary_click = Some(Rc::new(handler));
    };
    /// Follows the pointer from the primary button going down on the element until it goes up.
    /// [`on_click`](Self::on_click) runs after that only where the pointer hardly moved.
    fn on_drag(handler: impl Fn(&Drag, &mut EventCx) + 'static) => |on| on.on_drag = Some(Rc::new(handler));
    /// Leaves a finger that starts out across `direction` to what scrolls that way around the
    /// element. [`on_drag`](Self::on_drag) hears of a finger only once it is the element's.
    fn drag_along(direction: Direction) => |on| on.drag_along = Some(direction);
    /// Lets the user drag the element to one with [`on_drop`](Self::on_drop), in any window of the
    /// app, or to another app that takes a format in the offer. `offer` runs once, as the drag
    /// begins. A finger holds the element first. Escape gives up.
    fn draggable(offer: impl Fn(&mut EventCx) -> DataOffer + 'static) => |on| on.gives = Some(Rc::new(offer));
    /// Has a drag of the element copy instead of move while Option, or Control on Windows, is
    /// held.
    fn copyable() => |on| on.copyable = true;
    /// Lets other apps move what is dragged, and not only copy it. See
    /// [`on_taken`](Self::on_taken).
    fn moves_out() => |on| on.moves_out = true;
    /// Runs after the element was dragged somewhere that [moves](DropEffect::Move) it, to take
    /// it away here. It does not run when it only went to another of the same
    /// [`drop_slots`](Self::drop_slots).
    fn on_taken(handler: impl Fn(&mut EventCx) + 'static) => |on| on.on_taken = Some(Rc::new(handler));
    /// Takes what is dropped on the element, where nothing inside does.
    fn on_drop(handler: impl Fn(&DataReceived, &DropAt, &mut EventCx) + 'static) => |on| on.on_drop = Some(Rc::new(handler));
    /// Tells what dropping what is held over the element would do there. It is asked again as
    /// the pointer moves. Without it, anything is taken, with the [`effect`](DropAt::effect)
    /// given. It does nothing without [`on_drop`](Self::on_drop).
    fn drop_effect(effect: impl Fn(&DataReceived, &DropAt) -> DropEffect + 'static) => |on| on.drop_effect = Some(Rc::new(effect));
    /// Has [`DropAt`] tell between which of the elements right in this one something is held,
    /// which follow each other in `direction`. It works for an [`on_drop`](Self::on_drop) on the
    /// element and around it. Those that are [`absolute`](ElementExt::absolute) do not count. A
    /// collection has its items for that by itself.
    fn drop_slots(direction: Direction) => |on| on.slots = Some(direction);
    /// Takes what is pasted while the focus is on the element or inside it, if that is in one of
    /// `formats` and nothing closer to the focus takes it.
    fn on_paste(formats: impl IntoIterator<Item = Format>, handler: impl Fn(&DataReceived, &mut EventCx) + 'static) => |on| on.on_paste = Some((formats.into_iter().collect(), Rc::new(handler)));
    /// Hands the input that `recognizer` wants to it, before clicks and drags of the element, what
    /// scrolls around it and what keys are bound to. For several, give a tuple. See
    /// [`gesture`](crate::gesture) for those there are.
    fn gestures(recognizer: impl GestureRecognizer) => |on| on.gestures = Some(Rc::new(recognizer));
    fn on_focus(handler: impl Fn(&mut EventCx) + 'static) => |on| on.on_focus = Some(Rc::new(handler));
    fn on_blur(handler: impl Fn(&mut EventCx) + 'static) => |on| on.on_blur = Some(Rc::new(handler));
    /// Tells where a [`scroll`](crate::scroll), [`collection`](crate::collection) or
    /// [`text_area`](crate::text_area) is, once it is laid out and before it shows: at first and
    /// whenever that changed, by scrolling or not. What the handler changes shows with it.
    fn on_scroll(handler: impl Fn(&ScrollPosition, &mut EventCx) + 'static) => |on| on.on_scroll = Some(Rc::new(handler));
    /// Runs when the user asks to close the window or the dialog the element is in, or to quit
    /// the app. Returning false keeps it, as to ask first; [`EventCx::close`] or a handle such as
    /// [`EventCx::window_handle`], and [`EventCx::quit`] close it later.
    fn on_close_request(handler: impl Fn(CloseRequest, &mut EventCx) -> bool + 'static) => |on| on.on_close_request = Some(Rc::new(handler));
    fn focusable(focusable: Focusable) => |on| on.focusable = focusable;
    /// Names a context of the keymap for while the focus is on the element or inside it.
    fn key_context(context: &str) => |on| on.key_context = Some(context.into());
    /// In a dialog, has Enter press the element wherever the focus is, unless something handles
    /// [`Confirm`](crate::action::Confirm). Of several, the first that is not disabled is pressed.
    fn confirms() => |on| on.confirms = true;
    /// Dragging from the element moves the window, and a double click does what one on a title
    /// bar does, where nothing inside takes the press.
    fn window_drag() => |on| on.window_drag = true;
    /// Lets the user select text in the element and copy it, together with other such text in
    /// the window. Text in what is pressed, such as a button, stays as it is, and what is
    /// selected in an item of a collection does not go beyond that.
    fn selectable() => |on| on.selectable = true;
    /// The shape of the mouse pointer over the element, where nothing inside has another one. It
    /// stays while a button is held that went down there.
    fn cursor(cursor: Cursor) => |on| on.cursor = Some(cursor);
    /// Makes the element the one whose conditions those inside take with
    /// [`inherit_state`](Self::inherit_state).
    fn state_source() => |on| on.state_source = true;
    /// Looks as in `conditions` while the nearest [`state_source`](Self::state_source) around is
    /// in them, as a thumb that changes while its slider is pressed.
    fn inherit_state(conditions: Condition) => |on| on.inherit = conditions;
    /// In a menu, has `key` press the element. [`Text::access_key`] shows it.
    fn access_key(key: Option<char>) => |on| on.access_key = key;
}

macro_rules! impl_widget {
    ($type:ty) => {
        impl $crate::core::element::Paint for $type {
            fn look_mut(&mut self) -> &mut $crate::core::style::Look {
                &mut self.look
            }
        }

        impl $crate::core::element::Interact for $type {
            fn interaction_mut(&mut self) -> &mut $crate::core::element::Interaction {
                &mut self.interaction
            }
        }
    };
}
pub(crate) use impl_widget;

/// A box with children in a line.
#[derive(Clone)]
pub struct Flex {
    common: Common,
    look: Look,
    interaction: Interaction,
    direction: Direction,
    wraps: bool,
    title_bar: bool,
    children: Vec<Element>,
    mark: Option<(usize, Element)>,
}

impl_widget!(Flex);

fn flex<const N: usize>(direction: Direction, children: [Element; N]) -> Rc<Flex> {
    Rc::new(Flex {
        common: Common::default(),
        look: Look::default(),
        interaction: Interaction::default(),
        direction,
        wraps: false,
        title_bar: false,
        children: children.into(),
        mark: None,
    })
}

/// Children side by side.
pub fn row<const N: usize>(children: [Element; N]) -> Rc<Flex> {
    flex(Direction::Row, children)
}

/// Children one above another.
pub fn column<const N: usize>(children: [Element; N]) -> Rc<Flex> {
    flex(Direction::Column, children)
}

/// An empty box that takes the room left along its parent's main axis.
pub fn spacer() -> Rc<Flex> {
    column([]).grow(1.0)
}

/// A row that stands for the title bar of a window opened with
/// [`hidden_title_bar`](crate::NewWindow::hidden_title_bar), or of a [`dialog`](crate::dialog()):
/// it is at least as high, its children keep clear of the system's buttons where it lies under
/// them, and dragging it moves the window. While bars of the system come over the top in full
/// screen, it moves down over the content, which shows through it unless it has a background.
pub fn title_bar<const N: usize>(children: [Element; N]) -> Rc<Flex> {
    let mut bar = row(children).align(Align::Center).window_drag();
    Rc::make_mut(&mut bar).title_bar = true;
    bar
}

/// What [`Flex::children`] takes: elements of any one type.
pub trait IntoElement {
    fn into_element(self) -> Element;
}

impl IntoElement for Element {
    fn into_element(self) -> Element {
        self
    }
}

impl<W: Widget> IntoElement for Rc<W> {
    fn into_element(self) -> Element {
        self
    }
}

impl Flex {
    /// Adds children after those there are. Give each a [`key`](ElementExt::key) where they come
    /// and go.
    pub fn children<E: IntoElement>(
        mut self: Rc<Self>,
        children: impl IntoIterator<Item = E>,
    ) -> Rc<Self> {
        let children = children.into_iter().map(IntoElement::into_element);
        Rc::make_mut(&mut self).children.extend(children);
        self
    }

    /// Goes on in another line with the children that have no room in the one before. `grow`,
    /// `shrink`, `align` and `justify` work in each line. It shrinks where its parent lacks room,
    /// unless `shrink` says otherwise.
    pub fn wrap(mut self: Rc<Self>) -> Rc<Self> {
        let flex = Rc::make_mut(&mut self);
        flex.wraps = true;
        flex.common.layout.shrink.get_or_insert(1.0);
        self
    }

    /// Lays `mark` over child `at` and in front of all children, taking no room, such as for the
    /// line under the one chosen. [`absolute`](ElementExt::absolute) on it is in from the edges
    /// of that child, whose conditions it can [`inherit`](InteractExt::inherit_state). A
    /// [`transition`](crate::transition()) of its position and size moves it to another child,
    /// but does not hold it back where the child itself moves.
    pub fn mark(mut self: Rc<Self>, at: usize, mark: Element) -> Rc<Self> {
        Rc::make_mut(&mut self).mark = Some((at, mark.key("mark")));
        self
    }
}

impl Widget for Flex {
    fn common(&self) -> &Common {
        &self.common
    }

    fn common_mut(&mut self) -> &mut Common {
        &mut self.common
    }

    fn build(&self, _: &mut ViewCx) -> Built {
        let kind = Kind::Flex {
            direction: self.direction,
            wraps: self.wraps,
            title_bar: self.title_bar,
            children: self.children.clone(),
            mark: self.mark.clone(),
        };
        Built::spec(kind, self.look.clone(), self.interaction.clone())
    }
}

#[derive(Clone)]
pub struct Text {
    common: Common,
    look: Look,
    interaction: Interaction,
    text: SharedText,
    plain: bool,
    max_lines: Option<usize>,
    trim: bool,
    access_key: Option<char>,
}

impl_widget!(Text);

/// Text, wrapped into lines where it lacks room. With a [`rich_text`](crate::rich_text), parts
/// of it look different.
pub fn text(text: impl IntoText) -> Rc<Text> {
    Rc::new(Text {
        common: Common {
            layout: Layout {
                shrink: Some(1.0),
                ..Layout::default()
            },
            ..Common::default()
        },
        look: Look::default(),
        interaction: Interaction::default(),
        text: text.into_text(),
        plain: false,
        max_lines: None,
        trim: false,
        access_key: None,
    })
}

impl Text {
    /// Whether to leave out the colors that parts of the text have of their own, such as where
    /// it shows that it is disabled.
    pub fn without_colors(mut self: Rc<Self>, without: bool) -> Rc<Self> {
        Rc::make_mut(&mut self).plain = without;
        self
    }

    /// Shows at most `lines` lines, the last ending with "…" where the text goes on.
    pub fn max_lines(mut self: Rc<Self>, lines: usize) -> Rc<Self> {
        Rc::make_mut(&mut self).max_lines = Some(lines.max(1));
        self
    }

    /// Makes the box reach from the top of the first line's capitals to the last line's
    /// baseline, to line letters up with what is beside them. What goes beyond is still drawn.
    pub fn trim(mut self: Rc<Self>) -> Rc<Self> {
        Rc::make_mut(&mut self).trim = true;
        self
    }

    /// Shows which key is the [access key](MenuItem::access_key) of what the text names, with a
    /// line under it while the keyboard is used for menus. A key that is not in the text follows
    /// it in parentheses. Where access keys do nothing, the text stays as it is.
    pub fn access_key(mut self: Rc<Self>, key: Option<char>) -> Rc<Self> {
        Rc::make_mut(&mut self).access_key = key;
        self
    }
}

/// Where `key` is in `text`, preferably at the start of a word, with it added if it is not there.
fn mark_access_key(content: &mut SharedText, key: char) -> Range<usize> {
    let text = content.as_str();
    let is_key = |c: char| c.to_lowercase().eq(key.to_lowercase());
    let mut found: Option<Range<usize>> = None;
    let mut in_word = false;
    for (at, c) in text.char_indices() {
        if is_key(c) && (!in_word || found.is_none()) {
            found = Some(at..at + c.len_utf8());
            if !in_word {
                break;
            }
        }
        in_word = c.is_alphanumeric();
    }
    if let Some(found) = found {
        return found;
    }
    let shown: String = key.to_uppercase().collect();
    let at = text.trim_end_matches(['…', '.']).len();
    *content = RichText::with_added(&**content, at, &format!("({shown})")).into_text();
    at + 1..at + 1 + shown.len()
}

impl Widget for Text {
    fn common(&self) -> &Common {
        &self.common
    }

    fn common_mut(&mut self) -> &mut Common {
        &mut self.common
    }

    fn build(&self, cx: &mut ViewCx) -> Built {
        let mut text = Rc::clone(&self.text);
        let key = self.access_key.filter(|_| cx.tree.has_access_keys());
        let access_key = key.map(|key| mark_access_key(&mut text, key));
        let kind = Kind::Text {
            text,
            plain: self.plain,
            max_lines: self.max_lines,
            trim: self.trim,
            access_key,
        };
        Built::spec(kind, self.look.clone(), self.interaction.clone())
    }
}

#[derive(Clone)]
pub struct IconElement {
    common: Common,
    look: Look,
    interaction: Interaction,
    icon: Icon,
}

impl_widget!(IconElement);

/// A square with `icon` in it, in the color of text. Its sides are a little longer than the text
/// size, as icons leave a margin in it. In a box of another size, the icon is as large as fits,
/// in the middle.
pub fn icon(icon: Icon) -> Rc<IconElement> {
    Rc::new(IconElement {
        common: Common::default(),
        look: Look::default(),
        interaction: Interaction::default(),
        icon,
    })
}

impl Widget for IconElement {
    fn common(&self) -> &Common {
        &self.common
    }

    fn common_mut(&mut self) -> &mut Common {
        &mut self.common
    }

    fn build(&self, _: &mut ViewCx) -> Built {
        Built::spec(
            Kind::Icon(self.icon),
            self.look.clone(),
            self.interaction.clone(),
        )
    }
}

#[derive(Clone)]
pub struct ImageElement {
    common: Common,
    look: Look,
    interaction: Interaction,
    image: Image,
    placing: Placing,
}

impl_widget!(ImageElement);

/// A picture, of its own size unless the width or height is set; of one alone, the other follows.
/// It takes no room and shows nothing until it is read, which
/// [`image_status`](ViewCx::image_status) tells.
pub fn image(image: Image) -> Rc<ImageElement> {
    Rc::new(ImageElement {
        common: Common::default(),
        look: Look::default(),
        interaction: Interaction::default(),
        image,
        placing: Placing::default(),
    })
}

impl ImageElement {
    /// How the picture fills a box of another shape. Without it, that is [`Fit::Contain`].
    pub fn fit(mut self: Rc<Self>, fit: Fit) -> Rc<Self> {
        Rc::make_mut(&mut self).placing.fit = fit;
        self
    }

    /// Where the picture lies in a box it does not fill, or what of it shows where it goes beyond:
    /// from 0 at the left and the top to 1 at the right and the bottom. Without it, that is the
    /// middle.
    pub fn anchor(mut self: Rc<Self>, x: f32, y: f32) -> Rc<Self> {
        Rc::make_mut(&mut self).placing.anchor = Point { x, y };
        self
    }

    /// Shows the pixels as squares where the picture is enlarged.
    pub fn pixelated(mut self: Rc<Self>) -> Rc<Self> {
        Rc::make_mut(&mut self).placing.pixelated = true;
        self
    }
}

impl Widget for ImageElement {
    fn common(&self) -> &Common {
        &self.common
    }

    fn common_mut(&mut self) -> &mut Common {
        &mut self.common
    }

    fn build(&self, _: &mut ViewCx) -> Built {
        let kind = Kind::Image(self.image.clone(), self.placing);
        Built::spec(kind, self.look.clone(), self.interaction.clone())
    }
}

#[derive(Clone)]
pub struct Empty(Common);

/// Shows nothing and takes no room, not even a gap, but keeps its place among its siblings.
pub fn empty() -> Rc<Empty> {
    Rc::new(Empty(Common::default()))
}

impl Widget for Empty {
    fn common(&self) -> &Common {
        &self.0
    }

    fn common_mut(&mut self) -> &mut Common {
        &mut self.0
    }

    fn build(&self, _: &mut ViewCx) -> Built {
        Built::node(Kind::Empty)
    }
}

#[derive(Clone)]
pub struct Canvas {
    common: Common,
    look: Look,
    interaction: Interaction,
    draw: DrawFn,
}

impl_widget!(Canvas);

/// A box that `draw` draws in, given its size. It has no size of its own. It is drawn anew with
/// each view that places it.
pub fn canvas(draw: impl Fn(&mut Painter, Size) + 'static) -> Rc<Canvas> {
    Rc::new(Canvas {
        common: Common::default(),
        look: Look::default(),
        interaction: Interaction::default(),
        draw: Rc::new(draw),
    })
}

impl Widget for Canvas {
    fn common(&self) -> &Common {
        &self.common
    }

    fn common_mut(&mut self) -> &mut Common {
        &mut self.common
    }

    fn build(&self, _: &mut ViewCx) -> Built {
        Built::spec(
            Kind::Canvas(Rc::clone(&self.draw)),
            self.look.clone(),
            self.interaction.clone(),
        )
    }
}

#[derive(Clone)]
pub struct Surface {
    common: Common,
    look: Look,
    interaction: Interaction,
    source: Rc<dyn SurfaceSource>,
    placing: Placing,
}

impl_widget!(Surface);

/// Shows the frames `source` has, without running a view for each. It has no size of its own.
/// Keep the source rather than make it in a view.
pub fn surface<S: SurfaceSource>(source: &Rc<S>) -> Rc<Surface> {
    Rc::new(Surface {
        common: Common::default(),
        look: Look::default(),
        interaction: Interaction::default(),
        source: Rc::<S>::clone(source),
        placing: Placing::default(),
    })
}

impl Surface {
    /// How a frame fills a box of another shape. Without it, that is [`Fit::Contain`]. Its own
    /// size is a physical pixel for each of its pixels.
    pub fn fit(mut self: Rc<Self>, fit: Fit) -> Rc<Self> {
        Rc::make_mut(&mut self).placing.fit = fit;
        self
    }

    /// Where a frame lies in a box it does not fill, or what of it shows where it goes beyond:
    /// from 0 at the left and the top to 1 at the right and the bottom. Without it, that is the
    /// middle.
    pub fn anchor(mut self: Rc<Self>, x: f32, y: f32) -> Rc<Self> {
        Rc::make_mut(&mut self).placing.anchor = Point { x, y };
        self
    }

    /// Shows the pixels as squares where a frame is enlarged.
    pub fn pixelated(mut self: Rc<Self>) -> Rc<Self> {
        Rc::make_mut(&mut self).placing.pixelated = true;
        self
    }
}

impl Widget for Surface {
    fn common(&self) -> &Common {
        &self.common
    }

    fn common_mut(&mut self) -> &mut Common {
        &mut self.common
    }

    fn build(&self, _: &mut ViewCx) -> Built {
        Built::spec(
            Kind::Surface(Rc::clone(&self.source), self.placing),
            self.look.clone(),
            self.interaction.clone(),
        )
    }
}
