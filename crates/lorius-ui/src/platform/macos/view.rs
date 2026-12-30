/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

//! The view that fills a window: takes the pointer and the keyboard, and is what input methods
//! talk to.

use std::cell::Cell;
use std::ops::Range;
use std::rc::Rc;

use objc2::rc::Retained;
use objc2::runtime::{AnyObject, NSObjectProtocol, ProtocolObject, Sel};
use objc2::{AnyThread, DefinedClass, MainThreadOnly, Message, define_class, msg_send};
use objc2_app_kit::{
    NSDragOperation, NSDraggingContext, NSDraggingDestination, NSDraggingInfo, NSDraggingSession,
    NSDraggingSource, NSEvent, NSEventModifierFlags, NSEventPhase, NSTextInputClient,
    NSTrackingArea, NSTrackingAreaOptions, NSView,
};
use objc2_foundation::{
    MainThreadMarker, NSArray, NSAttributedString, NSNotFound, NSPoint, NSRange, NSRect, NSSize,
    NSString,
};
use objc2_quartz_core::CADisplayLink;

use super::keys::{edit_command, key_of, modifiers_of};
use super::{
    KEY_DOWN, MOUSE_DOWN, TEXT_FROM_SYSTEM, TEXT_STATES, WITH_COMMAND, cover, cursor, dispatch,
    drag, tell_modifiers, window_changed,
};
use crate::core::events::DragPhase;
use crate::platform::queue::is_busy;
use crate::platform::{
    Button, Event, Key, KeyEvent, Pointer, PointerButton, TextEvent, TextState, WindowEvent,
    WindowId,
};
use lorius_gfx::Point;

