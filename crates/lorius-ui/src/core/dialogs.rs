/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

//! Dialogs, and how they open and close. The tree keeps one that a handler opened on the
//! component the handler is of, and one that shows a state on the element that says so.

use std::cell::OnceCell;
use std::hash::Hash;
use std::rc::Rc;

use lorius_gfx::Color;

use crate::core::app::{Token, WindowHandle, request_close};
use crate::core::component::{EventCx, ViewCx};
use crate::core::element::{
    CloseHandler, Common, Element, Interaction, IntoElement, Kind, Placed, Spec, Unshare, hash_of,
};
use crate::core::events::CloseRequest;
use crate::core::popover::{Form, PopoverSpec};
use crate::core::state::{ComponentId, State};
use crate::core::style::{Layout, Look};
use crate::core::tree::{Place, Tree};
use crate::files::picker::PickerSpec;

/// Makes something for each view.
type Making<T> = dyn Fn(&mut ViewCx) -> T;

pub struct DialogSpec {
    /// `None` for an alert.
    title: Option<String>,
    modal: bool,
    scrim: Option<Rc<Making<Color>>>,
    layout: Layout,
    on_close_request: Option<CloseHandler>,
    key: Option<u64>,
    handle: WindowHandle,
    content: Rc<Making<Element>>,
}

impl DialogSpec {
    fn new<E: IntoElement>(
        title: Option<String>,
        content: impl Fn(&mut ViewCx) -> E + 'static,
    ) -> Self {
        Self {
            modal: title.is_none(),
            title,
            scrim: None,
            layout: Layout::default(),
            on_close_request: None,
            key: None,
            handle: WindowHandle::new(),
            content: Rc::new(move |cx| content(cx).into_element()),
        }
    }
}

impl DialogSpec {
    /// Whether both are dialogs or both alerts.
    fn is_like(&self, other: &Self) -> bool {
        self.title.is_some() == other.title.is_some()
    }
}

/// Something to work on beside the window; made by [`dialog`].
pub struct Dialog(DialogSpec);

/// A question or a notice to answer first; made by [`alert`].
pub struct Alert(DialogSpec);

/// What `content` makes in a window of its own titled `title`, which stays over the window it
/// is opened from and goes with that. It is in the middle of it at first, and the user can move
/// it and go on with the window, unless it is [`modal`](Dialog::modal). Open it with
/// [`EventCx::open`] or [`opens`](crate::ElementExt::opens). `content` runs again with each view
/// while it is open.
///
/// The system's close button lies over the top of the content, which counts to the dialog's
/// safe area; put the title there with a [`title_bar`](crate::title_bar).
///
/// The focus moves to its first text field, or to the dialog itself. Wherever it is in there,
/// Enter sends [`Confirm`](crate::action::Confirm), which presses what
/// [`confirms`](crate::InteractExt::confirms); Space presses what has the focus. Escape and the
/// close button close it, unless [`on_close_request`](Dialog::on_close_request) keeps it. It is
/// as large as its content, unless a width is set.
pub fn dialog<E: IntoElement>(
    title: impl Into<String>,
    content: impl Fn(&mut ViewCx) -> E + 'static,
) -> Dialog {
    Dialog(DialogSpec::new(Some(title.into()), content))
}

/// What `content` makes over the middle of the window, which takes no input until it is closed.
/// It has no title and no close button, and stays where it is. For all else it is as a
/// [`dialog`].
pub fn alert<E: IntoElement>(content: impl Fn(&mut ViewCx) -> E + 'static) -> Alert {
    Alert(DialogSpec::new(None, content))
}

impl Dialog {
    /// Has the window take no input until the dialog is closed.
    pub fn modal(mut self) -> Self {
        self.0.modal = true;
        self
    }
}

impl Alert {
    /// Covers the window with a color for as long as the alert is open.
    pub fn scrim(mut self, color: impl Fn(&mut ViewCx) -> Color + 'static) -> Self {
        self.0.scrim = Some(Rc::new(color));
        self
    }
}

