/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

//! What windows are sent: the pointer, the keyboard, and what the system does to them.

use std::cell::{Cell, RefCell};

use lorius_gfx::Point;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::UI::Controls::WM_MOUSELEAVE;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetDoubleClickTime, GetKeyState, ReleaseCapture, SetCapture, TME_LEAVE, TME_NONCLIENT,
    TRACKMOUSEEVENT, TRACKMOUSEEVENT_FLAGS, TrackMouseEvent, VK_F4, VK_LBUTTON, VK_MENU, VK_SHIFT,
    VK_SPACE,
};
use windows::Win32::UI::Input::Pointer::{
    GetPointerInfo, POINTER_FLAG_CANCELED, POINTER_FLAG_SECONDBUTTON, POINTER_INFO,
};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::PCWSTR;

use super::buttons::Button as WindowButton;
use super::window::{
    Kind, appearance, content_of_frame, cover_screen, from_screen, kind_of, limit_size, native,
    part_at, pixels, scale_of, set_dark, take_panels_along, update, window_changed,
};
use super::{KEY_DOWN, WINDOWS, cursor, dispatch, gesture, keys, on_main, text_store};
use crate::platform::queue::automated;
use crate::platform::{
    Button, Event, Modifiers, Pointer, PointerButton, PointerKind, TextEvent, WindowEvent, WindowId,
};

/// How far a line of a wheel scrolls, in points.
const WHEEL_LINE: f32 = 100.0 / 3.0;
/// The setting of lines per notch that stands for a page.
const WHEEL_PAGE: u32 = u32::MAX;

struct LastPress {
    window: WindowId,
    button: u8,
    time: i32,
    at: POINT,
    count: u32,
}

/// A window that a finger moves.
struct FingerDrag {
    pointer: u32,
    hwnd: HWND,
    /// From the finger to the corner of the window.
    grip: POINT,
}

thread_local! {
    static LAST_PRESS: RefCell<Option<LastPress>> = const { RefCell::new(None) };
    /// The mouse buttons that went down in the content, by bit.
    static MOUSE_HELD: Cell<u32> = const { Cell::new(0) };
    /// The finger or pen going down now.
    static POINTER_DOWN: Cell<Option<POINTER_INFO>> = const { Cell::new(None) };
    static FINGER_DRAG: RefCell<Option<FingerDrag>> = const { RefCell::new(None) };
    /// The first half of a character that comes in two messages.
    static HIGH_SURROGATE: Cell<Option<u16>> = const { Cell::new(None) };
    /// While Alt is down, whether nothing else was used since.
    static ALT_ALONE: Cell<Option<bool>> = const { Cell::new(None) };
    /// The modifiers a window was told of last.
    static MODIFIERS: Cell<Option<(WindowId, Modifiers)>> = const { Cell::new(None) };
}

pub(super) fn pointer_down() -> Option<POINTER_INFO> {
    POINTER_DOWN.get()
}

pub(super) fn point_of(lparam: LPARAM) -> POINT {
    POINT {
        x: i32::from(lparam.0 as i16),
        y: i32::from((lparam.0 >> 16) as i16),
    }
}

fn high_word(wparam: WPARAM) -> u16 {
    (wparam.0 >> 16) as u16
}

fn send(window: WindowId, event: WindowEvent) {
    dispatch(Event::Window { window, event });
}

/// Of no window for one that is not of the app.
fn id_of(hwnd: HWND) -> WindowId {
    let id = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) };
    WindowId(id.wrapping_sub(1) as u64)
}

/// Tells window `id` which modifiers are held, unless it knows.
pub(super) fn tell_modifiers(id: WindowId, held: Modifiers) {
    if MODIFIERS.replace(Some((id, held))) != Some((id, held)) {
        send(id, WindowEvent::ModifiersChanged(held));
    }
}

/// Leaves the buttons that are down, and the mouse, to something else.
pub(super) fn let_go_of_mouse() {
    MOUSE_HELD.set(0);
    let _ = unsafe { ReleaseCapture() };
}

