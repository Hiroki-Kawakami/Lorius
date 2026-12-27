/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

//! Win32: one window for each window and panel, all of it filled by DirectComposition.

mod buttons;
mod cursor;
mod gesture;
mod keys;
mod picker;
mod proc;
mod screen_keyboard;
mod scrollbars;
mod stage;
mod text_store;
mod window;

use std::cell::{Cell, OnceCell, RefCell};
use std::collections::BTreeMap;
use std::mem::ManuallyDrop;
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
use std::sync::{Mutex, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use lorius_gfx::{Canvas, Color, Device, Rect, Result};
use window::{OpenWindow, native, window_changed};
use windows::Win32::Foundation::{HANDLE, HGLOBAL, HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::Globalization::{GetUserPreferredUILanguages, MUI_LANGUAGE_NAME};
use windows::Win32::Graphics::Dwm::{DWM_TIMING_INFO, DwmFlush, DwmGetCompositionTimingInfo};
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx};
use windows::Win32::System::Console::{
    CTRL_BREAK_EVENT, CTRL_C_EVENT, CTRL_CLOSE_EVENT, SetConsoleCtrlHandler,
};
use windows::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, GetClipboardData, OpenClipboard, SetClipboardData,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Memory::{
    GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock,
};
use windows::Win32::System::Ole::CF_UNICODETEXT;
use windows::Win32::System::Performance::{QueryPerformanceCounter, QueryPerformanceFrequency};
use windows::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext,
};
use windows::Win32::UI::Input::KeyboardAndMouse::SetActiveWindow;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{BOOL, HSTRING, PWSTR, w};

use super::queue::{self, after_handler, automated, next_window};
use super::{
    Controls, Event, Frame, Hold, KeyEvent, MenuEntry, Panel, PanelPose, PickerId, Platform,
    SystemAction, TextEvent, TextState, WindowEvent, WindowId, WindowOptions,
};
use crate::behavior::edit::EditCommand;
use crate::core::cursor::Cursor;
use crate::files::picker::PickerOptions;

type Work = Box<dyn FnOnce() + Send>;

/// Sent to the window without a screen that work for the main thread goes through.
const RUN_WORK: u32 = WM_APP;
const TICK: u32 = WM_APP + 1;

static WORK: Mutex<Vec<Work>> = Mutex::new(Vec::new());
static MESSAGES: AtomicIsize = AtomicIsize::new(0);
/// A tick was sent and not yet handled.
static TICKING: AtomicBool = AtomicBool::new(false);

thread_local! {
    static STARTED: OnceCell<Instant> = const { OnceCell::new() };
    /// Not dropped as the process ends: letting go of what the system made can hang then.
    static WINDOWS: RefCell<ManuallyDrop<BTreeMap<WindowId, OpenWindow>>> =
        const { RefCell::new(ManuallyDrop::new(BTreeMap::new())) };
    /// The key going down now, for the system to turn into text if the app leaves it.
    static KEY_DOWN: Cell<Option<MSG>> = const { Cell::new(None) };
}

fn messages() -> HWND {
    HWND(MESSAGES.load(Ordering::Acquire) as *mut _)
}

/// Runs `work` on the main thread soon. Any thread may call it.
fn on_main(work: impl FnOnce() + Send + 'static) {
    let mut waiting = WORK.lock().unwrap_or_else(PoisonError::into_inner);
    waiting.push(Box::new(work));
    drop(waiting);
    let _ = unsafe { PostMessageW(Some(messages()), RUN_WORK, WPARAM(0), LPARAM(0)) };
}

fn dispatch(event: Event) {
    queue::dispatch(&System, event);
}

struct System;

impl Platform for System {
    fn now(&self) -> Duration {
        STARTED.with(|started| started.get_or_init(Instant::now).elapsed())
    }

    fn waker(&self) -> Option<super::Waker> {
        Some(std::sync::Arc::new(|| on_main(|| dispatch(Event::Woken))))
    }

    fn open_window(&self, options: &WindowOptions) -> WindowId {
        let id = next_window();
        if let Err(e) = window::open_window(id, options) {
            eprintln!("[lorius] opening a window: {e}");
        }
        window_changed(id);
        // By then the first picture is on it.
        after_handler(move || show(id));
        id
    }

