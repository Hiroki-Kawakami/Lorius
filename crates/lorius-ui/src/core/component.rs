/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

use std::any::{Any, TypeId};
use std::cell::OnceCell;
use std::collections::VecDeque;
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use lorius_gfx::Size;

use crate::core::app::{self, Token, WindowHandle};
use crate::core::dialogs::Asked;
use crate::core::element::{Built, Common, Element, Kind, Widget};
use crate::core::focus::NodeHandle;
use crate::core::geometry::SafeArea;
use crate::core::keymap::AnyAction;
use crate::core::state::{ComponentId, State, Uses};
use crate::core::transfer::DataOffer;
use crate::core::tree::Tree;
use crate::files::work::Ask;
use crate::image::{Image, ImageStatus};
use crate::platform::{Appearance, Controls};

/// A part of a window with state of its own. Its fields are what its parent gives it; place it
/// with [`component`].
pub trait Component: 'static {
    /// What it keeps for as long as it is there.
    type State: 'static;

    /// Runs once, when the component appears.
    fn init(&self, cx: &mut InitCx) -> Self::State;

    /// Runs when the component appears, when its parent places it again, and when state it read
    /// the last time changes.
    fn view(&self, state: &Self::State, cx: &mut ViewCx) -> Element;

    /// Whether the view would come out the same as `before`'s, so that it need not run again
    /// when the parent places the component again.
    fn same(&self, before: &Self) -> bool
    where
        Self: Sized,
    {
        let _ = before;
        false
    }
}

pub(crate) trait AnyComponent {
    fn init(&self, cx: &mut InitCx) -> Rc<dyn Any>;
    fn view(&self, state: &dyn Any, cx: &mut ViewCx) -> Element;
    fn same(&self, before: &dyn AnyComponent) -> bool;
    fn as_any(&self) -> &dyn Any;
    fn component_type(&self) -> TypeId;
}

impl<C: Component> AnyComponent for C {
    fn init(&self, cx: &mut InitCx) -> Rc<dyn Any> {
        Rc::new(Component::init(self, cx))
    }

    fn view(&self, state: &dyn Any, cx: &mut ViewCx) -> Element {
        let state = state.downcast_ref().expect("state of the component");
        Component::view(self, state, cx)
    }

    fn same(&self, before: &dyn AnyComponent) -> bool {
        before
            .as_any()
            .downcast_ref::<C>()
            .is_some_and(|before| Component::same(self, before))
    }

    fn as_any(&self) -> &dyn Any {
        self
    }

    fn component_type(&self) -> TypeId {
        TypeId::of::<C>()
    }
}

#[derive(Clone)]
pub struct ComponentElement {
    common: Common,
    component: Rc<dyn AnyComponent>,
}

/// Places a component. Among its siblings it keeps its state by its position, or by its
/// [`key`](crate::ElementExt::key).
pub fn component(component: impl Component) -> Rc<ComponentElement> {
    Rc::new(ComponentElement {
        common: Common::default(),
        component: Rc::new(component),
    })
}

impl Widget for ComponentElement {
    fn common(&self) -> &Common {
        &self.common
    }

    fn common_mut(&mut self) -> &mut Common {
        &mut self.common
    }

    fn build(&self, _: &mut ViewCx) -> Built {
        Built::node(Kind::Component(Rc::clone(&self.component)))
    }
}

/// Given to [`Component::init`].
pub struct InitCx<'a> {
    pub(crate) tree: &'a mut Tree,
    pub(crate) id: ComponentId,
}

