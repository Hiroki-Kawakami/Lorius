/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

//! Drags that the system carries, into windows and out of them.

use std::cell::{Cell, RefCell};
use std::ffi::c_void;
use std::rc::Rc;

use windows::Win32::Foundation::{
    COLORREF, DRAGDROP_S_CANCEL, DRAGDROP_S_DROP, DRAGDROP_S_USEDEFAULTCURSORS, HWND, POINT,
    POINTL, S_OK, SIZE,
};
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, CreateDIBSection, DIB_RGB_COLORS, DeleteObject, HBITMAP,
};
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance, IDataObject};
use windows::Win32::System::Ole::{
    DROPEFFECT, DROPEFFECT_COPY, DROPEFFECT_LINK, DROPEFFECT_MOVE, DROPEFFECT_NONE, DoDragDrop,
    IDropSource, IDropSource_Impl, IDropTarget, IDropTarget_Impl, RegisterDragDrop, RevokeDragDrop,
};
use windows::Win32::System::SystemServices::{
    MK_CONTROL, MK_LBUTTON, MK_SHIFT, MODIFIERKEYS_FLAGS,
};
use windows::Win32::UI::Shell::{
    CLSID_DragDropHelper, IDragSourceHelper, IDropTargetHelper, SHDRAGIMAGE,
};
use windows::Win32::UI::WindowsAndMessaging::{IDC_ARROW, LoadCursorW, SetCursor};
use windows::core::{BOOL, HRESULT, Ref, Result, implement};

use super::transfer::{Data, Offered, OnMain};
use super::window::{from_screen, native};
use super::{dispatch, keys, proc, transfer};
use crate::core::carry::DropEffect;
use crate::core::transfer::DataOffer;
use crate::platform::queue::automated;
use crate::platform::{Board, Dragged, Event, Lending, Modifiers, WindowEvent, WindowId};

thread_local! {
    /// What is dragged from here.
    static LENT: RefCell<Option<DataOffer>> = const { RefCell::new(None) };
    /// What the window of this app that it is over, or landed in, does with it.
    static HERE: Cell<Option<DropEffect>> = const { Cell::new(None) };
}

fn send(window: WindowId, event: WindowEvent) {
    dispatch(Event::Window { window, event });
}

/// Has `hwnd` take drags for window `id`.
pub(super) fn register(id: WindowId, hwnd: HWND) {
    let helper = unsafe { CoCreateInstance(&CLSID_DragDropHelper, None, CLSCTX_INPROC_SERVER) };
    let helper: Result<IDropTargetHelper> = helper;
    let target: IDropTarget = Target {
        id,
        hwnd: OnMain(hwnd),
        helper: OnMain(helper.ok()),
        over: OnMain(RefCell::default()),
    }
    .into();
    if let Err(e) = unsafe { RegisterDragDrop(hwnd, &target) } {
        eprintln!("[lorius] RegisterDragDrop: {e}");
    }
}

pub(super) fn unregister(hwnd: HWND) {
    // Fails for one that never was.
    let _ = unsafe { RevokeDragDrop(hwnd) };
}

#[implement(IDropTarget, Agile = false)]
struct Target {
    id: WindowId,
    hwnd: OnMain<HWND>,
    /// Shows the picture of the drag over the window.
    helper: OnMain<Option<IDropTargetHelper>>,
    over: OnMain<RefCell<Option<Rc<Data>>>>,
}

impl Target {
    /// Tells the window with `event`, and returns what it does with what is over it.
    fn tell(
        &self,
        (at, keys): (&POINTL, MODIFIERKEYS_FLAGS),
        allowed: DROPEFFECT,
        event: fn(Dragged) -> WindowEvent,
    ) -> DROPEFFECT {
        let Some(over) = self.over.borrow().clone() else {
            return DROPEFFECT_NONE;
        };
        let board: Rc<dyn Board> = over;
        let dragged = Dragged {
            position: from_screen(self.id, point(at)),
            modifiers: held(keys),
            board,
            effect: Rc::new(Cell::new(DropEffect::Refuse)),
        };
        let effect = Rc::clone(&dragged.effect);
        send(self.id, event(dragged));
        let effect = effect.get();
        if LENT.with_borrow(Option::is_some) {
            HERE.set(Some(effect));
        }
        way(effect, allowed)
    }
}

