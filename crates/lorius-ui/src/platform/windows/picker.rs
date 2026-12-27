/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

//! `IFileDialog`, each on a thread of its own: `Show` returns only once those that opened after
//! it on the same thread have closed.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::ffi::OsString;
use std::os::windows::ffi::OsStringExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
use std::thread;

use windows::Win32::Foundation::{ERROR_CANCELLED, HWND, LPARAM, WPARAM};
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, CoCreateInstance,
    CoInitializeEx, CoTaskMemFree, CoUninitialize, IBindCtx,
};
use windows::Win32::System::Ole::IOleWindow;
use windows::Win32::UI::Input::KeyboardAndMouse::EnableWindow;
use windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::{
    IDCANCEL, PostMessageW, SetForegroundWindow, WM_COMMAND,
};
use windows::core::{HSTRING, IUnknown, Interface, PCWSTR, Ref, Result, implement};

use super::window::{self, native};
use super::{dispatch, on_main};
use crate::files::picker::{Filter, PickerOptions};
use crate::lorius_strings as strings;
use crate::platform::queue::after_handler;
use crate::platform::{Event, PickerId, WindowId};

/// What the main thread and that of a dialog know of it.
#[derive(Default)]
struct Shown {
    /// 0 until it shows.
    hwnd: AtomicIsize,
    /// It is to close, if it shows only after this.
    closing: AtomicBool,
}

impl Shown {
    fn hwnd(&self) -> Option<HWND> {
        let hwnd = self.hwnd.load(Ordering::SeqCst);
        (hwnd != 0).then_some(HWND(hwnd as *mut _))
    }
}

struct Picker {
    shown: Arc<Shown>,
    over: WindowId,
    modal: bool,
}

thread_local! {
    static PICKERS: RefCell<BTreeMap<PickerId, Picker>> = const { RefCell::new(BTreeMap::new()) };
}

/// Has `window` take input unless it is blocked or a modal picker is over it. A dialog of the
/// system disables its owner as it opens, and enables it as it closes, whatever else is open.
pub(super) fn sync_input(window: WindowId) {
    let Some((hwnd, blocked)) = window::update(window, |open| (open.hwnd, open.blocked)) else {
        return;
    };
    let waits = |picker: &Picker| picker.modal && picker.over == window;
    let waits = PICKERS.with_borrow(|pickers| pickers.values().any(waits));
    let _ = unsafe { EnableWindow(hwnd, !blocked && !waits) };
}

pub(super) fn open(id: PickerId, over: WindowId, options: &PickerOptions) {
    let shown = Arc::<Shown>::default();
    let picker = Picker {
        shown: Arc::clone(&shown),
        over,
        modal: options.modal,
    };
    PICKERS.with_borrow_mut(|pickers| pickers.insert(id, picker));
    let options = options.clone();
    // The language is known only on this thread.
    let any = strings::all_files().to_owned();
    after_handler(move || {
        let Some(owner) = native(over).map(|hwnd| hwnd.0 as isize) else {
            eprintln!("[lorius] a file picker over a window that is gone");
            finish(id, None);
            return;
        };
        let work = move || {
            let events = Events { shown, over };
            let chosen = run(HWND(owner as *mut _), &options, &any, events);
            let chosen = chosen.unwrap_or_else(|e| {
                eprintln!("[lorius] a file picker: {e}");
                None
            });
            on_main(move || {
                finish(id, chosen);
                sync_input(over);
            });
        };
        let started = thread::Builder::new()
            .name("file picker".into())
            .spawn(work);
        if let Err(e) = started {
            eprintln!("[lorius] a thread for a file picker: {e}");
            finish(id, None);
        }
    });
}

fn finish(id: PickerId, chosen: Option<Vec<PathBuf>>) {
    if PICKERS
        .with_borrow_mut(|pickers| pickers.remove(&id))
        .is_some()
    {
        dispatch(Event::Picked { picker: id, chosen });
    }
}

