/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

//! The app: its windows, and what handlers ask of it.

use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::hash::Hash;
use std::path::PathBuf;
use std::rc::{Rc, Weak};

use lorius_gfx::{Result, Size};

use crate::core::component::{AnyComponent, Component, EventCx};
use crate::core::dialogs::{Open, Sealed};
use crate::core::element::hash_of;
use crate::core::events::CloseRequest;
use crate::core::keymap::Keymap;
use crate::core::language;
use crate::core::transfer::{DataOffer, Outgoing};
use crate::core::window::{Drawing, Shared, Window};
use crate::files::FileHandle;
use crate::files::work::{Answer, FileWork};
use crate::image::decode::Decoder;
use crate::platform::{self, Event, PickerId, Platform, WindowEvent, WindowId, WindowOptions};

/// Stands for one window or dialog, from when a handler asks for it. Holds whether it has opened.
pub(crate) type Token = Rc<Cell<bool>>;

/// What handlers asked for, done once the event at hand has been handled.
enum Request {
    Open(NewWindow, WindowHandle, Token),
    Activate(Token),
    Close(Token),
    Copy(DataOffer),
    Language(Option<String>),
    Quit { ask: bool },
}

thread_local! {
    static REQUESTS: RefCell<Vec<Request>> = const { RefCell::new(Vec::new()) };
}

fn request(request: Request) {
    REQUESTS.with_borrow_mut(|requests| requests.push(request));
}

pub(crate) fn request_quit(ask: bool) {
    request(Request::Quit { ask });
}

pub(crate) fn request_activate(token: Token) {
    request(Request::Activate(token));
}

pub(crate) fn request_close(token: Token) {
    request(Request::Close(token));
}

pub(crate) fn request_copy(offer: DataOffer) {
    request(Request::Copy(offer));
}

pub(crate) fn request_language(language: Option<&str>) {
    request(Request::Language(language.map(Into::into)));
}

/// A window to open; made by [`window`].
pub struct NewWindow {
    pub(crate) options: WindowOptions,
    pub(crate) component: Rc<dyn AnyComponent>,
    pub(crate) key: Option<u64>,
    handle: WindowHandle,
}

/// A window titled `title` showing `component`, to open with [`App::open`] or
/// [`EventCx::open`].
pub fn window(title: impl Into<String>, component: impl Component) -> NewWindow {
    NewWindow {
        options: WindowOptions {
            title: title.into(),
            size: Size {
                width: 640.0,
                height: 480.0,
            },
            min_size: Size::default(),
            resizable: true,
            title_bar: None,
        },
        component: Rc::new(component),
        key: None,
        handle: WindowHandle::new(),
    }
}

impl NewWindow {
    /// Makes `handle` name the window. If it names one that is open, that comes to the front and
    /// shows this title and component instead of another window opening; all else about it
    /// stays, and so does the state of a component of the same type.
    pub fn track(mut self, handle: &WindowHandle) -> Self {
        self.handle = handle.clone();
        self
    }

    /// Has the component start anew where it takes the place of one with another key.
    pub fn key(mut self, key: impl Hash) -> Self {
        self.key = Some(hash_of(key));
        self
    }

    pub fn size(mut self, width: f32, height: f32) -> Self {
        self.options.size = Size { width, height };
        self
    }

    pub fn min_size(mut self, width: f32, height: f32) -> Self {
        self.options.min_size = Size { width, height };
        self
    }

    pub fn resizable(mut self, resizable: bool) -> Self {
        self.options.resizable = resizable;
        self
    }

    /// Does without the system's title bar: the content fills the window up to the top. The
    /// system's buttons lie over it in a band of `height`, which counts to the safe area. See
    /// [`title_bar`](crate::title_bar) for what to put there.
    pub fn hidden_title_bar(mut self, height: f32) -> Self {
        self.options.title_bar = Some(height);
        self
    }
}

impl Sealed for NewWindow {}

impl Open for NewWindow {
    fn open(self, _: &mut EventCx) -> WindowHandle {
        let handle = self.handle.clone();
        let token = handle.claim();
        request(Request::Open(self, handle.clone(), token));
        handle
    }
}

/// Names a window, a dialog, an alert or a file picker: what [`EventCx::open`] returned it for, or
/// what was last opened with it, such as by [`Dialog::track`](crate::Dialog::track). What it is
/// asked happens once the handler has returned, and nothing does while it names nothing that is
/// open. Clones name the same.
#[derive(Clone, Default)]
pub struct WindowHandle(Rc<RefCell<Weak<Cell<bool>>>>);

