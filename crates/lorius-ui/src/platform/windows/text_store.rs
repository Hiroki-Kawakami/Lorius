/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

//! The field with the focus as a document of the Text Services Framework, which input methods
//! work on. They edit a copy while they hold a lock, and the field gets the difference when they
//! let go of it. Positions are UTF-16 units.

use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::mem::ManuallyDrop;
use std::ops::Range;

use lorius_gfx::Rect;
use windows::Win32::Foundation::{E_INVALIDARG, E_NOTIMPL, HWND, POINT, RECT};
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance, FORMATETC, IDataObject};
use windows::Win32::UI::TextServices::*;
use windows::Win32::UI::WindowsAndMessaging::{
    MSG, WM_KEYDOWN, WM_KEYUP, WM_SYSKEYDOWN, WM_SYSKEYUP,
};
use windows::core::{
    BOOL, Error, GUID, HRESULT, IUnknown, Interface, PCWSTR, PWSTR, Ref, Result, implement,
};

use super::dispatch;
use super::window::{from_screen, native, pixels, to_screen};
use crate::platform::queue::{after_handler, automated, is_busy};
use crate::platform::{Event, TextEvent, TextState, WindowEvent, WindowId};

/// The one view of the document.
const VIEW: u32 = 1;

/// What the system has for the thread.
#[derive(Clone)]
struct Services {
    manager: ITfThreadMgr,
    keys: ITfKeystrokeMgr,
    /// Of the field with the focus.
    document: ITfDocumentMgr,
    context: ITfContext,
    /// For when none has it: input methods stay off.
    nothing: ITfDocumentMgr,
    categories: ITfCategoryMgr,
    attributes: ITfDisplayAttributeMgr,
}

#[derive(Debug, Clone, Default, PartialEq)]
struct Copy {
    text: Vec<u16>,
    selection: Range<usize>,
}

impl Copy {
    fn of(state: &TextState) -> Self {
        Self {
            text: state.text.encode_utf16().collect(),
            selection: units(&state.text, &state.selection),
        }
    }

    fn replace(&mut self, range: Range<usize>, with: &[u16]) {
        let end = range.start + with.len();
        self.text.splice(range, with.iter().copied());
        self.selection = end..end;
    }
}

fn units(text: &str, bytes: &Range<usize>) -> Range<usize> {
    let count = |to: usize| text[..to].encode_utf16().count();
    count(bytes.start)..count(bytes.end)
}

fn byte(text: &[u16], unit: usize) -> usize {
    String::from_utf16_lossy(&text[..unit.min(text.len())]).len()
}

#[derive(Default)]
struct State {
    services: Option<Services>,
    /// The field with the focus, and where it is.
    field: Option<(WindowId, TextState)>,
    copy: Copy,
    sink: Option<ITextStoreACPSink>,
    composition: Option<ITfCompositionView>,
    /// The part of the composition being converted.
    target: Option<Range<usize>>,
    /// Whether text with an attribute, by its atom, is a target.
    targets: BTreeMap<u32, bool>,
    /// The target the field was last told of.
    told: Option<Range<usize>>,
    /// A lock asked for while there was one, or while the app was busy.
    waiting: Option<TEXT_STORE_LOCK_FLAGS>,
}

impl State {
    /// Has the copy hold what the field does, and returns what it held.
    fn take_field(&mut self) -> Copy {
        let now = self.field.as_ref().map(|(_, field)| Copy::of(field));
        std::mem::replace(&mut self.copy, now.unwrap_or_default())
    }

    fn is_composing(&self) -> bool {
        self.field.as_ref().is_some_and(|(_, f)| f.marked.is_some())
    }
}

thread_local! {
    /// Not dropped as the process ends: letting go of the services waits for ever then.
    static STATE: RefCell<ManuallyDrop<State>> = RefCell::default();
    static LOCK: Cell<TEXT_STORE_LOCK_FLAGS> = const { Cell::new(TEXT_STORE_LOCK_FLAGS(0)) };
    /// What input methods did is being handed to the field.
    static HANDING_OVER: Cell<bool> = const { Cell::new(false) };
}

fn state<R>(use_it: impl FnOnce(&mut State) -> R) -> R {
    STATE.with_borrow_mut(|state| use_it(state))
}

fn services() -> Option<Services> {
    state(|state| state.services.clone())
}