/// The state of the keyboard does not follow while another app has the focus.
fn held(keys: MODIFIERKEYS_FLAGS) -> Modifiers {
    const MK_ALT: u32 = 0x20;
    Modifiers {
        shift: keys.0 & MK_SHIFT.0 != 0,
        control: keys.0 & MK_CONTROL.0 != 0,
        alt: keys.0 & MK_ALT != 0,
        ..Modifiers::default()
    }
}

fn point(at: &POINTL) -> POINT {
    POINT { x: at.x, y: at.y }
}

/// How to say `effect` where the source allows `allowed`. Anything else is a refusal to the system,
/// even within the app: what is moved there may be said to be copied.
fn way(effect: DropEffect, allowed: DROPEFFECT) -> DROPEFFECT {
    let ways: &[DROPEFFECT] = match effect {
        DropEffect::Refuse => &[],
        DropEffect::Move => &[DROPEFFECT_MOVE, DROPEFFECT_COPY],
        DropEffect::Copy => &[DROPEFFECT_COPY],
        DropEffect::Link => &[DROPEFFECT_LINK],
    };
    let mut ways = ways.iter().copied();
    let way = ways.find(|way| allowed.0 & way.0 != 0);
    way.unwrap_or(DROPEFFECT_NONE)
}

fn effect_of(way: DROPEFFECT) -> DropEffect {
    if way.0 & DROPEFFECT_MOVE.0 != 0 {
        DropEffect::Move
    } else if way.0 & DROPEFFECT_COPY.0 != 0 {
        DropEffect::Copy
    } else if way.0 & DROPEFFECT_LINK.0 != 0 {
        DropEffect::Link
    } else {
        DropEffect::Refuse
    }
}

impl IDropTarget_Impl for Target_Impl {
    fn DragEnter(
        &self,
        data: Ref<IDataObject>,
        keys: MODIFIERKEYS_FLAGS,
        at: &POINTL,
        effect: *mut DROPEFFECT,
    ) -> Result<()> {
        let data = data.ok()?.clone();
        let over = Data {
            data: data.clone(),
            own: LENT.with_borrow(Clone::clone),
        };
        *self.over.borrow_mut() = (!over.is_private()).then(|| Rc::new(over));
        let way = self.tell((at, keys), unsafe { *effect }, WindowEvent::DragOver);
        unsafe { *effect = way };
        if let Some(helper) = &*self.helper {
            let _ = unsafe { helper.DragEnter(*self.hwnd, &data, &point(at), way) };
        }
        Ok(())
    }

    fn DragOver(
        &self,
        keys: MODIFIERKEYS_FLAGS,
        at: &POINTL,
        effect: *mut DROPEFFECT,
    ) -> Result<()> {
        let way = self.tell((at, keys), unsafe { *effect }, WindowEvent::DragOver);
        unsafe { *effect = way };
        if let Some(helper) = &*self.helper {
            let _ = unsafe { helper.DragOver(&point(at), way) };
        }
        Ok(())
    }

    fn DragLeave(&self) -> Result<()> {
        send(self.id, WindowEvent::DragLeft);
        self.over.borrow_mut().take();
        HERE.set(None);
        if let Some(helper) = &*self.helper {
            let _ = unsafe { helper.DragLeave() };
        }
        Ok(())
    }

    fn Drop(
        &self,
        data: Ref<IDataObject>,
        keys: MODIFIERKEYS_FLAGS,
        at: &POINTL,
        effect: *mut DROPEFFECT,
    ) -> Result<()> {
        if let Some(helper) = &*self.helper {
            let _ = unsafe { helper.Drop(data.ok()?, &point(at), *effect) };
        }
        let way = self.tell((at, keys), unsafe { *effect }, WindowEvent::Dropped);
        self.over.borrow_mut().take();
        unsafe { *effect = way };
        Ok(())
    }
}

#[implement(IDropSource)]
struct Source;

impl IDropSource_Impl for Source_Impl {
    fn QueryContinueDrag(&self, escape: BOOL, keys: MODIFIERKEYS_FLAGS) -> HRESULT {
        if escape.as_bool() {
            DRAGDROP_S_CANCEL
        } else if keys.0 & MK_LBUTTON.0 == 0 {
            DRAGDROP_S_DROP
        } else {
            S_OK
        }
    }

