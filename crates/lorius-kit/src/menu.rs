/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

use std::rc::Rc;

use lorius_gfx::Color;
use lorius_ui::{
    Align, Built, Common, Condition, Direction, Element, ElementExt, Flex, Focusable, Insets,
    InteractExt, Look, MenuItem, OpenExt, Paint, PaintExt, PressExt, Scroll, Style, ViewCx, Widget,
    column, icon, row, scroll, text,
};

use crate::divider::divider;
use crate::float::surface;
use crate::made::{Part, made};
use crate::theme::{Theme, closing, face, soft, theme};

#[derive(Clone)]
pub struct Menu {
    common: Common,
    look: Look,
    items: Vec<MenuItem>,
}

/// A menu of `items`, for [`context_menu`](lorius_ui::OpenExt::context_menu),
/// [`drop_down`](lorius_ui::OpenExt::drop_down) or a [`popover`](lorius_ui::popover()).
pub fn menu(items: impl IntoIterator<Item = MenuItem>) -> Rc<Menu> {
    Rc::new(Menu {
        common: Common::default(),
        look: Look::default(),
        items: items.into_iter().collect(),
    })
}

impl Paint for Menu {
    fn look_mut(&mut self) -> &mut Look {
        &mut self.look
    }
}

impl Widget for Menu {
    fn common(&self) -> &Common {
        &self.common
    }

    fn common_mut(&mut self) -> &mut Common {
        &mut self.common
    }

    fn build(&self, cx: &mut ViewCx) -> Built {
        let theme = theme(cx);
        let checks = self.items.iter().any(|item| item.checked.is_some());
        let lines = self.items.iter().cloned().map(|item| -> Element {
            let mut shown: Vec<Element> = Vec::new();
            if checks {
                shown.push(check(item.checked == Some(true), &theme));
            }
            if item.separator {
                shown.push(column([divider()]).grow(1.0));
                let look = made(&theme, Part::MenuSeparator, |theme| {
                    line_look(theme)
                        .height(9.0)
                        .background(Color::TRANSPARENT)
                        .style(theme.menu.separator.clone())
                });
                return row([]).children(shown).style(look);
            }
            shown.extend(item.icon.map(|shown| -> Element { icon(shown) }));
            let name = text(item.text.clone()).access_key(item.access_key);
            let name = name.without_colors(item.disabled);
            shown.push(name.max_lines(1).grow(1.0));
            if let Some(shortcut) = cx.shortcut(&item) {
                let room = Insets {
                    left: 16.0,
                    ..Insets::ZERO
                };
                shown.push(faint(text(shortcut.to_string()), &theme).padding_insets(room));
            }
            if !item.submenu.is_empty() {
                shown.push(faint(icon(theme.icons.submenu), &theme));
            }
            let mut line = line(shown, &theme)
                .role("menu-item")
                .label(item.text.as_str())
                .access_key(item.access_key)
                .disabled(item.disabled);
            if item.danger {
                line = line.foreground(theme.colors.danger);
            }
            if let Some(checked) = item.checked {
                line = line.value(if checked { "checked" } else { "unchecked" });
            }
            if item.submenu.is_empty() {
                line.on_press(move |cx| item.choose(cx))
                    .focusable(Focusable::TabAndHover)
            } else {
                let items = item.submenu;
                line.submenu(move |_| menu(items.clone()))
            }
        });
        list(lines, &theme)
            .role("menu")
            .look(self.look.clone())
            .into()
    }
}

/// The surface around the lines of a menu, which scrolls where they are more than it has room
/// for.
pub(crate) fn list(lines: impl IntoIterator<Item = Element>, theme: &Rc<Theme>) -> Rc<Scroll> {
    let look = made(theme, Part::Menu, |theme| {
        surface(theme)
            .style(theme.float.clone())
            .padding(4.0)
            .min_width(140.0)
            .scrollbar(theme.colors.ink_faint)
            .animate(closing(theme))
            .style(theme.menu.whole.clone())
    });
    scroll(Direction::Column, column([]).children(lines)).style(look)
}

pub(crate) fn line(shown: Vec<Element>, theme: &Rc<Theme>) -> Rc<Flex> {
    let look = made(theme, Part::MenuItem, line_look);
    row([]).children(shown).style(look)
}

fn line_look(theme: &Theme) -> Style {
    let highlight = face(theme.gloss.highlight, [0.0; 3]);
    soft(theme)
        .height(22.0)
        .padding_xy(7.0, 0.0)
        .gap(6.0)
        .align(Align::Center)
        .radius(4.0)
        .background(face(Color::TRANSPARENT, [0.0; 3]))
        .when(Condition::OPEN, |v| v.background(highlight))
        .when(Condition::FOCUSED, |v| v.background(highlight))
        .when(Condition::DISABLED, |v| {
            v.foreground(theme.colors.ink_faint)
        })
        .style(theme.menu.item.clone())
}

/// As wide without the mark as with it.
pub(crate) fn check(checked: bool, theme: &Theme) -> Element {
    let side = (theme.text.size * 1.2).round();
    if checked {
        icon(theme.icons.check).size(side, side)
    } else {
        row([]).width(side)
    }
}

fn faint(element: Element, theme: &Theme) -> Rc<Flex> {
    row([element])
        .align(Align::Center)
        .foreground(theme.colors.ink_faint)
}