/// COM must have been set up on the thread.
pub(super) fn start() {
    if automated() {
        return;
    }
    let make = || -> Result<Services> {
        unsafe {
            let manager: ITfThreadMgr =
                CoCreateInstance(&CLSID_TF_ThreadMgr, None::<&IUnknown>, CLSCTX_INPROC_SERVER)?;
            let client = manager.Activate()?;
            let document = manager.CreateDocumentMgr()?;
            let store: ITextStoreACP = Store.into();
            let (mut context, mut cookie) = (None, 0);
            document.CreateContext(client, 0, &store, &mut context, &mut cookie)?;
            let context = context.ok_or_else(Error::empty)?;
            document.Push(&context)?;
            let edits: ITfTextEditSink = Edits.into();
            let source: ITfSource = context.cast()?;
            source.AdviseSink(&ITfTextEditSink::IID, &edits)?;
            Ok(Services {
                keys: manager.cast()?,
                nothing: manager.CreateDocumentMgr()?,
                manager,
                document,
                context,
                categories: CoCreateInstance(
                    &CLSID_TF_CategoryMgr,
                    None::<&IUnknown>,
                    CLSCTX_INPROC_SERVER,
                )?,
                attributes: CoCreateInstance(
                    &CLSID_TF_DisplayAttributeMgr,
                    None::<&IUnknown>,
                    CLSCTX_INPROC_SERVER,
                )?,
            })
        }
    };
    match make() {
        Ok(services) => state(|state| state.services = Some(services)),
        Err(e) => eprintln!("[lorius] input methods are not available: {e}"),
    }
}

pub(super) fn stop() {
    if let Some(services) = state(|state| state.services.take()) {
        unsafe {
            let _ = services.document.Pop(TF_POPF_ALL);
            let _ = services.manager.Deactivate();
        }
    }
    let state = STATE.with_borrow_mut(|state| std::mem::take(&mut **state));
    drop(state);
}

/// Whether an input method took the key of `message`, which then goes nowhere else.
pub(super) fn takes_key(message: &MSG) -> bool {
    if state(|state| state.field.is_none()) {
        return false;
    }
    let Some(Services { keys, .. }) = services() else {
        return false;
    };
    let (wparam, lparam) = (message.wParam, message.lParam);
    unsafe {
        match message.message {
            WM_KEYDOWN | WM_SYSKEYDOWN => {
                keys.TestKeyDown(wparam, lparam)
                    .is_ok_and(|eats| eats.as_bool())
                    && keys.KeyDown(wparam, lparam).is_ok_and(|ate| ate.as_bool())
            }
            WM_KEYUP | WM_SYSKEYUP => {
                keys.TestKeyUp(wparam, lparam)
                    .is_ok_and(|eats| eats.as_bool())
                    && keys.KeyUp(wparam, lparam).is_ok_and(|ate| ate.as_bool())
            }
            _ => false,
        }
    }
}

pub(super) fn has_field() -> bool {
    state(|state| state.field.is_some())
}

/// Has input methods work on the field of `window`, which got the keyboard, or on nothing.
pub(super) fn focus(window: WindowId) {
    let Some(services) = services() else {
        return;
    };
    let on_field = state(|state| state.field.as_ref().is_some_and(|(w, _)| *w == window));
    let document = if on_field {
        &services.document
    } else {
        &services.nothing
    };
    if let Err(e) = unsafe { services.manager.SetFocus(document) } {
        eprintln!("[lorius] ITfThreadMgr::SetFocus: {e}");
    }
}

pub(super) fn set_state(window: WindowId, field: Option<TextState>) {
    let (before, had, ended) = state(|state| {
        let had = state.field.as_ref().map(|(window, _)| *window);
        let composed = state.is_composing();
        match field {
            Some(field) => state.field = Some((window, field)),
            None if had == Some(window) => state.field = None,
            None => return (None, had, false),
        }
        // What was done to the copy is still on its way to the field.
        if HANDING_OVER.get() {
            return (None, had, false);
        }
        let ended = state.composition.is_some() && composed && !state.is_composing();
        (Some(state.take_field()), had, ended)
    });
    let has = state(|state| state.field.as_ref().map(|(window, _)| *window));
    after_handler(move || {
        if let Some(before) = before {
            tell_changes(&before);
        }
        if ended {
            end_composition();
        }
        if has != had
            && let Some(window) = has.or(had)
        {
            focus(window);
        }
        layout_changed();
    });
}