define_class!(
    // SAFETY: NSView has no subclassing requirements, and the class does not implement Drop.
    #[unsafe(super = NSView)]
    #[thread_kind = MainThreadOnly]
    #[ivars = WindowId]
    pub(super) struct View;

    unsafe impl NSObjectProtocol for View {}

    unsafe impl NSDraggingDestination for View {
        #[unsafe(method(draggingEntered:))]
        fn dragging_entered(&self, info: &ProtocolObject<dyn NSDraggingInfo>) -> NSDragOperation {
            drag::tell(self, info, WindowEvent::DragOver)
        }

        #[unsafe(method(draggingUpdated:))]
        fn dragging_updated(&self, info: &ProtocolObject<dyn NSDraggingInfo>) -> NSDragOperation {
            drag::tell(self, info, WindowEvent::DragOver)
        }

        #[unsafe(method(draggingExited:))]
        fn dragging_exited(&self, _info: Option<&ProtocolObject<dyn NSDraggingInfo>>) {
            self.send(WindowEvent::DragLeft);
        }

        #[unsafe(method(performDragOperation:))]
        fn perform_drag(&self, info: &ProtocolObject<dyn NSDraggingInfo>) -> bool {
            !drag::tell(self, info, WindowEvent::Dropped).is_empty()
        }
    }

    unsafe impl NSDraggingSource for View {
        #[unsafe(method(draggingSession:sourceOperationMaskForDraggingContext:))]
        fn dragging_allows(
            &self,
            _session: &NSDraggingSession,
            context: NSDraggingContext,
        ) -> NSDragOperation {
            drag::allowed(context == NSDraggingContext::WithinApplication)
        }

        #[unsafe(method(draggingSession:endedAtPoint:operation:))]
        fn dragging_ended(
            &self,
            _session: &NSDraggingSession,
            _at: NSPoint,
            operation: NSDragOperation,
        ) {
            drag::ended(self, operation);
        }

        // What the keys mean is up to the element.
        #[unsafe(method(ignoreModifierKeysForDraggingSession:))]
        fn dragging_ignores_modifiers(&self, _session: &NSDraggingSession) -> bool {
            true
        }
    }

    impl View {
        #[unsafe(method(tick:))]
        fn tick(&self, _link: &CADisplayLink) {
            cover::follow(self.mtm(), *self.ivars());
            self.send(WindowEvent::Frame);
        }

        #[unsafe(method(isFlipped))]
        fn is_flipped(&self) -> bool {
            true
        }

        #[unsafe(method(acceptsFirstMouse:))]
        fn accepts_first_mouse(&self, _event: Option<&NSEvent>) -> bool {
            true
        }

        // Animated resizes, such as a zoom, change the view step by step and tell the delegate
        // only at the end.
        #[unsafe(method(setFrameSize:))]
        fn set_frame_size(&self, size: NSSize) {
            let _: () = unsafe { msg_send![super(self), setFrameSize: size] };
            window_changed(self.mtm(), *self.ivars());
        }

        #[unsafe(method(viewDidChangeEffectiveAppearance))]
        fn appearance_changed(&self) {
            window_changed(self.mtm(), *self.ivars());
        }

        #[unsafe(method(acceptsFirstResponder))]
        fn accepts_first_responder(&self) -> bool {
            true
        }

        // Comes before the menu bar looks for the key.
        #[unsafe(method(performKeyEquivalent:))]
        fn perform_key_equivalent(&self, event: &NSEvent) -> bool {
            self.takes_shortcut(event)
                || unsafe { msg_send![super(self), performKeyEquivalent: event] }
        }

        #[unsafe(method(keyDown:))]
        fn key_down(&self, event: &NSEvent) {
            // While an input method composes, the keys are its own.
            if self.text_state(|s| s.marked.is_some()).unwrap_or(false) {
                self.interpret(event);
                return;
            }
            if let Some(key) = key_of(event) {
                self.key_goes_down(&key);
                KEY_DOWN.with_borrow_mut(|down| *down = Some(event.retain()));
                self.send(WindowEvent::KeyDown(key));
                KEY_DOWN.with_borrow_mut(|down| *down = None);
            } else {
                self.interpret(event);
            }
        }

        #[unsafe(method(keyUp:))]
        fn key_up(&self, event: &NSEvent) {
            self.tell_modifiers(event.modifierFlags());
            if let Some(key) = key_of(event) {
                WITH_COMMAND.with_borrow_mut(|keys| keys.retain(|other| !other.is_of(&key)));
                self.send(WindowEvent::KeyUp(key));
            }
        }

        #[unsafe(method(flagsChanged:))]
        fn flags_changed(&self, event: &NSEvent) {
            self.tell_modifiers(event.modifierFlags());
        }

        #[unsafe(method(mouseMoved:))]
        fn mouse_moved(&self, event: &NSEvent) {
            self.send(WindowEvent::PointerMoved(self.pointer(event)));
        }

        #[unsafe(method(mouseDragged:))]
        fn mouse_dragged(&self, event: &NSEvent) {
            drag::moved(event);
            self.send(WindowEvent::PointerMoved(self.pointer(event)));
        }

        #[unsafe(method(mouseDown:))]
        fn mouse_down(&self, event: &NSEvent) {
            MOUSE_DOWN.with_borrow_mut(|down| *down = Some(event.retain()));
            self.send(WindowEvent::PointerDown(self.button(event)));
            MOUSE_DOWN.with_borrow_mut(|down| *down = None);
        }

        // AppKit would otherwise move the window from presses under the title bar, which the
        // content handles itself.
        #[unsafe(method(mouseDownCanMoveWindow))]
        fn mouse_down_can_move_window(&self) -> bool {
            false
        }

        #[unsafe(method(mouseUp:))]
        fn mouse_up(&self, event: &NSEvent) {
            self.send(WindowEvent::PointerUp(self.button(event)));
        }

        #[unsafe(method(rightMouseDown:))]
        fn right_mouse_down(&self, event: &NSEvent) {
            self.send(WindowEvent::PointerDown(self.button(event)));
        }

        #[unsafe(method(rightMouseUp:))]
        fn right_mouse_up(&self, event: &NSEvent) {
            self.send(WindowEvent::PointerUp(self.button(event)));
        }

        #[unsafe(method(rightMouseDragged:))]
        fn right_mouse_dragged(&self, event: &NSEvent) {
            self.send(WindowEvent::PointerMoved(self.pointer(event)));
        }

        #[unsafe(method(otherMouseDown:))]
        fn other_mouse_down(&self, event: &NSEvent) {
            self.send(WindowEvent::PointerDown(self.button(event)));
        }

        #[unsafe(method(otherMouseUp:))]
        fn other_mouse_up(&self, event: &NSEvent) {
            self.send(WindowEvent::PointerUp(self.button(event)));
        }

        #[unsafe(method(otherMouseDragged:))]
        fn other_mouse_dragged(&self, event: &NSEvent) {
            self.send(WindowEvent::PointerMoved(self.pointer(event)));
        }

        #[unsafe(method(scrollWheel:))]
        fn scroll_wheel(&self, event: &NSEvent) {
            self.tell_modifiers(event.modifierFlags());
            let precise = event.hasPreciseScrollingDeltas();
            // Wheels report lines, which AppKit scales by about this much.
            let scale = if precise { 1.0 } else { 10.0 };
            let delta = Point {
                x: (event.scrollingDeltaX() * scale) as f32,
                y: (event.scrollingDeltaY() * scale) as f32,
            };
            self.send(WindowEvent::Scroll {
                position: self.location(event),
                delta,
                precise,
                momentum: event.momentumPhase() != NSEventPhase::None,
            });
        }

        #[unsafe(method(magnifyWithEvent:))]
        fn magnify(&self, event: &NSEvent) {
            self.tell_modifiers(event.modifierFlags());
            let phase = match event.phase() {
                NSEventPhase::Began => DragPhase::Start,
                NSEventPhase::Ended => DragPhase::End,
                NSEventPhase::Cancelled => DragPhase::Cancel,
                _ => DragPhase::Move,
            };
            self.send(WindowEvent::Pinch {
                position: self.location(event),
                phase,
                scale: 1.0 + event.magnification() as f32,
            });
        }

        #[unsafe(method(mouseExited:))]
        fn mouse_exited(&self, _event: &NSEvent) {
            // AppKit also tells this when a panel comes or goes under a mouse that rests.
            if !cursor::is_over_any(self.mtm(), *self.ivars()) {
                self.send(WindowEvent::PointerLeft);
            }
        }

        // AppKit would show the arrow.
        #[unsafe(method(cursorUpdate:))]
        fn cursor_update(&self, _event: &NSEvent) {
            cursor::show(*self.ivars());
        }
    }

    unsafe impl NSTextInputClient for View {
        #[unsafe(method(insertText:replacementRange:))]
        unsafe fn insert_text(&self, string: &AnyObject, replacement: NSRange) {
            let text = string_of(string);
            self.text(match self.bytes_of(replacement) {
                Some(range) => TextEvent::Replace {
                    range,
                    text,
                    selected: None,
                },
                None => TextEvent::Insert(text),
            });
        }

        #[unsafe(method(doCommandBySelector:))]
        unsafe fn do_command(&self, selector: Sel) {
            if let Some(command) = edit_command(selector.name().to_str().unwrap_or("")) {
                self.text(TextEvent::Command(command));
            }
        }

        #[unsafe(method(setMarkedText:selectedRange:replacementRange:))]
        unsafe fn set_marked_text(
            &self,
            string: &AnyObject,
            selected: NSRange,
            replacement: NSRange,
        ) {
            let text = string_of(string);
            let selected = byte_range(&text, selected);
            self.text(match self.bytes_of(replacement) {
                Some(range) => TextEvent::Replace {
                    range,
                    text,
                    selected: Some(selected),
                },
                None => TextEvent::SetMarked { text, selected },
            });
        }

        #[unsafe(method(unmarkText))]
        fn unmark_text(&self) {
            self.text(TextEvent::Unmark);
        }

        #[unsafe(method(selectedRange))]
        fn selected_range(&self) -> NSRange {
            self.text_state(|s| utf16_range(&s.text, &s.selection))
                .unwrap_or(NOWHERE)
        }

        #[unsafe(method(markedRange))]
        fn marked_range(&self) -> NSRange {
            self.text_state(|s| s.marked.as_ref().map(|m| utf16_range(&s.text, m)))
                .flatten()
                .unwrap_or(NOWHERE)
        }

        #[unsafe(method(hasMarkedText))]
        fn has_marked_text(&self) -> bool {
            self.text_state(|s| s.marked.is_some()).unwrap_or(false)
        }

        #[unsafe(method_id(attributedSubstringForProposedRange:actualRange:))]
        unsafe fn attributed_substring(
            &self,
            range: NSRange,
            actual: *mut NSRange,
        ) -> Option<Retained<NSAttributedString>> {
            let bytes = self.bytes_of(range).filter(|bytes| !bytes.is_empty());
            let part = bytes.and_then(|bytes| {
                self.text_state(|s| (utf16_range(&s.text, &bytes), s.text[bytes].to_owned()))
            });
            part.map(|(range, text)| {
                if !actual.is_null() {
                    unsafe { actual.write(range) };
                }
                NSAttributedString::from_nsstring(&NSString::from_str(&text))
            })
        }

        #[unsafe(method_id(validAttributesForMarkedText))]
        fn valid_attributes(&self) -> Retained<NSArray<NSString>> {
            NSArray::new()
        }

        #[unsafe(method(firstRectForCharacterRange:actualRange:))]
        unsafe fn first_rect(&self, range: NSRange, actual: *mut NSRange) -> NSRect {
            let bytes = self.bytes_of(range);
            let first = self.text_state(|s| {
                let Some(bytes) = bytes else {
                    return s.caret;
                };
                let Some((rect, end)) = s.boxes(&bytes).into_iter().next() else {
                    return s.caret;
                };
                if !actual.is_null() {
                    unsafe { actual.write(utf16_range(&s.text, &(bytes.start..end))) };
                }
                rect
            });
            let Some(first) = first else {
                return NSRect::ZERO;
            };
            let rect = NSRect::new(
                NSPoint::new(f64::from(first.x), f64::from(first.y)),
                NSSize::new(f64::from(first.width), f64::from(first.height)),
            );
            let in_window = self.convertRect_toView(rect, None);
            match self.window() {
                Some(window) => window.convertRectToScreen(in_window),
                None => NSRect::ZERO,
            }
        }

        #[unsafe(method(characterIndexForPoint:))]
        fn character_index(&self, point: NSPoint) -> usize {
            let Some(window) = self.window() else {
                return NOWHERE.location;
            };
            let at = self.convertPoint_fromView(window.convertPointFromScreen(point), None);
            let at = Point {
                x: at.x as f32,
                y: at.y as f32,
            };
            self.text_state(|s| {
                let at = s.offset_at(at)?;
                Some(s.text[..at].encode_utf16().count())
            })
            .flatten()
            .unwrap_or(NOWHERE.location)
        }
    }
);

