/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

//! `NSOpenPanel` and `NSSavePanel`, as sheets.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::path::PathBuf;

use block2::RcBlock;
use objc2::Message;
use objc2::rc::Retained;
use objc2_app_kit::{NSModalResponse, NSModalResponseOK, NSOpenPanel, NSSavePanel};
use objc2_foundation::{MainThreadMarker, NSArray, NSString, NSURL};
use objc2_uniform_type_identifiers::{UTType, UTTypeFolder};

use super::dispatch;
use super::window::native;
use crate::files::picker::{Filter, PickerOptions};
use crate::platform::queue::after_handler;
use crate::platform::{Event, PickerId, WindowId};

#[derive(Clone)]
enum Picker {
    Open(Retained<NSOpenPanel>),
    Save(Retained<NSSavePanel>),
}

impl Picker {
    fn panel(&self) -> &NSSavePanel {
        match self {
            Self::Open(panel) => panel,
            Self::Save(panel) => panel,
        }
    }

    fn chosen(&self) -> Vec<PathBuf> {
        let urls: Vec<Retained<NSURL>> = match self {
            Self::Open(panel) => panel.URLs().to_vec(),
            Self::Save(panel) => panel.URL().into_iter().collect(),
        };
        urls.iter().filter_map(|url| url.to_file_path()).collect()
    }
}

thread_local! {
    static PICKERS: RefCell<BTreeMap<PickerId, Picker>> = const { RefCell::new(BTreeMap::new()) };
    /// Where the user last picked something. The system remembers it too, but does not tell
    /// whether it does.
    static LAST_FOLDER: RefCell<Option<PathBuf>> = const { RefCell::new(None) };
}

fn find(id: PickerId) -> Option<Picker> {
    PICKERS.with_borrow(|pickers| pickers.get(&id).cloned())
}

fn forget(id: PickerId) -> Option<Picker> {
    PICKERS.with_borrow_mut(|pickers| pickers.remove(&id))
}

pub(super) fn open(mtm: MainThreadMarker, id: PickerId, over: WindowId, options: &PickerOptions) {
    let picker = make(mtm, options);
    PICKERS.with_borrow_mut(|pickers| pickers.insert(id, picker));
    after_handler(move || {
        // It may have been closed since.
        let Some(picker) = find(id) else {
            return;
        };
        let Some(window) = native(over) else {
            eprintln!("[lorius] a file picker over a window that is gone");
            finish(mtm, id, None);
            return;
        };
        let done = RcBlock::new(move |response: NSModalResponse| {
            let chosen = find(id).filter(|_| response == NSModalResponseOK);
            if let Some(picker) = &chosen {
                let folder = picker.panel().directoryURL();
                LAST_FOLDER.set(folder.and_then(|url| url.to_file_path()));
            }
            finish(mtm, id, chosen.map(|picker| picker.chosen()));
        });
        let panel = picker.panel();
        panel.beginSheetModalForWindow_completionHandler(&window, &done);
    });
}

fn finish(mtm: MainThreadMarker, id: PickerId, chosen: Option<Vec<PathBuf>>) {
    if forget(id).is_some() {
        dispatch(mtm, Event::Picked { picker: id, chosen });
    }
}

fn make(mtm: MainThreadMarker, options: &PickerOptions) -> Picker {
    let types = types(options);
    let picker = match &options.saves {
        Some(name) => {
            let panel = NSSavePanel::savePanel(mtm);
            panel.setNameFieldStringValue(&NSString::from_str(name));
            panel.setShowsContentTypes(types.len() > 1);
            panel.setAllowsOtherFileTypes(options.filters.contains(&Filter::Any));
            Picker::Save(panel)
        }
        None => {
            let panel = NSOpenPanel::openPanel(mtm);
            panel.setCanChooseFiles(options.picks_files());
            panel.setCanChooseDirectories(options.picks_folders());
            panel.setAllowsMultipleSelection(options.multiple);
            Picker::Open(panel)
        }
    };
    let panel = picker.panel();
    panel.setCanCreateDirectories(options.saves.is_some() || options.picks_folders());
    if !types.is_empty() {
        panel.setAllowedContentTypes(&NSArray::from_retained_slice(&types));
    }
    let folder = options.start_folder().or_else(|| {
        options.start_default.as_ref()?;
        let last = LAST_FOLDER.with_borrow(Clone::clone);
        last.filter(|last| last.is_dir())
            .or_else(|| options.default_folder())
    });
    if let Some(folder) = folder {
        panel.setDirectoryURL(NSURL::from_directory_path(folder).as_deref());
    }
    // As a sheet, it shows no title.
    if let Some(title) = &options.title {
        panel.setMessage(Some(&NSString::from_str(title)));
    }
    if let Some(label) = &options.confirm_label {
        panel.setPrompt(Some(&NSString::from_str(label)));
    }
    picker
}

/// The types of files to allow. Empty for all.
fn types(options: &PickerOptions) -> Vec<Retained<UTType>> {
    let mut types: Vec<Retained<UTType>> = Vec::new();
    let extensions = if options.saves.is_some() {
        own_extensions(options)
    } else {
        options.extensions()
    };
    for extension in extensions {
        let Some(found) = UTType::typeWithFilenameExtension(&NSString::from_str(extension)) else {
            eprintln!("[lorius] no type of files for the extension {extension:?}");
            continue;
        };
        // Such as for "jpg" and "jpeg".
        if !types.contains(&found) {
            types.push(found);
        }
    }
    if !types.is_empty() && options.picks_folders() {
        types.push(unsafe { UTTypeFolder }.retain());
    }
    types
}

/// For saving, those of a filter count beside one for any file: they are what the user chooses
/// from, and the first is added to a name without one.
fn own_extensions(options: &PickerOptions) -> Vec<&str> {
    let filters = options.filters.iter().filter_map(|filter| match filter {
        Filter::Extensions { extensions, .. } => Some(extensions),
        _ => None,
    });
    filters.flatten().map(String::as_str).collect()
}

pub(super) fn activate(id: PickerId) {
    if let Some(picker) = find(id) {
        let panel = picker.panel();
        if let Some(window) = panel.sheetParent() {
            if window.isMiniaturized() {
                window.deminiaturize(None);
            }
            window.orderFront(None);
        }
        panel.makeKeyAndOrderFront(None);
    }
}

pub(super) fn close(id: PickerId) {
    // At once, as its window may be about to close.
    if let Some(picker) = forget(id)
        && picker.panel().sheetParent().is_some()
    {
        unsafe { picker.panel().cancel(None) };
    }
}
