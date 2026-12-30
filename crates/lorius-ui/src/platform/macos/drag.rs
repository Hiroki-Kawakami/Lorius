/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

//! Drags that the system carries, into windows and out of them.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use lorius_gfx::{Point, Rect};
use objc2::rc::Retained;
use objc2::runtime::ProtocolObject;
use objc2::{AnyThread, MainThreadMarker, Message};
use objc2_app_kit::{
    NSApplication, NSDragOperation, NSDraggingInfo, NSDraggingItem, NSEvent, NSImage,
    NSPasteboardTypeFileURL, NSPasteboardTypeHTML, NSPasteboardTypePNG, NSPasteboardTypeString,
    NSPasteboardTypeTIFF, NSPasteboardTypeURL, NSPasteboardWriting,
};
use objc2_foundation::{NSArray, NSData, NSPoint, NSRect, NSSize, NSString};

use super::keys::modifiers_of;
use super::pasteboard::{self, Pasteboard};
use super::view::View;
use super::{WINDOWS, dispatch};
use crate::core::carry::DropEffect;
use crate::image::png;
use crate::platform::queue::automated;
use crate::platform::{Dragged, Event, Lending, WindowEvent, WindowId};

/// In every drag from here, as AppKit only tells a view of drags with a type that it named, and
/// the names that apps make up are not known before.
const OURS: &str = "org.lorius.drag";
const COPIES: NSDragOperation = NSDragOperation::Copy.union(NSDragOperation::Link);

thread_local! {
    /// What other apps may do with what is dragged from here.
    static OUTSIDE: Cell<NSDragOperation> = const { Cell::new(NSDragOperation::None) };
    /// The event of the mouse that came last, which a drag starts from.
    static MOUSE_DRAGGED: RefCell<Option<Retained<NSEvent>>> = const { RefCell::new(None) };
}

pub(super) fn register(view: &View) {
    let known = unsafe {
        [
            NSPasteboardTypeString,
            NSPasteboardTypeURL,
            NSPasteboardTypeFileURL,
            NSPasteboardTypePNG,
            NSPasteboardTypeTIFF,
            NSPasteboardTypeHTML,
        ]
    };
    let ours = NSString::from_str(OURS);
    let more = pasteboard::PICTURES.map(NSString::from_str);
    let kinds: Vec<&NSString> = known
        .into_iter()
        .map(|kind| -> &NSString { kind })
        .chain(more.iter().map(|kind| &**kind))
        .chain([&*ours])
        .collect();
    view.registerForDraggedTypes(&NSArray::from_slice(&kinds));
}

/// Tells the window of `view` with `event` of what is over it. Returns what it does with that.
pub(super) fn tell(
    view: &View,
    info: &ProtocolObject<dyn NSDraggingInfo>,
    event: fn(Dragged) -> WindowEvent,
) -> NSDragOperation {
    let allowed = info.draggingSourceOperationMask();
    // Such as what another app keeps to itself.
    if allowed.is_empty() {
        view.send(WindowEvent::DragLeft);
        return NSDragOperation::None;
    }
    let at = view.convertPoint_fromView(info.draggingLocation(), None);
    let dragged = Dragged {
        position: Point {
            x: at.x as f32,
            y: at.y as f32,
        },
        modifiers: modifiers_of(NSEvent::modifierFlags_class()),
        board: Rc::new(Pasteboard(info.draggingPasteboard())),
        effect: Rc::new(Cell::new(DropEffect::Refuse)),
    };
    let effect = Rc::clone(&dragged.effect);
    view.send(event(dragged));
    operation(effect.get(), allowed)
}

/// How to say `effect` where the source allows `allowed`.
fn operation(effect: DropEffect, allowed: NSDragOperation) -> NSDragOperation {
    let ways: &[NSDragOperation] = match effect {
        DropEffect::Refuse => &[],
        DropEffect::Move => &[
            NSDragOperation::Move,
            NSDragOperation::Generic,
            NSDragOperation::Copy,
        ],
        DropEffect::Copy => &[NSDragOperation::Copy, NSDragOperation::Generic],
        DropEffect::Link => &[NSDragOperation::Link, NSDragOperation::Generic],
    };
    let way = ways.iter().find(|&&way| allowed.contains(way));
    way.copied().unwrap_or(NSDragOperation::None)
}

pub(super) fn allowed(inside: bool) -> NSDragOperation {
    if inside {
        COPIES | NSDragOperation::Move
    } else {
        OUTSIDE.get()
    }
}

pub(super) fn ended(view: &View, operation: NSDragOperation) {
    let effect = if operation.contains(NSDragOperation::Move) {
        DropEffect::Move
    } else if operation.contains(NSDragOperation::Link) {
        DropEffect::Link
    } else if operation.is_empty() {
        DropEffect::Refuse
    } else {
        DropEffect::Copy
    };
    view.tell_modifiers(NSEvent::modifierFlags_class());
    view.send(WindowEvent::DragEnded(effect));
}

pub(super) fn moved(event: &NSEvent) {
    MOUSE_DRAGGED.with_borrow_mut(|last| *last = Some(event.retain()));
}

pub(super) fn lend(mtm: MainThreadMarker, id: WindowId, lending: &Lending) {
    let view = WINDOWS.with_borrow(|windows| windows.get(&id).map(|open| open.view.clone()));
    let event = MOUSE_DRAGGED.with_borrow(Clone::clone);
    let event = event.or_else(|| NSApplication::sharedApplication(mtm).currentEvent());
    let (Some(view), Some(event), false) = (view, event, automated()) else {
        let event = WindowEvent::DragEnded(DropEffect::Refuse);
        dispatch(mtm, Event::Window { window: id, event });
        return;
    };
    OUTSIDE.set(if lending.outgoing.is_private() {
        NSDragOperation::None
    } else if lending.moves {
        COPIES | NSDragOperation::Move
    } else {
        COPIES
    });
    let Rect {
        x,
        y,
        width,
        height,
    } = lending.frame;
    let frame = NSRect::new(
        NSPoint::new(f64::from(x), f64::from(y)),
        NSSize::new(f64::from(width), f64::from(height)),
    );
    let picture = lending
        .picture
        .as_ref()
        .and_then(|(width, height, pixels)| {
            let data = NSData::from_vec(png::encode(*width, *height, pixels));
            let image = NSImage::initWithData(NSImage::alloc(), &data)?;
            image.setSize(frame.size);
            Some(image)
        });
    let items = pasteboard::items(&lending.outgoing);
    items[0].setString_forType(&NSString::new(), &NSString::from_str(OURS));
    let items: Vec<_> = items
        .iter()
        .enumerate()
        .map(|(at, item)| {
            let writer = ProtocolObject::<dyn NSPasteboardWriting>::from_ref(&**item);
            let item = NSDraggingItem::initWithPasteboardWriter(NSDraggingItem::alloc(), writer);
            let picture = picture.as_deref().filter(|_| at == 0);
            unsafe { item.setDraggingFrame_contents(frame, picture.map(|image| image as _)) };
            item
        })
        .collect();
    let session = view.beginDraggingSessionWithItems_event_source(
        &NSArray::from_retained_slice(&items),
        &event,
        ProtocolObject::from_ref(&*view),
    );
    pasteboard::remember(
        &session.draggingPasteboard(),
        lending.outgoing.offer.clone(),
    );
}
