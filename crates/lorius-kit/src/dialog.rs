/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

use std::rc::Rc;

use lorius_ui::{
    Align, Built, Common, Element, ElementExt, EventCx, Insets, PaintExt, TextStyle, ViewCx,
    Widget, appear, column, disappear, row, spacer, style, text,
};

use crate::theme::{face, theme};

const PADDING: f32 = 16.0;

pub struct Dialog {
    common: Common,
    title: String,
    content: Element,
    closable: bool,
    on_dismiss: Option<Handler>,
}

type Handler = Rc<dyn Fn(&mut EventCx)>;

/// `content` under a heading that says `title`, in a [`dialog`](lorius_ui::dialog()): for
/// [`show_dialog`](EventCx::show_dialog), or placed by a view for as long as it is to show. At
/// the end of the content, [`actions`] go. It is as wide as what is in it up to 440 points,
/// unless `width` or `max_width` is set.
pub fn dialog(title: impl Into<String>, content: Element) -> Box<Dialog> {
    Box::new(Dialog {
        common: Common::default(),
        title: title.into(),
        content,
        closable: false,
        on_dismiss: None,
    })
}

impl Dialog {
    /// Shows the system's close button at the top, which does what Escape does.
    pub fn closable(mut self: Box<Self>) -> Box<Self> {
        self.closable = true;
        self
    }

    /// Runs on Escape, in place of closing a dialog that a handler showed.
    pub fn on_dismiss(mut self: Box<Self>, handler: impl Fn(&mut EventCx) + 'static) -> Box<Self> {
        self.on_dismiss = Some(Rc::new(handler));
        self
    }
}

impl Widget for Dialog {
    fn common_mut(&mut self) -> &mut Common {
        &mut self.common
    }

    fn build(self: Box<Self>, cx: &mut ViewCx) -> Built {
        let theme = theme(cx);
        let styles = &theme.dialog;
        let heading = style().text_style(TextStyle {
            size: theme.text.size * 1.1,
            line_height: (theme.text.line_height * 1.1).round(),
            weight: 650,
            ..theme.text
        });
        let whole = style()
            .padding(PADDING)
            .gap(theme.gap + 2.0)
            .text_style(theme.text)
            .foreground(theme.colors.ink)
            .selection(theme.colors.selection())
            .background(face(theme.colors.float, [0.012, 0.0, 0.0]))
            .animate(appear(theme.motion.dialog, |f| f.opacity(0.0).scale(0.96)))
            .animate(disappear(theme.motion.dialog, |f| f.opacity(0.0)));
        let inside = column([
            text(self.title.clone())
                .style(heading)
                .style(styles.title.clone()),
            self.content,
        ])
        .style(whole)
        .style(styles.whole.clone())
        .safe_area();
        let mut dialog = lorius_ui::dialog(self.title, inside)
            .scrim(theme.colors.scrim)
            .max_width(440.0);
        if self.closable {
            dialog = dialog.closable();
        }
        if let Some(handler) = self.on_dismiss {
            dialog = dialog.on_dismiss(move |cx| handler(cx));
        }
        dialog.into()
    }
}

pub struct Actions {
    common: Common,
    leading: Vec<Element>,
    buttons: Vec<Element>,
}

/// The buttons at the end of a [`dialog`], from the left to the right as given, against the
/// right side. Enter presses the [`primary`](crate::Button::primary) one.
pub fn actions<const N: usize>(buttons: [Element; N]) -> Box<Actions> {
    Box::new(Actions {
        common: Common::default(),
        leading: Vec::new(),
        buttons: buttons.into(),
    })
}

impl Actions {
    /// Adds a button at the left side, away from the others.
    pub fn leading(mut self: Box<Self>, button: Element) -> Box<Self> {
        self.leading.push(button);
        self
    }
}

impl Widget for Actions {
    fn common_mut(&mut self) -> &mut Common {
        &mut self.common
    }

    fn build(self: Box<Self>, cx: &mut ViewCx) -> Built {
        let theme = theme(cx);
        let button = |button: Element| -> Element { row([button.grow(1.0)]).min_width(76.0) };
        let gap: Element = spacer();
        let buttons = self
            .leading
            .into_iter()
            .map(button)
            .chain([gap])
            .chain(self.buttons.into_iter().map(button));
        // With the gap above it, as far from the rest as from the edges.
        let above = Insets {
            top: (PADDING - theme.gap).max(0.0),
            ..Insets::ZERO
        };
        row([])
            .children(buttons)
            .gap(theme.gap + 2.0)
            .align(Align::Center)
            .padding_insets(above)
            .style(theme.dialog.actions)
            .into()
    }
}
