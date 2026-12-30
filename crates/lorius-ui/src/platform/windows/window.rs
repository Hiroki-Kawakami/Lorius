/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

use std::cell::RefCell;
use std::rc::Rc;

use lorius_gfx::{Corners, Point, Rect, Size};
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::{
    DWMWA_TRANSITIONS_FORCEDISABLED, DWMWA_USE_IMMERSIVE_DARK_MODE, DwmExtendFrameIntoClientArea,
    DwmSetWindowAttribute,
};
use windows::Win32::Graphics::Gdi::{
    ClientToScreen, GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromWindow,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW};
use windows::Win32::UI::Controls::MARGINS;
use windows::Win32::UI::HiDpi::{
    AdjustWindowRectExForDpi, GetDpiForWindow, GetSystemMetricsForDpi,
};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{BOOL, HSTRING, PCWSTR, Result, w};

use super::buttons::{self, Button, Look};
use super::stage::Stage;
use super::{WINDOWS, dispatch, drag, proc, screen_keyboard, scrollbars};
use crate::core::cursor::Cursor;
use crate::core::geometry::{Insets, SafeArea};
use crate::platform::{
    Appearance, Controls, Event, Metrics, Panel, PanelPose, WindowEvent, WindowId, WindowOptions,
};

const CLASS: PCWSTR = w!("LoriusWindow");
const STANDARD_DPI: f32 = 96.0;
pub(super) const DIALOG_TITLE_BAR: f32 = 32.0;

#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum Kind {
    Window {
        resizable: bool,
        min_size: Size,
        /// The height of the title bar where the content reaches under it.
        title_bar: Option<f32>,
    },
    Popover {
        parent: WindowId,
        takes_pointer: bool,
    },
    Dialog {
        parent: WindowId,
        closable: bool,
    },
}

impl Kind {
    pub(super) fn parent(self) -> Option<WindowId> {
        match self {
            Self::Window { .. } => None,
            Self::Popover { parent, .. } | Self::Dialog { parent, .. } => Some(parent),
        }
    }

    /// Whether the content covers what would be the frame.
    fn fills_frame(self) -> bool {
        !matches!(
            self,
            Self::Window {
                title_bar: None,
                ..
            }
        )
    }

    /// The buttons drawn over the content, and how high the bar they are in is.
    fn buttons(self) -> (&'static [Button], f32) {
        match self {
            Self::Window {
                title_bar: Some(height),
                ..
            } => (&[Button::Minimize, Button::Maximize, Button::Close], height),
            Self::Dialog { closable: true, .. } => (&[Button::Close], DIALOG_TITLE_BAR),
            _ => (&[], 0.0),
        }
    }
}

#[derive(Clone)]
pub(super) struct OpenWindow {
    pub(super) hwnd: HWND,
    pub(super) kind: Kind,
    /// `None` where DirectComposition failed.
    pub(super) stage: Option<Rc<RefCell<Stage>>>,
    /// Where the content was when the window last moved, in pixels of the screen.
    pub(super) origin: POINT,
    pub(super) hovered: Option<Button>,
    pub(super) pressed: Option<Button>,
    pub(super) active: bool,
    /// The app has it take no input.
    pub(super) blocked: bool,
    /// The size of a panel, in pixels, while it shows at another.
    unscaled: Option<(u32, u32)>,
    /// The shape of the pointer over the content.
    pub(super) cursor: Cursor,
    /// Set while it fills the screen.
    before_full_screen: Option<BeforeFullScreen>,
}

#[derive(Clone, Copy)]
struct BeforeFullScreen {
    placement: WINDOWPLACEMENT,
    /// The styles that make its frame.
    style: isize,
}

impl OpenWindow {
    /// The size in pixels of its picture.
    pub(super) fn pixels(&self) -> (u32, u32) {
        self.unscaled.unwrap_or_else(|| pixels(self.hwnd))
    }
}