    fn set_title(&self, window: WindowId, title: &str) {
        if let Some(hwnd) = native(window)
            && let Err(e) = unsafe { SetWindowTextW(hwnd, &HSTRING::from(title)) }
        {
            eprintln!("[lorius] SetWindowText: {e}");
        }
    }

    fn open_panel(&self, parent: WindowId, frame: Rect, pose: PanelPose, panel: Panel) -> WindowId {
        let id = next_window();
        let Some(over) = native(parent) else {
            return id;
        };
        if let Err(e) = window::open_panel(id, parent, over, (frame, pose), panel) {
            eprintln!("[lorius] opening a panel: {e}");
            return id;
        }
        after_handler(move || show(id));
        id
    }

    fn panel_frame(&self, parent: WindowId, panel: WindowId) -> Option<Rect> {
        window::panel_frame(parent, panel)
    }

    fn place_panel(&self, parent: WindowId, panel: WindowId, frame: Rect, pose: PanelPose) {
        window::place_panel(parent, panel, frame, pose, SET_WINDOW_POS_FLAGS(0));
    }

    fn retire_panel(&self, panel: WindowId) {
        if let Some(hwnd) = native(panel) {
            window::let_through(hwnd);
        }
    }

    fn set_blocked(&self, window: WindowId, blocked: bool) {
        window::update(window, |open| open.blocked = blocked);
        picker::sync_input(window);
    }

    fn set_key(&self, window: WindowId) {
        let Some(hwnd) = native(window).filter(|_| !automated()) else {
            return;
        };
        let activate = move || {
            let _ = unsafe { SetActiveWindow(hwnd) };
        };
        if unsafe { IsWindowVisible(hwnd) }.as_bool() {
            activate();
        } else {
            // It shows only then.
            after_handler(activate);
        }
    }

    fn raise_panel(&self, panel: WindowId) {
        let Some(hwnd) = native(panel).filter(|_| !automated()) else {
            return;
        };
        let flags = SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE;
        if let Err(e) = unsafe { SetWindowPos(hwnd, Some(HWND_TOP), 0, 0, 0, 0, flags) } {
            eprintln!("[lorius] raising a dialog: {e}");
        }
    }

    fn dialog_title_bar(&self) -> (f32, Controls) {
        let controls = Controls {
            leading: 0.0,
            trailing: buttons::WIDTH,
        };
        (window::DIALOG_TITLE_BAR, controls)
    }

    fn screen_area(&self, window: WindowId) -> Option<Rect> {
        window::screen_area(window)
    }

    fn has_screen(&self) -> bool {
        true
    }

    fn until_shown(&self, _: WindowId) -> Duration {
        until_composed().unwrap_or_default()
    }

    fn draw(&self, window: WindowId, device: &Device, frame: Frame) -> Result<bool> {
        let open = WINDOWS.with_borrow(|windows| windows.get(&window).cloned());
        let Some((open, stage)) = open.and_then(|open| {
            let stage = open.stage.clone()?;
            Some((open, stage))
        }) else {
            return Ok(true);
        };
        let size = open.pixels();
        // Hidden, there is no change of the window to go along with.
        let with_window = frame.with_window && unsafe { IsWindowVisible(open.hwnd) }.as_bool();
        let frame = Frame {
            with_window,
            ..frame
        };
        stage.borrow_mut().draw(size, device, frame)
    }

    fn draw_over(&self, window: WindowId, device: &Device, canvas: &mut Canvas, ink: Color) {
        if let Some((places, look)) = window::buttons_of(window) {
            buttons::draw(canvas, device, places.iter().copied(), &look, ink);
        }
    }

    fn interpret_key(&self, window: WindowId, key: &KeyEvent) {
        let send = |event| {
            let event = WindowEvent::Text(event);
            dispatch(Event::Window { window, event });
        };
        if let Some(command) = EditCommand::of(key) {
            send(TextEvent::Command(command));
            return;
        }
        match KEY_DOWN.get() {
            // Its text comes as a message of its own.
            Some(press) if press.message == WM_KEYDOWN => {
                let _ = unsafe { TranslateMessage(&press) };
            }
            Some(_) => {}
            // It did not come from the system, which then has nothing to interpret.
            None =>
            {
                #[cfg(feature = "automation")]
                if let Some(text) = TextEvent::of(key) {
                    send(text);
                }
            }
        }
    }

