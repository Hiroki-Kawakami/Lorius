/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

//! AppKit: one `NSWindow` for each window and panel, filled by one view.

mod cover;
mod cursor;
mod drag;
mod keys;
mod menu;
mod pasteboard;
mod picker;
mod signals;
mod stage;
mod view;
mod window;

use std::cell::{Cell, OnceCell, RefCell};
use std::collections::BTreeMap;
use std::rc::Rc;
use std::time::{Duration, Instant};

use block2::RcBlock;
use lorius_gfx::{Device, Rect, Result};
use objc2::rc::Retained;
use objc2::runtime::{NSObject, ProtocolObject};
use objc2::{ClassType, MainThreadOnly, define_class, msg_send, sel};
use objc2_app_kit::{
    NSApplication, NSApplicationActivationPolicy, NSApplicationDelegate,
    NSApplicationTerminateReply, NSEvent, NSEventType, NSPasteboard,
    NSPreferredScrollerStyleDidChangeNotification, NSWorkspace,
    NSWorkspaceAccessibilityDisplayOptionsDidChangeNotification,
};
use objc2_core_foundation::{CFRunLoop, kCFRunLoopCommonModes};
use objc2_foundation::{
    MainThreadMarker, NSLocale, NSNotification, NSNotificationCenter, NSObjectProtocol, NSString,
    NSUserDefaults,
};
use pasteboard::Pasteboard;
use window::{OpenWindow, native, rect_of, window_changed};

use super::queue::{self, after_handler, automated, next_window};
use super::{
    Board, Controls, Event, Frame, Hold, KeyEvent, Lending, MenuEntry, Modifiers, Panel, PanelPose,
    PickerId, Platform, SystemAction, TextState, WindowEvent, WindowId, WindowOptions,
};
use crate::core::cursor::Cursor;
use crate::core::transfer::Outgoing;
use crate::files::picker::PickerOptions;

thread_local! {
    static STARTED: OnceCell<Instant> = const { OnceCell::new() };
    /// Windows closed while their own objects were calling in, released at the next event.
    static CLOSED: RefCell<Vec<OpenWindow>> = const { RefCell::new(Vec::new()) };
    static WINDOWS: RefCell<BTreeMap<WindowId, OpenWindow>> = const { RefCell::new(BTreeMap::new()) };
    /// The event of the button going down now, which a window drag starts from.
    static MOUSE_DOWN: RefCell<Option<Retained<NSEvent>>> = const { RefCell::new(None) };
    /// The event of the key going down now, for text input to interpret if the app leaves it.
    static KEY_DOWN: RefCell<Option<Retained<NSEvent>>> = const { RefCell::new(None) };
    /// The modifiers a window was told of last.
    static MODIFIERS: Cell<Option<(WindowId, Modifiers)>> = const { Cell::new(None) };
    /// The keys that went down with Command. AppKit does not tell when they go up before that.
    static WITH_COMMAND: RefCell<Vec<KeyEvent>> = const { RefCell::new(Vec::new()) };
    /// What the field with the focus in each window holds, for the questions of input methods,
    /// which want answers at once.
    static TEXT_STATES: RefCell<BTreeMap<WindowId, TextState>> = const { RefCell::new(BTreeMap::new()) };
    /// An event of the system's text input is being handled.
    static TEXT_FROM_SYSTEM: Cell<bool> = const { Cell::new(false) };
    /// Set once the app itself ends, so that AppKit's question whether it may goes through.
    static TERMINATING: Cell<bool> = const { Cell::new(false) };
}

/// Runs `work` on the main thread soon. Any thread may call it.
fn on_main(work: impl Fn(MainThreadMarker) + Send + 'static) {
    let Some(main) = CFRunLoop::main() else {
        return;
    };
    let block = RcBlock::new(move || {
        if let Some(mtm) = MainThreadMarker::new() {
            work(mtm);
        }
    });
    unsafe {
        let mode = kCFRunLoopCommonModes.map(|mode| mode.as_ref());
        main.perform_block(mode, Some(&block));
    }
    main.wake_up();
}

