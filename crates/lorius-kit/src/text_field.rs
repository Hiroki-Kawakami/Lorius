/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

use lorius_ui::lorius_strings as strings;
use lorius_ui::{
    Align, Built, Common, Condition, Element, ElementExt, EventCx, Flyout, Interact, Interaction,
    Look, MenuItem, OpenExt, Paint, PaintExt, Style, TextInput, ViewCx, Widget, action, item, row,
    separator, style, text_input,
};

use crate::menu::menu;
use crate::theme::{Theme, control, fainter, rim, theme};

pub struct TextField {
    input: Box<TextInput>,
    look: Look,
    leading: Option<Element>,
    trailing: Option<Element>,
    invalid: bool,
}

/// A line of text to edit, showing `value`, which the view keeps up to date from
/// [`on_change`](TextField::on_change). It is as wide as its text unless something else says.
/// Its [`context_menu`](OpenExt::context_menu) is one for editing unless another is set.
pub fn text_field(value: impl Into<String>) -> Box<TextField> {
    Box::new(TextField {
        input: text_input(value).context_menu(edit_menu),
        look: Look::default(),
        leading: None,
        trailing: None,
        invalid: false,
    })
}

impl TextField {
    /// Shown while the field is empty.
    pub fn placeholder(mut self: Box<Self>, text: impl Into<String>) -> Box<Self> {
        self.input = self.input.placeholder(text);
        self
    }

    /// Runs with the whole text after each edit by the user, but not while an input method
    /// composes.
    pub fn on_change(
        mut self: Box<Self>,
        handler: impl Fn(&str, &mut EventCx) + 'static,
    ) -> Box<Self> {
        self.input = self.input.on_change(handler);
        self
    }

    /// Runs on Enter. Without it, Enter goes to what is around the field.
    pub fn on_submit(mut self: Box<Self>, handler: impl Fn(&mut EventCx) + 'static) -> Box<Self> {
        self.input = self.input.on_submit(handler);
        self
    }

    /// Runs on Escape. Without it, Escape goes to what is around the field.
    pub fn on_cancel(mut self: Box<Self>, handler: impl Fn(&mut EventCx) + 'static) -> Box<Self> {
        self.input = self.input.on_cancel(handler);
        self
    }

    /// Shows `element` before the text, such as an icon.
    pub fn leading(mut self: Box<Self>, element: Element) -> Box<Self> {
        self.leading = Some(element);
        self
    }

    /// Shows `element` at the end of the field, such as a unit.
    pub fn trailing(mut self: Box<Self>, element: Element) -> Box<Self> {
        self.trailing = Some(element);
        self
    }

    /// Whether the field shows that its text will not do.
    pub fn invalid(mut self: Box<Self>, invalid: bool) -> Box<Self> {
        self.invalid = invalid;
        self
    }
}

impl Paint for TextField {
    fn look_mut(&mut self) -> &mut Look {
        &mut self.look
    }
}

impl Interact for TextField {
    fn interaction_mut(&mut self) -> &mut Interaction {
        self.input.interaction_mut()
    }
}

impl Widget for TextField {
    fn common_mut(&mut self) -> &mut Common {
        self.input.common_mut()
    }

    fn build(self: Box<Self>, cx: &mut ViewCx) -> Built {
        let theme = theme(cx);
        let faint = |element: Element| {
            row([element])
                .align(Align::Center)
                .foreground(theme.colors.ink_faint)
        };
        let mut input = self.input;
        if let Some(element) = self.leading {
            input = input.leading(faint(element));
        }
        if let Some(element) = self.trailing {
            input = input.trailing(faint(element));
        }
        let mut look = field(&theme)
            .style(theme.control.clone())
            .style(theme.field.clone());
        if self.invalid {
            look = look.style(invalid(&theme));
        }
        input.style(look).look(self.look).into()
    }
}

pub(crate) fn edit_menu(cx: &mut ViewCx) -> Flyout {
    let items = vec![
        item(strings::cut())
            .disabled(!cx.can(action::Cut))
            .sends(action::Cut),
        copy(cx),
        item(strings::paste())
            .disabled(!cx.can(action::Paste))
            .sends(action::Paste),
        separator(),
        select_all(cx),
    ];
    theme(cx).menus.make(items, menu)
}

/// The menu for text that is [`selectable`](lorius_ui::InteractExt::selectable), to give to its
/// [`context_menu`](OpenExt::context_menu).
pub fn copy_menu(cx: &mut ViewCx) -> Flyout {
    let items = vec![copy(cx), separator(), select_all(cx)];
    theme(cx).menus.make(items, menu)
}

fn copy(cx: &ViewCx) -> MenuItem {
    item(strings::copy())
        .disabled(!cx.can(action::Copy))
        .sends(action::Copy)
}

fn select_all(cx: &ViewCx) -> MenuItem {
    item(strings::select_all())
        .disabled(!cx.can(action::SelectAll))
        .sends(action::SelectAll)
}

pub(crate) fn field(theme: &Theme) -> Style {
    let (colors, gloss) = (&theme.colors, theme.gloss);
    control()
        .padding_xy(8.0, 0.0)
        .gap(5.0)
        .text_style(theme.text)
        .foreground(colors.ink)
        .placeholder_color(colors.ink_faint)
        .selection(colors.selection())
        .background(colors.well)
        .border(gloss.rim, rim(gloss.flat, gloss.flat))
        // Its menu has the focus while it is open.
        .when(Condition::OPEN, |v| {
            v.border(gloss.focus_rim, rim(colors.accent, colors.accent))
        })
        .when(Condition::FOCUSED, |v| {
            v.border(gloss.focus_rim, rim(colors.accent, colors.accent))
        })
        .when(Condition::DISABLED, |v| {
            let line = fainter(gloss.flat, 0.5);
            v.foreground(colors.ink_faint)
                .border(gloss.rim, rim(line, line))
        })
}

pub(crate) fn invalid(theme: &Theme) -> Style {
    let (line, gloss) = (theme.colors.danger, theme.gloss);
    style()
        .border(gloss.rim, rim(line, line))
        .when(Condition::OPEN, |v| {
            v.border(gloss.focus_rim, rim(line, line))
        })
        .when(Condition::FOCUSED, |v| {
            v.border(gloss.focus_rim, rim(line, line))
        })
}
