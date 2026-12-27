/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

//! The file pickers that are open over a window: they go with what opened them, as dialogs do,
//! but the system shows them.

use std::cell::Cell;
use std::rc::Rc;

use crate::core::app::{Token, request_activate, request_close};
use crate::core::dialogs::Opener;
use crate::core::tree::{Place, Tree};
use crate::files::FileHandle;
use crate::files::picker::PickerSpec;
use crate::platform::PickerId;

thread_local! {
    static NEXT: Cell<u64> = const { Cell::new(0) };
}

pub(crate) struct OpenPicker {
    pub(crate) id: PickerId,
    pub(crate) spec: Rc<PickerSpec>,
    token: Token,
    /// The node whose handler opened it, for its own handlers.
    origin: Place,
    /// The node it goes with.
    host: Place,
    /// The dialog it is over, which it goes with too.
    dialog: Option<Place>,
    opener: Opener,
    /// The system has it.
    shown: bool,
}

#[derive(Default)]
pub(crate) struct PickerChanges {
    pub(crate) closed: Vec<PickerId>,
    /// With the dialog each is over.
    pub(crate) opened: Vec<(PickerId, Option<usize>, Rc<PickerSpec>)>,
}

impl Tree {
    /// Opens what a handler of node `origin` asked for, to go with node `host`.
    pub(crate) fn show_picker(
        &mut self,
        origin: Option<Place>,
        host: usize,
        spec: Rc<PickerSpec>,
        mut token: Token,
    ) {
        if self.picker_named(&token).is_some() {
            request_activate(token);
            return;
        }
        if let Some(dialog) = self.dialog_named(&token) {
            self.close_dialog(dialog);
        } else if token.get() {
            request_close(std::mem::take(&mut token));
            spec.handle.name(&token);
        }
        if !self.is_live(host) {
            return;
        }
        let origin = origin.and_then(|origin| self.at(origin)).unwrap_or(host);
        self.open_picker(origin, host, spec, token, Opener::Handler);
    }

    fn open_picker(
        &mut self,
        origin: usize,
        host: usize,
        spec: Rc<PickerSpec>,
        token: Token,
        opener: Opener,
    ) {
        token.set(true);
        let id = PickerId(NEXT.get());
        NEXT.set(id.0 + 1);
        self.pickers.push(OpenPicker {
            id,
            spec,
            token,
            origin: self.place(origin),
            host: self.place(host),
            dialog: None,
            opener,
            shown: false,
        });
    }

    pub(crate) fn picker_named(&self, token: &Token) -> Option<PickerId> {
        let mut pickers = self.pickers.iter();
        let named = pickers.find(|picker| Rc::ptr_eq(&picker.token, token));
        named.map(|picker| picker.id)
    }

    /// Has the picker at `place` among what the states of node `host` open be there as `spec`
    /// says. Without that, or with `spec` for something else, there is none.
    pub(crate) fn reconcile_picker(
        &mut self,
        host: usize,
        place: usize,
        spec: Option<Rc<PickerSpec>>,
        closed: &Rc<dyn Fn()>,
    ) {
        let at = self.place(host);
        let is_it = |picker: &OpenPicker| picker.host == at && picker.opener.is_at(place);
        let Some(spec) = spec else {
            self.close_pickers(is_it);
            return;
        };
        let opener = Opener::State(place, Rc::clone(closed));
        if let Some(open) = self.pickers.iter_mut().find(|picker| is_it(picker)) {
            if !open.spec.handle.is(&spec.handle) {
                spec.handle.name(&open.token);
            }
            open.spec = spec;
            open.opener = opener;
            return;
        }
        let token = Token::default();
        spec.handle.close();
        spec.handle.name(&token);
        self.open_picker(host, host, spec, token, opener);
    }

    /// Closes those of the states of node `host` from the one at `count` on.
    pub(crate) fn close_pickers_past(&mut self, host: usize, count: usize) {
        let at = self.place(host);
        self.close_pickers(|picker| picker.host == at && picker.opener.is_past(count));
    }

    fn close_pickers(&mut self, closes: impl Fn(&OpenPicker) -> bool) {
        for picker in self.pickers.extract_if(.., |picker| closes(picker)) {
            self.closed_pickers
                .extend(picker.shown.then_some(picker.id));
        }
    }

    /// Takes what the user did with picker `id`: `chosen`, or nothing. Returns false when a
    /// handler asked to close the window.
    pub(crate) fn end_picker(&mut self, id: PickerId, chosen: Option<Vec<FileHandle>>) -> bool {
        let Some(at) = self.pickers.iter().position(|picker| picker.id == id) else {
            return true;
        };
        let picker = self.pickers.remove(at);
        if let Opener::State(_, closed) = &picker.opener {
            closed();
        }
        let origin = self.at(picker.origin).or_else(|| self.at(picker.host));
        let spec = picker.spec;
        self.tell(origin, |cx| match (chosen, &spec.on_cancel) {
            (Some(files), _) if !files.is_empty() => (spec.on_choose)(files, cx),
            (_, Some(on_cancel)) => on_cancel(cx),
            _ => {}
        })
    }

    /// Closes picker `id` as the user would. Returns false when a handler asked to close the
    /// window.
    pub(crate) fn cancel_picker(&mut self, id: PickerId) -> bool {
        let mut pickers = self.pickers.iter();
        if pickers.any(|picker| picker.id == id && picker.shown) {
            self.closed_pickers.push(id);
        }
        self.end_picker(id, None)
    }

    /// Ends pickers whose host or dialog is gone, and tells what changed since the last call.
    /// `is_there` tells whether the system has a dialog, for a picker to be over it.
    pub(crate) fn picker_changes(&mut self, is_there: impl Fn(usize) -> bool) -> PickerChanges {
        if self.pickers.is_empty() && self.closed_pickers.is_empty() {
            return PickerChanges::default();
        }
        let mut pickers = std::mem::take(&mut self.pickers);
        let mut opened = Vec::new();
        pickers.retain_mut(|picker| {
            let stays = self.at(picker.host).is_some()
                && picker.dialog.is_none_or(|dialog| self.at(dialog).is_some());
            if !stays {
                self.closed_pickers
                    .extend(picker.shown.then_some(picker.id));
                return false;
            }
            if !picker.shown {
                let origin = self.at(picker.origin).or_else(|| self.at(picker.host));
                let dialog = origin.and_then(|origin| self.dialog_around(origin));
                if dialog.is_none_or(&is_there) {
                    picker.dialog = dialog.map(|dialog| self.place(dialog));
                    picker.shown = true;
                    opened.push((picker.id, dialog, Rc::clone(&picker.spec)));
                }
            }
            true
        });
        self.pickers = pickers;
        PickerChanges {
            closed: std::mem::take(&mut self.closed_pickers),
            opened,
        }
    }

    pub(crate) fn shown_pickers(&self) -> impl Iterator<Item = PickerId> {
        let shown = self.pickers.iter().filter(|picker| picker.shown);
        shown.map(|picker| picker.id)
    }

    /// Whether a picker keeps input from `dialog`, or without one from the window itself.
    #[cfg(feature = "automation")]
    pub(crate) fn waits_for_picker(&self, dialog: Option<usize>) -> bool {
        let over = |picker: &OpenPicker| picker.dialog.and_then(|dialog| self.at(dialog));
        let modal = |picker: &&OpenPicker| picker.shown && picker.spec.options.modal;
        let mut modals = self.pickers.iter().filter(modal);
        modals.any(|picker| over(picker) == dialog)
    }
}