macro_rules! impl_dialog {
    ($type:ty) => {
        impl $type {
            /// Makes `handle` name it. [`EventCx::open`] with one that names another of its kind,
            /// open over the same window, has that come to the front as this one instead: it
            /// stays where it is, and components of the same type keep their state. Anything
            /// else that `handle` names closes.
            pub fn track(mut self, handle: &WindowHandle) -> Self {
                self.0.handle = handle.clone();
                self
            }

            /// Has the content start anew where it takes the place of that with another key.
            pub fn key(mut self, key: impl Hash) -> Self {
                self.0.key = Some(hash_of(key));
                self
            }

            pub fn width(mut self, width: f32) -> Self {
                self.0.layout.width = Some(width);
                self
            }

            pub fn min_width(mut self, width: f32) -> Self {
                self.0.layout.min_width = Some(width);
                self
            }

            pub fn max_width(mut self, width: f32) -> Self {
                self.0.layout.max_width = Some(width);
                self
            }

            /// Runs when the user asks to close it, or the window or the app with it. Returning
            /// false keeps it, as to ask first.
            pub fn on_close_request(
                mut self,
                handler: impl Fn(CloseRequest, &mut EventCx) -> bool + 'static,
            ) -> Self {
                self.0.on_close_request = Some(Rc::new(handler));
                self
            }
        }

        impl Sealed for $type {}

        impl Open for $type {
            fn open(self, cx: &mut EventCx) -> WindowHandle {
                cx.open_over(self.into_openable())
            }
        }

        impl OpenFrom for $type {
            fn into_openable(self) -> Openable {
                Openable::Dialog(Rc::new(self.0))
            }
        }
    };
}

impl_dialog!(Dialog);
impl_dialog!(Alert);

pub trait Sealed {}

/// What [`EventCx::open`] opens: a [`window`](crate::window()), a [`dialog`], an [`alert`], a
/// [`file_picker`](crate::file_picker) or a [`save_picker`](crate::save_picker).
#[diagnostic::on_unimplemented(
    message = "`{Self}` is nothing to open",
    note = "`window(…)`, `dialog(…)`, `alert(…)`, `file_picker(…)` and `save_picker(…)` are"
)]
pub trait Open: Sealed {
    #[doc(hidden)]
    fn open(self, cx: &mut EventCx) -> WindowHandle;
}

/// What [`opens`](crate::ElementExt::opens) opens as well: all but a [`window`](crate::window()).
#[diagnostic::on_unimplemented(
    message = "`{Self}` cannot be open for as long as a state says",
    note = "dialogs, alerts and file pickers can; a window opens with `cx.open(…)`"
)]
pub trait OpenFrom: Open {
    #[doc(hidden)]
    fn into_openable(self) -> Openable;
}

/// What opens over a window and goes with it.
#[derive(Clone)]
pub enum Openable {
    Dialog(Rc<DialogSpec>),
    Picker(Rc<PickerSpec>),
}

/// What a handler asked for.
pub(crate) struct Asked {
    what: Openable,
    token: Token,
}

/// A dialog bound to a state, as a view said it.
#[derive(Clone)]
pub(crate) struct Bound {
    /// The dialog, while there is to be one.
    show: Rc<Making<Option<Openable>>>,
    /// Tells the state that the dialog closed.
    closed: Rc<dyn Fn()>,
}

impl Bound {
    pub(crate) fn when(shown: &State<bool>, what: impl OpenFrom) -> Self {
        let what = what.into_openable();
        let (shown, closed) = (shown.clone(), shown.clone());
        Self {
            show: Rc::new(move |cx| cx.read(&shown).then(|| what.clone())),
            closed: Rc::new(move || closed.set(false)),
        }
    }
}

pub(crate) enum Opener {
    Handler,
    /// The place among those of the element, and what tells the state.
    State(usize, Rc<dyn Fn()>),
}

impl Opener {
    pub(crate) fn is_at(&self, place: usize) -> bool {
        matches!(self, Self::State(at, _) if *at == place)
    }