/// Tells of modifiers, and when Alt is pressed on its own. It looks at messages before input
/// methods do, which take keys that go with Alt too.
pub(super) fn watch_modifiers(message: &MSG) {
    let id = id_of(message.hwnd);
    if kind_of(id).is_none() {
        return;
    }
    if let WM_KEYDOWN | WM_SYSKEYDOWN | WM_KEYUP | WM_SYSKEYUP = message.message {
        tell_modifiers(id, keys::modifiers());
    }
    let is_alt = message.wParam.0 as u16 == VK_MENU.0;
    match message.message {
        WM_KEYDOWN | WM_SYSKEYDOWN if is_alt => {
            // Held down, it repeats.
            if ALT_ALONE.get().is_some() {
                return;
            }
            // AltGr is Control and Alt.
            let held = keys::modifiers();
            ALT_ALONE.set(Some(!held.control && !held.shift && !held.meta));
            if !held.control {
                send(id, WindowEvent::AltHeld(true));
            }
        }
        WM_KEYUP | WM_SYSKEYUP if is_alt => {
            let alone = ALT_ALONE.take();
            send(id, WindowEvent::AltHeld(false));
            if alone == Some(true) {
                send(id, WindowEvent::AltTapped);
            }
        }
        WM_KEYDOWN | WM_SYSKEYDOWN | WM_LBUTTONDOWN | WM_RBUTTONDOWN | WM_MBUTTONDOWN
        | WM_XBUTTONDOWN | WM_NCLBUTTONDOWN | WM_NCRBUTTONDOWN | WM_NCMBUTTONDOWN
        | WM_NCXBUTTONDOWN | WM_POINTERDOWN | WM_MOUSEWHEEL | WM_MOUSEHWHEEL => {
            ALT_ALONE.set(ALT_ALONE.get().map(|_| false));
        }
        _ => {}
    }
}

pub(super) unsafe extern "system" fn window_proc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let id = id_of(hwnd);
    let handled = kind_of(id).and_then(|kind| handle(id, hwnd, kind, message, wparam, lparam));
    handled.unwrap_or_else(|| unsafe { DefWindowProcW(hwnd, message, wparam, lparam) })
}

