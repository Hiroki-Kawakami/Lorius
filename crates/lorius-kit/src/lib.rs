/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

//! Buttons, fields, choices and more that look alike, light and dark, as a [`Theme`] says.

mod badge;
mod button;
mod button_group;
mod checkbox;
mod choice;
mod dialog;
mod divider;
mod float;
#[path = "generated/icons.rs"]
pub mod icons;
mod list_row;
mod made;
mod menu;
mod menu_bar;
mod meter;
mod radio;
mod segmented;
mod select;
mod slider;
mod split;
mod switch;
mod table;
mod tabs;
mod text_area;
mod text_field;
mod theme;
mod title_bar;
mod tooltip;

use lorius_ui::App;

pub use badge::{Badge, badge};
pub use button::{Button, button};
pub use button_group::{ButtonGroup, GroupItem, button_group};
pub use checkbox::{Checkbox, checkbox};
pub use choice::{Choice, choice};
pub use dialog::{Actions, Heading, actions, alert, dialog, heading};
pub use divider::{Divider, divider};
pub use float::{Float, float};
pub use list_row::{ListRow, list_row};
pub use menu::{Menu, menu};
pub use menu_bar::{MenuBar, menu_bar};
pub use meter::{Meter, meter};
pub use radio::{RadioGroup, radio_group};
pub use segmented::{Segmented, segmented};
pub use select::{Select, select};
pub use slider::{Slider, slider};
pub use split::{Split, split};
pub use switch::{Switch, switch};
pub use table::{Table, table};
pub use tabs::{Tab, Tabs, tab, tabs};
pub use text_area::{TextArea, text_area};
pub use text_field::{TextField, copy_menu, text_field};
pub use theme::{
    ButtonGroupStyles, CheckboxStyles, Colors, DialogStyles, Gloss, Icons, MenuBarStyles,
    MenuStyles, MeterStyles, Motions, RadioStyles, SegmentedStyles, SliderStyles, SwitchStyles,
    TabStyles, TableStyles, TabsStyles, Theme, TitleBarStyles, theme,
};
pub use title_bar::{TitleBar, title_bar};
pub use tooltip::TooltipExt;

/// Makes the fonts of the parts and the [`icons`] known to the app. Without it, the system's
/// fonts stand in, and they lack the icons.
pub fn load_fonts(app: &mut App) -> Result<(), String> {
    app.register_font(SANS_FONT)?;
    app.register_font(MONO_FONT)?;
    app.register_font(ICON_FONT)?;
    Ok(())
}

const SANS_FONT: &[u8] = include_bytes!("../fonts/InterVariable.ttf");
const MONO_FONT: &[u8] = include_bytes!("../fonts/JetBrainsMono-Variable.ttf");
const ICON_FONT: &[u8] = include_bytes!("../fonts/tabler-icons.woff2");

#[cfg(test)]
mod tests {
    use lorius_ui::Family;
    use lorius_ui::automation::TestApp;

    use super::*;

    #[test]
    fn fonts_have_the_names_styles_use() {
        TestApp::start(|app| {
            for (font, family) in [(SANS_FONT, theme::SANS), (MONO_FONT, theme::MONO)] {
                let name = app.register_font(font).unwrap();
                assert!(
                    matches!(family, Family::Named(used) if used == name),
                    "{name}"
                );
            }
        });
    }
}
