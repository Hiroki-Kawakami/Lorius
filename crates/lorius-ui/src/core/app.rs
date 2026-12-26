/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

//! The app: its windows, and what handlers ask of it.

use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::rc::Rc;

use lorius_gfx::Result;

use crate::core::component::{AnyComponent, Component};
use crate::core::events::CloseRequest;
use crate::core::keymap::Keymap;
use crate::core::language;
use crate::core::window::{Drawing, Shared, Window};
use crate::image::decode::Decoder;
use crate::platform::{self, Event, Platform, WindowEvent, WindowId, WindowOptions};

type Slot = Rc<Cell<Option<WindowId>>>;

/// What handlers asked for, done once the event at hand has been handled.
enum Request {
    Open(WindowOptions, Rc<dyn AnyComponent>, Slot),
    Activate(Slot),
    Close(Slot),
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

pub(crate) fn request_language(language: Option<&str>) {
    request(Request::Language(language.map(Into::into)));
}

pub(crate) fn request_open(
    options: WindowOptions,
    component: Rc<dyn AnyComponent>,
) -> WindowHandle {
    let slot = Slot::default();
    request(Request::Open(options, component, Rc::clone(&slot)));
    WindowHandle(slot)
}

/// A window that was opened. What it is asked happens once the handler has returned, and
/// nothing does once the window has closed.
#[derive(Clone)]
pub struct WindowHandle(Slot);

impl WindowHandle {
    /// Brings the window to the front with the keyboard.
    pub fn activate(&self) {
        request(Request::Activate(Rc::clone(&self.0)));
    }

    /// Closes the window without asking it.
    pub fn close(&self) {
        request(Request::Close(Rc::clone(&self.0)));
    }
}

type Start = Box<dyn FnOnce(&mut App)>;

pub(crate) struct Runtime {
    start: Option<Start>,
    pub(crate) windows: BTreeMap<WindowId, Window>,
    pub(crate) drawing: Drawing,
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

    /// Opens a window showing `component`. The app ends once no window is open.
    pub fn open(&mut self, options: WindowOptions, component: impl Component) -> WindowHandle {
        let id = self
            .runtime
            .open(self.platform, &options, Rc::new(component));
        WindowHandle(Rc::new(Cell::new(Some(id))))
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
            Event::Window { window, event } => self.window_event(platform, window, event),
        }
        self.do_requests(platform);
        if self.start.is_none() && self.windows.is_empty() {
            platform.quit();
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
        options: &WindowOptions,
        component: Rc<dyn AnyComponent>,
    ) -> WindowId {
        let images = self.drawing.images.clone();
        let window = Window::open(platform, options, component, images);
        let id = window.id;
        self.windows.insert(id, window);
        id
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
                    Request::Open(options, component, slot) => {
                        slot.set(Some(self.open(platform, &options, component)));
                    }
                    Request::Activate(slot) => {
                        if let Some(id) = slot.get().filter(|id| self.windows.contains_key(id)) {
                            platform.activate_window(id);
                        }
                    }
                    Request::Close(slot) => {
                        if let Some(id) = slot.get() {
                            self.close(platform, id);
                        }
                    }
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
                if !window.tree.may_close(CloseRequest::Quit) {
                    platform.activate_window(id);
                    return false;
                }
            }
        }
        for window in std::mem::take(&mut self.windows).into_values() {
            window.close(platform);
        }
        platform.quit();
        true
    }
}