impl InitCx<'_> {
    /// The value of type `T` the nearest component above provides.
    pub fn find<T: 'static>(&self) -> Option<Rc<T>> {
        self.tree.find(self.id).map(|(_, value)| value)
    }

    /// Makes `value` the one the components below find for its type. An `Rc<T>` given here is
    /// not found as a `T`.
    pub fn provide<T: PartialEq + 'static>(&mut self, value: T) {
        self.tree.provide(self.id, value);
    }

    /// Runs `run` every `period`, first after one, before a frame of the window. A late frame
    /// runs it once.
    pub fn interval(&mut self, period: Duration, run: impl FnMut() + 'static) {
        self.tree.add_interval(self.id, period, Box::new(run));
    }

    /// A handle that names no element until a view [`track`](crate::ElementExt::track)s it.
    pub fn node_handle(&self) -> NodeHandle {
        NodeHandle::new(&self.tree.requests)
    }

    pub fn window(&self) -> WindowInfo {
        self.tree.window.clone()
    }

    /// Runs `receive` before the window's next frame for each value sent from any thread.
    pub fn inbox<T: Send + 'static>(&mut self, mut receive: impl FnMut(T) + 'static) -> Sender<T> {
        let queue = Arc::new(Mutex::new(Some(VecDeque::new())));
        let (drained, closed) = (Arc::clone(&queue), Arc::clone(&queue));
        let drain = move || {
            let mut queue = drained.lock().expect("inbox");
            let values = queue.as_mut().map(std::mem::take).unwrap_or_default();
            drop(queue);
            values.into_iter().for_each(&mut receive);
        };
        let close = move || *closed.lock().expect("inbox") = None;
        self.tree
            .add_inbox(self.id, Box::new(drain), Box::new(close));
        Sender { queue }
    }
}

/// Sends values to a component from any thread.
pub struct Sender<T> {
    queue: Arc<Mutex<Option<VecDeque<T>>>>,
}

impl<T> Clone for Sender<T> {
    fn clone(&self) -> Self {
        Self {
            queue: Arc::clone(&self.queue),
        }
    }
}

impl<T> Sender<T> {
    /// Returns false once the component is gone.
    pub fn send(&self, value: T) -> bool {
        match self.queue.lock().expect("inbox").as_mut() {
            Some(queue) => {
                queue.push_back(value);
                true
            }
            None => false,
        }
    }
}

/// Given to [`Component::view`] and [`Widget::build`].
pub struct ViewCx<'a> {
    pub(crate) tree: &'a mut Tree,
    pub(crate) id: ComponentId,
    /// Made once there is something to keep.
    pub(crate) uses: &'a OnceCell<Rc<Uses>>,
}

impl ViewCx<'_> {
    fn uses(&self) -> &Rc<Uses> {
        self.uses.get_or_init(Rc::default)
    }

    /// The value of `state`; the view runs again when it changes.
    pub fn read<T: 'static>(&mut self, state: &State<T>) -> T {
        let subscriber = self.tree.subscriber(self.id, self.uses());
        self.uses().add_read(state.subscribe(subscriber));
        state.get()
    }

    /// How far `image` has come, which is read now if it was not yet; the view runs again when
    /// that changes.
    pub fn image_status(&mut self, image: &Image) -> ImageStatus {
        let image = if image.has_variants() {
            let surroundings = self.tree.surroundings.clone();
            &image.pick(self.read(&surroundings))
        } else {
            image
        };
        let entry = self.tree.images.entry(image);
        let status = self.read(entry.progress()).status(image);
        self.uses().add_read(Box::new(move || drop(entry)));
        status
    }

    /// Titles the window, in place of the title it was opened with.
    pub fn set_title(&mut self, title: impl Into<String>) {
        self.tree.title = Some(title.into());
    }

    /// Whether the element `handle` names has the focus; the view runs again when that changes.
    pub fn read_focus(&mut self, handle: &NodeHandle) -> bool {
        self.read(&handle.0.focused)
    }

    /// The value of type `T` this component or the nearest one above provides; the view runs again
    /// when that changes.
    pub fn find<T: 'static>(&self) -> Option<Rc<T>> {
        let (from, value) = self.tree.find(self.id).unzip();
        self.uses().add_found(TypeId::of::<T>(), from);
        value
    }

    /// Makes `value` the one this component and those below find for its type. An `Rc<T>` given
    /// here is not found as a `T`. When it is not equal to that of the last view, such as another
    /// theme, the window looks as this view says at once, without the
    /// [`transition`](crate::transition())s to there.
    pub fn provide<T: PartialEq + 'static>(&mut self, value: T) {
        self.tree.provide(self.id, value);
    }

    pub fn window(&self) -> WindowInfo {
        self.tree.window.clone()
    }
}