/// `None` leaves the message to the system.
fn handle(
    id: WindowId,
    hwnd: HWND,
    kind: Kind,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> Option<LRESULT> {
    match message {
        WM_NCCALCSIZE => return Some(content_of_frame(id, hwnd, kind, wparam, lparam)),
        WM_NCHITTEST
            if matches!(
                kind,
                Kind::Popover {
                    takes_pointer: false,
                    ..
                }
            ) =>
        {
            return Some(LRESULT(HTTRANSPARENT as isize));
        }
        WM_NCHITTEST => return Some(LRESULT(part_at(id, hwnd, kind, lparam) as isize)),
        WM_GETMINMAXINFO => {
            limit_size(hwnd, kind, unsafe { &mut *(lparam.0 as *mut MINMAXINFO) });
        }
        WM_ERASEBKGND => return Some(LRESULT(1)),
        WM_SIZE => {
            if wparam.0 as u32 != SIZE_MINIMIZED {
                window_changed(id);
            }
        }
        WM_MOVE => {
            if !unsafe { IsIconic(hwnd) }.as_bool() {
                take_panels_along(id);
                text_store::layout_changed();
                send(id, WindowEvent::Moved);
                // The on-screen keyboard may cover more or less of it now.
                window_changed(id);
            }
        }
        WM_DPICHANGED => {
            if kind.parent().is_none() {
                let rect = unsafe { *(lparam.0 as *const RECT) };
                let (width, height) = (rect.right - rect.left, rect.bottom - rect.top);
                let flags = SWP_NOZORDER | SWP_NOACTIVATE;
                unsafe {
                    let _ = SetWindowPos(hwnd, None, rect.left, rect.top, width, height, flags);
                }
                cover_screen(id);
                window_changed(id);
            }
        }
        WM_SETTINGCHANGE => {
            let name = PCWSTR(lparam.0 as *const u16);
            let colors = !name.is_null()
                && unsafe { name.to_string() }.is_ok_and(|name| name == "ImmersiveColorSet");
            if colors {
                set_dark(hwnd, appearance());
                window_changed(id);
                send(id, WindowEvent::Redraw);
            }
            if [SPI_SETCLIENTAREAANIMATION.0, SPI_SETWHEELSCROLLLINES.0]
                .contains(&(wparam.0 as u32))
            {
                window_changed(id);
            }
            return None;
        }
        WM_ACTIVATE => {
            let active = wparam.0 as u16 != WA_INACTIVE as u16;
            if !active && ALT_ALONE.take().is_some() {
                send(id, WindowEvent::AltHeld(false));
            }
            if !active {
                tell_modifiers(id, Modifiers::default());
            }
            if active && !automated() {
                // It is not in the foreground yet.
                on_main(move || {
                    if native(id) == Some(unsafe { GetForegroundWindow() }) {
                        send(id, WindowEvent::BecameKey);
                    }
                });
            }
            return None;
        }
        // Also as the system flashes a dialog, for a press on what it blocks.
        WM_NCACTIVATE => {
            update(id, |open| open.active = wparam.0 != 0);
            send(id, WindowEvent::Redraw);
            return None;
        }
        WM_SETFOCUS => text_store::focus(id),
        WM_MOUSEACTIVATE if matches!(kind, Kind::Popover { .. }) => {
            return Some(LRESULT(MA_NOACTIVATE as isize));
        }
        WM_CLOSE => send(id, WindowEvent::CloseRequested),
        WM_QUERYENDSESSION => {
            dispatch(Event::QuitRequested { ask: true });
            let agreed = WINDOWS.with_borrow(|windows| windows.is_empty());
            return Some(LRESULT(agreed as isize));
        }
        // Alt on its own would move the keyboard to a menu of the system's that is not there.
        WM_SYSCOMMAND if wparam.0 as u32 & 0xfff0 == SC_KEYMENU && lparam.0 == 0 => {}
        WM_NCMOUSEMOVE..=WM_NCXBUTTONDBLCLK | WM_NCMOUSELEAVE => {
            return outside_content(id, hwnd, message, wparam);
        }
        WM_MOUSEMOVE | WM_MOUSELEAVE | WM_CAPTURECHANGED | WM_MOUSEWHEEL | WM_MOUSEHWHEEL => {
            mouse(id, hwnd, message, wparam, lparam);
        }
        WM_SETCURSOR if u32::from(lparam.0 as u16) == HTCLIENT => {
            cursor::show(id);
            return Some(LRESULT(1));
        }
        WM_LBUTTONDOWN | WM_LBUTTONUP | WM_RBUTTONDOWN | WM_RBUTTONUP | WM_MBUTTONDOWN
        | WM_MBUTTONUP | WM_XBUTTONDOWN | WM_XBUTTONUP => {
            mouse_button(id, hwnd, message, wparam, lparam);
            // Handled X buttons return true, the others 0.
            let x_button = matches!(message, WM_XBUTTONDOWN | WM_XBUTTONUP);
            return Some(LRESULT(x_button as isize));
        }
        WM_POINTERDOWN | WM_POINTERUPDATE | WM_POINTERUP | WM_POINTERCAPTURECHANGED => {
            return pointer(id, hwnd, message, wparam);
        }
        WM_KEYDOWN | WM_SYSKEYDOWN => return key_down(id, hwnd, message, wparam, lparam),
        WM_KEYUP | WM_SYSKEYUP => {
            if let Some(key) = keys::key_of(wparam, lparam) {
                send(id, WindowEvent::KeyUp(key));
            }
            return None;
        }
        WM_CHAR => typed(id, wparam.0 as u16),
        _ => return None,
    }
    Some(LRESULT(0))
}

fn in_content(id: WindowId, at: POINT) -> Point {
    let scale = scale_of(id);
    Point {
        x: at.x as f32 / scale,
        y: at.y as f32 / scale,
    }
}

fn track_leaving(hwnd: HWND, flags: TRACKMOUSEEVENT_FLAGS) {
    let mut track = TRACKMOUSEEVENT {
        cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
        dwFlags: flags,
        hwndTrack: hwnd,
        dwHoverTime: 0,
    };
    let _ = unsafe { TrackMouseEvent(&mut track) };
}

fn mouse(id: WindowId, hwnd: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) {
    match message {
        WM_MOUSEMOVE => {
            track_leaving(hwnd, TME_LEAVE);
            point_at_button(id, None);
            tell_modifiers(id, keys::modifiers());
            let at = in_content(id, point_of(lparam));
            send(id, WindowEvent::PointerMoved(Pointer::mouse(at)));
        }
        // Also sent when a panel comes under a mouse that rests.
        WM_MOUSELEAVE => {
            if !cursor::is_over_any(id) {
                send(id, WindowEvent::PointerLeft);
            }
        }
        WM_CAPTURECHANGED => {
            if MOUSE_HELD.replace(0) != 0 {
                let mut at = POINT::default();
                let _ = unsafe { GetCursorPos(&mut at) };
                let pointer = Pointer::mouse(from_screen(id, at));
                send(id, WindowEvent::PointerCancelled(pointer));
            }
        }
        _ => {
            tell_modifiers(id, keys::modifiers());
            let turned = f32::from(high_word(wparam) as i16) / WHEEL_DELTA as f32;
            let sideways = message == WM_MOUSEHWHEEL;
            let by = turned * wheel_notch(id, hwnd, sideways);
            let shift = unsafe { GetKeyState(i32::from(VK_SHIFT.0)) } < 0;
            let delta = match (sideways, shift) {
                (true, _) => Point { x: -by, y: 0.0 },
                (false, true) => Point { x: by, y: 0.0 },
                (false, false) => Point { x: 0.0, y: by },
            };
            let position = from_screen(id, point_of(lparam));
            send(
                id,
                WindowEvent::Scroll {
                    position,
                    delta,
                    precise: turned.fract() != 0.0,
                    momentum: false,
                },
            );
        }
    }
}

/// How far one notch of a wheel scrolls window `id`, in points.
pub(super) fn wheel_notch(id: WindowId, hwnd: HWND, sideways: bool) -> f32 {
    let setting = if sideways {
        SPI_GETWHEELSCROLLCHARS
    } else {
        SPI_GETWHEELSCROLLLINES
    };
    let mut lines = 3u32;
    unsafe {
        let to = Some((&raw mut lines).cast());
        let _ = SystemParametersInfoW(setting, 0, to, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0));
    }
    if lines == WHEEL_PAGE {
        pixels(hwnd).1 as f32 / scale_of(id)
    } else {
        lines as f32 * WHEEL_LINE
    }
}

