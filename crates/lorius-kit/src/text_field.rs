/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

use std::rc::Rc;

use lorius_ui::lorius_strings as strings;
use lorius_ui::{
    Align, Built, Common, Condition, Element, ElementExt, EventCx, Flyout, Interact, Interaction,
    IntoText, Look, MenuItem, OpenExt, Paint, PaintExt, SharedText, Style, TextContent, TextInput,
    TextSpan, ViewCx, Widget, action, item, row, separator, style, text_input,
};

use crate::made::{Part, made};
use crate::menu::menu;
use crate::theme::{Theme, control, fainter, rim, theme};

#[derive(Clone)]
pub struct TextField {
    input: Rc<TextInput>,
    placeholder: Option<SharedText>,
    look: Look,
    leading: Option<Element>,
    trailing: Option<Element>,
    invalid: bool,
}

/// A line of text to edit, showing `value`, which the view keeps up to date from
/// [`on_change`](TextField::on_change). It is as wide as its text unless something else says.
/// Its [`context_menu`](OpenExt::context_menu) is one for editing unless another is set.
pub fn text_field(value: impl Into<String>) -> Rc<TextField> {
    Rc::new(TextField {
        input: text_input(value).context_menu(edit_menu),
        placeholder: None,
        look: Look::default(),
        leading: None,
        trailing: None,
        invalid: false,
    })
}

impl TextField {
    /// Shown while the field is empty.
    pub fn placeholder(mut self: Rc<Self>, text: impl IntoText) -> Rc<Self> {
        Rc::make_mut(&mut self).placeholder = Some(text.into_text());
        self
    }

    /// Runs with the whole text after each edit by the user, but not while an input method
    /// composes.
    pub fn on_change(self: Rc<Self>, handler: impl Fn(&str, &mut EventCx) + 'static) -> Rc<Self> {
        self.change(|input| input.on_change(handler))
    }

    /// Runs on Enter. Without it, Enter goes to what is around the field.
    pub fn on_submit(self: Rc<Self>, handler: impl Fn(&mut EventCx) + 'static) -> Rc<Self> {
        self.change(|input| input.on_submit(handler))
    }

    /// Runs on Escape. Without it, Escape goes to what is around the field.
    pub fn on_cancel(self: Rc<Self>, handler: impl Fn(&mut EventCx) + 'static) -> Rc<Self> {
        self.change(|input| input.on_cancel(handler))
    }

    /// Shows `element` before the text, such as an icon.
    pub fn leading(mut self: Rc<Self>, element: Element) -> Rc<Self> {
        Rc::make_mut(&mut self).leading = Some(element);
        self
    }

    /// Shows `element` at the end of the field, such as a unit.
    pub fn trailing(mut self: Rc<Self>, element: Element) -> Rc<Self> {
        Rc::make_mut(&mut self).trailing = Some(element);
        self
    }

    /// Whether the field shows that its text will not do.
    pub fn invalid(mut self: Rc<Self>, invalid: bool) -> Rc<Self> {
        Rc::make_mut(&mut self).invalid = invalid;
        self
    }

    fn change(mut self: Rc<Self>, change: impl FnOnce(Rc<TextInput>) -> Rc<TextInput>) -> Rc<Self> {
        let this = Rc::make_mut(&mut self);
        // Changing one that is still held here would copy its text.
        let taken = std::mem::replace(&mut this.input, text_input(""));
        this.input = change(taken);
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
        Rc::make_mut(&mut self.input).interaction_mut()
    }
}

impl Widget for TextField {
    fn common(&self) -> &Common {
        self.input.common()
    }

    fn common_mut(&mut self) -> &mut Common {
        Rc::make_mut(&mut self.input).common_mut()
    }

    fn build(&self, cx: &mut ViewCx) -> Built {
        let theme = theme(cx);
        let faint = |element: Element| {
            row([element])
                .align(Align::Center)
                .foreground(theme.colors.ink_faint)
        };
        let mut input = Rc::clone(&self.input);
        if let Some(text) = &self.placeholder {
            let on = Rc::make_mut(&mut input).interaction_mut();
            let text = placeholder(text, on);
            input = input.placeholder(text);
        }
        if let Some(element) = &self.leading {
            input = input.leading(faint(Rc::clone(element)));
        }
        if let Some(element) = &self.trailing {
            input = input.trailing(faint(Rc::clone(element)));
        }
        let invalid = self.invalid;
        let look = made(&theme, Part::Field { invalid }, |theme| {
            field(theme, invalid)
        });
        input.style(look).look(self.look.clone()).into()
    }
}

/// A text whose parts have no colors of their own.
struct Colorless {
    text: SharedText,
    spans: Vec<TextSpan>,
}

impl TextContent for Colorless {
    fn as_str(&self) -> &str {
        self.text.as_str()
    }

    fn spans(&self) -> &[TextSpan] {
        &self.spans
    }
}

/// `text` as the placeholder of a field with `interaction` shows it.
pub(crate) fn placeholder(text: &SharedText, interaction: &Interaction) -> SharedText {
    if !interaction.condition().contains(Condition::DISABLED) || text.spans().is_empty() {
        return text.clone();
    }
    let mut spans = text.spans().to_vec();
    for span in &mut spans {
        (span.style.foreground, span.style.background) = (None, None);
    }
    let text = text.clone();
    Colorless { text, spans }.into_text()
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

pub(crate) fn field(theme: &Theme, is_invalid: bool) -> Style {
    let look = plain(theme)
        .style(theme.control.clone())
        .style(theme.field.clone());
    if is_invalid {
        look.style(invalid(theme))
    } else {
        look
    }
}

fn plain(theme: &Theme) -> Style {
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

fn invalid(theme: &Theme) -> Style {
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