    fn set_text_state(&self, window: WindowId, state: Option<TextState>) {
        let none = state.is_none();
        text_store::set_state(window, state);
        if none {
            screen_keyboard::hide(window);
        }
    }

    fn set_cursor(&self, window: WindowId, cursor: Cursor) {
        cursor::set(window, cursor);
    }

    fn show_keyboard(&self, window: WindowId) {
        screen_keyboard::show(window);
    }

    fn follow_finger(&self, window: WindowId, hold: Hold) -> bool {
        // One that automation has go down is not there for the system.
        proc::pointer_down().is_some_and(|down| gesture::follow(window, down, hold))
    }

    fn stop_gliding(&self) {
        gesture::stop();
    }

    fn is_key(&self, window: WindowId) -> bool {
        automated() || native(window) == Some(unsafe { GetForegroundWindow() })
    }

    fn close_window(&self, window: WindowId) {
        let Some(open) = WINDOWS.with_borrow_mut(|windows| windows.remove(&window)) else {
            return;
        };
        unsafe {
            screen_keyboard::forget(window);
            drop(open.stage);
            // Fails for a panel that went with the one that owned it.
            let _ = DestroyWindow(open.hwnd);
        }
    }

    fn activate_window(&self, window: WindowId) {
        let Some(hwnd) = native(window).filter(|_| !automated()) else {
            return;
        };
        let whole = window::kind_of(window).and_then(window::Kind::parent);
        let whole = whole.and_then(native).unwrap_or(hwnd);
        after_handler(move || unsafe {
            if IsIconic(whole).as_bool() {
                let _ = ShowWindow(whole, SW_RESTORE);
            }
            let _ = SetForegroundWindow(hwnd);
        });
    }

    fn open_picker(&self, picker: PickerId, over: WindowId, options: &PickerOptions) {
        if !automated() {
            picker::open(picker, over, options);
        }
    }

    fn activate_picker(&self, picker: PickerId) {
        picker::activate(picker);
    }

    fn close_picker(&self, picker: PickerId) {
        picker::close(picker);
    }

    fn drag_window(&self, window: WindowId) {
        if let Some(hwnd) = native(window).filter(|_| !window::fills_screen(window)) {
            proc::drag(hwnd);
        }
    }

    fn title_bar_double_click(&self, window: WindowId) {
        let Some(hwnd) = native(window) else {
            return;
        };
        let style = unsafe { GetWindowLongPtrW(hwnd, GWL_STYLE) } as u32;
        if style & WS_MAXIMIZEBOX.0 == 0 {
            return;
        }
        after_handler(move || unsafe {
            let to = if IsZoomed(hwnd).as_bool() {
                SW_RESTORE
            } else {
                SW_MAXIMIZE
            };
            let _ = ShowWindow(hwnd, to);
        });
    }

    fn languages(&self) -> Vec<String> {
        let (mut count, mut length) = (0, 0);
        let flags = MUI_LANGUAGE_NAME;
        let mut names = Vec::new();
        let found = unsafe { GetUserPreferredUILanguages(flags, &mut count, None, &mut length) }
            .and_then(|()| {
                names.resize(length as usize, 0u16);
                let names = Some(PWSTR(names.as_mut_ptr()));
                unsafe { GetUserPreferredUILanguages(flags, &mut count, names, &mut length) }
            });
        if let Err(e) = found {
            eprintln!("[lorius] GetUserPreferredUILanguages: {e}");
        }
        let names = names.split(|&unit| unit == 0);
        names
            .filter(|name| !name.is_empty())
            .map(String::from_utf16_lossy)
            .collect()
    }

    fn app_name(&self) -> String {
        let path = std::env::current_exe().unwrap_or_default();
        let name = path.file_stem().unwrap_or_default();
        name.to_string_lossy().into_owned()
    }

    fn performs(&self, action: SystemAction) -> bool {
        matches!(
            action,
            SystemAction::Minimize | SystemAction::Zoom | SystemAction::ToggleFullScreen
        )
    }

    fn perform(&self, window: WindowId, action: SystemAction) {
        match action {
            SystemAction::Minimize => after_handler(move || {
                if let Some(hwnd) = native(window) {
                    let _ = unsafe { ShowWindow(hwnd, SW_MINIMIZE) };
                }
            }),
            SystemAction::Zoom => self.title_bar_double_click(window),
            SystemAction::ToggleFullScreen => {
                after_handler(move || window::toggle_full_screen(window));
            }
            _ => {}
        }
    }

