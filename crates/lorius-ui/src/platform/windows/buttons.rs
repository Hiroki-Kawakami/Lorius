/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

//! The buttons at the end of a title bar that is part of the content, as the system draws them.

use std::cell::RefCell;
use std::mem::ManuallyDrop;

use lorius_gfx::{Canvas, Color, Device, Rect, Result, Shape, Texture, TextureFormat};
use windows::Win32::UI::WindowsAndMessaging::{HTCLOSE, HTMAXBUTTON, HTMINBUTTON};

use crate::text::symbol;

pub(super) const WIDTH: f32 = 46.0;
const SYMBOL: f32 = 10.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Button {
    Minimize,
    /// Restores a window that is maximized.
    Maximize,
    Close,
}

impl Button {
    pub(super) fn hit_code(self) -> u32 {
        match self {
            Self::Minimize => HTMINBUTTON,
            Self::Maximize => HTMAXBUTTON,
            Self::Close => HTCLOSE,
        }
    }

    pub(super) fn of_hit_code(code: u32) -> Option<Self> {
        [Self::Minimize, Self::Maximize, Self::Close]
            .into_iter()
            .find(|button| button.hit_code() == code)
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Look {
    pub(super) active: bool,
    pub(super) maximized: bool,
    pub(super) resizable: bool,
    pub(super) hovered: Option<Button>,
    pub(super) pressed: Option<Button>,
}

/// Where `buttons`, the last at the end, are in a title bar `height` high of a window `width`
/// wide.
pub(super) fn places(
    buttons: &[Button],
    width: f32,
    height: f32,
) -> impl Iterator<Item = (Button, Rect)> {
    let start = width - WIDTH * buttons.len() as f32;
    buttons.iter().enumerate().map(move |(i, &button)| {
        let x = start + WIDTH * i as f32;
        (button, Rect::new(x, 0.0, WIDTH, height))
    })
}

struct Symbol {
    texture: Texture,
    device: Device,
    character: char,
    pixels: u32,
}

thread_local! {
    /// Not dropped as the process ends, as they hold the device.
    static SYMBOLS: RefCell<ManuallyDrop<Vec<Symbol>>> =
        const { RefCell::new(ManuallyDrop::new(Vec::new())) };
}

pub(super) fn forget_symbols() {
    SYMBOLS.with_borrow_mut(|symbols| symbols.clear());
}

fn symbol_texture(device: &Device, character: char, pixels: u32) -> Result<Option<Texture>> {
    let found = SYMBOLS.with_borrow_mut(|symbols| {
        symbols.retain(|symbol| symbol.device.is_same(device));
        let same = |symbol: &&Symbol| (symbol.character, symbol.pixels) == (character, pixels);
        symbols.iter().find(same).map(|found| found.texture.clone())
    });
    if found.is_some() {
        return Ok(found);
    }
    let Some(bitmap) = symbol(character, pixels as f32) else {
        return Ok(None);
    };
    let (width, height) = (bitmap.width, bitmap.height);
    let texture = device.texture(width, height, TextureFormat::R8)?;
    texture.write(0, 0, width, height, &bitmap.pixels, width as usize);
    SYMBOLS.with_borrow_mut(|symbols| {
        symbols.push(Symbol {
            texture: texture.clone(),
            device: device.clone(),
            character,
            pixels,
        });
    });
    Ok(Some(texture))
}

pub(super) fn draw(
    canvas: &mut Canvas,
    device: &Device,
    places: impl Iterator<Item = (Button, Rect)>,
    look: &Look,
    ink: Color,
) {
    let scale = canvas.scale();
    let (ink, hover, press) = if ink.r + ink.g + ink.b < 1.5 {
        (Color::rgb(0x000000), 0.035, 0.024)
    } else {
        (Color::rgb(0xffffff), 0.06, 0.042)
    };
    let (red, white) = (Color::rgb(0xc42b1c), Color::rgb(0xffffff));
    for (button, rect) in places {
        let enabled = button != Button::Maximize || look.resizable;
        let held = look.pressed == Some(button);
        // While one is held down, the others do not react.
        let over = look.hovered == Some(button) && look.pressed.is_none_or(|p| p == button);
        let (fill, color) = match (button, enabled && over) {
            (_, false) if enabled && look.active => (None, ink.alpha(0.9)),
            (_, false) => (None, ink.alpha(0.36)),
            (Button::Close, _) if held => (Some(red.alpha(0.9)), white.alpha(0.7)),
            (Button::Close, _) => (Some(red), white),
            (_, _) if held => (Some(ink.alpha(press)), ink.alpha(0.62)),
            (_, _) => (Some(ink.alpha(hover)), ink.alpha(0.9)),
        };
        if let Some(fill) = fill {
            let shape = Shape {
                fill: fill.into(),
                ..Shape::default()
            };
            canvas.shape(rect, &shape);
        }
        let character = match button {
            Button::Minimize => '\u{e921}',
            Button::Maximize if look.maximized => '\u{e923}',
            Button::Maximize => '\u{e922}',
            Button::Close => '\u{e8bb}',
        };
        let texture = symbol_texture(device, character, (SYMBOL * scale).round() as u32);
        let texture = texture.unwrap_or_else(|e| {
            eprintln!("[lorius] window buttons: {e}");
            None
        });
        let Some(texture) = texture else {
            continue;
        };
        let (width, height) = (texture.width() as f32, texture.height() as f32);
        let whole = |at: f32| (at * scale).round() / scale;
        let place = Rect::new(
            whole(rect.x + (rect.width - width / scale) / 2.0),
            whole(rect.y + (rect.height - height / scale) / 2.0),
            width / scale,
            height / scale,
        );
        canvas.mask(&texture, Rect::new(0.0, 0.0, width, height), place, color);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn buttons_end_where_the_window_does() {
        let all = [Button::Minimize, Button::Maximize, Button::Close];
        let places: Vec<_> = places(&all, 640.0, 40.0).collect();
        assert_eq!(places[0].1.x, 640.0 - 3.0 * WIDTH);
        assert_eq!(
            places[2],
            (Button::Close, Rect::new(594.0, 0.0, 46.0, 40.0))
        );
    }
}