impl WindowHandle {
    /// Names nothing until something is opened with it.
    pub fn new() -> Self {
        Self::default()
    }

    /// Brings it to the front with the keyboard, which goes to where it was in there. Under an
    /// alert or a modal dialog, that keeps the keyboard.
    pub fn activate(&self) {
        if let Some(token) = self.0.borrow().upgrade() {
            request(Request::Activate(token));
        }
    }

    /// Closes it without asking it.
    pub fn close(&self) {
        if let Some(token) = self.0.take().upgrade() {
            request(Request::Close(token));
        }
    }

    pub(crate) fn naming(token: &Token) -> Self {
        let handle = Self::new();
        handle.name(token);
        handle
    }

    pub(crate) fn name(&self, token: &Token) {
        self.0.replace(Rc::downgrade(token));
    }

    /// The token of what it names, or a new one that it names from now on.
    pub(crate) fn claim(&self) -> Token {
        let named = self.0.borrow().upgrade();
        named.unwrap_or_else(|| {
            let token = Token::default();
            self.name(&token);
            token
        })
    }

    pub(crate) fn is(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

type Start = Box<dyn FnOnce(&mut App)>;

/// What a [`WindowHandle`] can name.
enum Named {
    Window,
    Dialog(usize),
    Picker(PickerId),
}

pub(crate) struct Runtime {
    start: Option<Start>,
    pub(crate) windows: BTreeMap<WindowId, Window>,
    pub(crate) drawing: Drawing,
    pub(crate) files: FileWork,
    keymap: Rc<Keymap>,
    reopen: Option<Box<dyn FnMut()>>,
    languages: &'static [&'static str],
    /// What the app says it is to be in.
    language: Option<String>,
    #[cfg(feature = "automation")]
    pub(crate) server: Option<crate::automation::server::Server>,
    /// The window that got input from outside last.
    #[cfg(feature = "automation")]
    pub(crate) front: Option<WindowId>,
}

/// Given to the closure [`run`] starts with.
pub struct App<'a> {
    platform: &'a dyn Platform,
    runtime: &'a mut Runtime,
}

impl App<'_> {
    /// Binds keys in every window, after the bindings there are for the focus, buttons and
    /// text fields.
    pub fn set_keymap(&mut self, keymap: Keymap) {
        self.runtime.keymap = Rc::new(Keymap::defaults().then(keymap));
    }

    /// Makes the font in `data` draw [`Family::Named`](crate::Family::Named) text and the
    /// [`Icon`](crate::Icon)s of its family, and returns the family's name. A variable font takes
    /// the weight of the text style. It can be compressed as WOFF or WOFF2.
    pub fn register_font(&mut self, data: &[u8]) -> std::result::Result<String, String> {
        self.runtime.drawing.text.register_font(data)
    }

    /// Has `decoder` read the pictures it accepts, before those registered earlier and those
    /// there always are are asked. Register it before opening windows: a picture that was read
    /// stays as it is.
    pub fn register_decoder(&mut self, decoder: impl Decoder) {
        self.runtime.drawing.images.register(decoder);
    }

    /// Tells which languages the app has, as BCP 47 has them, such as "en" or "zh-Hant". It is in
    /// the one the user prefers in the settings of the system, or in the first if there is none.
    /// [`language`](crate::language()) tells which.
    pub fn set_languages(&mut self, languages: &'static [&'static str]) {
        self.runtime.languages = languages;
        self.runtime.choose_language(self.platform);
    }

    /// Has the app be in `language`, such as one the user chose in it before, or for `None` in the
    /// one the user has the system in.
    pub fn set_language(&mut self, language: Option<&str>) {
        self.runtime.language = language.map(Into::into);
        self.runtime.choose_language(self.platform);
    }

    /// Has menus and other things that Lorius says itself be so in `language`, by the keys they
    /// have in `docs/assets.md`. Those left out are in English.
    pub fn add_lorius_strings(
        &mut self,
        language: &'static str,
        strings: &'static [(&'static str, &'static str)],
    ) {
        language::add(language, strings);
    }

    /// Runs `reopen` when the user asks for the app again while it runs, as from where the
    /// system lists running apps.
    pub fn on_reopen(&mut self, reopen: impl FnMut() + 'static) {
        self.runtime.reopen = Some(Box::new(reopen));
    }

    /// Opens `window`. The app ends once no window is open.
    pub fn open(&mut self, window: NewWindow) -> WindowHandle {
        let handle = window.handle.clone();
        let token = handle.claim();
        self.runtime.open(self.platform, window, &handle, token);
        handle
    }
}