    pub(crate) fn is_past(&self, count: usize) -> bool {
        matches!(self, Self::State(at, _) if *at >= count)
    }
}

pub(crate) struct OpenDialog {
    spec: Rc<DialogSpec>,
    token: Token,
    pub(crate) popover: usize,
    opener: Opener,
}

/// Where the focus was as a dialog opened, to give it back.
#[derive(Clone, Copy)]
pub(crate) struct Back {
    pub(crate) node: usize,
    /// The dialog that was in, to fall back to.
    pub(crate) dialog: Option<usize>,
}

impl Back {
    /// Goes on without node `gone`. Returns false when nothing is left of it.
    pub(crate) fn stays_without(&mut self, gone: usize) -> bool {
        self.dialog.take_if(|dialog| *dialog == gone);
        if self.node == gone
            && let Some(dialog) = self.dialog
        {
            self.node = dialog;
        }
        self.node != gone
    }
}

impl EventCx {
    /// Opens `what` once the handler returns. All but a window goes with the component the
    /// handler is in, or for one in a menu, the component the menu was opened from.
    pub fn open(&mut self, what: impl Open) -> WindowHandle {
        what.open(self)
    }

    pub(crate) fn open_over(&mut self, what: Openable) -> WindowHandle {
        let handle = match &what {
            Openable::Dialog(spec) => spec.handle.clone(),
            Openable::Picker(spec) => spec.handle.clone(),
        };
        let token = handle.claim();
        self.dialogs.push(Asked { what, token });
        handle
    }
}

impl Tree {
    /// The node that what a handler of node `from` asks for comes from: that, or what the menu
    /// it is in was opened from.
    pub(crate) fn origin(&self, from: Option<usize>) -> Option<usize> {
        let from = from.filter(|&from| self.is_live(from));
        let from = from.or(self.focus).or(self.root)?;
        let path = self.path_to(from);
        let dialog = path.iter().rposition(|&i| self.is_dialog(i));
        let mut inside = path[dialog.map_or(0, |at| at + 1)..].iter();
        // A menu is gone by the time the dialog shows.
        let menu = inside.find(|&&i| self.how(i).is_some());
        let opener = menu.and_then(|&menu| self.node(menu).parent);
        Some(opener.unwrap_or(from))
    }

    /// Opens what handlers of node `origin` asked for, to go with the component of node `host`.
    pub(crate) fn show_dialogs(&mut self, origin: Option<Place>, host: usize, asked: Vec<Asked>) {
        for Asked { what, mut token } in asked {
            let spec = match what {
                Openable::Dialog(spec) => spec,
                Openable::Picker(spec) => {
                    self.show_picker(origin, host, spec, token);
                    continue;
                }
            };
            match self.dialog_named(&token) {
                Some(open) if self.becomes(open, &spec) => {
                    self.replace_dialog(open, host, spec);
                    continue;
                }
                Some(open) => self.close_dialog(open),
                // It stands for something of another window, or for what has closed.
                None if token.get() => {
                    request_close(std::mem::take(&mut token));
                    spec.handle.name(&token);
                }
                None => {}
            }
            let host = Some(host).filter(|&host| self.is_live(host)).or(self.root);
            if let Some((host, owner)) =
                host.and_then(|host| Some((host, self.component_of(host)?)))
            {
                self.open_dialog(host, owner, spec, token, Opener::Handler);
                self.check_focus();
            }
        }
    }

    pub(crate) fn dialog_named(&self, token: &Token) -> Option<usize> {
        let mut dialogs = self.nodes.iter().flatten().flat_map(|node| &node.dialogs);
        let named = dialogs.find(|dialog| Rc::ptr_eq(&dialog.token, token));
        named.map(|dialog| dialog.popover)
    }

    /// Whether dialog `index` can go on as what a handler asks for.
    fn becomes(&self, index: usize, spec: &DialogSpec) -> bool {
        let host = self.node(index).parent;
        let mut dialogs = host.into_iter().flat_map(|host| &self.node(host).dialogs);
        dialogs.any(|dialog| {
            dialog.popover == index
                && matches!(dialog.opener, Opener::Handler)
                && dialog.spec.is_like(spec)
        })
    }