/// Has the input method let go of what it composed, which the app put an end to.
fn end_composition() {
    let Some(Services { context, .. }) = services() else {
        return;
    };
    let ended = context
        .cast::<ITfContextOwnerCompositionServices>()
        .and_then(|services| unsafe { services.TerminateComposition(None) });
    if let Err(e) = ended {
        eprintln!("[lorius] ending a composition: {e}");
    }
    state(|state| state.composition = None);
}

fn sink() -> Option<ITextStoreACPSink> {
    state(|state| state.sink.clone())
}

/// Whether an input method has the document, or what it did is not all in the field yet.
fn is_held() -> bool {
    LOCK.get().0 != 0 || HANDING_OVER.get()
}

/// The first unit that differs, and the ends of what does in each.
fn difference(from: &[u16], to: &[u16]) -> (usize, usize, usize) {
    let start = from.iter().zip(to).take_while(|(a, b)| a == b).count();
    let (from_rest, to_rest) = (&from[start..], &to[start..]);
    let same = from_rest.iter().rev().zip(to_rest.iter().rev());
    let same = same.take_while(|(a, b)| a == b).count();
    (start, from.len() - same, to.len() - same)
}

fn tell_changes(before: &Copy) {
    let Some(sink) = sink().filter(|_| !is_held()) else {
        return;
    };
    let now = state(|state| state.copy.clone());
    unsafe {
        if before.text != now.text {
            let (start, old_end, new_end) = difference(&before.text, &now.text);
            let change = TS_TEXTCHANGE {
                acpStart: start as i32,
                acpOldEnd: old_end as i32,
                acpNewEnd: new_end as i32,
            };
            let _ = sink.OnTextChange(TS_ST_NONE, &change);
        }
        if *before != now {
            let _ = sink.OnSelectionChange();
        }
    }
}

/// The caret moved on the screen.
pub(super) fn layout_changed() {
    if let Some(sink) = sink().filter(|_| !is_held()) {
        let _ = unsafe { sink.OnLayoutChange(TS_LC_CHANGE, VIEW) };
    }
}

/// Lets the input method at the document, then hands over what it did.
fn lock(flags: TEXT_STORE_LOCK_FLAGS) -> HRESULT {
    let Some(sink) = sink() else {
        return HRESULT(0);
    };
    let before = state(|state| state.copy.clone());
    LOCK.set(TEXT_STORE_LOCK_FLAGS(flags.0 & TS_LF_READWRITE.0));
    let result = unsafe { sink.OnLockGranted(flags) };
    LOCK.set(TEXT_STORE_LOCK_FLAGS(0));
    if flags.0 & TS_LF_READWRITE.0 == TS_LF_READWRITE.0 {
        hand_over(&before);
    }
    if let Some(flags) = state(|state| state.waiting.take()) {
        let _ = lock(flags);
    }
    result.map_or_else(|e| e.code(), |()| HRESULT(0))
}

fn extent(range: &ITfRange) -> Option<Range<usize>> {
    let range: ITfRangeACP = range.cast().ok()?;
    let (mut start, mut length) = (0, 0);
    unsafe { range.GetExtent(&mut start, &mut length) }.ok()?;
    let start = usize::try_from(start).ok()?;
    Some(start..start + usize::try_from(length).ok()?)
}