fn dispatch(mtm: MainThreadMarker, event: Event) {
    if !queue::is_busy() {
        CLOSED.with_borrow_mut(Vec::clear);
    }
    queue::dispatch(&System { mtm }, event);
}

/// Tells `window` which modifiers are held, unless it knows.
fn tell_modifiers(mtm: MainThreadMarker, window: WindowId, held: Modifiers) {
    let tell = |event| dispatch(mtm, Event::Window { window, event });
    if MODIFIERS.replace(Some((window, held))) != Some((window, held)) {
        tell(WindowEvent::ModifiersChanged(held));
    }
    if !held.meta {
        for key in WITH_COMMAND.take() {
            tell(WindowEvent::KeyUp(key));
        }
    }
}

struct System {
    mtm: MainThreadMarker,
}

impl System {
    fn activate(&self) {
        if !automated() {
            // Its replacement does nothing for an app started as a bare binary.
            #[allow(deprecated)]
            NSApplication::sharedApplication(self.mtm).activateIgnoringOtherApps(true);
        }
    }
}

impl Platform for System {
    fn now(&self) -> Duration {
        STARTED.with(|started| started.get_or_init(Instant::now).elapsed())
    }

    fn waker(&self) -> Option<super::Waker> {
        Some(std::sync::Arc::new(|| {
            on_main(|mtm| dispatch(mtm, Event::Woken))
        }))
    }

    fn open_window(&self, options: &WindowOptions) -> WindowId {
        let id = next_window();
        let open = OpenWindow::new(self.mtm, id, options);
        open.window.center();
        if automated() {
            open.window.orderBack(None);
        } else {
            open.window.makeKeyAndOrderFront(None);
        }
        WINDOWS.with_borrow_mut(|windows| windows.insert(id, open));
        window_changed(self.mtm, id);
        id
    }

    fn set_title(&self, window: WindowId, title: &str) {
        if let Some(window) = native(window) {
            window.setTitle(&NSString::from_str(title));
        }
    }

    fn open_panel(&self, parent: WindowId, frame: Rect, pose: PanelPose, panel: Panel) -> WindowId {
        let id = next_window();
        let Some(over) = native(parent) else {
            return id;
        };
        let under = match panel {
            Panel::Popover { over, .. } => native(over),
            _ => None,
        };
        let mut open = OpenWindow::new_panel(self.mtm, id, (parent, &over), frame.size(), panel);
        open.set_scale(frame.size(), pose.scale);
        window::place_panel(&over, &open.window, frame, pose);
        open.show_over(under.as_deref().unwrap_or(&over));
        WINDOWS.with_borrow_mut(|windows| windows.insert(id, open));
        window_changed(self.mtm, id);
        id
    }

    fn panel_frame(&self, parent: WindowId, panel: WindowId) -> Option<Rect> {
        let (parent, panel) = (native(parent)?, native(panel)?);
        let in_window = parent.convertRectFromScreen(panel.frame());
        let view = parent.contentView()?;
        Some(rect_of(view.convertRect_fromView(in_window, None)))
    }

    fn place_panel(&self, parent: WindowId, panel: WindowId, frame: Rect, pose: PanelPose) {
        let window = WINDOWS.with_borrow_mut(|windows| {
            let open = windows.get_mut(&panel)?;
            open.set_scale(frame.size(), pose.scale);
            Some(open.window.clone())
        });
        if let (Some(over), Some(window)) = (native(parent), window) {
            window::place_panel(&over, &window, frame, pose);
        }
    }

    fn retire_panel(&self, panel: WindowId) {
        if let Some(window) = native(panel) {
            window.setIgnoresMouseEvents(true);
        }
    }

    fn set_blocked(&self, window: WindowId, blocked: bool) {
        if let Some(window) = native(window) {
            window::set_blocked(&window, blocked);
        }
    }