pub(super) fn register_class() {
    let instance = unsafe { GetModuleHandleW(None) }.unwrap_or_default().into();
    let class = WNDCLASSEXW {
        cbSize: size_of::<WNDCLASSEXW>() as u32,
        lpfnWndProc: Some(proc::window_proc),
        hInstance: instance,
        // The icon with the number 1, where the executable has one.
        hIcon: unsafe { LoadIconW(Some(instance), PCWSTR(1 as _)) }.unwrap_or_default(),
        hCursor: unsafe { LoadCursorW(None, IDC_ARROW) }.unwrap_or_default(),
        lpszClassName: CLASS,
        ..WNDCLASSEXW::default()
    };
    if unsafe { RegisterClassExW(&class) } == 0 {
        eprintln!(
            "[lorius] RegisterClassExW: {}",
            windows::core::Error::from_thread()
        );
    }
}

fn create(
    id: WindowId,
    kind: Kind,
    title: &str,
    (ex_style, style): (WINDOW_EX_STYLE, WINDOW_STYLE),
    owner: Option<HWND>,
) -> Result<OpenWindow> {
    unsafe {
        let hwnd = CreateWindowExW(
            // Without it, what the window showed last would stay under the pictures.
            ex_style | WS_EX_NOREDIRECTIONBITMAP,
            CLASS,
            &HSTRING::from(title),
            style,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            owner,
            None,
            Some(GetModuleHandleW(None)?.into()),
            None,
        )?;
        // 0 stands for none.
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, id.0 as isize + 1);
        let stage = Stage::new(hwnd).map_err(|e| eprintln!("[lorius] {e}")).ok();
        if kind.fills_frame() && !matches!(kind, Kind::Popover { .. }) {
            // Keeps the shadow of a window without a frame of its own.
            let line = MARGINS {
                cyTopHeight: 1,
                ..MARGINS::default()
            };
            if let Err(e) = DwmExtendFrameIntoClientArea(hwnd, &line) {
                eprintln!("[lorius] DwmExtendFrameIntoClientArea: {e}");
            }
        }
        set_dark(hwnd, appearance());
        drag::register(id, hwnd);
        Ok(OpenWindow {
            hwnd,
            kind,
            stage: stage.map(|stage| Rc::new(RefCell::new(stage))),
            origin: POINT::default(),
            hovered: None,
            pressed: None,
            active: false,
            blocked: false,
            unscaled: None,
            cursor: Cursor::Arrow,
            before_full_screen: None,
        })
    }
}

/// Opens hidden.
pub(super) fn open_window(id: WindowId, options: &WindowOptions) -> Result<()> {
    let kind = Kind::Window {
        resizable: options.resizable,
        min_size: options.min_size,
        title_bar: options.title_bar,
    };
    let mut style = WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX;
    if options.resizable {
        style |= WS_THICKFRAME | WS_MAXIMIZEBOX;
    }
    let styles = (WINDOW_EX_STYLE(0), style);
    let open = create(id, kind, &options.title, styles, None)?;
    let hwnd = open.hwnd;
    WINDOWS.with_borrow_mut(|windows| windows.insert(id, open));
    let size = outer_size(hwnd, kind, options.size);
    let area = work_area(hwnd).unwrap_or_default();
    let middle = |from: i32, to: i32, length: i32| (from + (to - from - length) / 2).max(from);
    unsafe {
        SetWindowPos(
            hwnd,
            None,
            middle(area.left, area.right, size.cx),
            middle(area.top, area.bottom, size.cy),
            size.cx,
            size.cy,
            SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED,
        )
    }?;
    set_origin(id);
    screen_keyboard::watch(id, hwnd);
    Ok(())
}