const NOWHERE: NSRange = NSRange {
    location: NSNotFound as usize,
    length: 0,
};

impl View {
    pub(super) fn new(mtm: MainThreadMarker, id: WindowId, frame: NSRect) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(id);
        let view: Retained<Self> = unsafe { msg_send![super(this), initWithFrame: frame] };
        let options = NSTrackingAreaOptions::MouseEnteredAndExited
            | NSTrackingAreaOptions::MouseMoved
            | NSTrackingAreaOptions::ActiveAlways;
        // An area that is always active cannot ask for the cursor.
        let cursor = NSTrackingAreaOptions::CursorUpdate | NSTrackingAreaOptions::ActiveInActiveApp;
        for options in [options, cursor] {
            let area = unsafe {
                NSTrackingArea::initWithRect_options_owner_userInfo(
                    NSTrackingArea::alloc(),
                    NSRect::ZERO,
                    options | NSTrackingAreaOptions::InVisibleRect,
                    Some(&view),
                    None,
                )
            };
            view.addTrackingArea(&area);
        }
        drag::register(&view);
        view
    }

    fn location(&self, event: &NSEvent) -> Point {
        let point = self.convertPoint_fromView(event.locationInWindow(), None);
        Point {
            x: point.x as f32,
            y: point.y as f32,
        }
    }

    fn pointer(&self, event: &NSEvent) -> Pointer {
        self.tell_modifiers(event.modifierFlags());
        Pointer::mouse(self.location(event))
    }

    pub(super) fn tell_modifiers(&self, flags: NSEventModifierFlags) {
        tell_modifiers(self.mtm(), *self.ivars(), modifiers_of(flags));
    }

    fn key_goes_down(&self, key: &KeyEvent) {
        tell_modifiers(self.mtm(), *self.ivars(), key.modifiers);
        if key.modifiers.meta {
            WITH_COMMAND.with_borrow_mut(|keys| {
                if !keys.iter().any(|other| other.is_of(key)) {
                    keys.push(key.clone());
                }
            });
        }
    }

    fn button(&self, event: &NSEvent) -> PointerButton {
        let flags = event.modifierFlags();
        // A control-click is how one-button mice ask for the secondary action.
        let button = match event.buttonNumber() {
            0 if flags.contains(NSEventModifierFlags::Control) => Button::Secondary,
            0 => Button::Primary,
            1 => Button::Secondary,
            2 => Button::Middle,
            n => Button::Other(n.clamp(0, u8::MAX as isize) as u8),
        };
        PointerButton {
            pointer: self.pointer(event),
            button,
            modifiers: modifiers_of(flags),
            count: event.clickCount().max(1) as u32,
        }
    }

    pub(super) fn send(&self, event: WindowEvent) {
        let window = *self.ivars();
        dispatch(self.mtm(), Event::Window { window, event });
    }

    /// Handles a key that a menu could have, if the app or an input method has a use for it.
    fn takes_shortcut(&self, event: &NSEvent) -> bool {
        let Some(key) = key_of(event) else {
            return false;
        };
        if !(key.modifiers.meta || key.modifiers.control || matches!(key.key, Key::F(_))) {
            return false;
        }
        if self.text_state(|s| s.marked.is_some()).unwrap_or(false) {
            self.interpret(event);
            return true;
        }
        // What waits for the handler to return cannot tell in time.
        let taken = Rc::new(Cell::new(is_busy()));
        self.key_goes_down(&key);
        self.send(WindowEvent::KeyOffered(key, Rc::clone(&taken)));
        taken.get()
    }

    /// Has the system's text input, and through it input methods, take the key.
    pub(super) fn interpret(&self, event: &NSEvent) {
        let events = NSArray::from_retained_slice(&[event.retain()]);
        self.interpretKeyEvents(&events);
    }

    fn text(&self, event: TextEvent) {
        let outer = TEXT_FROM_SYSTEM.replace(true);
        self.send(WindowEvent::Text(event));
        TEXT_FROM_SYSTEM.set(outer);
    }

    fn text_state<T>(&self, read: impl FnOnce(&TextState) -> T) -> Option<T> {
        TEXT_STATES.with_borrow(|states| states.get(self.ivars()).map(read))
    }

    /// `range` of the text as bytes, `None` for nowhere.
    fn bytes_of(&self, range: NSRange) -> Option<Range<usize>> {
        if range.location == NOWHERE.location {
            return None;
        }
        self.text_state(|s| byte_range(&s.text, range))
    }
}