    fn set_key(&self, window: WindowId) {
        let Some(window) = native(window).filter(|_| !automated()) else {
            return;
        };
        if window.parentWindow().is_some() {
            window.makeKeyAndOrderFront(None);
        } else {
            window.makeKeyWindow();
        }
    }

    fn raise_panel(&self, panel: WindowId) {
        if let Some(window) = native(panel).filter(|_| !automated()) {
            window.orderFront(None);
        }
    }

    fn dialog_title_bar(&self) -> (f32, Controls) {
        window::dialog_title_bar(self.mtm)
    }

    fn screen_area(&self, window: WindowId) -> Option<Rect> {
        let window = native(window)?;
        let area = window.screen()?.visibleFrame();
        let in_window = window.convertRectFromScreen(area);
        let view = window.contentView()?;
        Some(rect_of(view.convertRect_fromView(in_window, None)))
    }

    fn has_screen(&self) -> bool {
        true
    }

    fn until_shown(&self, window: WindowId) -> Duration {
        WINDOWS.with_borrow(|windows| {
            let open = windows.get(&window);
            open.map_or(Duration::ZERO, OpenWindow::until_shown)
        })
    }

    fn draw(&self, window: WindowId, device: &Device, frame: Frame) -> Result<bool> {
        WINDOWS.with_borrow_mut(|windows| {
            let Some(open) = windows.get_mut(&window) else {
                return Ok(true);
            };
            let pixels = open.pixels();
            open.stage.draw(window, pixels, device, frame)
        })
    }

    fn interpret_key(&self, window: WindowId, _key: &KeyEvent) {
        let Some(event) = KEY_DOWN.with_borrow(Clone::clone) else {
            // It did not come from the system, which then has nothing to interpret.
            #[cfg(feature = "automation")]
            if let Some(text) = super::TextEvent::of(_key) {
                let event = super::WindowEvent::Text(text);
                dispatch(self.mtm, Event::Window { window, event });
            }
            return;
        };
        after_handler(move || {
            let view = WINDOWS.with_borrow(|windows| windows.get(&window).map(|o| o.view.clone()));
            if let Some(view) = view {
                view.interpret(&event);
            }
        });
    }

    fn show_keyboard(&self, _: WindowId) {}

    fn follow_finger(&self, _: WindowId, _: Hold) -> bool {
        false
    }

    fn stop_gliding(&self) {}

    fn set_text_state(&self, window: WindowId, state: Option<TextState>) {
        let composes = |state: &Option<TextState>| {
            let marked = state.as_ref().and_then(|state| state.marked.as_ref());
            marked.is_some()
        };
        let composing = composes(&state);
        let before = TEXT_STATES.with_borrow_mut(|states| match state {
            Some(state) => states.insert(window, state),
            None => states.remove(&window),
        });
        // The app ended the composition, which the input method does not know.
        if composes(&before) && !composing && !TEXT_FROM_SYSTEM.get() {
            after_handler(move || {
                let view =
                    WINDOWS.with_borrow(|windows| windows.get(&window).map(|o| o.view.clone()));
                if let Some(context) = view.and_then(|view| view.inputContext()) {
                    context.discardMarkedText();
                }
            });
        }
    }

    fn set_cursor(&self, window: WindowId, cursor: Cursor) {
        cursor::set(self.mtm, window, cursor);
    }

    fn is_key(&self, window: WindowId) -> bool {
        automated()
            || native(window).is_some_and(|window| window.isKeyWindow())
                && NSApplication::sharedApplication(self.mtm).isActive()
    }

    fn close_window(&self, window: WindowId) {
        let Some(open) = WINDOWS.with_borrow_mut(|windows| windows.remove(&window)) else {
            return;
        };
        TEXT_STATES.with_borrow_mut(|states| states.remove(&window));
        menu::forget(window);
        open.close();
        CLOSED.with_borrow_mut(|closed| closed.push(open));
    }