/// Opens hidden, `frame` being in the content of the window that `over` is.
pub(super) fn open_panel(
    id: WindowId,
    parent: WindowId,
    over: HWND,
    (frame, pose): (Rect, PanelPose),
    panel: Panel,
) -> Result<()> {
    let popup = WS_POPUP | WS_CLIPSIBLINGS;
    let dialog = |closable| Kind::Dialog { parent, closable };
    // Owned windows stay above their owner, whichever is active, and go with it: a dialog is not
    // owned by another one that may close first.
    let (kind, title, styles, owner) = match panel {
        Panel::Popover {
            over: under,
            takes_pointer,
        } => (
            Kind::Popover {
                parent,
                takes_pointer,
            },
            String::new(),
            (WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW, popup),
            native(under).unwrap_or(over),
        ),
        Panel::Dialog { title } => (
            dialog(true),
            title,
            (WS_EX_LAYERED, popup | WS_CAPTION | WS_SYSMENU),
            over,
        ),
        // The system's menu would have it moved.
        Panel::Alert { title } => (
            dialog(false),
            title,
            (WS_EX_LAYERED, popup | WS_CAPTION),
            over,
        ),
    };
    let open = create(id, kind, &title, styles, Some(owner))?;
    if let Kind::Dialog { .. } = kind {
        // The app has it appear and disappear.
        let on = BOOL::from(true);
        let set = unsafe {
            DwmSetWindowAttribute(
                open.hwnd,
                DWMWA_TRANSITIONS_FORCEDISABLED,
                (&raw const on).cast(),
                size_of::<BOOL>() as u32,
            )
        };
        if let Err(e) = set {
            eprintln!("[lorius] DWMWA_TRANSITIONS_FORCEDISABLED: {e}");
        }
    }
    WINDOWS.with_borrow_mut(|windows| windows.insert(id, open));
    place_panel(parent, id, frame, pose, SWP_FRAMECHANGED);
    set_origin(id);
    Ok(())
}

pub(super) fn native(id: WindowId) -> Option<HWND> {
    WINDOWS.with_borrow(|windows| windows.get(&id).map(|open| open.hwnd))
}

pub(super) fn kind_of(id: WindowId) -> Option<Kind> {
    WINDOWS.with_borrow(|windows| windows.get(&id).map(|open| open.kind))
}

pub(super) fn update<R>(id: WindowId, change: impl FnOnce(&mut OpenWindow) -> R) -> Option<R> {
    WINDOWS.with_borrow_mut(|windows| windows.get_mut(&id).map(change))
}

/// Physical pixels per point in `id`: a panel has that of its window, wherever it is.
pub(super) fn scale_of(id: WindowId) -> f32 {
    let of = kind_of(id).and_then(Kind::parent).unwrap_or(id);
    native(of).map_or(1.0, |hwnd| {
        let dpi = unsafe { GetDpiForWindow(hwnd) };
        dpi as f32 / STANDARD_DPI
    })
}

/// The size in pixels of the content.
pub(super) fn pixels(hwnd: HWND) -> (u32, u32) {
    let mut rect = RECT::default();
    let _ = unsafe { GetClientRect(hwnd, &mut rect) };
    (rect.right.max(1) as u32, rect.bottom.max(1) as u32)
}

fn client_origin(hwnd: HWND) -> POINT {
    let mut point = POINT::default();
    let _ = unsafe { ClientToScreen(hwnd, &mut point) };
    point
}

pub(super) fn set_origin(id: WindowId) {
    if let Some(hwnd) = native(id) {
        let origin = client_origin(hwnd);
        update(id, |open| open.origin = origin);
    }
}

/// `at` on the screen, in the content of `id`.
pub(super) fn from_screen(id: WindowId, at: POINT) -> Point {
    let origin = native(id).map(client_origin).unwrap_or_default();
    let scale = scale_of(id);
    Point {
        x: (at.x - origin.x) as f32 / scale,
        y: (at.y - origin.y) as f32 / scale,
    }
}

fn rect_from_screen(id: WindowId, rect: RECT) -> Rect {
    let (left, top) = (rect.left, rect.top);
    let from = from_screen(id, POINT { x: left, y: top });
    let scale = scale_of(id);
    Rect::new(
        from.x,
        from.y,
        (rect.right - left) as f32 / scale,
        (rect.bottom - top) as f32 / scale,
    )
}