/// 2 for the second press in a row in the same place, and so on.
fn count_press(window: WindowId, button: u8, at: POINT) -> u32 {
    let time = unsafe { GetMessageTime() };
    let (wide, high) = unsafe {
        (
            GetSystemMetrics(SM_CXDOUBLECLK),
            GetSystemMetrics(SM_CYDOUBLECLK),
        )
    };
    LAST_PRESS.with_borrow_mut(|last| {
        let again = last.as_ref().filter(|last| {
            (last.window, last.button) == (window, button)
                && time.wrapping_sub(last.time) as u32 <= unsafe { GetDoubleClickTime() }
                && (at.x - last.at.x).abs() * 2 <= wide
                && (at.y - last.at.y).abs() * 2 <= high
        });
        let count = again.map_or(1, |last| last.count + 1);
        *last = Some(LastPress {
            window,
            button,
            time,
            at,
            count,
        });
        count
    })
}

fn last_count(button: u8) -> u32 {
    LAST_PRESS.with_borrow(|last| {
        let last = last.as_ref().filter(|last| last.button == button);
        last.map_or(1, |last| last.count)
    })
}

fn mouse_button(id: WindowId, hwnd: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) {
    let (button, number) = match message {
        WM_LBUTTONDOWN | WM_LBUTTONUP => (Button::Primary, 0),
        WM_RBUTTONDOWN | WM_RBUTTONUP => (Button::Secondary, 1),
        WM_MBUTTONDOWN | WM_MBUTTONUP => (Button::Middle, 2),
        _ => {
            let number = 2 + high_word(wparam).clamp(1, 2) as u8;
            (Button::Other(number), number)
        }
    };
    let down = matches!(
        message,
        WM_LBUTTONDOWN | WM_RBUTTONDOWN | WM_MBUTTONDOWN | WM_XBUTTONDOWN
    );
    let at = point_of(lparam);
    let held = MOUSE_HELD.get();
    let count = if down {
        if held == 0 {
            unsafe { SetCapture(hwnd) };
        }
        MOUSE_HELD.set(held | 1 << number);
        count_press(id, number, at)
    } else {
        MOUSE_HELD.set(held & !(1 << number));
        last_count(number)
    };
    let modifiers = keys::modifiers();
    tell_modifiers(id, modifiers);
    let event = PointerButton {
        pointer: Pointer::mouse(in_content(id, at)),
        button,
        modifiers,
        count,
    };
    if down {
        send(id, WindowEvent::PointerDown(event));
        return;
    }
    if held != 0 && MOUSE_HELD.get() == 0 {
        let _ = unsafe { ReleaseCapture() };
    }
    release_button(id, None);
    send(id, WindowEvent::PointerUp(event));
}

