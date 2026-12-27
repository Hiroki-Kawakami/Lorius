/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

use std::cell::RefCell;
use std::time::Duration;

use lorius_gfx::{Corners, Rect, Size};
use objc2::rc::Retained;
use objc2::runtime::{NSObject, ProtocolObject};
use objc2::{DefinedClass, MainThreadOnly, available, define_class, msg_send, sel};
use objc2_app_kit::{
    NSAppearanceCustomization, NSAppearanceNameAqua, NSAppearanceNameDarkAqua, NSBackingStoreType,
    NSButton, NSColor, NSScroller, NSScrollerStyle, NSViewLayoutRegion,
    NSViewLayoutRegionAdaptivityAxis, NSWindow, NSWindowAnimationBehavior, NSWindowButton,
    NSWindowDelegate, NSWindowOrderingMode, NSWindowStyleMask, NSWindowTitleVisibility,
    NSWorkspace,
};
use objc2_foundation::{
    MainThreadMarker, NSArray, NSNotification, NSObjectProtocol, NSPoint, NSRect, NSRunLoop,
    NSRunLoopCommonModes, NSSize, NSString,
};
use objc2_quartz_core::{CAAutoresizingMask, CACurrentMediaTime, CADisplayLink};

use super::cover::Cover;
use super::stage::Stage;
use super::view::View;
use super::{WINDOWS, dispatch, menu, tell_modifiers};
use crate::core::cursor::Cursor;
use crate::core::geometry::{Insets, SafeArea};
use crate::core::scrollbar::Scrollbars;
use crate::platform::queue::automated;
use crate::platform::{
    Appearance, Controls, Event, Metrics, Modifiers, Panel, PanelPose, WindowEvent, WindowId,
    WindowOptions,
};

pub(super) struct OpenWindow {
    pub(super) window: Retained<NSWindow>,
    pub(super) view: Retained<View>,
    pub(super) stage: Stage,
    _delegate: Retained<WindowDelegate>,
    pub(super) panel_of: Option<WindowId>,
    /// Only of a window; it draws its panels too.
    display_link: Option<Retained<CADisplayLink>>,
    /// The height of the title bar where the content reaches under it.
    title_bar: Option<f32>,
    /// What lies over the content in full screen, where the content is under the title bar.
    cover: Option<Cover>,
    closable_panel: bool,
    /// The size of a panel while it shows at another.
    unscaled: Option<Size>,
    /// The shape of the pointer over the content.
    pub(super) cursor: Cursor,
}

impl OpenWindow {
    pub(super) fn new(mtm: MainThreadMarker, id: WindowId, options: &WindowOptions) -> Self {
        let mut style = NSWindowStyleMask::Titled
            | NSWindowStyleMask::Closable
            | NSWindowStyleMask::Miniaturizable;
        if options.resizable {
            style |= NSWindowStyleMask::Resizable;
        }
        if options.title_bar.is_some() {
            style |= NSWindowStyleMask::FullSizeContentView;
        }
        let mut open = Self::with_style(mtm, id, options.size, style, true);
        open.title_bar = options.title_bar;
        let window = &open.window;
        window.setTitle(&NSString::from_str(&options.title));
        if options.title_bar.is_some() {
            window.setTitlebarAppearsTransparent(true);
            window.setTitleVisibility(NSWindowTitleVisibility::Hidden);
        }
        window.setContentMinSize(NSSize::new(
            f64::from(options.min_size.width),
            f64::from(options.min_size.height),
        ));
        let link = unsafe {
            let view = &open.view;
            let link = view.displayLinkWithTarget_selector(view, sel!(tick:));
            link.addToRunLoop_forMode(&NSRunLoop::mainRunLoop(), NSRunLoopCommonModes);
            link
        };
        open.display_link = Some(link);
        open
    }

    pub(super) fn until_shown(&self) -> Duration {
        let target = self
            .display_link
            .as_ref()
            .map(|link| link.targetTimestamp());
        // It is in the past while the link does not run.
        let left = target.map_or(0.0, |target| target - CACurrentMediaTime());
        Duration::from_secs_f64(left.clamp(0.0, 1.0))
    }