/// What a component can know of its window, as state to [`read`](ViewCx::read).
#[derive(Clone)]
pub struct WindowInfo {
    /// Of all that elements can be in, in points. Until the window has opened, it is the size
    /// that was asked for.
    pub size: State<Size>,
    /// How many pixels of the display there are to a point, along each side. Until the window
    /// has opened, it is 1.
    pub scale: State<f32>,
    pub appearance: State<Appearance>,
    /// Whether the user asks the system for less to move about. Nothing heeds it by itself.
    pub reduced_motion: State<bool>,
    /// Layout keeps clear of it with [`safe_area`](crate::ElementExt::safe_area) without
    /// running views again.
    pub safe_area: State<SafeArea>,
    /// A [`title_bar`](crate::title_bar) keeps clear of them by itself.
    pub controls: State<Controls>,
    /// Whether the system has a place outside of windows where it shows the menu bar of the app
    /// in front. [`system_menu_bar`](crate::system_menu_bar) puts one there.
    pub has_system_menu_bar: State<bool>,
}

/// Given to event handlers.
pub struct EventCx {
    /// The handler asked to close what it is in.
    pub(crate) closes: bool,
    /// That turned out to be the window.
    pub(crate) close_window: bool,
    pub(crate) end_drag: bool,
    /// By a menu, to what it was opened on.
    pub(crate) sent: Option<Rc<dyn AnyAction>>,
    pub(crate) dialogs: Vec<Asked>,
    pub(crate) files: Vec<Ask>,
    /// The node whose handler ran last; without one, where the focus is.
    pub(crate) from: Option<usize>,
    /// What a drag handler keeps for the next event of the same drag.
    pub(crate) held: Option<Held>,
    window: Token,
}

/// A value held by the pointer.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Held {
    /// The value before the drag.
    pub(crate) from: f32,
    /// The value last told.
    pub(crate) last: f32,
    /// Where the pointer took hold of it.
    pub(crate) off: f32,
    /// Whether the pointer went so far that it moves the value, for what takes clicks too.
    pub(crate) moved: bool,
}

impl EventCx {
    pub(crate) fn new(from: Option<usize>, window: &Token) -> Self {
        Self {
            closes: false,
            close_window: false,
            end_drag: false,
            sent: None,
            dialogs: Vec::new(),
            files: Vec::new(),
            from,
            held: None,
            window: Rc::clone(window),
        }
    }

    /// Closes what the element of the handler is in, once the handler returns, without asking
    /// it: in a menu, that with those it came out of, in a popover or a dialog, only that, and
    /// else the window. A popover that a view placed is asked with
    /// [`on_dismiss`](crate::Popover::on_dismiss). To close something else, keep the handle that
    /// [`open`](Self::open) returned, or see [`window_handle`](Self::window_handle).
    pub fn close(&mut self) {
        self.closes = true;
    }

    /// Names the window the handler is in, or the one of the dialog it is in.
    pub fn window_handle(&self) -> WindowHandle {
        WindowHandle::naming(&self.window)
    }

    /// Closes every window and ends the app once the handler returns, without asking them.
    pub fn quit(&mut self) {
        app::request_quit(false);
    }

    /// Puts `offer`, which may be just text, in the clipboard, in place of what is there, once the
    /// handler returns.
    pub fn copy(&mut self, offer: impl Into<DataOffer>) {
        app::request_copy(offer.into());
    }

    /// Has the app be in `language`, or for `None` in the one the user has the system in, once the
    /// handler returns. See [`App::set_languages`](crate::App::set_languages).
    pub fn set_language(&mut self, language: Option<&str>) {
        app::request_language(language);
    }

    /// In a drag handler: ends the drag though the button is still down. The element gets
    /// nothing more of it.
    pub fn end_drag(&mut self) {
        self.end_drag = true;
    }
}