/// The mouse on the frame, or on the buttons over the content.
fn outside_content(id: WindowId, hwnd: HWND, message: u32, wparam: WPARAM) -> Option<LRESULT> {
    let button = WindowButton::of_hit_code(wparam.0 as u32)
        // Those of a frame of the system's are its own.
        .filter(|_| super::window::buttons_of(id).is_some_and(|(places, _)| !places.is_empty()));
    match message {
        WM_NCMOUSEMOVE => {
            track_leaving(hwnd, TME_LEAVE | TME_NONCLIENT);
            point_at_button(id, button);
        }
        WM_NCMOUSELEAVE => point_at_button(id, None),
        WM_NCLBUTTONDOWN | WM_NCLBUTTONDBLCLK if button.is_some() => {
            dispatch(Event::PressOutsideContent);
            update(id, |open| open.pressed = button);
            send(id, WindowEvent::Redraw);
        }
        WM_NCLBUTTONUP if button.is_some() => release_button(id, button),
        WM_NCLBUTTONDOWN | WM_NCRBUTTONDOWN | WM_NCMBUTTONDOWN | WM_NCXBUTTONDOWN => {
            dispatch(Event::PressOutsideContent);
            return None;
        }
        _ => {}
    }
    button.map(|_| LRESULT(0))
}

fn point_at_button(id: WindowId, button: Option<WindowButton>) {
    let let_go = unsafe { GetKeyState(i32::from(VK_LBUTTON.0)) } >= 0;
    let changed = update(id, |open| {
        let before = (open.hovered, open.pressed);
        open.hovered = button;
        if let_go {
            open.pressed = None;
        }
        before != (open.hovered, open.pressed)
    });
    if changed == Some(true) {
        send(id, WindowEvent::Redraw);
    }
}

/// Does what the pressed button is for if the mouse is let go on it.
fn release_button(id: WindowId, on: Option<WindowButton>) {
    let Some(pressed) = update(id, |open| open.pressed.take()).flatten() else {
        return;
    };
    send(id, WindowEvent::Redraw);
    let Some(hwnd) = native(id).filter(|_| on == Some(pressed)) else {
        return;
    };
    let command = match pressed {
        WindowButton::Minimize => SC_MINIMIZE,
        WindowButton::Maximize if unsafe { IsZoomed(hwnd) }.as_bool() => SC_RESTORE,
        WindowButton::Maximize => SC_MAXIMIZE,
        WindowButton::Close => SC_CLOSE,
    };
    let command = WPARAM(command as usize);
    let _ = unsafe { PostMessageW(Some(hwnd), WM_SYSCOMMAND, command, LPARAM(0)) };
}

