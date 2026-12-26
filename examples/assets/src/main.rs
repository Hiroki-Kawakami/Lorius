/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

//! An app with assets of every kind, as `docs/assets.md` tells of them.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::ffi::{CString, c_char, c_uint};

use lorius::kit::{button, menu_bar, segmented, theme};
use lorius::*;

lorius::assets!();

use assets::{files, fonts, icons, images, strings};

unsafe extern "C" {
    fn linktest_count_words(text: *const c_char) -> c_uint;
}

fn words(text: &str) -> u32 {
    let text = CString::new(text).unwrap_or_default();
    unsafe { linktest_count_words(text.as_ptr()) }
}

struct Page;

#[derive(Clone)]
struct PageState {
    files: State<u32>,
    language: State<Option<&'static str>>,
}

impl Component for Page {
    type State = PageState;

    fn init(&self, _: &mut InitCx) -> PageState {
        PageState {
            files: state(1),
            language: state(None),
        }
    }

    fn view(&self, s: &PageState, cx: &mut ViewCx) -> Element {
        let theme = theme(cx);
        cx.set_title(strings::title());
        let poem = match files::POEM.read() {
            Ok(poem) => String::from_utf8_lossy(&poem).into_owned(),
            Err(e) => e.to_string(),
        };
        let (count, chosen) = (s.files.clone(), s.language.clone());
        let picture = |shown: Image, label: &str| image(shown).label(label).height(90.0);
        let mut lines: Vec<Element> = vec![
            row([
                picture(images::SHORE, "shore"),
                picture(images::changing::SKY, "sky"),
                picture(images::changing::STAMP, "stamp"),
            ])
            .gap(theme.gap),
            row([
                icon(icons::LEAF).size(32.0, 32.0),
                icon(icons::RING).size(32.0, 32.0),
                icon(icons::WIDE).size(32.0, 32.0),
            ])
            .gap(theme.gap),
            text(strings::greeting("Lori")),
            text(strings::place()),
            row([
                text(strings::files(cx.read(&s.files))),
                button(strings::add()).on_press(move |_| count.update(|n| *n += 1)),
            ])
            .gap(theme.gap)
            .align(Align::Center),
            text(strings::words(words(&poem))),
            text(poem).text_style(TextStyle {
                family: fonts::MONO,
                ..theme.text
            }),
            segmented(
                cx.read(&s.language),
                [
                    kit::choice(None, strings::language::system()),
                    kit::choice(Some("en"), strings::language::english()),
                    kit::choice(Some("ja"), strings::language::japanese()),
                ],
            )
            .on_change(move |language, cx| {
                chosen.set(language);
                cx.set_language(language);
            }),
        ];
        if cfg!(feature = "one-file") {
            lines.push(text(strings::one_file()));
        }
        column([
            menu_bar(standard_menus()),
            column([])
                .children(lines)
                .gap(theme.gap)
                .align(Align::Start)
                .padding(20.0),
        ])
        .text_style(theme.text)
        .background(theme.colors.surface)
        .foreground(theme.colors.ink)
    }
}

fn start(app: &mut App) {
    if let Err(e) = kit::load_fonts(app).and_then(|()| assets::load(app)) {
        eprintln!("assets: {e}");
    }
    app.open(window(strings::title(), Page).size(520.0, 480.0));
}

fn main() -> lorius::gfx::Result<()> {
    run(start)
}

#[cfg(test)]
mod tests {
    use lorius::automation::TestApp;

    use super::*;

    #[test]
    fn everything_is_there_in_every_language() {
        let mut app = TestApp::start(start);
        assert_eq!(app.count("text 'Hello, Lori'"), 1);
        assert_eq!(app.count("text '1 file'"), 1);
        assert_eq!(app.count("text 'The poem has 14 words'"), 1);
        app.find("button 'Add'").click();
        assert_eq!(app.count("text '2 files'"), 1);
        assert_eq!(app.count("menu-item 'Copy'"), 1);
        assert_eq!(app.count("menu-item 'Select Everything'"), 1);
        assert!(app.outline().starts_with("window \"Assets\""));

        app.find("'日本語'").click();
        assert_eq!(app.count("text 'こんにちは、Loriさん'"), 1);
        assert_eq!(app.count("text '2個のファイル'"), 1);
        assert_eq!(app.count("menu-item '編集'"), 1);
        assert_eq!(app.count("menu-item '全部選択'"), 1);
        assert_eq!(strings::lorius::copy(), "コピー");
        assert!(app.outline().starts_with("window \"アセット\""));

        app.find("'システムに合わせる'").click();
        assert_eq!(app.count("text 'Hello, Lori'"), 1);
    }
}