/// What to do to a field that holds `before`, with `marked` of it composed, for it to hold
/// `after` with `composed` of it.
fn events(
    before: &[u16],
    marked: Option<Range<usize>>,
    after: &Copy,
    composed: Option<Range<usize>>,
    target: Option<Range<usize>>,
) -> Vec<TextEvent> {
    let text = &after.text;
    let string = |range: Range<usize>| String::from_utf16_lossy(&text[range]);
    let in_before = |range: Range<usize>| byte(before, range.start)..byte(before, range.end);
    let (start, old_end, new_end) = difference(before, text);
    // As ranges of `after`: what differs, what was composed before and what is now.
    let grown = |end: usize| text.len() + end - before.len();
    let changed = (start < old_end || start < new_end).then_some(start..new_end);
    let marked = marked.map(|marked| marked.start..grown(marked.end.max(old_end)));
    let parts = || [&changed, &marked, &composed].into_iter().flatten();
    let select = || {
        let Range { start, end } = after.selection;
        TextEvent::Select(byte(text, start)..byte(text, end))
    };
    let Some(from) = parts().map(|part| part.start).min() else {
        return vec![select()];
    };
    let to = parts().map(|part| part.end).fold(from, usize::max);
    let replaced = in_before(from..before.len() + to - text.len());
    let Some(composed) = composed else {
        let mut events = vec![TextEvent::Replace {
            range: replaced,
            text: string(from..to),
            selected: None,
        }];
        if after.selection != (to..to) {
            events.push(select());
        }
        return events;
    };
    let selection = target.unwrap_or(after.selection.clone());
    let within = |at: usize| string(composed.start..at.clamp(composed.start, composed.end)).len();
    let compose = |range| TextEvent::Replace {
        range,
        text: string(composed.clone()),
        selected: Some(within(selection.start)..within(selection.end)),
    };
    if (from..to) == composed {
        return vec![compose(replaced)];
    }
    // What is around the part still composed was settled.
    let at = byte(text, composed.start);
    let settled = TextEvent::Replace {
        range: replaced,
        text: string(from..composed.start) + &string(composed.end..to),
        selected: None,
    };
    vec![settled, compose(at..at)]
}

fn hand_over(before: &Copy) {
    let view = state(|state| state.composition.clone());
    let composed = view
        .and_then(|view| unsafe { view.GetRange() }.ok())
        .and_then(|range| extent(&range));
    let found = state(|state| {
        let (window, field) = state.field.as_ref()?;
        let composed = composed.filter(|c| !c.is_empty() && c.end <= state.copy.text.len());
        let is_composed = composed.is_some();
        let target = state.target.clone().filter(|_| is_composed);
        let marked = field.marked.as_ref().map(|m| units(&field.text, m));
        if state.copy == *before && marked == composed && state.told == target {
            return None;
        }
        state.told = target.clone();
        let events = events(&before.text, marked, &state.copy, composed, target);
        Some((*window, is_composed, events))
    });
    let Some((window, is_composed, events)) = found else {
        return;
    };
    HANDING_OVER.set(true);
    for event in events {
        let event = WindowEvent::Text(event);
        dispatch(Event::Window { window, event });
    }
    HANDING_OVER.set(false);
    // The field may have taken it in its own way.
    let (mine, ended) = state(|state| {
        let ended = is_composed && !state.is_composing();
        let field = state.field.as_ref().map(|(_, field)| Copy::of(field));
        let same_text = field.is_some_and(|field| field.text == state.copy.text);
        // While composing, what the field has selected is the target.
        let mine = (!is_composed || ended || !same_text).then(|| state.take_field());
        (mine, ended)
    });
    if let Some(mine) = mine {
        tell_changes(&mine);
    }
    if ended {
        end_composition();
    }
    layout_changed();
}

fn check_lock(needed: TEXT_STORE_LOCK_FLAGS) -> Result<()> {
    if LOCK.get().0 & needed.0 == needed.0 {
        Ok(())
    } else {
        Err(TS_E_NOLOCK.into())
    }
}

/// The range from `start` to `end`, which is the end of the text when negative.
fn checked(copy: &Copy, start: i32, end: i32) -> Result<Range<usize>> {
    let length = copy.text.len();
    let end = if end < 0 { length } else { end as usize };
    match usize::try_from(start) {
        Ok(start) if start <= end && end <= length => Ok(start..end),
        _ => Err(TS_E_INVALIDPOS.into()),
    }
}

#[implement(ITextStoreACP, ITfContextOwnerCompositionSink)]
struct Store;

impl ITextStoreACP_Impl for Store_Impl {
    fn AdviseSink(&self, riid: *const GUID, punk: Ref<IUnknown>, _: u32) -> Result<()> {
        if unsafe { *riid } != ITextStoreACPSink::IID {
            return Err(E_INVALIDARG.into());
        }
        let sink = punk.ok()?.cast()?;
        state(|state| state.sink = Some(sink));
        Ok(())
    }

    fn UnadviseSink(&self, _: Ref<IUnknown>) -> Result<()> {
        state(|state| state.sink = None);
        Ok(())
    }