/// `frame` in the content of `id`, on the screen.
pub(super) fn to_screen(id: WindowId, frame: Rect) -> RECT {
    let origin = native(id).map(client_origin).unwrap_or_default();
    let scale = scale_of(id);
    let pixels = |length: f32| (length * scale).round() as i32;
    let (left, top) = (origin.x + pixels(frame.x), origin.y + pixels(frame.y));
    RECT {
        left,
        top,
        right: left + pixels(frame.width),
        bottom: top + pixels(frame.height),
    }
}

pub(super) fn place_panel(
    parent: WindowId,
    panel: WindowId,
    frame: Rect,
    pose: PanelPose,
    flags: SET_WINDOW_POS_FLAGS,
) {
    let Some((hwnd, kind)) = native(panel).zip(kind_of(panel)) else {
        return;
    };
    let whole = to_screen(parent, frame);
    let size = (whole.right - whole.left, whole.bottom - whole.top);
    let unscaled = (pose.scale != 1.0).then(|| (size.0.max(1) as u32, size.1.max(1) as u32));
    let changed = update(panel, |open| {
        let before = std::mem::replace(&mut open.unscaled, unscaled);
        (before.is_some() || unscaled.is_some()).then(|| open.stage.clone())
    });
    if let Some(stage) = changed.flatten().flatten()
        && let Err(e) = stage.borrow_mut().set_scale(pose.scale)
    {
        eprintln!("[lorius] {e}");
    }
    if let Kind::Dialog { .. } = kind {
        let alpha = (pose.opacity.clamp(0.0, 1.0) * 255.0).round() as u8;
        let set = unsafe { SetLayeredWindowAttributes(hwnd, COLORREF(0), alpha, LWA_ALPHA) };
        if let Err(e) = set {
            eprintln!("[lorius] SetLayeredWindowAttributes: {e}");
        }
    }
    let rect = to_screen(parent, pose.of(frame));
    let placed = unsafe {
        SetWindowPos(
            hwnd,
            None,
            rect.left,
            rect.top,
            rect.right - rect.left,
            rect.bottom - rect.top,
            SWP_NOZORDER | SWP_NOACTIVATE | flags,
        )
    };
    if let Err(e) = placed {
        eprintln!("[lorius] placing a panel: {e}");
    }
}

/// Has the pointer reach what is under the panel `hwnd`, which is a layered window.
pub(super) fn let_through(hwnd: HWND) {
    unsafe {
        let ex_style = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) | WS_EX_TRANSPARENT.0 as isize;
        SetWindowLongPtrW(hwnd, GWL_EXSTYLE, ex_style);
    }
}

pub(super) fn panel_frame(parent: WindowId, panel: WindowId) -> Option<Rect> {
    let mut rect = RECT::default();
    unsafe { GetWindowRect(native(panel)?, &mut rect) }.ok()?;
    Some(rect_from_screen(parent, rect))
}

fn work_area(hwnd: HWND) -> Option<RECT> {
    monitor_of(hwnd).map(|info| info.rcWork)
}

fn monitor_of(hwnd: HWND) -> Option<MONITORINFO> {
    let mut info = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..MONITORINFO::default()
    };
    let found = unsafe {
        let monitor = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
        GetMonitorInfoW(monitor, &mut info)
    };
    found.as_bool().then_some(info)
}

pub(super) fn screen_area(id: WindowId) -> Option<Rect> {
    let mut area = work_area(native(id)?)?;
    area.bottom -= screen_keyboard::covers(area);
    Some(rect_from_screen(id, area))
}