    fn activate_window(&self, window: WindowId) {
        let Some(window) = native(window).filter(|_| !automated()) else {
            return;
        };
        let parent = window.parentWindow();
        let whole = parent.as_ref().unwrap_or(&window);
        if whole.isMiniaturized() {
            whole.deminiaturize(None);
        }
        whole.orderFront(None);
        window.makeKeyAndOrderFront(None);
        self.activate();
    }

    fn open_picker(&self, picker: PickerId, over: WindowId, options: &PickerOptions) {
        if !automated() {
            picker::open(self.mtm, picker, over, options);
        }
    }

    fn activate_picker(&self, picker: PickerId) {
        picker::activate(picker);
        self.activate();
    }

    fn close_picker(&self, picker: PickerId) {
        picker::close(picker);
    }

    fn drag_window(&self, window: WindowId) {
        let Some(event) = MOUSE_DOWN.with_borrow(Clone::clone) else {
            return;
        };
        after_handler(move || {
            if let Some(window) = native(window) {
                window.performWindowDragWithEvent(&event);
            }
        });
    }

    fn title_bar_double_click(&self, window: WindowId) {
        let key = NSString::from_str("AppleActionOnDoubleClick");
        let action = NSUserDefaults::standardUserDefaults().stringForKey(&key);
        let action = action.map(|action| action.to_string());
        after_handler(move || {
            let Some(window) = native(window) else {
                return;
            };
            match action.as_deref() {
                Some("Minimize") => window.miniaturize(None),
                Some("None") => {}
                _ => window.zoom(None),
            }
        });
    }

    fn languages(&self) -> Vec<String> {
        let languages = NSLocale::preferredLanguages();
        languages.iter().map(|tag| tag.to_string()).collect()
    }

    fn app_name(&self) -> String {
        menu::app_name()
    }

    fn performs(&self, action: SystemAction) -> bool {
        matches!(
            action,
            SystemAction::About
                | SystemAction::Hide
                | SystemAction::HideOthers
                | SystemAction::ShowAll
                | SystemAction::BringAllToFront
                | SystemAction::Minimize
                | SystemAction::Zoom
                | SystemAction::ToggleFullScreen
        )
    }

    fn perform(&self, window: WindowId, action: SystemAction) {
        menu::perform(self.mtm, window, action);
    }

    fn set_menu_bar(&self, window: WindowId, menus: &[MenuEntry]) {
        menu::set(self.mtm, window, menus);
    }

    fn clipboard(&self) -> Rc<dyn Board> {
        Rc::new(Pasteboard(NSPasteboard::generalPasteboard()))
    }

    fn write_clipboard(&self, outgoing: Outgoing) {
        pasteboard::write(&NSPasteboard::generalPasteboard(), &outgoing);
    }

    fn lend(&self, window: WindowId, lending: Lending) {
        let mtm = self.mtm;
        after_handler(move || drag::lend(mtm, window, &lending));
    }

    fn quit(&self) {
        TERMINATING.set(true);
        NSApplication::sharedApplication(self.mtm).terminate(None);
    }
}

/// Runs the app on the calling thread, which must be the main thread, until it quits, which
/// ends the process. The handler gets [`Event::Started`] first.
pub(crate) fn run(handler: impl FnMut(&dyn Platform, Event) + 'static) {
    let mtm = MainThreadMarker::new().expect("the UI runs on the main thread");
    signals::quit_on_signals();
    queue::set_handler(handler);
    // Made before anything asks for the shared application, so that it is this class.
    let app: Retained<NSApplication> =
        unsafe { msg_send![<Application as ClassType>::class(), sharedApplication] };
    app.setActivationPolicy(if automated() {
        NSApplicationActivationPolicy::Accessory
    } else {
        NSApplicationActivationPolicy::Regular
    });
    menu::leave_out_full_screen();
    let delegate = AppDelegate::new(mtm);
    app.setDelegate(Some(ProtocolObject::from_ref(&*delegate)));
    app.run();
}