    fn RequestLock(&self, flags: u32) -> Result<HRESULT> {
        let asked = TEXT_STORE_LOCK_FLAGS(flags);
        if !is_held() && !is_busy() {
            return Ok(lock(asked));
        }
        if flags & TS_LF_SYNC != 0 {
            return Ok(TS_E_SYNCHRONOUS);
        }
        state(|state| state.waiting = Some(asked));
        if !is_held() {
            after_handler(|| {
                if let Some(flags) = state(|state| state.waiting.take()) {
                    let _ = lock(flags);
                }
            });
        }
        Ok(TS_S_ASYNC)
    }

    fn GetStatus(&self) -> Result<TS_STATUS> {
        Ok(TS_STATUS {
            dwDynamicFlags: 0,
            dwStaticFlags: TS_SS_NOHIDDENTEXT,
        })
    }

    fn QueryInsert(
        &self,
        start: i32,
        end: i32,
        _: u32,
        result_start: *mut i32,
        result_end: *mut i32,
    ) -> Result<()> {
        state(|state| checked(&state.copy, start, end))?;
        unsafe {
            result_start.write(start);
            result_end.write(end);
        }
        Ok(())
    }

    fn GetSelection(
        &self,
        index: u32,
        count: u32,
        selection: *mut TS_SELECTION_ACP,
        fetched: *mut u32,
    ) -> Result<()> {
        check_lock(TS_LF_READ)?;
        unsafe { fetched.write(0) };
        if count == 0 || (index != 0 && index != TS_DEFAULT_SELECTION) {
            return Err(TS_E_NOSELECTION.into());
        }
        let range = state(|state| state.copy.selection.clone());
        unsafe {
            selection.write(TS_SELECTION_ACP {
                acpStart: range.start as i32,
                acpEnd: range.end as i32,
                style: TS_SELECTIONSTYLE {
                    ase: TS_AE_END,
                    fInterimChar: false.into(),
                },
            });
            fetched.write(1);
        }
        Ok(())
    }

    fn SetSelection(&self, count: u32, selection: *const TS_SELECTION_ACP) -> Result<()> {
        check_lock(TS_LF_READWRITE)?;
        if count == 0 || selection.is_null() {
            return Err(E_INVALIDARG.into());
        }
        let selection = unsafe { *selection };
        state(|state| {
            state.copy.selection = checked(&state.copy, selection.acpStart, selection.acpEnd)?;
            Ok(())
        })
    }

    fn GetText(
        &self,
        start: i32,
        end: i32,
        plain: PWSTR,
        plain_room: u32,
        plain_count: *mut u32,
        runs: *mut TS_RUNINFO,
        runs_room: u32,
        runs_count: *mut u32,
        next: *mut i32,
    ) -> Result<()> {
        check_lock(TS_LF_READ)?;
        state(|state| {
            let mut range = checked(&state.copy, start, end)?;
            unsafe {
                if plain_room > 0 && !plain.is_null() {
                    range.end = range.end.min(range.start + plain_room as usize);
                    let text = &state.copy.text[range.clone()];
                    plain.0.copy_from_nonoverlapping(text.as_ptr(), text.len());
                    plain_count.write(text.len() as u32);
                } else {
                    plain_count.write(0);
                }
                let has_run = runs_room > 0 && !runs.is_null() && !range.is_empty();
                if has_run {
                    runs.write(TS_RUNINFO {
                        uCount: range.len() as u32,
                        r#type: TS_RT_PLAIN,
                    });
                }
                runs_count.write(has_run.into());
                next.write(range.end as i32);
            }
            Ok(())
        })
    }

    fn SetText(
        &self,
        _: u32,
        start: i32,
        end: i32,
        text: &PCWSTR,
        count: u32,
    ) -> Result<TS_TEXTCHANGE> {
        check_lock(TS_LF_READWRITE)?;
        let text = unsafe { units_at(text, count) };
        state(|state| {
            let range = checked(&state.copy, start, end)?;
            Ok(put(&mut state.copy, range, text))
        })
    }

    fn GetFormattedText(&self, _: i32, _: i32) -> Result<IDataObject> {
        Err(E_NOTIMPL.into())
    }

    fn GetEmbedded(&self, _: i32, _: *const GUID, _: *const GUID) -> Result<IUnknown> {
        Err(E_NOTIMPL.into())
    }

    fn QueryInsertEmbedded(&self, _: *const GUID, _: *const FORMATETC) -> Result<BOOL> {
        Ok(false.into())
    }