    pub(super) fn new_panel(
        mtm: MainThreadMarker,
        id: WindowId,
        (parent, over): (WindowId, &NSWindow),
        size: Size,
        panel: Panel,
    ) -> Self {
        let closable = matches!(panel, Panel::Dialog { .. });
        let mut open = match panel {
            Panel::Popover { takes_pointer, .. } => {
                let style = NSWindowStyleMask::Borderless;
                let open = Self::with_style(mtm, id, size, style, false);
                open.window.setOpaque(false);
                open.window.setBackgroundColor(Some(&NSColor::clearColor()));
                open.window.setHasShadow(false);
                if !takes_pointer {
                    open.window.setIgnoresMouseEvents(true);
                }
                open
            }
            Panel::Dialog { title } | Panel::Alert { title } => {
                let mut style = NSWindowStyleMask::Titled | NSWindowStyleMask::FullSizeContentView;
                if closable {
                    style |= NSWindowStyleMask::Closable;
                }
                let mut open = Self::with_style(mtm, id, size, style, true);
                let window = &open.window;
                window.setMovable(closable);
                window.setAnimationBehavior(NSWindowAnimationBehavior::None);
                window.setTitle(&NSString::from_str(&title));
                window.setTitlebarAppearsTransparent(true);
                window.setTitleVisibility(NSWindowTitleVisibility::Hidden);
                for (button, shown) in [
                    (NSWindowButton::CloseButton, closable),
                    (NSWindowButton::MiniaturizeButton, false),
                    (NSWindowButton::ZoomButton, false),
                ] {
                    if let Some(button) = window.standardWindowButton(button) {
                        button.setHidden(!shown);
                    }
                }
                open.closable_panel = closable;
                open
            }
        };
        open.stage.layer.setContentsScale(over.backingScaleFactor());
        open.panel_of = Some(parent);
        open.title_bar = None;
        open.window.setExcludedFromWindowsMenu(true);
        open
    }

    pub(super) fn show_over(&self, parent: &NSWindow) {
        unsafe { parent.addChildWindow_ordered(&self.window, NSWindowOrderingMode::Above) };
    }

    /// Has a panel of `size` ready for [`place_panel`] with a scale of `scale`.
    pub(super) fn set_scale(&mut self, size: Size, scale: f32) {
        let scaled = scale != 1.0;
        if scaled != self.unscaled.is_some() {
            self.stage.stretch(scaled);
        }
        self.unscaled = scaled.then_some(size);
    }

    fn with_style(
        mtm: MainThreadMarker,
        id: WindowId,
        size: Size,
        style: NSWindowStyleMask,
        opaque: bool,
    ) -> Self {
        let rect = NSRect::new(
            NSPoint::new(0.0, 0.0),
            NSSize::new(f64::from(size.width), f64::from(size.height)),
        );
        let window = Window::new(mtm, rect, style).into_super();
        // Kept alive by `WINDOWS` instead, as there is no window controller.
        unsafe { window.setReleasedWhenClosed(false) };
        let view = View::new(mtm, id, rect);
        let stage = Stage::new(opaque);
        stage.layer.setAutoresizingMask(
            CAAutoresizingMask::LayerWidthSizable | CAAutoresizingMask::LayerHeightSizable,
        );
        // Setting the layer before asking for one makes the view host it as it is.
        view.setLayer(Some(&stage.layer));
        view.setWantsLayer(true);
        window.setContentView(Some(&view));
        window.makeFirstResponder(Some(&view));
        let delegate = WindowDelegate::new(mtm, id);
        window.setDelegate(Some(ProtocolObject::from_ref(&*delegate)));
        Self {
            window,
            view,
            stage,
            _delegate: delegate,
            panel_of: None,
            display_link: None,
            title_bar: None,
            cover: None,
            closable_panel: false,
            unscaled: None,
            cursor: Cursor::Arrow,
        }
    }

    /// The size of its picture.
    pub(super) fn pixels(&self) -> (u32, u32) {
        let unscaled = self.unscaled;
        let size = unscaled.map_or(self.view.bounds().size, |size| {
            NSSize::new(f64::from(size.width), f64::from(size.height))
        });
        let scale = self.window.backingScaleFactor();
        let pixels = |length: f64| (length * scale).round().max(1.0) as u32;
        (pixels(size.width), pixels(size.height))
    }

    pub(super) fn close(&self) {
        if let Some(link) = &self.display_link {
            link.invalidate();
        }
        if let Some(parent) = self.window.parentWindow() {
            parent.removeChildWindow(&self.window);
        }
        self.window.setDelegate(None);
        self.window.close();
    }

    /// Whether what lies over the content reaches another way down than it did.
    pub(super) fn follow_cover(&mut self) -> bool {
        let Some(cover) = &mut self.cover else {
            return false;
        };
        let before = cover.ahead;
        cover.follow(&self.window);
        cover.ahead != before
    }

