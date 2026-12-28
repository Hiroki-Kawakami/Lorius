/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

use std::rc::Rc;

use lorius_gfx::{Rect, Size};
use lorius_ui::lorius_strings as strings;
use lorius_ui::{
    Align, Arrange, BarMenus, Built, Children, Common, Element, ElementExt, Insets, IntoText,
    Justify, Look, Paint, PaintExt, SharedText, TextStyle, ViewCx, Widget, arranged, icon, row,
    system_menu_bar, text, window_menu_bar,
};

use crate::menu::menu;
use crate::menu_bar;
use crate::theme::{Theme, theme};
use crate::tooltip::TooltipExt;

/// The most room before the first element, also where the bar is high.
const MARGIN_MAX: f32 = 19.0;
const MARGIN_END: f32 = 12.0;
const GAP: f32 = 8.0;

#[derive(Clone)]
pub struct TitleBar {
    common: Common,
    look: Look,
    title: SharedText,
    menus: Option<BarMenus>,
    leading: Vec<Element>,
    trailing: Vec<Element>,
}

/// The title bar of a window opened with
/// [`hidden_title_bar`](lorius_ui::NewWindow::hidden_title_bar), at the top of its view.
/// It is as high as said there, and dragging it moves the window. It has no background of its
/// own, but needs one in full screen; see [`lorius_ui::title_bar`].
pub fn title_bar(title: impl IntoText) -> Rc<TitleBar> {
    Rc::new(TitleBar {
        common: Common::default(),
        look: Look::default(),
        title: title.into_text(),
        menus: None,
        leading: Vec::new(),
        trailing: Vec::new(),
    })
}

impl TitleBar {
    /// Gives the window a menu bar, as [`menu_bar`](crate::menu_bar()) does. Where the system
    /// has no place for it, a button at the start shows the menus in place of all else in the
    /// title bar for as long as they are used.
    pub fn menu(mut self: Rc<Self>, menus: impl Into<BarMenus>) -> Rc<Self> {
        Rc::make_mut(&mut self).menus = Some(menus.into());
        self
    }

    /// Puts `elements` before the title.
    pub fn leading<const N: usize>(mut self: Rc<Self>, elements: [Element; N]) -> Rc<Self> {
        Rc::make_mut(&mut self).leading.extend(elements);
        self
    }

    /// Puts `elements` at the end.
    pub fn trailing<const N: usize>(mut self: Rc<Self>, elements: [Element; N]) -> Rc<Self> {
        Rc::make_mut(&mut self).trailing.extend(elements);
        self
    }
}

impl Paint for TitleBar {
    fn look_mut(&mut self) -> &mut Look {
        &mut self.look
    }
}

impl Widget for TitleBar {
    fn common(&self) -> &Common {
        &self.common
    }

    fn common_mut(&mut self) -> &mut Common {
        &mut self.common
    }

    fn build(&self, cx: &mut ViewCx) -> Built {
        let Self {
            look,
            title,
            menus,
            leading,
            trailing,
            ..
        } = self.clone();
        let theme = theme(cx);
        let window = cx.window();
        let system = cx.read(&window.has_system_menu_bar);
        let controls = cx.read(&window.controls);

        let title = text(title)
            .max_lines(1)
            .trim()
            .text_style(TextStyle {
                weight: 650,
                ..theme.text
            })
            .style(theme.title_bar.title.clone())
            .grow(1.0)
            .basis(0.0);
        let title_is_first = leading.is_empty();
        let ends_with_title = trailing.is_empty();
        let mut shown = leading;
        shown.push(title);
        shown.extend(trailing);

        let mut bar = lorius_ui::title_bar([]).gap(GAP);
        let (system_menus, menus) = match menus {
            Some(menus) if system => (Some(menus), None),
            menus => (None, menus),
        };
        if let Some(menus) = menus {
            let window_bar = folded(menus, shown, &theme);
            bar = bar.children([if controls.leading > 0.0 {
                window_bar.grow(1.0).basis(0.0)
            } else {
                let height = menu_bar::item_look(&theme).layout.height;
                inset(window_bar, height).grow(1.0).basis(0.0)
            }]);
        } else {
            if controls.leading == 0.0 {
                let first = inset(shown.remove(0), None);
                let first = if title_is_first {
                    first.grow(1.0).basis(0.0)
                } else {
                    first
                };
                shown.insert(0, first);
            }
            bar = bar.children(shown);
        }
        let beside_controls = !ends_with_title && controls.trailing > 0.0;
        let end = if beside_controls {
            controls.trailing + GAP
        } else {
            MARGIN_END
        };
        bar.children(system_menus.map(system_menu_bar))
            .padding_insets(Insets {
                right: end,
                ..Insets::ZERO
            })
            .style(theme.title_bar.whole.clone())
            .look(look)
            .into()
    }
}

fn folded(menus: BarMenus, shown: Vec<Element>, theme: &Rc<Theme>) -> Element {
    let button = row([icon(theme.icons.menu)])
        .style(menu_bar::item_look(theme))
        .justify(Justify::Center)
        .padding(0.0)
        .aspect_ratio(1.0)
        .label(strings::menu())
        .tooltip(strings::menu());
    let rest = row([])
        .children(shown)
        .gap(GAP)
        .align(Align::Center)
        .padding_insets(Insets {
            left: GAP,
            ..Insets::ZERO
        })
        .grow(1.0)
        .basis(0.0);
    let of = Rc::clone(theme);
    window_menu_bar(menus, move |item| menu_bar::title(item, &of), menu)
        .align(Align::Center)
        .style(theme.menu_bar.whole.clone())
        .folded(button, rest)
}

/// `element` with as much room before it as an element of `height`, or else itself, has above.
fn inset(element: Element, height: Option<f32>) -> Element {
    arranged(Inset { height }, [element]).align_self(Align::Stretch)
}

struct Inset {
    height: Option<f32>,
}

impl Inset {
    fn margin(&self, room: f32, child: f32) -> f32 {
        ((room - self.height.unwrap_or(child)) / 2.0).clamp(0.0, MARGIN_MAX)
    }
}

impl Arrange for Inset {
    fn measure(&self, width: Option<f32>, height: Option<f32>, children: &mut Children) -> Size {
        let child = children.measure(0, width, height);
        let margin = height.map_or(0.0, |height| self.margin(height, child.height));
        Size {
            width: child.width + margin,
            height: child.height,
        }
    }

    fn place(&self, size: Size, children: &mut Children) {
        let height = children
            .measure(0, Some(size.width), Some(size.height))
            .height;
        let margin = self.margin(size.height, height);
        let width = (size.width - margin).max(0.0);
        let y = (size.height - height) / 2.0;
        children.place(0, Rect::new(margin, y, width, height));
    }
}