define_class!(
    // SAFETY: NSApplication allows subclasses that call up from `sendEvent:`, and the class
    // does not implement Drop.
    #[unsafe(super = NSApplication)]
    #[thread_kind = MainThreadOnly]
    struct Application;

    impl Application {
        #[unsafe(method(sendEvent:))]
        fn send_event(&self, event: &NSEvent) {
            if is_press(event) {
                let window = event.window(self.mtm());
                let blocked = window.is_some_and(|window| window::press_blocked(&window));
                if !on_content(self.mtm(), event) {
                    dispatch(self.mtm(), Event::PressOutsideContent);
                    // A double click on the title bar would zoom or minimize the window.
                    if blocked && event.clickCount() > 1 {
                        return;
                    }
                }
            }
            let send = || {
                let _: () = unsafe { msg_send![super(self), sendEvent: event] };
            };
            if event.r#type() == NSEventType::KeyDown {
                menu::sending_key(send);
            } else {
                send();
            }
        }
    }
);

fn is_press(event: &NSEvent) -> bool {
    matches!(
        event.r#type(),
        NSEventType::LeftMouseDown | NSEventType::RightMouseDown | NSEventType::OtherMouseDown
    )
}

/// Whether the event lands on a window's content, rather than on what AppKit draws around it
/// or over it.
fn on_content(mtm: MainThreadMarker, event: &NSEvent) -> bool {
    let Some(content) = event.window(mtm).and_then(|window| window.contentView()) else {
        return false;
    };
    let Some(frame_view) = (unsafe { content.superview() }) else {
        return true;
    };
    let hit = frame_view.hitTest(event.locationInWindow());
    hit.is_some_and(|hit| Retained::as_ptr(&hit) == Retained::as_ptr(&content))
}

define_class!(
    // SAFETY: NSObject has no subclassing requirements, and the class does not implement Drop.
    #[unsafe(super = NSObject)]
    #[thread_kind = MainThreadOnly]
    struct AppDelegate;

    unsafe impl NSObjectProtocol for AppDelegate {}

    unsafe impl NSApplicationDelegate for AppDelegate {
        #[unsafe(method(applicationDidFinishLaunching:))]
        fn did_finish_launching(&self, _notification: &NSNotification) {
            let system = System { mtm: self.mtm() };
            system.activate();
            let center = NSWorkspace::sharedWorkspace().notificationCenter();
            unsafe {
                center.addObserver_selector_name_object(
                    self,
                    sel!(displayOptionsChanged:),
                    Some(NSWorkspaceAccessibilityDisplayOptionsDidChangeNotification),
                    None,
                );
                NSNotificationCenter::defaultCenter().addObserver_selector_name_object(
                    self,
                    sel!(displayOptionsChanged:),
                    Some(NSPreferredScrollerStyleDidChangeNotification),
                    None,
                );
            }
            dispatch(self.mtm(), Event::Started);
        }

        // Quitting from the Dock or at logout asks the app, which ends by itself if its windows
        // agree.
        #[unsafe(method(applicationShouldTerminate:))]
        fn should_terminate(&self, _sender: &NSApplication) -> NSApplicationTerminateReply {
            if TERMINATING.get() {
                return NSApplicationTerminateReply::TerminateNow;
            }
            dispatch(self.mtm(), Event::QuitRequested { ask: true });
            NSApplicationTerminateReply::TerminateCancel
        }

        #[unsafe(method(applicationShouldHandleReopen:hasVisibleWindows:))]
        fn should_handle_reopen(&self, _sender: &NSApplication, _visible: bool) -> bool {
            dispatch(self.mtm(), Event::Reopen);
            false
        }
    }

    impl AppDelegate {
        #[unsafe(method(displayOptionsChanged:))]
        fn display_options_changed(&self, _notification: &NSNotification) {
            let open: Vec<WindowId> =
                WINDOWS.with_borrow(|windows| windows.keys().copied().collect());
            for window in open {
                window_changed(self.mtm(), window);
            }
        }
    }
);

impl AppDelegate {
    fn new(mtm: MainThreadMarker) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(());
        unsafe { msg_send![super(this), init] }
    }
}