    fn InsertEmbedded(&self, _: u32, _: i32, _: i32, _: Ref<IDataObject>) -> Result<TS_TEXTCHANGE> {
        Err(E_NOTIMPL.into())
    }

    fn InsertTextAtSelection(
        &self,
        flags: u32,
        text: &PCWSTR,
        count: u32,
        start: *mut i32,
        end: *mut i32,
        change: *mut TS_TEXTCHANGE,
    ) -> Result<()> {
        let only_asks = flags & TS_IAS_QUERYONLY != 0;
        check_lock(if only_asks {
            TS_LF_READ
        } else {
            TS_LF_READWRITE
        })?;
        let text = unsafe { units_at(text, count) };
        let (at, changed) = state(|state| {
            let range = state.copy.selection.clone();
            if only_asks {
                return (range, None);
            }
            let changed = put(&mut state.copy, range.clone(), text);
            (range.start..range.start + text.len(), Some(changed))
        });
        unsafe {
            if !start.is_null() {
                start.write(at.start as i32);
            }
            if !end.is_null() {
                end.write(at.end as i32);
            }
            if let Some(changed) = changed.filter(|_| !change.is_null()) {
                change.write(changed);
            }
        }
        Ok(())
    }

    fn InsertEmbeddedAtSelection(
        &self,
        _: u32,
        _: Ref<IDataObject>,
        _: *mut i32,
        _: *mut i32,
        _: *mut TS_TEXTCHANGE,
    ) -> Result<()> {
        Err(E_NOTIMPL.into())
    }

    fn RequestSupportedAttrs(&self, _: u32, _: u32, _: *const GUID) -> Result<()> {
        Ok(())
    }

    fn RequestAttrsAtPosition(&self, _: i32, _: u32, _: *const GUID, _: u32) -> Result<()> {
        Ok(())
    }

    fn RequestAttrsTransitioningAtPosition(
        &self,
        _: i32,
        _: u32,
        _: *const GUID,
        _: u32,
    ) -> Result<()> {
        Ok(())
    }

    fn FindNextAttrTransition(
        &self,
        _: i32,
        _: i32,
        _: u32,
        _: *const GUID,
        _: u32,
        next: *mut i32,
        found: *mut BOOL,
        offset: *mut i32,
    ) -> Result<()> {
        unsafe {
            next.write(0);
            found.write(false.into());
            offset.write(0);
        }
        Ok(())
    }

    fn RetrieveRequestedAttrs(&self, _: u32, _: *mut TS_ATTRVAL, fetched: *mut u32) -> Result<()> {
        unsafe { fetched.write(0) };
        Ok(())
    }

    fn GetEndACP(&self) -> Result<i32> {
        check_lock(TS_LF_READ)?;
        Ok(state(|state| state.copy.text.len()) as i32)
    }

    fn GetActiveView(&self) -> Result<u32> {
        Ok(VIEW)
    }

    fn GetACPFromPoint(&self, _: u32, point: *const POINT, _: u32) -> Result<i32> {
        let point = unsafe { *point };
        let at = state(|state| {
            let (window, field) = state.field.as_ref()?;
            let at = field.offset_at(from_screen(*window, point))?;
            Some(field.text[..at].encode_utf16().count())
        });
        at.map(|at| at as i32)
            .ok_or_else(|| TS_E_INVALIDPOINT.into())
    }

    fn GetTextExt(
        &self,
        _: u32,
        start: i32,
        end: i32,
        rect: *mut RECT,
        clipped: *mut BOOL,
    ) -> Result<()> {
        check_lock(TS_LF_READ)?;
        let (window, around, shows) = state(|state| {
            let range = checked(&state.copy, start, end)?;
            let (window, field) = state.field.as_ref().ok_or(Error::from(TS_E_NOLAYOUT))?;
            // What was done under this lock is not in the field yet.
            let around = if state.copy.text.len() == field.text.encode_utf16().count() {
                let copy = &state.copy.text;
                let boxes = field.boxes(&(byte(copy, range.start)..byte(copy, range.end)));
                boxes.into_iter().map(|(rect, _)| rect).reduce(around)
            } else {
                None
            };
            let around = around.unwrap_or(field.caret);
            Ok::<_, Error>((*window, around, field.shows(around)))
        })?;
        unsafe {
            rect.write(to_screen(window, around));
            clipped.write((!shows).into());
        }
        Ok(())
    }

