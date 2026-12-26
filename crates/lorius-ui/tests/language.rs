/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

//! What an app says in the language it is in.

use lorius_ui::automation::TestApp;
use lorius_ui::*;

struct Page;

impl Component for Page {
    type State = ();

    fn init(&self, _: &mut InitCx) {}

    fn view(&self, _: &(), cx: &mut ViewCx) -> Element {
        cx.set_title(format!("In {}", language()));
        let choose = |to: Option<&'static str>, label: &str| -> Element {
            row([])
                .label(label)
                .size(60.0, 20.0)
                .on_press(move |cx| cx.set_language(to))
        };
        column([
            window_menu_bar(
                standard_menus(),
                |item| text(item.text.clone()),
                |items| {
                    let line = |item: MenuItem| -> Element { text(item.text.clone()) };
                    column([]).children(items.into_iter().map(line))
                },
            ),
            choose(Some("ja-JP"), "japanese"),
            choose(Some("fr"), "french"),
            choose(Some("de"), "german"),
            choose(None, "system"),
        ])
    }
}

fn start(languages: &'static [&'static str]) -> TestApp {
    TestApp::start(move |app| {
        app.set_languages(languages);
        app.add_lorius_strings("ja", &[("edit", "編集")]);
        let french = &[("edit", "Édition"), ("about", "À propos de {app}")];
        app.add_lorius_strings("fr", french);
        app.open(window("First", Page).size(300.0, 200.0));
    })
}

#[test]
fn another_language_changes_all_that_is_said() {
    let mut app = start(&["en", "ja", "fr"]);
    let says = |app: &mut TestApp, title: &str, menu: &str, about: &str| {
        let outline = app.outline();
        assert!(
            outline.starts_with(&format!("window {title:?}")),
            "{outline}"
        );
        assert_eq!(app.count(&format!("menu-item '{menu}'")), 1, "{outline}");
        assert!(outline.contains(about), "{outline}");
    };
    says(&mut app, "In en", "Edit", "About App");
    app.find("'japanese'").click();
    says(&mut app, "In ja", "編集", "App");
    app.find("'french'").click();
    says(&mut app, "In fr", "Édition", "À propos de App");
    assert_eq!(app.count("menu-item 'File'"), 1);
    app.find("'german'").click();
    says(&mut app, "In en", "Edit", "About App");
    app.find("'japanese'").click();
    app.find("'system'").click();
    says(&mut app, "In en", "Edit", "About App");
}

#[test]
fn the_first_language_is_for_who_prefers_none_there_is() {
    let mut app = start(&["ja", "fr"]);
    assert!(app.outline().starts_with("window \"In ja\""));
}

#[test]
fn an_app_without_languages_is_in_english() {
    let mut app = start(&[]);
    app.find("'japanese'").click();
    assert!(app.outline().starts_with("window \"In en\""));
}