    /// Has dialog `index` go on as `spec` says, on top and with the keyboard, and as one of the
    /// component of node `host`.
    fn replace_dialog(&mut self, index: usize, host: usize, spec: Rc<DialogSpec>) {
        let Some(before) = self.node(index).parent else {
            return;
        };
        let inside = |tree: &Self, node| tree.path_to(node).contains(&index);
        let stays = !self.is_live(host) || inside(self, host);
        let host = if stays { before } else { host };
        let Some(owner) = self.component_of(host) else {
            return;
        };
        let back = self.back().filter(|back| !inside(self, back.node));
        self.dialog_returns.extend(back.map(|back| (index, back)));
        let dialogs = &mut self.node_mut(before).dialogs;
        let Some(at) = dialogs.iter().position(|dialog| dialog.popover == index) else {
            return;
        };
        let mut dialog = dialogs.remove(at);
        dialog.spec = Rc::clone(&spec);
        self.node_mut(host).dialogs.push(dialog);
        self.place_dialog(host, owner, &spec, Some(index));
        let kept = self.kept_focus.get(&Some(index));
        if kept.is_some_and(|&kept| kept != index) {
            self.take_key(Some(index));
        } else {
            self.raise(index);
            self.popover_opened = Some(index);
        }
        self.check_focus();
    }

    /// Where the focus is, for a dialog to give it back.
    fn back(&mut self) -> Option<Back> {
        // This may run while views are matched, when the tree cannot be walked from its root.
        let focus = self.focus.filter(|&focus| self.is_live(focus));
        let back = focus.or(self.keyed).map(|node| Back {
            node,
            dialog: self.dialog_around(node),
        });
        back.or(self.dialog_left.take())
    }

    fn open_dialog(
        &mut self,
        host: usize,
        owner: ComponentId,
        spec: Rc<DialogSpec>,
        token: Token,
        opener: Opener,
    ) {
        token.set(true);
        let back = self.back();
        let popover = self.place_dialog(host, owner, &spec, None);
        self.dialog_returns.extend(back.map(|back| (popover, back)));
        self.node_mut(host).dialogs.push(OpenDialog {
            spec,
            token,
            popover,
            opener,
        });
    }

    fn place_dialog(
        &mut self,
        host: usize,
        owner: ComponentId,
        spec: &DialogSpec,
        old: Option<usize>,
    ) -> usize {
        let style = self.text_style_of(owner);
        let uses = OnceCell::new();
        let mut cx = ViewCx {
            tree: self,
            id: owner,
            uses: &uses,
        };
        let form = Form::Dialog {
            title: spec.title.clone(),
            modal: spec.modal,
            scrim: spec.scrim.as_ref().map(|scrim| scrim(&mut cx)),
        };
        let mut content = (spec.content)(&mut cx);
        if spec.key.is_some() {
            let common = Unshare::unshare(&mut content).common_mut();
            common.key = Some(hash_of((spec.key, common.key)));
        }
        let made = Spec {
            kind: Kind::Popover(PopoverSpec {
                form,
                on_dismiss: None,
                content,
            }),
            common: Common {
                layout: spec.layout.clone(),
                ..Common::default()
            },
            look: Look::default(),
            interaction: Interaction {
                on_close_request: spec.on_close_request.clone(),
                ..Interaction::default()
            },
            widget: None,
            placed: Some(Placed {
                element: None,
                inherited: style,
                owner,
                uses,
                stale: false,
            }),
        };
        let popover = self.reconcile_spec(made, old, style, Some(owner));
        self.node_mut(popover).parent = Some(host);
        popover
    }