    fn GetScreenExt(&self, _: u32) -> Result<RECT> {
        let window = state(|state| state.field.as_ref().map(|(window, _)| *window));
        let Some((window, hwnd)) = window.and_then(|w| Some((w, native(w)?))) else {
            return Ok(RECT::default());
        };
        let corner = to_screen(window, Rect::default());
        let (width, height) = pixels(hwnd);
        Ok(RECT {
            right: corner.left + width as i32,
            bottom: corner.top + height as i32,
            ..corner
        })
    }

    fn GetWnd(&self, _: u32) -> Result<HWND> {
        let window = state(|state| state.field.as_ref().map(|(window, _)| *window));
        window.and_then(native).ok_or_else(|| E_INVALIDARG.into())
    }
}

/// What holds both.
fn around(a: Rect, b: Rect) -> Rect {
    let (x, y) = (a.x.min(b.x), a.y.min(b.y));
    let right = (a.x + a.width).max(b.x + b.width);
    let bottom = (a.y + a.height).max(b.y + b.height);
    Rect::new(x, y, right - x, bottom - y)
}

/// # Safety
///
/// `text` must point to `count` units, or be null.
unsafe fn units_at(text: &PCWSTR, count: u32) -> &[u16] {
    if text.is_null() || count == 0 {
        return &[];
    }
    unsafe { std::slice::from_raw_parts(text.0, count as usize) }
}

fn put(copy: &mut Copy, range: Range<usize>, text: &[u16]) -> TS_TEXTCHANGE {
    let change = TS_TEXTCHANGE {
        acpStart: range.start as i32,
        acpOldEnd: range.end as i32,
        acpNewEnd: (range.start + text.len()) as i32,
    };
    copy.replace(range, text);
    change
}

impl ITfContextOwnerCompositionSink_Impl for Store_Impl {
    fn OnStartComposition(&self, composition: Ref<ITfCompositionView>) -> Result<BOOL> {
        let view = composition.cloned();
        Ok(state(|state| {
            state.composition = view.filter(|_| state.field.is_some());
            state.target = None;
            state.composition.is_some().into()
        }))
    }

    fn OnUpdateComposition(&self, _: Ref<ITfCompositionView>, _: Ref<ITfRange>) -> Result<()> {
        Ok(())
    }

    fn OnEndComposition(&self, _: Ref<ITfCompositionView>) -> Result<()> {
        state(|state| {
            state.composition = None;
            state.target = None;
        });
        // Inside a lock, letting go of it hands over.
        if !is_held() && !is_busy() {
            let now = state(|state| state.copy.clone());
            hand_over(&now);
        }
        Ok(())
    }
}

/// Learns which part of what is composed is being converted.
#[implement(ITfTextEditSink)]
struct Edits;

impl ITfTextEditSink_Impl for Edits_Impl {
    fn OnEndEdit(
        &self,
        context: Ref<ITfContext>,
        cookie: u32,
        _: Ref<ITfEditRecord>,
    ) -> Result<()> {
        if state(|state| state.composition.is_some())
            && let (Some(context), Some(services)) = (context.as_ref(), services())
        {
            let target = target_of(context, cookie, &services).unwrap_or_else(|e| {
                eprintln!("[lorius] reading what is composed: {e}");
                None
            });
            state(|state| state.target = target);
        }
        Ok(())
    }
}

fn target_of(
    context: &ITfContext,
    cookie: u32,
    services: &Services,
) -> Result<Option<Range<usize>>> {
    let mut target: Option<Range<usize>> = None;
    unsafe {
        let property = context.GetProperty(&GUID_PROP_ATTRIBUTE)?;
        let mut ranges = None;
        property.EnumRanges(cookie, &mut ranges, None)?;
        let Some(ranges) = ranges else {
            return Ok(None);
        };
        loop {
            let (mut next, mut count) = ([None], 0);
            if ranges.Next(&mut next, &mut count).is_err() || count == 0 {
                return Ok(target);
            }
            let [Some(range)] = next else {
                return Ok(target);
            };
            let value = property.GetValue(cookie, &range)?;
            // Zero where the text has no attribute.
            let Some(atom) = i32::try_from(&value).ok().filter(|atom| *atom != 0) else {
                continue;
            };
            if is_target(atom as u32, services)?
                && let Some(range) = extent(&range)
            {
                target = Some(match target {
                    Some(target) => target.start.min(range.start)..target.end.max(range.end),
                    None => range,
                });
            }
        }
    }
}

