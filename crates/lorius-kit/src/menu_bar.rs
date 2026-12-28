/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

use std::rc::Rc;

use lorius_gfx::Color;
use lorius_ui::{
    Align, BarMenus, Built, Common, Condition, ElementExt, Flex, Look, MenuItem, Paint, PaintExt,
    Style, ViewCx, Widget, row, system_menu_bar, text, window_menu_bar,
};

use crate::made::{Part, made};
use crate::menu::menu;
use crate::theme::{Theme, face, soft, theme};

#[derive(Clone)]
pub struct MenuBar {
    common: Common,
    look: Look,
    menus: BarMenus,
}

/// The menu bar of the window: [`standard_menus`](lorius_ui::standard_menus), or an array of
/// [`item`](lorius_ui::item())s with a submenu each.
///
/// Where the system has a place outside of windows for menu bars, it shows the menus there, and
/// the element takes no room.
pub fn menu_bar(menus: impl Into<BarMenus>) -> Rc<MenuBar> {
    Rc::new(MenuBar {
        common: Common::default(),
        look: Look::default(),
        menus: menus.into(),
    })
}

impl Paint for MenuBar {
    fn look_mut(&mut self) -> &mut Look {
        &mut self.look
    }
}

impl Widget for MenuBar {
    fn common(&self) -> &Common {
        &self.common
    }

    fn common_mut(&mut self) -> &mut Common {
        &mut self.common
    }

    fn build(&self, cx: &mut ViewCx) -> Built {
        let system = cx.window().has_system_menu_bar;
        if cx.read(&system) {
            return system_menu_bar(self.menus.clone()).into();
        }
        let theme = theme(cx);
        let whole = theme.menu_bar.whole.clone();
        window_menu_bar(self.menus.clone(), move |item| title(item, &theme), menu)
            .align(Align::Center)
            .style(whole)
            .look(self.look.clone())
            .into()
    }
}

pub(crate) fn title(item: &MenuItem, theme: &Rc<Theme>) -> Rc<Flex> {
    row([text(item.text.clone())
        .max_lines(1)
        .without_colors(item.disabled)
        .access_key(item.access_key)])
    .style(item_look(theme))
}

pub(crate) fn item_look(theme: &Rc<Theme>) -> Style {
    made(theme, Part::MenuTitle, title_look)
}

fn title_look(theme: &Theme) -> Style {
    let highlight = face(theme.gloss.highlight, [0.0; 3]);
    soft(theme)
        .height(22.0)
        .padding_xy(8.0, 0.0)
        .align(Align::Center)
        .radius(4.0)
        .background(face(Color::TRANSPARENT, [0.0; 3]))
        .when(Condition::HOVERED, |v| v.background(highlight))
        .when(Condition::OPEN, |v| v.background(highlight))
        .when(Condition::FOCUSED, |v| v.background(highlight))
        .when(Condition::DISABLED, |v| {
            v.foreground(theme.colors.ink_faint)
        })
        .style(theme.menu_bar.item.clone())
}