/// Runs the app on the calling thread, which must be the main thread, until no window is open.
/// `start` runs once windows can open.
pub fn run<R>(start: impl FnOnce(&mut App) -> R + 'static) -> Result<()> {
    let mut runtime = Runtime::new(Box::new(|app| {
        start(app);
    }));
    platform::run(move |platform, event| runtime.handle(platform, event));
    Ok(())
}

impl Runtime {
    pub(crate) fn new(start: Start) -> Self {
        language::reset();
        Self {
            start: Some(start),
            windows: BTreeMap::new(),
            drawing: Drawing::new(),
            files: FileWork::default(),
            keymap: Rc::new(Keymap::defaults()),
            reopen: None,
            languages: &[],
            language: None,
            #[cfg(feature = "automation")]
            server: None,
            #[cfg(feature = "automation")]
            front: None,
        }
    }

    pub(crate) fn handle(&mut self, platform: &dyn Platform, event: Event) {
        match event {
            Event::Started => {
                if let Some(waker) = platform.waker() {
                    #[cfg(feature = "automation")]
                    {
                        let waker = waker.clone();
                        self.server = crate::automation::server::Server::from_env(waker);
                    }
                    self.files.start(waker.clone());
                    self.drawing.images.start(waker);
                }
                if let Some(start) = self.start.take() {
                    start(&mut App {
                        platform,
                        runtime: self,
                    });
                }
            }
            Event::QuitRequested { ask } => request_quit(ask),
            Event::Reopen => {
                if let Some(reopen) = &mut self.reopen {
                    reopen();
                }
            }
            Event::Woken => {
                self.drawing.images.receive();
                #[cfg(feature = "automation")]
                crate::automation::server::answer(self, platform);
            }
            Event::PressOutsideContent => {
                let closing: Vec<WindowId> = self
                    .windows
                    .iter_mut()
                    .filter_map(|(&id, window)| (!window.dismiss_popovers()).then_some(id))
                    .collect();
                for id in closing {
                    self.close(platform, id);
                }
            }
            Event::Picked { picker, chosen } => self.picked(platform, picker, chosen),
            Event::Window { window, event } => self.window_event(platform, window, event),
        }
        self.do_requests(platform);
        while let Some(answer) = self.files.receive() {
            self.answer(platform, answer);
            self.do_requests(platform);
        }
        for window in self.windows.values_mut() {
            window.sync_pickers(platform);
        }
        if self.start.is_none() && self.windows.is_empty() {
            self.files.finish();
            platform.quit();
        }
    }

    fn picked(&mut self, platform: &dyn Platform, picker: PickerId, chosen: Option<Vec<PathBuf>>) {
        let mut windows = self.windows.iter_mut();
        let Some((&id, window)) =
            windows.find(|(_, window)| window.tree.shown_pickers().any(|shown| shown == picker))
        else {
            return;
        };
        window.tree.now = platform.now();
        let chosen = chosen.map(|paths| paths.into_iter().map(FileHandle::from).collect());
        if !window.tree.end_picker(picker, chosen) {
            self.close(platform, id);
        }
    }

    /// Hands what came of work with files to its handler.
    fn answer(&mut self, platform: &dyn Platform, answer: Answer) {
        let mut windows = self.windows.iter_mut();
        let Some((&id, window)) = windows.find(|(_, window)| answer.is_for(&window.tree.token))
        else {
            return;
        };
        window.tree.now = platform.now();
        let origin = answer.origin.and_then(|origin| window.tree.at(origin));
        if !window.tree.tell(origin, answer.tell) {
            self.close(platform, id);
        }
    }

    fn window_event(&mut self, platform: &dyn Platform, surface: WindowId, event: WindowEvent) {
        let found = self
            .windows
            .iter_mut()
            .find(|(id, window)| **id == surface || window.owns(surface));
        let Some((&id, window)) = found else {
            return;
        };
        let mut shared = Shared {
            drawing: &mut self.drawing,
            keymap: &self.keymap,
            platform,
        };
        if !window.event(surface, event, &mut shared) {
            self.close(platform, id);
        }
    }