    fn metrics(&self) -> Metrics {
        let size = self.view.bounds().size;
        let mut safe_area = SafeArea::default();
        let mut controls = Controls::default();
        if let Some(height) = self.title_bar {
            safe_area.hidden = Insets {
                top: height,
                ..Insets::ZERO
            };
            controls.leading = place_window_controls(&self.window, f64::from(height)) as f32;
        }
        let names = unsafe { [NSAppearanceNameAqua, NSAppearanceNameDarkAqua] };
        let appearance = self
            .view
            .effectiveAppearance()
            .bestMatchFromAppearancesWithNames(&NSArray::from_slice(&names));
        let dark = appearance.is_some_and(|name| *name == *unsafe { NSAppearanceNameDarkAqua });
        Metrics {
            size: Size {
                width: size.width as f32,
                height: size.height as f32,
            },
            scale: self.window.backingScaleFactor() as f32,
            safe_area,
            controls,
            covered_top: self.cover.as_ref().map_or(0.0, |cover| cover.ahead as f32),
            appearance: if dark {
                Appearance::Dark
            } else {
                Appearance::Light
            },
            reduced_motion: NSWorkspace::sharedWorkspace().accessibilityDisplayShouldReduceMotion(),
            scrollbars: match NSScroller::preferredScrollerStyle(self.window.mtm()) {
                NSScrollerStyle::Legacy => Scrollbars::Always,
                _ => Scrollbars::Scrolling,
            },
            scroll_buttons: None,
            corners: self.corners(),
            has_system_menu_bar: true,
        }
    }

    fn corners(&self) -> Corners {
        if self
            .window
            .styleMask()
            .contains(NSWindowStyleMask::FullScreen)
        {
            return Corners::SQUARE;
        }
        let radius = if available!(macos = 26.0) {
            let region = NSViewLayoutRegion::safeAreaLayoutRegionWithCornerAdaptation(
                NSViewLayoutRegionAdaptivityAxis::Vertical,
            );
            self.view.edgeInsetsForLayoutRegion(&region).bottom as f32
        } else {
            CORNER_RADIUS
        };
        let top = if self.title_bar.is_some() {
            radius
        } else {
            0.0
        };
        Corners {
            top_left: top,
            top_right: top,
            bottom_right: radius,
            bottom_left: radius,
        }
    }
}

/// Of windows, where AppKit does not tell.
const CORNER_RADIUS: f32 = 10.0;

pub(super) fn native(id: WindowId) -> Option<Retained<NSWindow>> {
    WINDOWS.with_borrow(|windows| windows.get(&id).map(|open| open.window.clone()))
}

pub(super) fn rect_of(rect: NSRect) -> Rect {
    Rect::new(
        rect.origin.x as f32,
        rect.origin.y as f32,
        rect.size.width as f32,
        rect.size.height as f32,
    )
}

/// `frame` in the content of `window`, on the screen.
pub(super) fn to_screen(window: &NSWindow, frame: Rect) -> Option<NSRect> {
    let rect = NSRect::new(
        NSPoint::new(f64::from(frame.x), f64::from(frame.y)),
        NSSize::new(f64::from(frame.width), f64::from(frame.height)),
    );
    let in_window = window.contentView()?.convertRect_toView(rect, None);
    Some(window.convertRectToScreen(in_window))
}

pub(super) fn place_panel(parent: &NSWindow, panel: &NSWindow, frame: Rect, pose: PanelPose) {
    let opacity = f64::from(pose.opacity);
    if panel.alphaValue() != opacity {
        panel.setAlphaValue(opacity);
    }
    if let Some(frame) = to_screen(parent, pose.of(frame)) {
        panel.setFrame_display(frame, false);
    }
}

pub(super) fn window_changed(mtm: MainThreadMarker, id: WindowId) {
    // AppKit may call while the windows are being drawn or opened, and then calls again.
    let metrics = WINDOWS.with(|windows| {
        let windows = windows.try_borrow().ok()?;
        let open = windows.get(&id)?;
        let metrics = open.metrics();
        open.stage.layer.setContentsScale(f64::from(metrics.scale));
        if open.closable_panel {
            place_close_button(&open.window);
        }
        open.window.parentWindow().is_none().then_some(metrics)
    });
    if let Some(metrics) = metrics {
        let event = WindowEvent::Changed(metrics);
        dispatch(mtm, Event::Window { window: id, event });
    }
}

/// Where AppKit has the window's buttons in from the top and the left under a toolbar.
const CONTROLS_MARGIN_MAX: f64 = 19.0;