    fn set_menu_bar(&self, _: WindowId, _: &[MenuEntry]) {}

    fn read_clipboard(&self) -> Option<String> {
        let _open = Clipboard::open()?;
        unsafe {
            let data = GetClipboardData(u32::from(CF_UNICODETEXT.0)).ok()?;
            let memory = HGLOBAL(data.0);
            let units = GlobalLock(memory).cast::<u16>();
            if units.is_null() {
                return None;
            }
            let units = std::slice::from_raw_parts(units, GlobalSize(memory) / 2);
            let text = units.split(|&unit| unit == 0).next().unwrap_or_default();
            let text = String::from_utf16_lossy(text);
            let _ = GlobalUnlock(memory);
            Some(text)
        }
    }

    fn write_clipboard(&self, text: &str) {
        let Some(_open) = Clipboard::open() else {
            return;
        };
        let text = text.replace("\r\n", "\n").replace('\n', "\r\n");
        let units: Vec<u16> = text.encode_utf16().chain([0]).collect();
        let write = || -> windows::core::Result<()> {
            unsafe {
                EmptyClipboard()?;
                let memory = GlobalAlloc(GMEM_MOVEABLE, size_of_val(&units[..]))?;
                let to = GlobalLock(memory).cast::<u16>();
                if to.is_null() {
                    return Err(windows::core::Error::from_thread());
                }
                to.copy_from_nonoverlapping(units.as_ptr(), units.len());
                let _ = GlobalUnlock(memory);
                // From then on the memory is the system's.
                SetClipboardData(u32::from(CF_UNICODETEXT.0), Some(HANDLE(memory.0)))?;
            }
            Ok(())
        };
        if let Err(e) = write() {
            eprintln!("[lorius] writing the clipboard: {e}");
        }
    }

    fn quit(&self) {
        unsafe { PostQuitMessage(0) };
    }
}

struct Clipboard;

impl Clipboard {
    fn open() -> Option<Self> {
        const TRIES: u32 = 5;
        // Another app may have it open for a moment.
        for _ in 0..TRIES {
            if unsafe { OpenClipboard(Some(messages())) }.is_ok() {
                return Some(Self);
            }
            thread::sleep(Duration::from_millis(5));
        }
        let e = windows::core::Error::from_thread();
        eprintln!("[lorius] opening the clipboard: {e}");
        None
    }
}

impl Drop for Clipboard {
    fn drop(&mut self) {
        let _ = unsafe { CloseClipboard() };
    }
}

fn show(id: WindowId) {
    let Some((hwnd, kind)) = native(id).zip(window::kind_of(id)) else {
        return;
    };
    let quiet = automated() || kind.parent().is_some();
    unsafe {
        let how = if quiet { SW_SHOWNOACTIVATE } else { SW_SHOW };
        let _ = ShowWindow(hwnd, how);
        if automated() && kind.parent().is_none() {
            let flags = SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE;
            let _ = SetWindowPos(hwnd, Some(HWND_BOTTOM), 0, 0, 0, 0, flags);
        }
    }
}

unsafe extern "system" fn messages_proc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match message {
        RUN_WORK => {
            let waiting = std::mem::take(&mut *WORK.lock().unwrap_or_else(PoisonError::into_inner));
            for work in waiting {
                work();
            }
        }
        TICK => {
            gesture::tick();
            let windows: Vec<WindowId> = WINDOWS.with_borrow(|windows| {
                let own = windows.iter().filter(|(_, w)| w.kind.parent().is_none());
                own.map(|(&id, _)| id).collect()
            });
            for window in windows {
                let event = WindowEvent::Frame;
                dispatch(Event::Window { window, event });
            }
            TICKING.store(false, Ordering::Release);
        }
        _ => return unsafe { DefWindowProcW(hwnd, message, wparam, lparam) },
    }
    LRESULT(0)
}