    /// Gives the dialogs that handlers opened on the component of node `host` the content its new
    /// view says.
    pub(crate) fn refresh_dialogs(&mut self, host: usize) {
        let Some(owner) = self.component_of(host) else {
            return;
        };
        for at in 0..self.node(host).dialogs.len() {
            let dialog = &self.node(host).dialogs[at];
            if let Opener::Handler = dialog.opener {
                let (spec, popover) = (Rc::clone(&dialog.spec), dialog.popover);
                self.place_dialog(host, owner, &spec, Some(popover));
            }
        }
    }

    /// Has node `host` show of the dialogs in `bound` what their states say.
    pub(crate) fn reconcile_bound(&mut self, host: usize, bound: Vec<Bound>, owner: ComponentId) {
        let count = bound.len();
        for (place, Bound { show, closed }) in bound.into_iter().enumerate() {
            // Kept with the host, as there may be no dialog to keep it.
            let uses = self.uses_of(host);
            let what = show(&mut ViewCx {
                tree: self,
                id: owner,
                uses: &uses,
            });
            let (spec, picker) = match what {
                Some(Openable::Dialog(spec)) => (Some(spec), None),
                Some(Openable::Picker(spec)) => (None, Some(spec)),
                None => (None, None),
            };
            self.reconcile_picker(host, place, picker, &closed);
            let mut dialogs = self.node(host).dialogs.iter();
            let at = dialogs.position(|dialog| dialog.opener.is_at(place));
            let open = at.map(|at| &self.node(host).dialogs[at]);
            let Some(spec) = spec else {
                if let Some(popover) = open.map(|open| open.popover) {
                    self.close_quietly(popover);
                }
                continue;
            };
            match (at, open) {
                (Some(at), Some(open)) if open.spec.is_like(&spec) => {
                    let popover = open.popover;
                    if !open.spec.handle.is(&spec.handle) {
                        spec.handle.name(&open.token);
                    }
                    self.place_dialog(host, owner, &spec, Some(popover));
                    let open = &mut self.node_mut(host).dialogs[at];
                    open.spec = spec;
                    open.opener = Opener::State(place, closed);
                }
                (_, open) => {
                    if let Some(popover) = open.map(|open| open.popover) {
                        self.close_quietly(popover);
                    }
                    let token = Token::default();
                    spec.handle.close();
                    spec.handle.name(&token);
                    self.open_dialog(host, owner, spec, token, Opener::State(place, closed));
                }
            }
        }
        let dialogs = self.node(host).dialogs.iter();
        let left = dialogs.filter(|dialog| dialog.opener.is_past(count));
        for popover in left.map(|dialog| dialog.popover).collect::<Vec<_>>() {
            self.close_quietly(popover);
        }
        self.close_pickers_past(host, count);
    }

    /// Closes dialog `index` without asking it, and gives the focus back.
    pub(crate) fn close_dialog(&mut self, index: usize) {
        if let Some(Opener::State(_, closed)) = self.close_quietly(index) {
            closed();
        }
        self.check_focus();
    }

    /// Closes dialog `index` without telling its state. [`check_focus`](Self::check_focus) gives
    /// the focus back.
    fn close_quietly(&mut self, index: usize) -> Option<Opener> {
        let host = self.node(index).parent?;
        let dialogs = &mut self.node_mut(host).dialogs;
        let at = dialogs.iter().position(|d| d.popover == index)?;
        let opener = dialogs.remove(at).opener;
        let back = self.dialog_returns.remove(&index);
        let dialog = back.and_then(|back| back.dialog);
        // The user may have gone on there since.
        let kept = self.kept_focus.get(&dialog);
        let back = kept.map(|&node| Back { node, dialog }).or(back);
        let had_key = self.keyed == Some(index);
        self.take_away(index);
        if had_key {
            self.dialog_left = back;
        }
        Some(opener)
    }

    /// Of what is in dialog `index`, the first that Enter presses.
    pub(crate) fn confirming(&self, index: usize) -> Option<usize> {
        let node = self.node(index);
        if node.on.confirms && !node.is_disabled() {
            return Some(index);
        }
        let shows = |&&i: &&usize| !self.is_popover(i) && !self.is_hidden(i);
        let mut inside = node.children.iter().filter(shows);
        inside.find_map(|&child| self.confirming(child))
    }
}