pub(super) fn activate(id: PickerId) {
    let hwnd = PICKERS.with_borrow(|pickers| pickers.get(&id)?.shown.hwnd());
    if let Some(hwnd) = hwnd {
        after_handler(move || {
            let _ = unsafe { SetForegroundWindow(hwnd) };
        });
    }
}

pub(super) fn close(id: PickerId) {
    let picker = PICKERS.with_borrow_mut(|pickers| pickers.remove(&id));
    let Some(Picker { shown, .. }) = picker else {
        return;
    };
    shown.closing.store(true, Ordering::SeqCst);
    // `IFileDialog::Close` works only from within its own events.
    if let Some(hwnd) = shown.hwnd() {
        let cancel = WPARAM(IDCANCEL.0 as usize);
        if let Err(e) = unsafe { PostMessageW(Some(hwnd), WM_COMMAND, cancel, LPARAM(0)) } {
            eprintln!("[lorius] closing a file picker: {e}");
        }
    }
}

fn run(
    owner: HWND,
    options: &PickerOptions,
    any: &str,
    events: Events,
) -> Result<Option<Vec<PathBuf>>> {
    unsafe {
        CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE).ok()?;
        let chosen = pick(owner, options, any, events);
        CoUninitialize();
        chosen
    }
}

unsafe fn pick(
    owner: HWND,
    options: &PickerOptions,
    any: &str,
    events: Events,
) -> Result<Option<Vec<PathBuf>>> {
    unsafe {
        let class = if options.saves.is_some() {
            &FileSaveDialog
        } else {
            &FileOpenDialog
        };
        let dialog: IFileDialog = CoCreateInstance(class, None::<&IUnknown>, CLSCTX_INPROC_SERVER)?;
        set_up(&dialog, options, any)?;
        let events: IFileDialogEvents = events.into();
        dialog.Advise(&events)?;
        match dialog.Show(Some(owner)) {
            Ok(()) => {}
            Err(e) if e.code() == ERROR_CANCELLED.to_hresult() => return Ok(None),
            Err(e) => return Err(e),
        }
        if options.saves.is_some() {
            return Ok(Some(vec![path_of(&dialog.GetResult()?)?]));
        }
        let items = dialog.cast::<IFileOpenDialog>()?.GetResults()?;
        let paths = (0..items.GetCount()?).map(|at| path_of(&items.GetItemAt(at)?));
        paths.collect::<Result<_>>().map(Some)
    }
}

unsafe fn set_up(dialog: &IFileDialog, options: &PickerOptions, any: &str) -> Result<()> {
    unsafe {
        let mut flags = dialog.GetOptions()? | FOS_FORCEFILESYSTEM | FOS_NOCHANGEDIR;
        if options.multiple {
            flags |= FOS_ALLOWMULTISELECT;
        }
        // It picks either files or folders.
        if options.picks_folders() {
            flags |= FOS_PICKFOLDERS;
        } else {
            set_filters(dialog, options, any)?;
        }
        dialog.SetOptions(flags)?;
        if let Some(name) = &options.saves {
            dialog.SetFileName(&HSTRING::from(name))?;
        }
        if let Some(title) = &options.title {
            dialog.SetTitle(&HSTRING::from(title))?;
        }
        if let Some(label) = &options.confirm_label {
            dialog.SetOkButtonLabel(&HSTRING::from(label))?;
        }
        if let Some(folder) = options.default_folder().and_then(|path| item_of(&path)) {
            dialog.SetDefaultFolder(&folder)?;
        }
        if let Some(folder) = options.start_folder().and_then(|path| item_of(&path)) {
            dialog.SetFolder(&folder)?;
        }
    }
    Ok(())
}

unsafe fn item_of(path: &Path) -> Option<IShellItem> {
    let name = HSTRING::from(path.as_os_str());
    unsafe { SHCreateItemFromParsingName(&name, None::<&IBindCtx>) }
        .inspect_err(|e| eprintln!("[lorius] {}: {e}", path.display()))
        .ok()
}

