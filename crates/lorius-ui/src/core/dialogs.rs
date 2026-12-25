/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

//! Dialogs that handlers show. The tree keeps them, on the component the handler is of.

use std::rc::Rc;

use crate::core::component::{EventCx, ViewCx};
use crate::core::element::{Element, IntoElement, Kind};
use crate::core::popover::{Form, PopoverSpec};
use crate::core::tree::{NodeKind, Tree};

pub(crate) type MakeDialog = Rc<dyn Fn(&mut ViewCx) -> Element>;

pub(crate) struct OpenDialog {
    make: MakeDialog,
    pub(crate) popover: usize,
}

impl EventCx {
    /// Shows a [`dialog`](crate::dialog()) once the handler returns, until
    /// [`close_popover`](Self::close_popover) in a handler of it or Escape. `content` makes it,
    /// and again with each view while it shows. It goes with the component the handler is in, or
    /// for one in a menu, the component the menu was opened from. With an
    /// [`on_dismiss`](crate::Dialog::on_dismiss), Escape only runs that.
    pub fn show_dialog<E: IntoElement>(&mut self, content: impl Fn(&mut ViewCx) -> E + 'static) {
        self.dialogs
            .push(Rc::new(move |cx| content(cx).into_element()));
    }
}

impl Tree {
    /// The node of the component that keeps what a handler of node `from` shows.
    pub(crate) fn dialog_host(&self, from: Option<usize>) -> Option<usize> {
        let from = from.filter(|&from| self.is_live(from));
        let from = from.or(self.focus).or(self.root)?;
        let path = self.path_to(from);
        let dialog = path.iter().rposition(|&i| self.is_dialog(i));
        let mut inside = path[dialog.map_or(0, |at| at + 1)..].iter();
        // A menu is gone by the time the dialog shows.
        let menu = inside.find(|&&i| self.how(i).is_some());
        let opener = menu.and_then(|&menu| self.node(menu).parent);
        self.component_around(opener.unwrap_or(from))
    }

    pub(crate) fn show_dialogs(&mut self, host: usize, makes: Vec<MakeDialog>) {
        for make in makes {
            let back = self.focus;
            let Some(popover) = self.place_dialog(host, &make, None) else {
                continue;
            };
            self.node_mut(host)
                .dialogs
                .push(OpenDialog { make, popover });
            if let Some(back) = back {
                self.dialog_returns.insert(popover, back);
            }
            self.check_focus();
        }
    }

    fn place_dialog(
        &mut self,
        host: usize,
        make: &MakeDialog,
        old: Option<usize>,
    ) -> Option<usize> {
        let node = self.node(host);
        let (style, NodeKind::Component(id)) = (node.text_style, &node.kind) else {
            return None;
        };
        let id = *id;
        let element = make(&mut ViewCx { tree: self, id });
        let spec = self.expand(element, id);
        let is_dialog = matches!(
            spec.kind,
            Kind::Popover(PopoverSpec {
                form: Form::Dialog { .. },
                ..
            })
        );
        if !is_dialog {
            eprintln!("[lorius] show_dialog: what it was given is not a dialog");
            if let Some(old) = old {
                self.remove(old);
            }
            return None;
        }
        let popover = self.reconcile_spec(spec, old, style, Some(id));
        self.node_mut(popover).parent = Some(host);
        Some(popover)
    }

    /// Gives the dialogs of the component of node `host` the content its new view says.
    pub(crate) fn refresh_dialogs(&mut self, host: usize) {
        let dialogs = std::mem::take(&mut self.node_mut(host).dialogs);
        for OpenDialog { make, popover } in dialogs {
            let back = self.dialog_returns.get(&popover).copied();
            if let Some(popover) = self.place_dialog(host, &make, Some(popover)) {
                self.dialog_returns.extend(back.map(|back| (popover, back)));
                self.node_mut(host)
                    .dialogs
                    .push(OpenDialog { make, popover });
            }
        }
    }

    /// Whether a handler showed popover `index`.
    pub(crate) fn is_from_handler(&self, index: usize) -> bool {
        let host = self.node(index).parent.map(|host| self.node(host));
        host.is_some_and(|host| host.dialogs.iter().any(|d| d.popover == index))
    }

    /// Takes away dialog `index`, which a handler showed, and gives the focus back.
    pub(crate) fn close_dialog(&mut self, index: usize) {
        let back = self.dialog_returns.remove(&index);
        if let Some(host) = self.node(index).parent {
            self.node_mut(host).dialogs.retain(|d| d.popover != index);
        }
        self.remove(index);
        if self.focus.is_none() {
            let back = back.filter(|&back| self.takes_focus(back));
            self.set_focus(back.or_else(|| self.modal()), self.keyboard_last);
        }
    }

    /// Of what is in dialog `index`, the first that Enter presses.
    pub(crate) fn confirming(&self, index: usize) -> Option<usize> {
        let node = self.node(index);
        if node.on.confirms && !node.is_disabled() {
            return Some(index);
        }
        let mut inside = node.children.iter().filter(|&&i| !self.is_popover(i));
        inside.find_map(|&child| self.confirming(child))
    }
}