    fn choose_language(&mut self, platform: &dyn Platform) {
        let preferred = match &self.language {
            Some(language) => vec![language.clone()],
            None => platform.languages(),
        };
        let chosen = language::choose(self.languages, &preferred);
        if chosen != language::language() {
            language::set(chosen);
            for window in self.windows.values_mut() {
                window.tree.translate();
            }
        }
    }

    fn open(
        &mut self,
        platform: &dyn Platform,
        window: NewWindow,
        handle: &WindowHandle,
        mut token: Token,
    ) {
        match self.named(&token) {
            Some((id, Named::Window)) => {
                if let Some(open) = self.windows.get_mut(&id) {
                    open.show(window);
                }
                self.activate(platform, &token);
                return;
            }
            Some(_) => {
                self.close_named(platform, &token);
                token = Token::default();
                handle.name(&token);
            }
            None => {}
        }
        let images = self.drawing.images.clone();
        let mut window = Window::open(platform, window, images, token);
        window.tree.files = self.files.clone();
        self.windows.insert(window.id, window);
    }

    /// What `token` stands for, with the window that is or is over.
    fn named(&self, token: &Token) -> Option<(WindowId, Named)> {
        self.windows.iter().find_map(|(&id, window)| {
            let tree = &window.tree;
            if Rc::ptr_eq(&tree.token, token) {
                return Some((id, Named::Window));
            }
            let dialog = tree.dialog_named(token).map(Named::Dialog);
            let named = dialog.or_else(|| tree.picker_named(token).map(Named::Picker))?;
            Some((id, named))
        })
    }

    fn activate(&mut self, platform: &dyn Platform, token: &Token) {
        let Some((id, named)) = self.named(token) else {
            return;
        };
        let dialog = match named {
            Named::Window => None,
            Named::Dialog(dialog) => Some(dialog),
            Named::Picker(picker) => {
                platform.activate_picker(picker);
                return;
            }
        };
        let window = self.windows.get_mut(&id);
        if window.is_some_and(|window| !window.activate(dialog, platform)) {
            self.close(platform, id);
        }
    }

    fn close_named(&mut self, platform: &dyn Platform, token: &Token) {
        let Some((id, named)) = self.named(token) else {
            return;
        };
        let window = self.windows.get_mut(&id);
        let stays = window.is_some_and(|window| match named {
            Named::Window => false,
            Named::Dialog(dialog) => {
                window.tree.close_dialog(dialog);
                true
            }
            Named::Picker(picker) => window.tree.cancel_picker(picker),
        });
        if !stays {
            self.close(platform, id);
        }
    }

    fn close(&mut self, platform: &dyn Platform, id: WindowId) {
        if let Some(window) = self.windows.remove(&id) {
            window.close(platform);
        }
    }

    /// Does what handlers asked, including what that asks in turn.
    fn do_requests(&mut self, platform: &dyn Platform) {
        loop {
            let requests = REQUESTS.with_borrow_mut(std::mem::take);
            if requests.is_empty() {
                return;
            }
            for request in requests {
                match request {
                    Request::Open(window, handle, token) => {
                        self.open(platform, window, &handle, token);
                    }
                    Request::Activate(token) => self.activate(platform, &token),
                    Request::Close(token) => self.close_named(platform, &token),
                    Request::Copy(offer) => platform.write_clipboard(Outgoing {
                        offer,
                        decoders: self.drawing.images.decoders(),
                    }),
                    Request::Language(language) => {
                        self.language = language;
                        self.choose_language(platform);
                    }
                    Request::Quit { ask } => {
                        if self.quit(platform, ask) {
                            // What windows asked as they closed is moot.
                            REQUESTS.with_borrow_mut(Vec::clear);
                            return;
                        }
                    }
                }
            }
        }
    }

    /// Closes every window and ends the app; with `ask`, only if every window agrees, the first
    /// that does not coming to the front.
    fn quit(&mut self, platform: &dyn Platform, ask: bool) -> bool {
        if ask {
            for (&id, window) in &mut self.windows {
                if !window.tree.may_close(CloseRequest::Quit, None) {
                    platform.activate_window(id);
                    return false;
                }
            }
        }
        for window in std::mem::take(&mut self.windows).into_values() {
            window.close(platform);
        }
        self.files.finish();
        platform.quit();
        true
    }
}
