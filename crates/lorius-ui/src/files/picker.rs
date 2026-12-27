/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

//! What has the user pick files with the system's own dialogs.

use std::path::PathBuf;
use std::rc::Rc;

use super::FileHandle;
use crate::core::app::WindowHandle;
use crate::core::component::EventCx;
use crate::core::dialogs::{Open, OpenFrom, Openable, Sealed};

/// What can be picked; made by [`extensions`], [`folders`] and [`any_file`].
#[derive(Debug, Clone, PartialEq)]
pub struct FileFilter(pub(crate) Filter);

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Filter {
    Extensions {
        name: String,
        /// Without the dot.
        extensions: Vec<String>,
    },
    Folders,
    Any,
}

/// Files with one of `extensions`, such as "png". The user sees them as `name` where the system
/// has one choose between filters.
pub fn extensions<E: Into<String>>(
    name: impl Into<String>,
    extensions: impl IntoIterator<Item = E>,
) -> FileFilter {
    let extensions = extensions.into_iter().map(|extension| {
        let extension = extension.into();
        extension.trim_start_matches('.').to_owned()
    });
    FileFilter(Filter::Extensions {
        name: name.into(),
        extensions: extensions.collect(),
    })
}

/// Folders, in place of files. With filters for files beside it, the user picks either where the
/// system can do that, and folders elsewhere. A [`save_picker`] does not heed it.
pub fn folders() -> FileFilter {
    FileFilter(Filter::Folders)
}

/// Every file, to let the user go beyond other filters.
pub fn any_file() -> FileFilter {
    FileFilter(Filter::Any)
}

/// What the system is to show.
#[derive(Debug, Clone, Default)]
pub(crate) struct PickerOptions {
    /// Of one for saving: the name to begin with.
    pub(crate) saves: Option<String>,
    pub(crate) filters: Vec<Filter>,
    pub(crate) multiple: bool,
    pub(crate) modal: bool,
    pub(crate) start_in: Option<FileHandle>,
    pub(crate) start_default: Option<FileHandle>,
    pub(crate) title: Option<String>,
    pub(crate) confirm_label: Option<String>,
}

impl PickerOptions {
    pub(crate) fn picks_folders(&self) -> bool {
        self.saves.is_none() && self.filters.contains(&Filter::Folders)
    }

    #[cfg_attr(all(windows, not(feature = "automation")), allow(dead_code))]
    pub(crate) fn picks_files(&self) -> bool {
        !self.picks_folders() || self.filters.iter().any(|filter| *filter != Filter::Folders)
    }

    /// The extensions of all filters for files. Empty when any will do.
    #[cfg_attr(all(windows, not(feature = "automation")), allow(dead_code))]
    pub(crate) fn extensions(&self) -> Vec<&str> {
        let mut all = Vec::new();
        for filter in &self.filters {
            match filter {
                Filter::Extensions { extensions, .. } => {
                    all.extend(extensions.iter().map(String::as_str));
                }
                Filter::Any => return Vec::new(),
                Filter::Folders => {}
            }
        }
        all
    }

    /// The folder to start in, if it is there. It looks at the disk.
    pub(crate) fn start_folder(&self) -> Option<PathBuf> {
        folder_of(self.start_in.as_ref()?)
    }

    /// The folder to start in when the user has picked nothing before, if it is there. It looks
    /// at the disk.
    pub(crate) fn default_folder(&self) -> Option<PathBuf> {
        folder_of(self.start_default.as_ref()?)
    }

    /// Tells why the user could not pick `paths`.
    #[cfg(feature = "automation")]
    pub(crate) fn check(&self, paths: &[PathBuf]) -> Result<(), String> {
        if paths.is_empty() {
            return Err("no file to choose is given".into());
        }
        if paths.len() > 1 && !self.multiple {
            return Err("it takes only one file".into());
        }
        if self.saves.is_some() {
            return Ok(());
        }
        let extensions = self.extensions();
        for path in paths {
            let shown = path.display();
            if path.is_dir() {
                if !self.picks_folders() {
                    return Err(format!("{shown} is a folder, and it takes files"));
                }
                continue;
            }
            if !self.picks_files() {
                return Err(format!("{shown} is no folder, and it takes only those"));
            }
            let extension = path.extension().unwrap_or_default().to_string_lossy();
            let fits = |wanted: &&str| wanted.eq_ignore_ascii_case(&extension);
            if !extensions.is_empty() && !extensions.iter().any(fits) {
                let wanted = extensions.join(", ");
                return Err(format!("{shown} has none of the extensions {wanted}"));
            }
        }
        Ok(())
    }
}

fn folder_of(file: &FileHandle) -> Option<PathBuf> {
    let start = file.absolute().ok()?.0;
    if start.is_dir() {
        return Some(start);
    }
    start
        .parent()
        .filter(|parent| parent.is_dir())
        .map(Into::into)
}