unsafe fn set_filters(dialog: &IFileDialog, options: &PickerOptions, any: &str) -> Result<()> {
    let filters = options.filters.iter().filter_map(|filter| match filter {
        Filter::Extensions { name, extensions } => {
            let patterns: Vec<String> = extensions.iter().map(|e| format!("*.{e}")).collect();
            Some((name.as_str(), patterns.join(";"), &extensions[..]))
        }
        Filter::Any => Some((any, "*.*".into(), &[][..])),
        Filter::Folders => None,
    });
    let filters: Vec<(&str, String, &[String])> = filters.collect();
    if filters.is_empty() {
        return Ok(());
    }
    let texts: Vec<(HSTRING, HSTRING)> = filters
        .iter()
        .map(|(name, patterns, _)| (HSTRING::from(*name), HSTRING::from(patterns)))
        .collect();
    let specs: Vec<COMDLG_FILTERSPEC> = texts
        .iter()
        .map(|(name, patterns)| COMDLG_FILTERSPEC {
            pszName: PCWSTR(name.as_ptr()),
            pszSpec: PCWSTR(patterns.as_ptr()),
        })
        .collect();
    unsafe { dialog.SetFileTypes(&specs)? };
    let Some(name) = &options.saves else {
        return Ok(());
    };
    let own = Path::new(name).extension().unwrap_or_default();
    let own = own.to_string_lossy();
    let fits = |extensions: &[String]| extensions.iter().any(|e| e.eq_ignore_ascii_case(&own));
    let first = filters.iter().position(|(.., all)| fits(all));
    let first = first.unwrap_or(0);
    let added = match filters[first].2 {
        all if fits(all) => &own,
        all => all.first().map_or(&*own, String::as_str),
    };
    unsafe {
        dialog.SetFileTypeIndex(first as u32 + 1)?;
        // With one, it adds that of the filter the user turns to as well.
        dialog.SetDefaultExtension(&HSTRING::from(added))
    }
}

unsafe fn path_of(item: &IShellItem) -> Result<PathBuf> {
    unsafe {
        let name = item.GetDisplayName(SIGDN_FILESYSPATH)?;
        let path = OsString::from_wide(name.as_wide());
        CoTaskMemFree(Some(name.0.cast()));
        Ok(path.into())
    }
}

/// Learns which window the dialog has.
#[implement(IFileDialogEvents)]
struct Events {
    shown: Arc<Shown>,
    over: WindowId,
}

impl IFileDialogEvents_Impl for Events_Impl {
    fn OnFileOk(&self, _: Ref<IFileDialog>) -> Result<()> {
        Ok(())
    }

    fn OnFolderChanging(&self, _: Ref<IFileDialog>, _: Ref<IShellItem>) -> Result<()> {
        Ok(())
    }

    /// Comes as it opens, too.
    fn OnFolderChange(&self, dialog: Ref<IFileDialog>) -> Result<()> {
        let dialog = dialog.ok()?;
        let hwnd = unsafe { dialog.cast::<IOleWindow>()?.GetWindow()? };
        self.shown.hwnd.store(hwnd.0 as isize, Ordering::SeqCst);
        if self.shown.closing.load(Ordering::SeqCst) {
            unsafe { dialog.Close(ERROR_CANCELLED.to_hresult())? };
        }
        let over = self.over;
        on_main(move || sync_input(over));
        Ok(())
    }

    fn OnSelectionChange(&self, _: Ref<IFileDialog>) -> Result<()> {
        Ok(())
    }

    fn OnShareViolation(
        &self,
        _: Ref<IFileDialog>,
        _: Ref<IShellItem>,
    ) -> Result<FDE_SHAREVIOLATION_RESPONSE> {
        Ok(FDESVR_DEFAULT)
    }

    fn OnTypeChange(&self, _: Ref<IFileDialog>) -> Result<()> {
        Ok(())
    }

    fn OnOverwrite(
        &self,
        _: Ref<IFileDialog>,
        _: Ref<IShellItem>,
    ) -> Result<FDE_OVERWRITE_RESPONSE> {
        Ok(FDEOR_DEFAULT)
    }
}