/// Centers the window's buttons in the top `band` points, as far in from the left as from the
/// top, and returns how far they reach with as much room after them. AppKit lays them out anew
/// as the window changes.
fn place_window_controls(window: &NSWindow, band: f64) -> f64 {
    if window.styleMask().contains(NSWindowStyleMask::FullScreen) {
        return 0.0;
    }
    let buttons = [
        NSWindowButton::CloseButton,
        NSWindowButton::MiniaturizeButton,
        NSWindowButton::ZoomButton,
    ]
    .map(|button| window.standardWindowButton(button));
    let [Some(close), Some(minimize), Some(zoom)] = buttons else {
        return 0.0;
    };
    let Some(container) = (unsafe { close.superview() }) else {
        return 0.0;
    };
    let height = close.frame().size.height;
    let margin = ((band - height) / 2.0).clamp(0.0, CONTROLS_MARGIN_MAX);
    let y = if container.isFlipped() {
        margin
    } else {
        container.frame().size.height - margin - height
    };
    let shift = margin - close.frame().origin.x;
    for button in [&close, &minimize, &zoom] {
        let x = button.frame().origin.x + shift;
        button.setFrameOrigin(NSPoint::new(x, y));
    }
    zoom.frame().origin.x + zoom.frame().size.width + margin
}

const CLOSE_MARGIN: f64 = 8.0;

fn place_close_button(window: &NSWindow) {
    let Some(close) = window.standardWindowButton(NSWindowButton::CloseButton) else {
        return;
    };
    let Some(container) = (unsafe { close.superview() }) else {
        return;
    };
    let y = if container.isFlipped() {
        CLOSE_MARGIN
    } else {
        container.frame().size.height - CLOSE_MARGIN - close.frame().size.height
    };
    close.setFrameOrigin(NSPoint::new(CLOSE_MARGIN, y));
}

pub(super) fn dialog_title_bar(mtm: MainThreadMarker) -> (f32, Controls) {
    let style = NSWindowStyleMask::Titled | NSWindowStyleMask::Closable;
    let button =
        NSWindow::standardWindowButton_forStyleMask(NSWindowButton::CloseButton, style, mtm);
    let size = button.map_or(NSSize::new(14.0, 14.0), |button| button.frame().size);
    let controls = Controls {
        leading: (size.width + 2.0 * CLOSE_MARGIN) as f32,
        trailing: 0.0,
    };
    ((size.height + 2.0 * CLOSE_MARGIN) as f32, controls)
}

define_class!(
    // SAFETY: NSWindow allows subclasses that call up from what they override, and the class
    // does not implement Drop.
    #[unsafe(super = NSWindow)]
    #[thread_kind = MainThreadOnly]
    // While it takes no input, the buttons to enable once it does.
    #[ivars = RefCell<Option<Vec<Retained<NSButton>>>>]
    struct Window;

    impl Window {
        #[unsafe(method(canBecomeKeyWindow))]
        fn can_become_key(&self) -> bool {
            !self.is_blocked() && unsafe { msg_send![super(self), canBecomeKeyWindow] }
        }

        #[unsafe(method(canBecomeMainWindow))]
        fn can_become_main(&self) -> bool {
            !self.is_blocked() && unsafe { msg_send![super(self), canBecomeMainWindow] }
        }
    }
);

impl Window {
    fn new(mtm: MainThreadMarker, rect: NSRect, style: NSWindowStyleMask) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(RefCell::default());
        unsafe {
            msg_send![
                super(this),
                initWithContentRect: rect,
                styleMask: style,
                backing: NSBackingStoreType::Buffered,
                defer: false,
            ]
        }
    }

    fn is_blocked(&self) -> bool {
        self.ivars().borrow().is_some()
    }

    fn set_blocked(&self, blocked: bool) {
        if blocked == self.is_blocked() {
            return;
        }
        if blocked {
            let buttons = [
                NSWindowButton::CloseButton,
                NSWindowButton::MiniaturizeButton,
                NSWindowButton::ZoomButton,
            ];
            let buttons = buttons.iter().filter_map(|&b| self.standardWindowButton(b));
            let enabled: Vec<_> = buttons.filter(|button| button.isEnabled()).collect();
            for button in &enabled {
                button.setEnabled(false);
            }
            self.ivars().replace(Some(enabled));
        } else if let Some(buttons) = self.ivars().take() {
            for button in &buttons {
                button.setEnabled(true);
            }
        }
    }
}

fn is_blocked(window: &NSWindow) -> bool {
    window
        .downcast_ref::<Window>()
        .is_some_and(Window::is_blocked)
}