type ChooseHandler = Rc<dyn Fn(Vec<FileHandle>, &mut EventCx)>;
type CancelHandler = Rc<dyn Fn(&mut EventCx)>;

pub struct PickerSpec {
    pub(crate) options: PickerOptions,
    pub(crate) on_choose: ChooseHandler,
    pub(crate) on_cancel: Option<CancelHandler>,
    pub(crate) handle: WindowHandle,
}

impl PickerSpec {
    fn new(on_choose: impl Fn(Vec<FileHandle>, &mut EventCx) + 'static) -> Self {
        Self {
            options: PickerOptions::default(),
            on_choose: Rc::new(on_choose),
            on_cancel: None,
            handle: WindowHandle::new(),
        }
    }
}

/// The system's dialog to open files or folders with; made by [`file_picker`].
pub struct FilePicker(PickerSpec);

/// The system's dialog to save a file with; made by [`save_picker`].
pub struct SavePicker(PickerSpec);

/// Has the user pick a file, with the dialog of the system for that. The user can go on with the
/// window it is opened from, unless it is [`modal`](FilePicker::modal). Open it with
/// [`EventCx::open`] or [`opens`](crate::ElementExt::opens). `on_choose` gets what the user
/// picked: a single file, or some with [`multiple`](FilePicker::multiple). Without a
/// [`filter`](FilePicker::filter), that is any file; for a folder, filter by [`folders`].
pub fn file_picker(on_choose: impl Fn(Vec<FileHandle>, &mut EventCx) + 'static) -> FilePicker {
    FilePicker(PickerSpec::new(on_choose))
}

/// Has the user say where to save a file, starting with `name`, as [`file_picker`] has them pick
/// one. The user has then agreed to replace a file that is there. Nothing is written: that is
/// for `on_choose` to do.
pub fn save_picker(
    name: impl Into<String>,
    on_choose: impl Fn(FileHandle, &mut EventCx) + 'static,
) -> SavePicker {
    let mut spec = PickerSpec::new(move |files, cx| {
        if let Some(file) = files.into_iter().next() {
            on_choose(file, cx);
        }
    });
    spec.options.saves = Some(name.into());
    SavePicker(spec)
}

impl FilePicker {
    /// Lets the user pick several at once.
    pub fn multiple(mut self) -> Self {
        self.0.options.multiple = true;
        self
    }
}

macro_rules! impl_picker {
    ($type:ty) => {
        impl $type {
            /// Has the window or dialog it is opened from take no input until it is closed.
            pub fn modal(mut self) -> Self {
                self.0.options.modal = true;
                self
            }

            /// Allows what `filter` does, beside what other filters do. Some systems have the
            /// user choose between them, starting with the first.
            pub fn filter(mut self, filter: FileFilter) -> Self {
                self.0.options.filters.push(filter.0);
                self
            }

            /// Starts in this folder, or in the one this file is in. Without it, or if that is
            /// not there, the system chooses, such as where the user was last.
            pub fn start_in(mut self, folder: &FileHandle) -> Self {
                self.0.options.start_in = Some(folder.clone());
                self
            }

            /// Starts where the user last picked something in the app, or in this folder, or the
            /// one this file is in, if they have not yet. Some systems forget the last place
            /// when the app ends. [`start_in`](Self::start_in) goes before it.
            pub fn start_default(mut self, folder: &FileHandle) -> Self {
                self.0.options.start_default = Some(folder.clone());
                self
            }

            /// Says what it is for, where the system has a place for that.
            pub fn title(mut self, title: impl Into<String>) -> Self {
                self.0.options.title = Some(title.into());
                self
            }

            /// What the button says that takes what is picked.
            pub fn confirm_label(mut self, label: impl Into<String>) -> Self {
                self.0.options.confirm_label = Some(label.into());
                self
            }

            /// Runs in place of `on_choose` when the user closes it without picking, or
            /// [`WindowHandle::close`] does.
            pub fn on_cancel(mut self, handler: impl Fn(&mut EventCx) + 'static) -> Self {
                self.0.on_cancel = Some(Rc::new(handler));
                self
            }

            /// Makes `handle` name it. [`EventCx::open`] with one that names a picker open over
            /// the same window brings that to the front, as it is, and opens no other. Anything
            /// else that `handle` names closes.
            pub fn track(mut self, handle: &WindowHandle) -> Self {
                self.0.handle = handle.clone();
                self
            }
        }

        impl Sealed for $type {}

        impl Open for $type {
            fn open(self, cx: &mut EventCx) -> WindowHandle {
                cx.open_over(self.into_openable())
            }
        }

        impl OpenFrom for $type {
            fn into_openable(self) -> Openable {
                Openable::Picker(Rc::new(self.0))
            }
        }
    };
}

impl_picker!(FilePicker);
impl_picker!(SavePicker);