/// How large a window is whose content is `size`.
fn outer_size(hwnd: HWND, kind: Kind, size: Size) -> windows::Win32::Foundation::SIZE {
    let dpi = unsafe { GetDpiForWindow(hwnd) };
    let pixels = |length: f32| (length * dpi as f32 / STANDARD_DPI).round() as i32;
    let mut rect = RECT {
        left: 0,
        top: 0,
        right: pixels(size.width),
        bottom: pixels(size.height),
    };
    unsafe {
        let style = WINDOW_STYLE(GetWindowLongPtrW(hwnd, GWL_STYLE) as u32);
        let ex_style = WINDOW_EX_STYLE(GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32);
        let _ = AdjustWindowRectExForDpi(&mut rect, style, false, ex_style, dpi);
    }
    if kind.fills_frame() {
        rect.top = 0;
    }
    windows::Win32::Foundation::SIZE {
        cx: rect.right - rect.left,
        cy: rect.bottom - rect.top,
    }
}

pub(super) fn appearance() -> Appearance {
    let (mut light, mut size) = (1u32, size_of::<u32>() as u32);
    let read = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            w!("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize"),
            w!("AppsUseLightTheme"),
            RRF_RT_REG_DWORD,
            None,
            Some((&raw mut light).cast()),
            Some(&mut size),
        )
    };
    // Missing until the user first chose.
    if read.is_ok() && light == 0 {
        Appearance::Dark
    } else {
        Appearance::Light
    }
}