/// How long until a picture given to the system now shows: the system takes it at the next
/// refresh of the display, and what it makes of it shows at the one after.
fn until_composed() -> Option<Duration> {
    let mut timing = DWM_TIMING_INFO {
        cbSize: size_of::<DWM_TIMING_INFO>() as u32,
        ..Default::default()
    };
    let (mut now, mut frequency) = (0, 0);
    unsafe {
        DwmGetCompositionTimingInfo(HWND::default(), &mut timing).ok()?;
        QueryPerformanceCounter(&mut now).ok()?;
        QueryPerformanceFrequency(&mut frequency).ok()?;
    }
    let (refreshed, period) = (timing.qpcVBlank, timing.qpcRefreshPeriod);
    let since = (now as u64).saturating_sub(refreshed);
    let left = period.checked_sub(since.checked_rem(period)?)? + period;
    Some(Duration::from_secs_f64(left as f64 / frequency as f64))
}

/// Sends a tick for each refresh of the display, unless the one before is still waiting.
fn tick() {
    const REFRESH: Duration = Duration::from_micros(16_667);
    loop {
        let from = Instant::now();
        let flushed = unsafe { DwmFlush() };
        // It returns at once while the display is off.
        if flushed.is_err() || from.elapsed() < Duration::from_millis(1) {
            thread::sleep(REFRESH);
        }
        if !TICKING.swap(true, Ordering::AcqRel) {
            let sent = unsafe { PostMessageW(Some(messages()), TICK, WPARAM(0), LPARAM(0)) };
            if sent.is_err() {
                return;
            }
        }
    }
}

/// Has Ctrl+C, and closing the console, quit the app as it quits by itself; a second one ends
/// it at once.
unsafe extern "system" fn console_event(event: u32) -> BOOL {
    static ASKED: AtomicBool = AtomicBool::new(false);
    if !matches!(event, CTRL_C_EVENT | CTRL_BREAK_EVENT | CTRL_CLOSE_EVENT) {
        return false.into();
    }
    if ASKED.swap(true, Ordering::AcqRel) {
        eprintln!("[lorius] asked to end again, exiting now");
        std::process::exit(1);
    }
    on_main(|| dispatch(Event::QuitRequested { ask: false }));
    if event == CTRL_CLOSE_EVENT {
        // The system ends the process once this returns.
        thread::sleep(Duration::from_secs(5));
    }
    true.into()
}

/// Runs the app on the calling thread, which must be the main thread, until it quits. The
/// handler gets [`Event::Started`] first.
pub(crate) fn run(handler: impl FnMut(&dyn Platform, Event) + 'static) {
    unsafe {
        if let Err(e) = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) {
            // The manifest of the app may have set it already.
            eprintln!("[lorius] SetProcessDpiAwarenessContext: {e}");
        }
        window::register_class();
        let instance = GetModuleHandleW(None).unwrap_or_default().into();
        let class = WNDCLASSW {
            lpfnWndProc: Some(messages_proc),
            hInstance: instance,
            lpszClassName: w!("LoriusMessages"),
            ..WNDCLASSW::default()
        };
        RegisterClassW(&class);
        let messages = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            class.lpszClassName,
            None,
            WINDOW_STYLE(0),
            0,
            0,
            0,
            0,
            Some(HWND_MESSAGE),
            None,
            Some(instance),
            None,
        )
        .expect("a window for messages needs nothing");
        MESSAGES.store(messages.0 as isize, Ordering::Release);
        if let Err(e) = SetConsoleCtrlHandler(Some(console_event), true) {
            eprintln!("[lorius] SetConsoleCtrlHandler: {e}");
        }
    }
    // Never undone: objects of the app may still use it as the process ends.
    if let Err(e) = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }.ok() {
        eprintln!("[lorius] CoInitializeEx: {e}");
    }
    text_store::start();
    scrollbars::watch();
    queue::set_handler(handler);
    dispatch(Event::Started);
    thread::spawn(tick);
    let mut message = MSG::default();
    // Negative when it fails, which it does only for windows that are not there.
    while unsafe { GetMessageW(&mut message, None, 0, 0) }.0 > 0 {
        proc::watch_modifiers(&message);
        if !text_store::takes_key(&message) {
            unsafe { DispatchMessageW(&message) };
        }
    }
    gesture::end();
    text_store::stop();
    screen_keyboard::stop();
    scrollbars::stop();
    queue::drop_handler();
    drop(WINDOWS.with_borrow_mut(|windows| std::mem::take(&mut **windows)));
    buttons::forget_symbols();
}