/// A finger or a pen.
fn pointer(id: WindowId, hwnd: HWND, message: u32, wparam: WPARAM) -> Option<LRESULT> {
    let number = u32::from(wparam.0 as u16);
    let mut info = POINTER_INFO::default();
    unsafe { GetPointerInfo(number, &mut info) }.ok()?;
    let kind = match info.pointerType {
        PT_TOUCH => PointerKind::Touch,
        PT_PEN => PointerKind::Pen,
        _ => return None,
    };
    let at = info.ptPixelLocation;
    if drag_by_finger(number, at, message) {
        return Some(LRESULT(0));
    }
    let pointer = Pointer {
        kind,
        id: u64::from(number),
        position: from_screen(id, at),
    };
    tell_modifiers(id, keys::modifiers());
    let secondary = info.pointerFlags.contains(POINTER_FLAG_SECONDBUTTON);
    let button = |count| PointerButton {
        pointer,
        button: if secondary && kind == PointerKind::Pen {
            Button::Secondary
        } else {
            Button::Primary
        },
        modifiers: keys::modifiers(),
        count,
    };
    let kind = 0x80 | info.pointerType.0 as u8;
    match message {
        WM_POINTERDOWN => {
            if unsafe { GetForegroundWindow() } != hwnd
                && matches!(kind_of(id), Some(Kind::Window { .. } | Kind::Dialog { .. }))
            {
                let _ = unsafe { SetForegroundWindow(hwnd) };
            }
            let count = count_press(id, kind, at);
            POINTER_DOWN.set(Some(info));
            send(id, WindowEvent::PointerDown(button(count)));
            POINTER_DOWN.set(None);
        }
        WM_POINTERUPDATE => {
            send(id, WindowEvent::PointerMoved(pointer));
            gesture::moved(&info);
        }
        WM_POINTERUP if !info.pointerFlags.contains(POINTER_FLAG_CANCELED) => {
            gesture::lifted(&info);
            send(id, WindowEvent::PointerUp(button(last_count(kind))));
        }
        _ => {
            gesture::cancelled(&info);
            send(id, WindowEvent::PointerCancelled(pointer));
        }
    }
    Some(LRESULT(0))
}

/// Moves `hwnd` with what just went down on it, until that is let go.
pub(super) fn drag(hwnd: HWND) {
    if let Some(down) = POINTER_DOWN.get() {
        let (pointer, at) = (down.pointerId, down.ptPixelLocation);
        let mut rect = RECT::default();
        if unsafe { GetWindowRect(hwnd, &mut rect) }.is_ok() {
            let grip = POINT {
                x: rect.left - at.x,
                y: rect.top - at.y,
            };
            FINGER_DRAG.set(Some(FingerDrag {
                pointer,
                hwnd,
                grip,
            }));
        }
        return;
    }
    if MOUSE_HELD.replace(0) == 0 {
        return;
    }
    super::queue::after_handler(move || unsafe {
        let _ = ReleaseCapture();
        let mut at = POINT::default();
        let _ = GetCursorPos(&mut at);
        let at = LPARAM(((at.y as isize) << 16) | (at.x as isize & 0xffff));
        let on = WPARAM(HTCAPTION as usize);
        SendMessageW(hwnd, WM_NCLBUTTONDOWN, Some(on), Some(at));
    });
}

fn drag_by_finger(pointer: u32, at: POINT, message: u32) -> bool {
    let to = FINGER_DRAG.with_borrow_mut(|drag| {
        let dragged = drag.as_ref().filter(|drag| drag.pointer == pointer)?;
        let to = (dragged.hwnd, dragged.grip.x + at.x, dragged.grip.y + at.y);
        if message != WM_POINTERUPDATE {
            *drag = None;
        }
        Some(to)
    });
    let Some((hwnd, x, y)) = to else {
        return false;
    };
    let flags = SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE;
    let _ = unsafe { SetWindowPos(hwnd, None, x, y, 0, 0, flags) };
    true
}

fn key_down(
    id: WindowId,
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> Option<LRESULT> {
    let press = MSG {
        hwnd,
        message,
        wParam: wparam,
        lParam: lparam,
        ..MSG::default()
    };
    let key = wparam.0 as u16;
    // Closing the window and its menu are the system's.
    if message == WM_SYSKEYDOWN && (key == VK_F4.0 || key == VK_SPACE.0) {
        let _ = unsafe { TranslateMessage(&press) };
        return None;
    }
    let Some(key) = keys::key_of(wparam, lparam) else {
        // Dead keys take effect in what comes after them.
        let _ = unsafe { TranslateMessage(&press) };
        return None;
    };
    KEY_DOWN.set(Some(press));
    send(id, WindowEvent::KeyDown(key));
    KEY_DOWN.set(None);
    Some(LRESULT(0))
}

fn typed(id: WindowId, unit: u16) {
    let high = HIGH_SURROGATE.take();
    if (0xd800..0xdc00).contains(&unit) {
        HIGH_SURROGATE.set(Some(unit));
        return;
    }
    let units: Vec<u16> = high.into_iter().chain([unit]).collect();
    let text = String::from_utf16_lossy(&units);
    if !text.chars().any(char::is_control) {
        send(id, WindowEvent::Text(TextEvent::Insert(text)));
    }
}