fn reduced_motion() -> bool {
    let mut animates = BOOL::from(true);
    let read = unsafe {
        SystemParametersInfoW(
            SPI_GETCLIENTAREAANIMATION,
            0,
            Some((&raw mut animates).cast()),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
    };
    if let Err(e) = read {
        eprintln!("[lorius] SPI_GETCLIENTAREAANIMATION: {e}");
    }
    !animates.as_bool()
}

/// Has the system draw its part of the window in `appearance`.
pub(super) fn set_dark(hwnd: HWND, appearance: Appearance) {
    let dark = BOOL::from(appearance == Appearance::Dark);
    let set = unsafe {
        DwmSetWindowAttribute(
            hwnd,
            DWMWA_USE_IMMERSIVE_DARK_MODE,
            (&raw const dark).cast(),
            size_of::<BOOL>() as u32,
        )
    };
    if let Err(e) = set {
        eprintln!("[lorius] DWMWA_USE_IMMERSIVE_DARK_MODE: {e}");
    }
}

pub(super) fn window_changed(id: WindowId) {
    let Some((hwnd, kind)) = native(id).zip(kind_of(id)) else {
        return;
    };
    if kind.parent().is_some() || unsafe { IsIconic(hwnd) }.as_bool() {
        return;
    }
    let (width, height) = pixels(hwnd);
    let scale = scale_of(id);
    let (buttons, title_bar) = buttons_on(id, kind);
    let corner = to_screen(id, Rect::default());
    let on_screen = RECT {
        right: corner.left + width as i32,
        bottom: corner.top + height as i32,
        ..corner
    };
    let covered = screen_keyboard::covers(on_screen);
    let metrics = Metrics {
        size: Size {
            width: width as f32 / scale,
            height: height as f32 / scale,
        },
        scale,
        safe_area: SafeArea {
            hidden: Insets {
                top: title_bar,
                bottom: covered as f32 / scale,
                ..Insets::ZERO
            },
            ..SafeArea::default()
        },
        controls: Controls {
            leading: 0.0,
            trailing: buttons::WIDTH * buttons.len() as f32,
        },
        covered_top: 0.0,
        appearance: appearance(),
        reduced_motion: reduced_motion(),
        scrollbars: scrollbars::shown(),
        scroll_buttons: Some(scrollbars::buttons(proc::wheel_notch(id, hwnd, false))),
        // Bars keep far enough from the ends for the corners there are.
        corners: Corners::SQUARE,
        has_system_menu_bar: false,
    };
    let event = WindowEvent::Changed(metrics);
    dispatch(Event::Window { window: id, event });
}

/// The buttons over the content of `id`, and how high the bar they are in is.
fn buttons_on(id: WindowId, kind: Kind) -> (&'static [Button], f32) {
    let (buttons, height) = kind.buttons();
    (if fills_screen(id) { &[] } else { buttons }, height)
}

pub(super) fn fills_screen(id: WindowId) -> bool {
    update(id, |open| open.before_full_screen.is_some()).unwrap_or(false)
}

/// Has window `id` cover its whole screen without a frame, or be as it was before.
pub(super) fn toggle_full_screen(id: WindowId) {
    let Some(hwnd) = native(id) else {
        return;
    };
    let style = unsafe { GetWindowLongPtrW(hwnd, GWL_STYLE) };
    let framed = (WS_OVERLAPPEDWINDOW | WS_MAXIMIZE).0 as isize;
    if let Some(before) = update(id, |open| open.before_full_screen.take()).flatten() {
        unsafe {
            SetWindowLongPtrW(hwnd, GWL_STYLE, style | before.style);
            if let Err(e) = SetWindowPlacement(hwnd, &before.placement) {
                eprintln!("[lorius] SetWindowPlacement: {e}");
            }
            let flags = SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_FRAMECHANGED;
            let _ = SetWindowPos(hwnd, None, 0, 0, 0, 0, flags);
        }
    } else {
        let mut placement = WINDOWPLACEMENT {
            length: size_of::<WINDOWPLACEMENT>() as u32,
            ..WINDOWPLACEMENT::default()
        };
        if let Err(e) = unsafe { GetWindowPlacement(hwnd, &mut placement) } {
            eprintln!("[lorius] GetWindowPlacement: {e}");
            return;
        }
        let before = BeforeFullScreen {
            placement,
            // The placement has it maximized again.
            style: style & framed & !(WS_MAXIMIZE.0 as isize),
        };
        update(id, |open| open.before_full_screen = Some(before));
        unsafe { SetWindowLongPtrW(hwnd, GWL_STYLE, style & !framed) };
        cover_screen(id);
    }
    window_changed(id);
}

/// Has window `id` cover the screen it is on, if it is to fill one.
pub(super) fn cover_screen(id: WindowId) {
    let Some(hwnd) = native(id).filter(|_| fills_screen(id)) else {
        return;
    };
    let Some(info) = monitor_of(hwnd) else {
        return;
    };
    let RECT {
        left,
        top,
        right,
        bottom,
    } = info.rcMonitor;
    let flags = SWP_NOOWNERZORDER | SWP_FRAMECHANGED;
    let (width, height) = (right - left, bottom - top);
    let placed = unsafe { SetWindowPos(hwnd, Some(HWND_TOP), left, top, width, height, flags) };
    if let Err(e) = placed {
        eprintln!("[lorius] filling the screen: {e}");
    }
}

/// How the buttons over the content of `id` look, and where they are.
pub(super) fn buttons_of(id: WindowId) -> Option<(Vec<(Button, Rect)>, Look)> {
    let open = WINDOWS.with_borrow(|windows| windows.get(&id).cloned())?;
    let (buttons, height) = buttons_on(id, open.kind);
    let width = open.pixels().0 as f32 / scale_of(id);
    let look = Look {
        active: open.active,
        maximized: unsafe { IsZoomed(open.hwnd) }.as_bool(),
        resizable: matches!(
            open.kind,
            Kind::Window {
                resizable: true,
                ..
            }
        ),
        hovered: open.hovered,
        pressed: open.pressed,
    };
    Some((buttons::places(buttons, width, height).collect(), look))
}

/// `WM_NCCALCSIZE`: gives the content the title bar, or all of the window.
pub(super) fn content_of_frame(
    id: WindowId,
    hwnd: HWND,
    kind: Kind,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let default = || unsafe { DefWindowProcW(hwnd, WM_NCCALCSIZE, wparam, lparam) };
    if wparam.0 == 0 || !kind.fills_frame() {
        return default();
    }
    if kind.parent().is_some() || fills_screen(id) {
        return LRESULT(0);
    }
    // The first rectangle goes in as the window and comes out as the content.
    let rect = lparam.0 as *mut RECT;
    let top = unsafe { (*rect).top };
    let result = default();
    unsafe {
        (*rect).top = if IsZoomed(hwnd).as_bool() {
            // A maximized window reaches past the screen by its frame.
            let caption = GetSystemMetricsForDpi(SM_CYCAPTION, GetDpiForWindow(hwnd));
            (*rect).top - caption
        } else {
            top
        };
    }
    result
}

/// `WM_NCHITTEST`.
pub(super) fn part_at(id: WindowId, hwnd: HWND, kind: Kind, lparam: LPARAM) -> u32 {
    if fills_screen(id) {
        return HTCLIENT;
    }
    if !kind.fills_frame() {
        return unsafe { DefWindowProcW(hwnd, WM_NCHITTEST, WPARAM(0), lparam) }.0 as u32;
    }
    let resizable = matches!(
        kind,
        Kind::Window {
            resizable: true,
            ..
        }
    ) && !unsafe { IsZoomed(hwnd) }.as_bool();
    if kind.parent().is_none() {
        let part = unsafe { DefWindowProcW(hwnd, WM_NCHITTEST, WPARAM(0), lparam) }.0 as u32;
        // The sides and the bottom are still the system's.
        if part != HTCLIENT {
            return part;
        }
    }
    let at = from_screen(id, proc::point_of(lparam));
    if resizable {
        let dpi = unsafe { GetDpiForWindow(hwnd) };
        let frame = unsafe {
            GetSystemMetricsForDpi(SM_CYSIZEFRAME, dpi)
                + GetSystemMetricsForDpi(SM_CXPADDEDBORDER, dpi)
        } as f32
            / scale_of(id);
        if at.y < frame {
            let width = pixels(hwnd).0 as f32 / scale_of(id);
            return match at.x {
                x if x < frame => HTTOPLEFT,
                x if x >= width - frame => HTTOPRIGHT,
                _ => HTTOP,
            };
        }
    }
    let Some((places, look)) = buttons_of(id) else {
        return HTCLIENT;
    };
    let mut from_end = places.iter().rev();
    match from_end.find(|(_, rect)| at.x >= rect.x && at.y < rect.height) {
        Some((Button::Maximize, _)) if !look.resizable => HTCLIENT,
        Some((button, _)) => button.hit_code(),
        None => HTCLIENT,
    }
}

/// `WM_GETMINMAXINFO`.
pub(super) fn limit_size(hwnd: HWND, kind: Kind, info: &mut MINMAXINFO) {
    if let Kind::Window { min_size, .. } = kind {
        let least = outer_size(hwnd, kind, min_size);
        info.ptMinTrackSize.x = info.ptMinTrackSize.x.max(least.cx);
        info.ptMinTrackSize.y = info.ptMinTrackSize.y.max(least.cy);
    }
}

/// Moves the panels of `id` along with it.
pub(super) fn take_panels_along(id: WindowId) {
    let Some(hwnd) = native(id) else {
        return;
    };
    let origin = client_origin(hwnd);
    let Some(before) = update(id, |open| std::mem::replace(&mut open.origin, origin)) else {
        return;
    };
    let (x, y) = (origin.x - before.x, origin.y - before.y);
    if (x, y) == (0, 0) {
        return;
    }
    let panels: Vec<HWND> = WINDOWS.with_borrow(|windows| {
        let of_it = windows.values().filter(|w| w.kind.parent() == Some(id));
        of_it.map(|open| open.hwnd).collect()
    });
    for panel in panels {
        let mut rect = RECT::default();
        unsafe {
            if GetWindowRect(panel, &mut rect).is_ok() {
                let flags = SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE;
                let _ = SetWindowPos(panel, None, rect.left + x, rect.top + y, 0, 0, flags);
            }
        }
    }
}