#[cfg(all(test, feature = "automation"))]
mod tests {
    use std::time::Duration;

    use crate::automation::{TestApp, open};
    use crate::core::geometry::RectExt;
    use crate::platform::{Button, Event, Pointer, PointerButton, WindowEvent, WindowId};
    use crate::*;

    const WINDOW: WindowId = WindowId(0);

    struct Page;

    impl Component for Page {
        type State = ();

        fn init(&self, _: &mut InitCx) {}

        fn view(&self, _: &(), _: &mut ViewCx) -> Element {
            let field = |label: &str| text_input("").label(label).size(80.0, 20.0);
            let bar = || title_bar([text("Title")]).label("bar").height(28.0);
            column([
                field("page"),
                row([text("Find")]).on_press(move |cx| {
                    cx.open(dialog("Find", move |_| column([bar(), field("found")])));
                }),
                row([text("Modal")]).on_press(move |cx| {
                    cx.open(dialog("Modal", move |_| field("named").safe_area()).modal());
                }),
                row([text("Alert")]).on_press(move |cx| {
                    cx.open(alert(move |_| bar()));
                }),
                title_bar([text("Page")]).label("page bar").height(28.0),
            ])
        }
    }

    fn show() -> TestApp {
        open(Page, 300.0, 200.0)
    }

    fn key(app: &TestApp) -> WindowId {
        app.platform().key().unwrap_or(WINDOW)
    }

    /// Has the user turn to `surface`.
    fn turn_to(app: &mut TestApp, surface: WindowId) {
        let event = WindowEvent::BecameKey;
        let window = surface;
        app.platform().send(Event::Window { window, event });
        app.advance(Duration::ZERO);
    }

    #[test]
    fn the_keyboard_goes_where_the_focus_is() {
        let mut app = show();
        app.find("button 'Find'").click();
        let panel = app.panels()[0];
        assert_eq!(key(&app), panel);
        assert_eq!(app.platform().blocked(), []);
        app.find("'page'").click();
        assert_eq!(key(&app), WINDOW);
        app.find("'found'").click();
        assert_eq!(key(&app), panel);
        app.key("escape");
        assert_eq!(key(&app), WINDOW);
    }

    #[test]
    fn the_focus_goes_where_the_user_turns_to() {
        let mut app = show();
        app.find("'page'").click();
        app.find("button 'Find'").click();
        app.find("'page'").click();
        let panel = app.panels()[0];
        turn_to(&mut app, panel);
        assert!(app.find("'found'").is("focused"));
        turn_to(&mut app, WINDOW);
        assert!(app.find("'page'").is("focused"));
    }

    #[test]
    fn what_a_modal_dialog_covers_is_blocked() {
        for (opener, role) in [
            ("button 'Modal'", "dialog 'Modal'"),
            ("button 'Alert'", "alert"),
        ] {
            let mut app = show();
            app.find("button 'Find'").click();
            let below = app.panels()[0];
            app.find(opener).click();
            let above = *app.panels().iter().find(|&&panel| panel != below).unwrap();
            assert_eq!(app.platform().blocked(), [WINDOW, below]);
            assert_eq!(key(&app), above);
            turn_to(&mut app, WINDOW);
            assert_eq!(key(&app), above, "it takes the keyboard back");
            app.key("escape");
            assert_eq!(app.count(role), 0);
            assert_eq!(app.platform().blocked(), []);
        }
    }

    /// A page with a button to open the dialog `handle` names, and one over it.
    struct Tracked(WindowHandle);

    impl Component for Tracked {
        type State = State<i32>;

        fn init(&self, _: &mut InitCx) -> State<i32> {
            state(0)
        }