    fn GiveFeedback(&self, said: DROPEFFECT) -> HRESULT {
        if HERE.get() == Some(DropEffect::Move) && said.0 & DROPEFFECT_MOVE.0 == 0 {
            unsafe { SetCursor(LoadCursorW(None, IDC_ARROW).ok()) };
            return S_OK;
        }
        DRAGDROP_S_USEDEFAULTCURSORS
    }
}

/// Runs until the drag ends.
pub(super) fn lend(id: WindowId, lending: Lending) {
    let effect = if automated() || native(id).is_none() {
        DropEffect::Refuse
    } else {
        proc::let_go_of_mouse();
        drag(lending)
    };
    proc::tell_modifiers(id, keys::modifiers());
    send(id, WindowEvent::DragEnded(effect));
}

fn drag(lending: Lending) -> DropEffect {
    let offer = lending.outgoing.offer.clone();
    let is_private = lending.outgoing.is_private();
    let data = Offered::object(lending.outgoing);
    if is_private && let Err(e) = transfer::mark_private(&data) {
        eprintln!("[lorius] marking a drag as private: {e}");
        return DropEffect::Refuse;
    }
    if let Some((width, height, pixels)) = &lending.picture
        && let Err(e) = show(&data, (*width, *height), pixels, lending.hold)
    {
        eprintln!("[lorius] the picture of a drag: {e}");
    }
    let copies = DROPEFFECT_COPY | DROPEFFECT_LINK;
    let allowed = if lending.moves {
        copies | DROPEFFECT_MOVE
    } else {
        copies
    };
    LENT.set(Some(offer));
    HERE.set(None);
    let source: IDropSource = Source.into();
    let mut way = DROPEFFECT_NONE;
    let ended = unsafe { DoDragDrop(&data, &source, allowed, &mut way) };
    LENT.set(None);
    let here = HERE.take();
    if ended == DRAGDROP_S_DROP {
        return match here {
            Some(effect) => effect,
            // Another app may claim to have taken what it cannot read.
            None if is_private => DropEffect::Refuse,
            None => effect_of(way),
        };
    }
    if ended.is_err() {
        eprintln!("[lorius] DoDragDrop: {ended:?}");
    }
    DropEffect::Refuse
}

/// Has the system show `pixels` with `data`, held at `hold` from their top left.
fn show(
    data: &IDataObject,
    (width, height): (u32, u32),
    pixels: &[u8],
    hold: lorius_gfx::Point,
) -> Result<()> {
    const NO_COLOR: COLORREF = COLORREF(0xffff_ffff);
    unsafe {
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: width as i32,
                // Negative for the first row to be at the top.
                biHeight: -(height as i32),
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..BITMAPINFOHEADER::default()
            },
            ..BITMAPINFO::default()
        };
        let mut to: *mut c_void = std::ptr::null_mut();
        let bitmap: HBITMAP = CreateDIBSection(None, &info, DIB_RGB_COLORS, &mut to, None, 0)?;
        // Unlike elsewhere, the colors are not to be premultiplied.
        let straight = |&[b, g, r, a]: &[u8; 4]| {
            let color = |c: u8| (u32::from(c) * 255 / u32::from(a.max(1))).min(255) as u8;
            [color(b), color(g), color(r), a]
        };
        let pixels: Vec<u8> = pixels.as_chunks().0.iter().flat_map(straight).collect();
        to.cast::<u8>()
            .copy_from_nonoverlapping(pixels.as_ptr(), pixels.len());
        let image = SHDRAGIMAGE {
            sizeDragImage: SIZE {
                cx: width as i32,
                cy: height as i32,
            },
            ptOffset: POINT {
                x: hold.x.round() as i32,
                y: hold.y.round() as i32,
            },
            hbmpDragImage: bitmap,
            crColorKey: NO_COLOR,
        };
        let helper: IDragSourceHelper =
            CoCreateInstance(&CLSID_DragDropHelper, None, CLSCTX_INPROC_SERVER)?;
        // From then on the bitmap is the system's, unless it fails.
        helper
            .InitializeFromBitmap(&image, data)
            .inspect_err(|_| _ = DeleteObject(bitmap.into()))
    }
}