/// Whether text with the attribute `atom` is what is being converted.
fn is_target(atom: u32, services: &Services) -> Result<bool> {
    if let Some(is_target) = state(|state| state.targets.get(&atom).copied()) {
        return Ok(is_target);
    }
    let mut look = TF_DISPLAYATTRIBUTE::default();
    unsafe {
        let guid = services.categories.GetGUID(atom)?;
        // GetDisplayAttributeInfo rejects attributes that this lists.
        let all = services.attributes.EnumDisplayAttributeInfo()?;
        loop {
            let (mut next, mut count) = ([None], 0);
            if all.Next(&mut next, &mut count).is_err() || count == 0 {
                break;
            }
            if let [Some(info)] = &next
                && info.GetGUID()? == guid
            {
                info.GetAttributeInfo(&mut look)?;
                break;
            }
        }
    }
    let is_target = matches!(
        look.bAttr,
        TF_ATTR_TARGET_CONVERTED | TF_ATTR_TARGET_NOTCONVERTED
    );
    state(|state| state.targets.insert(atom, is_target));
    Ok(is_target)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::behavior::edit::TextEdit;

    fn units_of(text: &str) -> Vec<u16> {
        text.encode_utf16().collect()
    }

    /// Goes through `events` as a field does, from `before`, and returns what it then holds.
    fn field(
        before: &str,
        marked: Option<Range<usize>>,
        after: &str,
        composed: Option<Range<usize>>,
    ) -> TextEdit {
        let mut edit = TextEdit::new(before);
        if let Some(marked) = &marked {
            let text = before[marked.clone()].to_owned();
            edit.replace(marked.clone(), &text, Some(0..0));
        }
        let marked = marked.map(|marked| units(before, &marked));
        let text = units_of(after);
        let selection = text.len()..text.len();
        let copy = Copy { text, selection };
        let composed = composed.map(|composed| units(after, &composed));
        for event in events(&units_of(before), marked, &copy, composed, None) {
            match event {
                TextEvent::Replace {
                    range,
                    text,
                    selected,
                } => edit.replace(range, &text, selected),
                TextEvent::Select(range) => edit.pick(range),
                _ => panic!("{event:?}"),
            }
        }
        edit
    }

    #[test]
    fn a_field_ends_up_with_what_the_input_method_made() {
        let cases = [
            // Composing starts, goes on, is converted and settled.
            ("Aん", None, "Aかん", Some(1..4)),
            ("Aか", Some(1..4), "Aかん", Some(1..7)),
            ("Aかん", Some(1..7), "A漢", Some(1..4)),
            ("A漢", Some(1..4), "A漢", None),
            ("A漢", Some(1..4), "A感", None),
            // Its beginning is settled while the rest goes on.
            ("かんじ", Some(0..9), "漢じ", Some(3..6)),
            // All of it is taken back.
            ("Aか", Some(1..4), "A", None),
            // Text that was there is composed anew.
            ("貴社の記者", None, "貴社の記者", Some(9..15)),
            ("貴社の記者", None, "貴社の汽車", Some(9..15)),
            // Text goes in without composing.
            ("a👍b", None, "a👍👍b", None),
            ("ab", None, "b", None),
            // The caret alone moves.
            ("ab", None, "ab", None),
            // The same letter again leaves open which of them is new.
            ("ああ", Some(3..6), "あああ", Some(3..9)),
        ];
        for (before, marked, after, composed) in cases {
            let edit = field(before, marked.clone(), after, composed.clone());
            let case = format!("{before} {marked:?} to {after} {composed:?}");
            assert_eq!(&**edit.shown(), after, "{case}");
            assert_eq!(edit.marked(), composed, "{case}");
            assert_eq!(
                edit.caret().at,
                composed.map_or(after.len(), |c| c.end),
                "{case}"
            );
        }
    }

    #[test]
    fn differences_are_as_small_as_can_be() {
        let difference = |a, b| difference(&units_of(a), &units_of(b));
        assert_eq!(difference("abcd", "abXd"), (2, 3, 3));
        assert_eq!(difference("aa", "aaa"), (2, 2, 3));
        assert_eq!(difference("abc", ""), (0, 3, 0));
        assert_eq!(difference("abc", "abc"), (3, 3, 3));
    }
}