        fn view(&self, opened: &State<i32>, _: &mut ViewCx) -> Element {
            let field = |label: &str| text_input("").label(label).size(80.0, 20.0);
            let (handle, opened) = (self.0.clone(), opened.clone());
            column([
                field("page"),
                row([text("Track")]).on_press(move |cx| {
                    opened.update(|opened| *opened += 1);
                    let content =
                        move |_: &mut ViewCx| column([field("a"), field("b")]).safe_area();
                    cx.open(dialog(format!("{}", opened.get()), content).track(&handle));
                }),
                row([text("Over")]).on_press(move |cx| {
                    cx.open(dialog("Over", move |_| field("c").safe_area()));
                }),
                row([text("Alert")]).on_press(move |cx| {
                    cx.open(alert(move |_| field("d")));
                }),
            ])
        }
    }

    #[test]
    fn a_dialog_comes_to_the_front_with_the_keyboard() {
        let handle = WindowHandle::new();
        let mut app = open(Tracked(handle.clone()), 300.0, 200.0);
        handle.activate();
        app.advance(Duration::ZERO);
        assert_eq!(app.platform().activated(), None, "it names nothing yet");
        app.find("button 'Track'").click();
        let panel = app.panels()[0];
        app.find("'b'").click();
        app.find("button 'Over'").click();
        assert_ne!(key(&app), panel);
        handle.activate();
        app.advance(Duration::ZERO);
        assert_eq!(app.platform().activated(), Some(panel));
        assert_eq!(key(&app), panel);
        assert!(app.find("'b'").is("focused"));
        app.find("'page'").click();
        app.key("tab");
        app.key("space");
        assert_eq!(app.panels().len(), 2, "no other one opens");
        assert_eq!(app.platform().titled(), Some((panel, "2".into())));
        assert_eq!(key(&app), panel);
        assert!(app.find("'b'").is("focused"));
        app.key("escape");
        assert_eq!(key(&app), WINDOW);
        assert!(app.find("button 'Track'").is("focused"));
    }

    #[test]
    fn what_blocks_a_dialog_keeps_the_keyboard() {
        let handle = WindowHandle::new();
        let mut app = open(Tracked(handle.clone()), 300.0, 200.0);
        app.find("button 'Track'").click();
        let panel = app.panels()[0];
        app.find("button 'Over'").click();
        app.find("button 'Alert'").click();
        let above = key(&app);
        handle.activate();
        app.advance(Duration::ZERO);
        assert_eq!(app.platform().raised(), [panel, above]);
        assert_eq!(app.platform().activated(), Some(above));
        assert_eq!(key(&app), above);
        assert!(app.find("'d'").is("focused"));
    }

    #[test]
    fn what_a_dialog_blocks_can_still_be_moved() {
        let mut app = show();
        app.find("button 'Find'").click();
        let below = app.panels()[0];
        let found = app.find("dialog 'Find'").frame();
        let bar = app.find("'bar'").frame().center();
        let in_below = lorius_gfx::Point {
            x: bar.x - found.x,
            y: bar.y - found.y,
        };
        let in_window = app.find("'page bar'").frame().center();
        let field = app.find("'page'").frame().center();
        app.find("button 'Alert'").click();
        let above = key(&app);
        for (window, position, count, dragged) in [
            (WINDOW, in_window, 1, true),
            (WINDOW, in_window, 2, false),
            (WINDOW, field, 1, false),
            (below, in_below, 1, true),
        ] {
            let event = WindowEvent::PointerDown(PointerButton {
                pointer: Pointer::mouse(position),
                button: Button::Primary,
                modifiers: Modifiers::default(),
                count,
            });
            app.platform().send(Event::Window { window, event });
            app.advance(Duration::ZERO);
            assert_eq!(app.platform().dragged(), dragged.then_some(window));
            assert_eq!(key(&app), above);
        }
    }

    #[test]
    fn an_alert_stays_where_it_is() {
        for (opener, drags) in [("button 'Alert'", false), ("button 'Find'", true)] {
            let mut app = show();
            app.find(opener).click();
            let bar = app.find("'bar'").frame().center();
            assert_eq!(app.first_window().tree.drags_window(bar), drags, "{opener}");
        }
    }
}