pub(super) fn set_blocked(window: &NSWindow, blocked: bool) {
    if let Some(window) = window.downcast_ref::<Window>() {
        window.set_blocked(blocked);
    }
}

/// Has a press on `window` bring what blocks it to the front with the keyboard, unless a dialog
/// has that already. Returns whether anything blocks it.
pub(super) fn press_blocked(window: &NSWindow) -> bool {
    if !is_blocked(window) {
        return false;
    }
    let parent = window.parentWindow();
    let whole = parent.as_deref().unwrap_or(window);
    let dialogs = whole.childWindows().map_or(Vec::new(), |all| all.to_vec());
    if !automated() && !dialogs.iter().any(|dialog| dialog.isKeyWindow()) {
        whole.orderFront(None);
        if let Some(dialog) = dialogs.iter().rfind(|dialog| dialog.canBecomeKeyWindow()) {
            dialog.makeKeyAndOrderFront(None);
        }
    }
    true
}

define_class!(
    // SAFETY: NSObject has no subclassing requirements, and the class does not implement Drop.
    #[unsafe(super = NSObject)]
    #[thread_kind = MainThreadOnly]
    #[ivars = WindowId]
    struct WindowDelegate;

    unsafe impl NSObjectProtocol for WindowDelegate {}

    unsafe impl NSWindowDelegate for WindowDelegate {
        #[unsafe(method(windowShouldClose:))]
        fn window_should_close(&self, _sender: &NSWindow) -> bool {
            self.send(WindowEvent::CloseRequested);
            false
        }

        #[unsafe(method(windowWillResize:toSize:))]
        fn window_will_resize(&self, window: &NSWindow, size: NSSize) -> NSSize {
            // Only the user's: AppKit may ask as well when it goes in and out of full screen.
            if window.inLiveResize() && is_blocked(window) {
                window.frame().size
            } else {
                size
            }
        }

        #[unsafe(method(windowDidResize:))]
        fn window_did_resize(&self, _notification: &NSNotification) {
            window_changed(self.mtm(), *self.ivars());
        }

        #[unsafe(method(windowDidMove:))]
        fn window_did_move(&self, _notification: &NSNotification) {
            self.send(WindowEvent::Moved);
        }

        #[unsafe(method(windowDidBecomeKey:))]
        fn window_did_become_key(&self, _notification: &NSNotification) {
            menu::show_for(self.mtm(), *self.ivars());
            if !automated() {
                self.send(WindowEvent::BecameKey);
            }
        }

        #[unsafe(method(windowDidResignKey:))]
        fn window_did_resign_key(&self, _notification: &NSNotification) {
            tell_modifiers(self.mtm(), *self.ivars(), Modifiers::default());
        }

        #[unsafe(method(windowDidChangeBackingProperties:))]
        fn window_did_change_backing_properties(&self, _notification: &NSNotification) {
            window_changed(self.mtm(), *self.ivars());
        }

        #[unsafe(method(windowDidEnterFullScreen:))]
        fn window_did_enter_full_screen(&self, _notification: &NSNotification) {
            self.set_covered(true);
            window_changed(self.mtm(), *self.ivars());
        }

        #[unsafe(method(windowWillExitFullScreen:))]
        fn window_will_exit_full_screen(&self, _notification: &NSNotification) {
            self.set_covered(false);
            window_changed(self.mtm(), *self.ivars());
        }

        #[unsafe(method(windowDidFailToExitFullScreen:))]
        fn window_did_fail_to_exit_full_screen(&self, _window: &NSWindow) {
            self.set_covered(true);
        }

        #[unsafe(method(windowDidExitFullScreen:))]
        fn window_did_exit_full_screen(&self, _notification: &NSNotification) {
            window_changed(self.mtm(), *self.ivars());
        }
    }
);

impl WindowDelegate {
    fn new(mtm: MainThreadMarker, id: WindowId) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(id);
        unsafe { msg_send![super(this), init] }
    }

    /// Whether AppKit may move its bars over the content from now on.
    fn set_covered(&self, covered: bool) {
        let (mtm, id) = (self.mtm(), *self.ivars());
        WINDOWS.with(|windows| {
            let Ok(mut windows) = windows.try_borrow_mut() else {
                eprintln!("[lorius] full screen: the windows are in use");
                return;
            };
            if let Some(open) = windows.get_mut(&id) {
                let covered = covered && open.title_bar.is_some();
                open.cover = covered.then(|| Cover::new(mtm, id));
            }
        });
    }

    fn send(&self, event: WindowEvent) {
        let window = *self.ivars();
        dispatch(self.mtm(), Event::Window { window, event });
    }
}