/// The range of `bytes` in `text`, as AppKit counts.
fn utf16_range(text: &str, bytes: &Range<usize>) -> NSRange {
    let start = text[..bytes.start].encode_utf16().count();
    let length = text[bytes.start..bytes.end].encode_utf16().count();
    NSRange::new(start, length)
}

/// The byte offset in `text` of UTF-16 offset `units`.
fn byte_offset(text: &str, units: usize) -> usize {
    let mut count = 0;
    for (at, c) in text.char_indices() {
        if count >= units {
            return at;
        }
        count += c.len_utf16();
    }
    text.len()
}

fn byte_range(text: &str, units: NSRange) -> Range<usize> {
    let start = byte_offset(text, units.location);
    start..start + byte_offset(&text[start..], units.length)
}

/// The text in what AppKit hands a text input client: a string, plain or attributed.
fn string_of(object: &AnyObject) -> String {
    if let Some(attributed) = object.downcast_ref::<NSAttributedString>() {
        return attributed.string().to_string();
    }
    let plain = object.downcast_ref::<NSString>();
    plain.map(|s| s.to_string()).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn offsets_convert_between_encodings() {
        let text = "a日👍b";
        assert_eq!(utf16_range(text, &(1..8)), NSRange::new(1, 3));
        assert_eq!(byte_offset(text, 2), 4);
        assert_eq!(byte_offset(text, 4), 8);
        assert_eq!(byte_offset(text, 99), text.len());
        assert_eq!(byte_range(text, NSRange::new(1, 3)), 1..8);
        assert_eq!(byte_range(text, NSRange::new(9, 3)), 9..9);
    }
}
