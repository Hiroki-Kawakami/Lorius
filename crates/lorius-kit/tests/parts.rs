/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

//! What the parts do when used, and how a theme reaches them.

use std::path::PathBuf;
use std::time::Duration;

use lorius_gfx::{Color, Rect};
use lorius_kit::{
    Theme, TooltipExt, actions, alert, badge, button, button_group, checkbox, choice, copy_menu,
    dialog, divider, float, heading, icons, list_row, load_fonts, menu, menu_bar, meter,
    radio_group, segmented, select, slider, split, switch, tab, table, tabs, text_area, text_field,
    title_bar,
};
use lorius_ui::automation::{TestApp, open};
use lorius_ui::*;

struct Form {
    values: Values,
}

#[derive(Clone)]
struct Values {
    theme: State<Theme>,
    presses: State<u32>,
    name: State<String>,
    level: State<f32>,
}

impl Values {
    fn new() -> Self {
        Self {
            theme: state(Theme::light()),
            presses: state(0),
            name: state(String::new()),
            level: state(20.0),
        }
    }
}

impl Component for Form {
    type State = NodeHandle;

    fn init(&self, cx: &mut InitCx) -> NodeHandle {
        cx.node_handle()
    }

    fn view(&self, field: &NodeHandle, cx: &mut ViewCx) -> Element {
        let values = self.values.clone();
        let theme = cx.read(&values.theme);
        cx.provide(theme);
        let focusing = field.clone();
        column([
            button("Edit").on_press(move |_| {
                values.presses.update(|n| *n += 1);
                focusing.focus();
            }),
            button("Off").danger().on_press(|_| {}).disabled(true),
            text_field(cx.read(&values.name))
                .placeholder("Name")
                .trailing(text("ms"))
                .track(field)
                .on_change(move |text, _| values.name.set(text.into())),
            slider(cx.read(&values.level), 0.0..=100.0)
                .step(5.0)
                .on_change(move |level, _| values.level.set(level))
                .width(211.0),
        ])
        .align(Align::Start)
        .gap(40.0)
        .padding(20.0)
    }
}

fn show(values: &Values) -> TestApp {
    let values = values.clone();
    open(Form { values }, 300.0, 300.0)
}

#[test]
fn parts_do_what_they_say() {
    let values = Values::new();
    let mut app = show(&values);
    app.find("button 'Edit'").click();
    assert_eq!(values.presses.get(), 1);
    assert!(app.find("text-input 'Name'").is("focused"));
    app.type_text("abc");
    assert_eq!(values.name.get(), "abc");
    app.find("slider").drag(-41.0, 0.0);
    assert_eq!(values.level.get(), 30.0);
    app.key("shift-tab");
    assert!(app.find("slider").is("focused"));
    app.key("left");
    assert_eq!(app.find("slider").value().unwrap(), "25");
    assert!(app.find("button 'Off'").is("disabled"));
}

#[test]
fn themes_change_sizes() {
    let values = Values::new();
    let mut app = show(&values);
    let parts = ["button 'Edit'", "text-input", "slider"];
    let mut heights = || parts.map(|part| app.find(part).frame().height);
    assert_eq!(heights(), [24.0; 3]);

    let mut theme = Theme::light();
    theme.control = style().height(32.0);
    values.theme.set(theme.clone());
    assert_eq!(heights(), [32.0; 3]);

    theme.button = style().height(20.0);
    theme.slider.whole = style().height(40.0);
    values.theme.set(theme);
    assert_eq!(heights(), [20.0, 32.0, 40.0]);
}

#[test]
fn a_wider_thumb_moves_less_far() {
    let values = Values::new();
    let mut app = show(&values);
    let mut theme = Theme::light();
    theme.slider.thumb = style().width(61.0);
    values.theme.set(theme);
    // From the middle, half of the 150 points the thumb can move.
    app.find("slider").drag(-75.0, 0.0);
    assert_eq!(values.level.get(), 0.0);
}

/// Tells the theme in force, and provides one with another gap to `below`.
struct Telling {
    below: Option<Element>,
}

impl Component for Telling {
    type State = ();

    fn init(&self, _: &mut InitCx) {}

    fn view(&self, _: &(), cx: &mut ViewCx) -> Element {
        let theme = lorius_kit::theme(cx);
        let told = text(format!("{:?} {}", theme.appearance, theme.gap));
        let mut changed = Theme::clone(&theme);
        changed.gap = 99.0;
        cx.provide(changed);
        column([told]).children(self.below.clone())
    }
}

#[test]
fn a_theme_follows_the_system_and_can_be_changed_for_what_is_below() {
    let below: Element = component(Telling { below: None });
    let mut app = open(Telling { below: Some(below) }, 200.0, 100.0);
    for appearance in [Appearance::Light, Appearance::Dark, Appearance::Light] {
        app.set_appearance(appearance);
        let gap = Theme::of(appearance).gap;
        assert_eq!(app.count(&format!("text '{appearance:?} {gap}'")), 1);
        assert_eq!(app.count(&format!("text '{appearance:?} 99'")), 1);
    }
}

struct WithIcons {
    shown: Icon,
}

impl Component for WithIcons {
    type State = ();

    fn init(&self, _: &mut InitCx) {}

    fn view(&self, _: &(), _: &mut ViewCx) -> Element {
        column([
            button("Save").on_press(|_| {}),
            button("Save")
                .icon(self.shown)
                .on_press(|_| {})
                .label("Both"),
            button("").icon(self.shown).on_press(|_| {}).label("Alone"),
        ])
        .align(Align::Start)
    }
}

#[test]
fn buttons_make_room_for_icons() {
    let shown = icons::DEVICE_FLOPPY;
    let mut app = open(WithIcons { shown }, 200.0, 100.0);
    let mut width = |name: &str| app.find(name).frame().width;
    // The icon and a gap.
    let added = width("button 'Both'") - width("button 'Save'");
    assert!((added - (14.0 + 5.0)).abs() < 0.01, "{added}");
    assert_eq!(width("button 'Alone'"), 24.0);
}

#[test]
fn icons_show_once_the_fonts_are_loaded() {
    let picture = |name: &str, shown: Icon| {
        let path = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(name);
        let mut app = TestApp::start(move |app| {
            load_fonts(app).unwrap();
            app.open(window("Test", WithIcons { shown }).size(200.0, 100.0));
        });
        app.snapshot(&path);
        std::fs::read(path).unwrap()
    };
    let empty = picture("no-icon.png", Icon::new("tabler-icons", ' '));
    let one = picture("one-icon.png", icons::DEVICE_FLOPPY);
    assert!(one != empty);
    assert!(one != picture("other-icon.png", icons::TRASH));
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Span {
    Day,
    Week,
    Month,
}

#[derive(Clone)]
struct Choosing {
    checked: State<[bool; 2]>,
    on: State<bool>,
    span: State<Option<Span>>,
    theme: State<Theme>,
}

impl Component for Choosing {
    type State = ();

    fn init(&self, _: &mut InitCx) {}

    fn view(&self, _: &(), cx: &mut ViewCx) -> Element {
        let theme = cx.read(&self.theme);
        cx.provide(theme);
        let checked = cx.read(&self.checked);
        let span = cx.read(&self.span);
        let of = self.clone();
        let (one, all, on) = (of.checked.clone(), of.checked, of.on);
        let (radio, segment) = (of.span.clone(), of.span);
        let choices = || {
            [
                choice(Some(Span::Day), "Day"),
                choice(Some(Span::Week), "Week").disabled(true),
                choice(Some(Span::Month), "").label("Month"),
            ]
        };
        column([
            checkbox("All", checked.contains(&true))
                .mixed(checked.contains(&false))
                .on_change(move |on, _| all.set([on; 2])),
            checkbox("One", checked[0]).on_change(move |on, _| one.update(|c| c[0] = on)),
            checkbox("Off", true)
                .on_change(|_, _| panic!("disabled"))
                .disabled(true),
            switch(cx.read(&self.on))
                .label("Automatic")
                .on_change(move |to, _| on.set(to)),
            radio_group(span, choices())
                .label("Radio")
                .on_change(move |to, _| radio.set(to)),
            segmented(span, choices())
                .label("Segments")
                .on_change(move |to, _| segment.set(to)),
            segmented(span, choices())
                .label("Off")
                .on_change(|_, _| panic!("disabled"))
                .disabled(true),
            meter(0.25).label("Known").width(100.0),
            meter(f32::NAN).label("Unknown").width(100.0),
            badge("New"),
        ])
        .align(Align::Start)
        .gap(30.0)
        .padding(20.0)
    }
}

fn choosing() -> (Choosing, TestApp) {
    let of = Choosing {
        checked: state([false; 2]),
        on: state(false),
        span: state(None),
        theme: state(Theme::light()),
    };
    let app = open(of.clone(), 300.0, 600.0);
    (of, app)
}

#[test]
fn a_checkbox_is_mixed_only_while_checked() {
    let (of, mut app) = choosing();
    let all = "checkbox 'All'";
    assert!(!app.find(all).is("selected"));
    assert_eq!(app.find(all).value(), None);
    app.find("checkbox 'One'").click();
    assert_eq!(of.checked.get(), [true, false]);
    assert!(app.find(all).is("selected"));
    assert_eq!(app.find(all).value().unwrap(), "mixed");
    app.find(all).click();
    assert_eq!(of.checked.get(), [true; 2]);
    assert_eq!(app.find(all).value(), None);
    app.find(all).click();
    assert_eq!(of.checked.get(), [false; 2]);
    assert!(app.find("checkbox 'Off'").is("disabled"));
}

#[test]
fn a_switch_turns_by_a_press_and_by_its_thumb() {
    let (of, mut app) = choosing();
    app.find("switch 'Automatic'").click();
    assert!(of.on.get() && app.find("switch").is("selected"));
    app.find("switch").drag(-8.0, 0.0);
    assert!(!of.on.get());
}

#[test]
fn one_of_several_is_chosen_by_presses_and_keys() {
    let (of, mut app) = choosing();
    assert_eq!(app.count("radio selected"), 0);
    app.find("'Radio' > radio 'Month'").click();
    assert_eq!(of.span.get(), Some(Span::Month));
    assert!(app.find("'Segments' > radio 'Month'").is("selected"));
    assert_eq!(app.find("'Segments'").value().unwrap(), "Month");
    assert!(app.find("'Radio' > radio 'Week'").is("disabled"));
    assert!(app.find("'Off' > radio 'Day'").is("disabled"));
    for _ in 0..4 {
        app.key("tab");
    }
    assert!(app.find("'Radio'").is("focused"));
    app.key("up");
    assert_eq!(of.span.get(), Some(Span::Day));
    app.key("tab");
    assert!(app.find("'Segments'").is("focused"));
    app.key("right");
    assert_eq!(of.span.get(), Some(Span::Month));
}

#[test]
fn meters_and_badges_say_what_they_show() {
    let (_, mut app) = choosing();
    assert_eq!(app.find("meter 'Known'").value().unwrap(), "25%");
    assert_eq!(app.find("meter 'Unknown'").value().unwrap(), "0%");
    assert_eq!(app.count("'New'"), 1);
}

#[test]
fn a_theme_changes_the_icons_of_parts() {
    let picture = |name: &str, check: Icon| {
        let path = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(name);
        let mut theme = Theme::light();
        theme.icons.check = check;
        let of = Choosing {
            checked: state([true; 2]),
            on: state(false),
            span: state(None),
            theme: state(theme),
        };
        let mut app = TestApp::start(move |app| {
            load_fonts(app).unwrap();
            app.open(window("Test", of).size(300.0, 100.0));
        });
        app.snapshot(&path);
        std::fs::read(path).unwrap()
    };
    let check = picture("check.png", icons::CHECK);
    assert!(check != picture("star.png", icons::STAR));
}

#[derive(Clone)]
struct Opening {
    theme: Theme,
    said: State<String>,
    channel: State<u32>,
    text: State<String>,
}

impl Component for Opening {
    type State = ();

    fn init(&self, _: &mut InitCx) {}

    fn view(&self, _: &(), cx: &mut ViewCx) -> Element {
        cx.provide(self.theme.clone());
        let (said, chosen) = (self.said.clone(), self.channel.clone());
        let (typed, replaced) = (self.text.clone(), self.text.clone());
        let items = move |_: &mut ViewCx| {
            let say = |text: &'static str| {
                let said = said.clone();
                item(text).on_choose(move |_| said.set(text.into()))
            };
            menu([
                say("Rename").shortcut("mod-r"),
                say("Pinned").checked(true),
                separator(),
                say("Gone").disabled(true),
                item("More").submenu([say("Inner").danger()]),
            ])
        };
        column([
            button("Menu").drop_down(items).tooltip("What to do"),
            select(
                cx.read(&self.channel),
                (1..=40).map(|n| choice(n, format!("Channel {n}")).disabled(n == 2)),
            )
            .placeholder("None")
            .on_change(move |to, _| chosen.set(to))
            .width(200.0),
            text_field(cx.read(&self.text))
                .on_change(move |text, _| typed.set(text.into()))
                .label("plain"),
            text_field("").label("own").context_menu(move |_| {
                let clear = replaced.clone();
                menu([item("Clear").on_choose(move |_| clear.set(String::new()))])
            }),
            row([text("Ground")]).role("ground").context_menu(|_| {
                float(column([
                    text("Anything"),
                    button("Done").on_press(|cx| cx.close()),
                ]))
            }),
        ])
        .align(Align::Start)
        .gap(10.0)
        .padding(20.0)
    }
}

fn opening(theme: Theme) -> (Opening, TestApp) {
    let of = Opening {
        theme,
        said: state(String::new()),
        channel: state(0),
        text: state("some words".into()),
    };
    let app = open(of.clone(), 400.0, 300.0);
    (of, app)
}

#[test]
fn a_menu_tells_what_was_chosen() {
    let (of, mut app) = opening(Theme::light());
    app.find("button 'Menu'").click();
    assert_eq!(app.count("menu > menu-item"), 4);
    assert_eq!(app.find("menu-item 'Pinned'").value().unwrap(), "checked");
    assert!(app.find("menu-item 'Gone'").is("disabled"));
    app.find("menu-item 'Rename'").click();
    assert_eq!(of.said.get(), "Rename");
    assert_eq!(app.count("menu"), 0);

    app.key("space");
    app.key("m");
    app.key("right");
    app.key("enter");
    assert_eq!(of.said.get(), "Inner");
    assert_eq!(app.count("menu"), 0);
}

#[test]
fn a_select_shows_and_changes_what_is_chosen() {
    let (of, mut app) = opening(Theme::light());
    assert_eq!(app.count("'None'"), 1);
    app.find("select").click();
    assert_eq!(app.count("option"), 40);
    let (whole, open) = (app.find("select").frame(), app.find("popover").frame());
    assert_eq!((open.x, open.width), (whole.x, 200.0));
    app.find("option 'Channel 30'").click();
    assert_eq!(of.channel.get(), 30);
    assert_eq!(app.find("select").value().unwrap(), "Channel 30");

    app.find("select").click();
    assert!(app.find("option 'Channel 30'").is("focused"));
    let (list, chosen) = (
        app.find("popover").frame(),
        app.find("option selected").frame(),
    );
    assert!(chosen.y >= list.y && chosen.y + chosen.height <= list.y + list.height);
    for key in ["c", "h", "a", "n", "n", "e", "l", "space", "1"] {
        app.key(key);
    }
    assert!(app.find("option 'Channel 1'").is("focused"));
    app.key("down");
    app.key("enter");
    assert_eq!(of.channel.get(), 3);
    assert!(app.find("select").is("focused"));
}

#[test]
fn a_text_field_has_a_menu_of_its_own_or_another() {
    let (of, mut app) = opening(Theme::light());
    app.find("text-input 'plain'").secondary_click();
    assert!(app.find("menu-item 'Cut'").is("disabled"));
    app.find("menu-item 'Select All'").click();
    app.find("text-input 'plain'").secondary_click();
    app.find("menu-item 'Cut'").click();
    assert_eq!(of.text.get(), "");
    app.find("text-input 'plain'").secondary_click();
    app.find("menu-item 'Paste'").click();
    assert_eq!(of.text.get(), "some words");
    app.find("text-input 'own'").secondary_click();
    app.find("menu-item 'Clear'").click();
    assert_eq!(of.text.get(), "");
}

struct Areas(Theme);

impl Component for Areas {
    type State = ();

    fn init(&self, _: &mut InitCx) {}

    fn view(&self, _: &(), cx: &mut ViewCx) -> Element {
        cx.provide(self.0.clone());
        column([
            text_field("a").label("field").into_element(),
            text_area("a").label("line").min_lines(1).into_element(),
            text_area("a").label("lines").into_element(),
            text("shown")
                .selectable()
                .context_menu(copy_menu)
                .into_element(),
        ])
        .text_style(self.0.text)
    }
}

#[test]
fn a_text_area_of_one_line_is_as_high_as_a_text_field() {
    let mut roomy = Theme::light();
    roomy.set_text_size(14.0);
    roomy.control = style().height(32.0).padding_xy(12.0, 0.0);
    for theme in [Theme::light(), roomy] {
        let line = theme.text.line_height;
        let mut app = open(Areas(theme), 200.0, 200.0);
        let mut height = |name: &str| app.find(name).frame().height;
        let one = height("'field'");
        assert_eq!(height("'line'"), one);
        assert_eq!(height("'lines'"), one + 2.0 * line);
    }
}

#[test]
fn selected_text_and_a_text_area_have_menus() {
    let mut app = open(Areas(Theme::light()), 200.0, 200.0);
    app.find("text 'shown'").secondary_click();
    assert!(app.find("menu-item 'Copy'").is("disabled"));
    app.find("menu-item 'Select All'").click();
    app.key("mod-c");
    assert_eq!(app.clipboard().unwrap(), "shown");
    app.find("text-area 'lines'").secondary_click();
    assert_eq!(app.count("menu-item"), 4);
}

fn choose_last(items: Vec<MenuItem>) -> Flyout {
    Flyout::outside(move |_, cx| items[items.len() - 1].choose(cx))
}

#[test]
fn a_theme_decides_how_the_menus_of_parts_show() {
    let mut theme = Theme::light();
    theme.menus = Menus::new(choose_last);
    let (_, mut app) = opening(theme);
    app.find("text-input 'plain'").secondary_click();
    assert_eq!(app.count("popover"), 0);
    app.key("mod-c");
    assert_eq!(app.clipboard().unwrap(), "some words");
}

#[test]
fn a_float_holds_anything_and_a_tooltip_words() {
    let (_, mut app) = opening(Theme::dark());
    app.find("ground").secondary_click();
    app.find("popover > button 'Done'").click();
    assert_eq!(app.count("popover"), 0);
    app.find("button 'Menu'").hover();
    app.advance(Duration::from_secs(1));
    assert_eq!(app.find("tooltip").name(), "What to do");
}

#[derive(Clone)]
struct Asking {
    theme: Theme,
    said: State<String>,
}

impl Component for Asking {
    type State = ();

    fn init(&self, _: &mut InitCx) {}

    fn view(&self, _: &(), cx: &mut ViewCx) -> Element {
        cx.provide(self.theme.clone());
        let said = self.said.clone();
        let content = move |_: &mut ViewCx| {
            let answer = |name: &'static str| {
                let said = said.clone();
                button(name).on_press(move |cx| {
                    said.set(name.into());
                    cx.close();
                })
            };
            column([
                select(1, [choice(1, "One"), choice(2, "Two")]),
                actions([answer("Cancel"), answer("Save").primary()])
                    .leading(answer("Never").danger()),
            ])
        };
        let asking = content.clone();
        row([
            button("Ask").on_press(move |cx| {
                cx.open(dialog("Save?", asking.clone()).width(320.0));
            }),
            button("Warn").on_press(move |cx| {
                let content = content.clone();
                let warning = move |cx: &mut ViewCx| column([heading("Sure?"), content(cx)]);
                cx.open(alert(warning).width(320.0));
            }),
        ])
    }
}

#[test]
fn a_dialog_has_its_title_beside_the_close_button_and_an_alert_a_heading() {
    let asking = Asking {
        theme: Theme::light(),
        said: state(String::new()),
    };
    let mut app = open(asking, 400.0, 300.0);
    app.find("button 'Ask'").click();
    let whole = app.find("dialog").frame();
    let title = app.find("dialog > text 'Save?'").frame();
    let below = app.find("dialog > select").frame();
    assert!(title.x > whole.x + 16.0, "clear of the close button");
    assert!(below.y >= title.y + title.height);
    assert_eq!(below.x - whole.x, 16.0);
    app.key("escape");

    app.find("button 'Warn'").click();
    let whole = app.find("alert").frame();
    let heading = app.find("alert > text 'Sure?'").frame();
    assert_eq!((heading.x - whole.x, heading.y - whole.y), (16.0, 16.0));
    app.key("enter");
    assert_eq!(app.count("alert"), 0);
}

#[test]
fn a_dialog_lines_up_its_actions_and_enter_is_for_the_primary_one() {
    let asking = Asking {
        theme: Theme::light(),
        said: state(String::new()),
    };
    let mut app = open(asking.clone(), 400.0, 300.0);
    app.find("button 'Ask'").click();
    let whole = app.find("dialog 'Save?'").frame();
    let mut frame = |name: &str| app.find(&format!("dialog > button '{name}'")).frame();
    let (never, cancel, save) = (frame("Never"), frame("Cancel"), frame("Save"));
    assert_eq!(whole.width, 320.0);
    assert_eq!(never.x - whole.x, 16.0);
    assert_eq!(whole.x + whole.width - save.x - save.width, 16.0);
    assert_eq!(whole.y + whole.height - save.y - save.height, 16.0);
    assert_eq!(save.x - cancel.x - cancel.width, 8.0);
    assert_eq!((never.width, cancel.width, save.width), (76.0, 76.0, 76.0));

    app.key("tab");
    assert!(app.find("dialog > select").is("focused"));
    app.key("enter");
    assert_eq!(asking.said.get(), "Save");
    app.find("button 'Ask'").click();
    app.key("tab");
    app.key("tab");
    app.key("space");
    assert_eq!(asking.said.get(), "Never");
}

struct Rows {
    theme: Theme,
    said: State<String>,
    chosen: State<Selection<usize>>,
}

impl Component for Rows {
    type State = ();

    fn init(&self, _: &mut InitCx) {}

    fn view(&self, _: &(), cx: &mut ViewCx) -> Element {
        cx.provide(self.theme.clone());
        let (said, chosen) = (self.said.clone(), self.chosen.clone());
        let layout = ListLayout::rows(self.theme.row);
        column([
            collection(keyed(0..3, |i| *i), layout, |i, _| {
                list_row([text(format!("Row {i}")).grow(1.0), text("end")])
            })
            .on_select(&cx.read(&self.chosen), move |next, _| chosen.set(next))
            .grow(1.0),
            list_row([text("Alone")]).on_press(move |_| said.set("Alone".into())),
        ])
    }
}

#[test]
fn a_row_is_as_high_as_the_theme_says_in_a_list_and_alone() {
    let mut theme = Theme::light();
    theme.row = 30.0;
    let (said, chosen) = (state(String::new()), state(Selection::single()));
    let rows = Rows {
        theme,
        said: said.clone(),
        chosen: chosen.clone(),
    };
    let mut app = open(rows, 200.0, 150.0);
    assert_eq!(
        app.find("list-item 'Row 1 end'").frame(),
        Rect::new(0.0, 30.0, 200.0, 30.0)
    );
    app.find("list-item 'Row 1 end'").click();
    assert!(chosen.get().contains(&1));
    let mut picture = |name: &str| {
        let path = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(name);
        app.find("list-item 'Alone'").hover();
        app.snapshot(&path);
        app.key("tab");
        std::fs::read(path).unwrap()
    };
    assert!(
        picture("focused.png") != picture("inactive.png"),
        "what is selected shows where the focus is"
    );
    app.find("list-item 'Alone'").click();
    assert_eq!(said.get(), "Alone");
}

struct Grouped(State<String>);

impl Component for Grouped {
    type State = ();

    fn init(&self, _: &mut InitCx) {}

    fn view(&self, _: &(), _: &mut ViewCx) -> Element {
        let say = |name: &'static str| {
            let said = self.0.clone();
            button(name).on_press(move |_| said.set(name.into()))
        };
        row([button_group([
            say("Left"),
            say("Off").disabled(true),
            divider().label("line"),
            say("Right").selected(true),
        ])
        .label("group")
        .role("group")])
        .align(Align::Start)
        .padding(10.0)
    }
}

#[test]
fn grouped_buttons_fill_the_box_and_are_pressed_one_by_one() {
    let said = state(String::new());
    let mut app = open(Grouped(said.clone()), 300.0, 60.0);
    let mut frame = |name: &str| app.find(name).frame();
    let (group, left, off) = (frame("group"), frame("'Left'"), frame("'Off'"));
    let (line, right) = (frame("'line'"), frame("'Right'"));
    assert_eq!((left.x, left.y), (group.x + 2.0, group.y + 2.0));
    assert_eq!(left.height, group.height - 4.0);
    assert_eq!(off.x, left.x + left.width + 1.0);
    assert_eq!((line.x, line.width), (off.x + off.width + 1.5, 1.0));
    assert_eq!((line.y, line.height), (group.y + 5.0, group.height - 10.0));
    assert_eq!(right.x, line.x + 2.5);
    assert_eq!(right.x + right.width, group.x + group.width - 2.0);
    app.key("tab");
    app.key("tab");
    app.key("space");
    assert_eq!(said.get(), "Right");
    assert!(app.find("'Right'").is("selected"));
}

#[derive(Clone)]
struct Tabbed {
    active: State<u32>,
    unsaved: State<bool>,
    said: State<String>,
    theme: Theme,
}

impl Tabbed {
    fn new() -> Self {
        Self {
            active: state(0),
            unsaved: state(false),
            said: state(String::new()),
            theme: Theme::light(),
        }
    }
}

impl Component for Tabbed {
    type State = ();

    fn init(&self, _: &mut InitCx) {}

    fn view(&self, _: &(), cx: &mut ViewCx) -> Element {
        cx.provide(self.theme.clone());
        let say = |what: &'static str| {
            let said = self.said.clone();
            move |_: &mut EventCx| said.set(what.into())
        };
        let (choosing, moved) = (self.active.clone(), self.said.clone());
        let strip = tabs(
            cx.read(&self.active),
            [
                tab(0, "Plain"),
                tab(1, "Marked").unsaved(cx.read(&self.unsaved)),
                tab(2, "Closes").on_close(say("closed")),
                tab(3, "Off").on_close(say("closed off")).disabled(true),
                tab(4, "A name far too long to show all of it"),
            ],
        )
        .on_change(move |to, _| choosing.set(to))
        .on_reorder(move |id, before, _| moved.set(format!("{id} {before:?}")))
        .after([button("")
            .quiet()
            .icon(icons::PLUS)
            .label("Add")
            .on_press(say("added"))])
        .label("strip");
        column([strip])
    }
}

#[test]
fn tabs_keep_room_for_what_they_show() {
    let tabbed = Tabbed::new();
    let mut app = open(tabbed.clone(), 700.0, 60.0);
    let frame = |app: &mut TestApp, name: &str| app.find(name).frame();
    let sides = |app: &mut TestApp, name: &str| {
        let tab = frame(app, &format!("tab '{name}'"));
        let text = frame(app, &format!("tab '{name}' > '{name}'"));
        let left = text.x - tab.x;
        (left, tab.width - text.width - left)
    };
    let near = |(a, b): (f32, f32), to: (f32, f32)| {
        assert!(
            (a - to.0).abs() < 0.01 && (b - to.1).abs() < 0.01,
            "{a} {b}"
        );
    };
    near(sides(&mut app, "Plain"), (10.0, 10.0));
    near(sides(&mut app, "Marked"), (18.0, 18.0));
    near(sides(&mut app, "Closes"), (18.0, 26.0));
    assert_eq!(frame(&mut app, "'strip'").height, 30.0);
    let long = "tab 'A name far too long to show all of it'";
    assert_eq!(frame(&mut app, long).width, 176.0);
    let marked = frame(&mut app, "tab 'Marked'");
    tabbed.unsaved.set(true);
    assert_eq!(frame(&mut app, "tab 'Marked'"), marked);
    let value = app.find("tab 'Marked'").value();
    assert_eq!(value.as_deref(), Some("unsaved"));
}

struct IconTabs;

impl Component for IconTabs {
    type State = ();

    fn init(&self, _: &mut InitCx) {}

    fn view(&self, _: &(), _: &mut ViewCx) -> Element {
        let shown = icons::DEVICE_FLOPPY;
        column([tabs(
            0,
            [tab(0, "").icon(shown), tab(1, "Both").icon(shown)],
        )])
    }
}

#[test]
fn a_tab_without_a_name_has_no_room_for_one() {
    let mut app = open(IconTabs, 400.0, 60.0);
    assert_eq!(app.count("tab"), 2);
    let both = app.find("tab 'Both'").frame();
    // The icon between the paddings, right before the other tab.
    assert!((both.x - 34.0).abs() < 0.01, "{}", both.x);
}

#[test]
fn tabs_are_closed_with_their_button() {
    let tabbed = Tabbed::new();
    let mut app = open(tabbed.clone(), 700.0, 60.0);
    assert_eq!(app.count("tab 'Off' > button"), 0);
    app.find("tab 'Closes' > button").tap();
    assert_eq!((tabbed.active.get(), &*tabbed.said.get()), (2, ""));
    app.find("tab 'Closes' > button").tap();
    assert_eq!(tabbed.said.get(), "closed");
    tabbed.active.set(0);
    tabbed.said.set(String::new());
    app.find("tab 'Closes' > button").click();
    assert_eq!((tabbed.active.get(), &*tabbed.said.get()), (0, "closed"));
    app.find("button 'Add'").click();
    assert_eq!(tabbed.said.get(), "added");
}

#[test]
fn tabs_are_dragged_to_another_place() {
    let tabbed = Tabbed::new();
    let mut app = open(tabbed.clone(), 700.0, 60.0);
    app.find("tab 'Plain'").drag(600.0, 0.0);
    assert_eq!(tabbed.said.get(), "0 None");
    let closes = app.find("tab 'Closes'").frame();
    let to_start = 5.0 - (closes.x + closes.width / 2.0);
    app.find("tab 'Closes'").drag(to_start, 0.0);
    assert_eq!((tabbed.active.get(), &*tabbed.said.get()), (2, "2 Some(0)"));
}

struct Exchange {
    said: State<String>,
}

impl Component for Exchange {
    type State = ();

    fn init(&self, _: &mut InitCx) {}

    fn view(&self, _: &(), cx: &mut ViewCx) -> Element {
        cx.provide(Theme::light());
        let strip = |ids: [i32; 2]| {
            let (dropped, moved) = (self.said.clone(), self.said.clone());
            let all = ids.map(|id| {
                let taken = self.said.clone();
                tab(id, format!("Tab {id}"))
                    .draggable(move |_| DataOffer::new().value(id))
                    .on_taken(move |_| taken.update(|said| said.push_str("taken ")))
            });
            tabs(ids[0], all)
                .on_reorder(move |id, before, _| {
                    moved.update(|said| said.push_str(&format!("{id} {before:?} ")));
                })
                .drop_effect(|data, at| match data.value::<i32>() {
                    Some(4) | None => DropEffect::Refuse,
                    Some(_) => at.effect,
                })
                .on_drop(move |data, at, _| {
                    let id = data.value::<i32>().unwrap();
                    dropped.update(|said| said.push_str(&format!("{id} at {:?} ", at.index)));
                })
        };
        column([strip([1, 2]), strip([3, 4])])
    }
}

#[test]
fn tabs_take_those_of_others() {
    let said = state(String::new());
    let mut app = open(Exchange { said: said.clone() }, 300.0, 100.0);
    let mut drag = |from: &str, to: &str, x: f32| {
        let (from_at, to_at) = (app.find(from).frame(), app.find(to).frame());
        let by = to_at.x + to_at.width / 2.0 + x - from_at.x - from_at.width / 2.0;
        app.find(from).drag(by, to_at.y - from_at.y);
        let heard = said.get();
        said.set(String::new());
        heard
    };
    assert_eq!(
        drag("tab 'Tab 3'", "tab 'Tab 2'", -5.0),
        "3 at Some(1) taken "
    );
    assert_eq!(
        drag("tab 'Tab 1'", "tab 'Tab 4'", 150.0),
        "1 at Some(2) taken "
    );
    assert_eq!(drag("tab 'Tab 1'", "tab 'Tab 2'", 5.0), "1 None ");
    assert_eq!(drag("tab 'Tab 4'", "tab 'Tab 1'", 0.0), "");
    assert_eq!(drag("tab 'Tab 4'", "tab 'Tab 3'", -5.0), "");
}

#[test]
fn tabs_with_a_least_width_shrink_before_they_scroll() {
    let mut tabbed = Tabbed::new();
    tabbed.theme.tabs.all.tab = style().min_width(50.0);
    let mut app = open(tabbed, 280.0, 60.0);
    let mut width = |name: &str| {
        let width = app.find(&format!("tab '{name}'")).frame().width;
        (width * 100.0).round() / 100.0
    };
    assert_eq!(width("Plain"), 50.0);
    assert_eq!(width("Closes"), 50.0);
    assert_eq!(width("A name far too long to show all of it"), 50.0);
    let add = app.find("button 'Add'").frame();
    assert!(add.x + add.width <= 280.0);
}

struct Underlined(State<u32>);

impl Component for Underlined {
    type State = ();

    fn init(&self, _: &mut InitCx) {}

    fn view(&self, _: &(), cx: &mut ViewCx) -> Element {
        let chosen = self.0.clone();
        let choices = [choice(0, "One"), choice(1, "Two")];
        let segments = segmented(cx.read(&self.0), choices)
            .underlined()
            .on_change(move |to, _| chosen.set(to));
        row([segments]).align(Align::Start)
    }
}

#[test]
fn underlined_segments_are_chosen_as_others_are() {
    let chosen = state(0);
    let mut app = open(Underlined(chosen.clone()), 300.0, 60.0);
    let (one, two) = (
        app.find("radio 'One'").frame(),
        app.find("radio 'Two'").frame(),
    );
    assert_eq!((one.height, two.x), (24.0, one.x + one.width));
    app.find("radio 'Two'").click();
    assert_eq!(chosen.get(), 1);
}

struct Divided;

impl Component for Divided {
    type State = ();

    fn init(&self, _: &mut InitCx) {}

    fn view(&self, _: &(), _: &mut ViewCx) -> Element {
        column([
            row([]).height(10.0),
            divider().label("across"),
            row([row([]).width(20.0), divider().label("down").basis(3.0)])
                .align(Align::Center)
                .grow(1.0),
        ])
    }
}

#[test]
fn dividers_go_across_what_they_are_in() {
    let mut app = open(Divided, 100.0, 60.0);
    let mut frame = |name: &str| app.find(name).frame();
    assert_eq!(frame("'across'"), Rect::new(0.0, 10.0, 100.0, 1.0));
    assert_eq!(frame("'down'"), Rect::new(20.0, 11.0, 3.0, 49.0));
}

struct Parted {
    states: State<Vec<PaneState>>,
    theme: Theme,
}

impl Component for Parted {
    type State = ();

    fn init(&self, _: &mut InitCx) {}

    fn view(&self, _: &(), cx: &mut ViewCx) -> Element {
        cx.provide(self.theme.clone());
        let states = self.states.clone();
        let panes = ["left", "right"].map(|name| pane(row([]).label(name)).min(20.0));
        split(Direction::Row, cx.read(&self.states), panes)
            .on_change(move |to, _| states.set(to.to_vec()))
            .background(self.theme.colors.surface)
    }
}

#[test]
fn the_line_of_a_split_shows_that_it_can_be_moved() {
    a_line_is_moved(Theme::light(), "light");
    a_line_is_moved(Theme::dark(), "dark");
}

fn a_line_is_moved(mut theme: Theme, name: &str) {
    let states = state(vec![PaneState::new(1.0); 2]);
    theme.split = style().basis(3.0);
    let parted = Parted {
        states: states.clone(),
        theme,
    };
    let mut app = open(parted, 103.0, 40.0);
    assert_eq!(
        app.find("'right'").frame(),
        Rect::new(53.0, 0.0, 50.0, 40.0)
    );
    let picture = |app: &mut TestApp, how: &str| {
        let file = format!("split-{name}-{how}.png");
        let path = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(file);
        app.snapshot(&path);
        std::fs::read(path).unwrap()
    };
    let resting = picture(&mut app, "resting");
    app.find("splitter").hover();
    assert!(picture(&mut app, "hovered") != resting);
    app.find("splitter").drag(20.0, 0.0);
    let sizes = states
        .get()
        .iter()
        .map(|state| state.size)
        .collect::<Vec<_>>();
    assert_eq!(sizes, [70.0, 30.0]);
}

struct Tabled {
    theme: Theme,
    states: State<Vec<ColumnState<char>>>,
    sort: State<Option<Sort<char>>>,
    chosen: State<Selection<usize>>,
}

impl Component for Tabled {
    type State = ();

    fn init(&self, _: &mut InitCx) {}

    fn view(&self, _: &(), cx: &mut ViewCx) -> Element {
        cx.provide(self.theme.clone());
        let Self {
            states,
            sort,
            chosen,
            ..
        } = self;
        let (sized, sorted, picked) = (states.clone(), sort.clone(), chosen.clone());
        let column = |id: char, title: &str| {
            let cell = move |i: &usize, _: &mut ViewCx| text(format!("{id}{i}")).role("words");
            table_column(id, title, cell).width(80.0)
        };
        let columns = [
            column('a', "First").pinned().sortable(),
            column('b', "Second").hideable(),
            column('c', "Third").justify(Justify::End).hideable(),
        ];
        table(keyed(0..30, |i| *i), &cx.read(states), columns)
            .sorted(cx.read(sort))
            .on_sort(move |by, _| sorted.set(Some(by)))
            .on_columns_change(move |next, _| sized.set(next))
            .on_select(&cx.read(chosen), move |next, _| picked.set(next))
            .label("table")
    }
}

#[test]
fn a_table_is_sorted_sized_and_hides_columns() {
    let mut theme = Theme::light();
    theme.row = 30.0;
    theme.table.cell = style().padding_xy(5.0, 0.0);
    let tabled = Tabled {
        theme,
        states: state(Vec::new()),
        sort: state(None),
        chosen: state(Selection::multiple()),
    };
    let (states, sort) = (tabled.states.clone(), tabled.sort.clone());
    let mut app = open(tabled, 300.0, 152.0);
    let frame = |app: &mut TestApp, name: &str| app.find(name).frame();
    let end = |frame: Rect| frame.x + frame.width;
    assert_eq!(frame(&mut app, "words 'a1'").x, 5.0);
    assert_eq!(end(frame(&mut app, "words 'c1'")), 235.0);
    app.find("words 'b1'").click();
    // Below headings that are a little higher than the rows.
    assert_eq!(
        frame(&mut app, "row selected"),
        Rect::new(0.0, 62.0, 300.0, 30.0)
    );

    app.find("column-header 'First'").click();
    let ascending = Sort {
        column: 'a',
        order: SortOrder::Ascending,
    };
    assert_eq!(sort.get(), Some(ascending));
    app.find("splitter 'Second'").drag(20.0, 0.0);
    assert_eq!(states.get()[1].width, 100.0);
    app.find("column-header 'First'").secondary_click();
    assert_eq!(app.count("menu-item"), 2);
    app.find("menu-item 'Second'").click();
    assert!(states.get()[1].hidden);
    assert_eq!(end(frame(&mut app, "words 'c1'")), 155.0);
}

struct Asked {
    theme: Theme,
    asked: Style,
}

impl Component for Asked {
    type State = ();

    fn init(&self, _: &mut InitCx) {}

    fn view(&self, _: &(), cx: &mut ViewCx) -> Element {
        cx.provide(self.theme.clone());
        column([
            button("Plain").style(self.asked.clone()),
            button("Primary").primary().style(self.asked.clone()),
            text_field("Field").style(self.asked.clone()),
        ])
        .gap(8.0)
        .padding(8.0)
    }
}

#[test]
fn what_a_part_is_asked_wins_over_the_theme() {
    let picture = |name: &str, theme: &Theme, asked: Style| {
        let path = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(name);
        let theme = theme.clone();
        open(Asked { theme, asked }, 100.0, 120.0).snapshot(&path);
        std::fs::read(path).unwrap()
    };
    let round = || style().radius(12.0);
    let plain = Theme::light();
    let mut square = Theme::light();
    square.control = style().radius(0.0);

    let asked = picture("asked.png", &plain, round());
    assert!(picture("square.png", &square, style()) != asked);
    assert!(picture("square-asked.png", &square, round()) == asked);
    square.control = round();
    assert!(picture("round.png", &square, style()) == asked);
}

#[test]
fn a_tap_leaves_no_hover_behind() {
    let picture = |app: &mut TestApp, name: &str| {
        let path = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(name);
        app.snapshot(&path);
        std::fs::read(path).unwrap()
    };
    let mut app = open(Plain, 100.0, 40.0);
    let before = picture(&mut app, "before.png");
    app.find("button").tap();
    app.advance(Duration::from_secs(1));
    assert!(picture(&mut app, "tapped.png") == before);
    app.find("button").hover();
    assert!(picture(&mut app, "hovered.png") != before);
}

/// Takes pictures of `app` before and after what moves ends, and tells whether they differ.
fn moves(app: &mut TestApp, name: &str) -> bool {
    let [now, later] = [0, 1].map(|seconds| {
        app.advance(Duration::from_secs(seconds));
        let path = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("{name}-{seconds}.png"));
        app.snapshot(&path);
        std::fs::read(path).unwrap()
    });
    now != later
}

#[test]
fn a_theme_says_how_long_changes_take() {
    let (of, mut app) = choosing();
    let choose = |app: &mut TestApp| {
        app.find("switch 'Automatic'").click();
        moves(app, "switch")
    };
    assert!(!moves(&mut app, "still"));
    assert!(choose(&mut app));
    let mut theme = Theme::light();
    theme.motion.color = Motion::NONE;
    of.theme.set(theme.clone());
    app.advance(Duration::ZERO);
    assert!(choose(&mut app), "the thumb still slides");
    theme.motion.slide = Motion::NONE;
    of.theme.set(theme);
    app.advance(Duration::ZERO);
    assert!(!choose(&mut app));
}

struct Busy;

impl Component for Busy {
    type State = ();

    fn init(&self, _: &mut InitCx) {}

    fn view(&self, _: &(), _: &mut ViewCx) -> Element {
        row([meter(None).width(100.0)]).padding(8.0)
    }
}

#[test]
fn a_meter_that_does_not_know_goes_to_and_fro() {
    let mut app = open(Busy, 120.0, 30.0);
    assert_eq!(app.find("meter").value(), None);
    let shot = |app: &mut TestApp, name: &str| {
        let path = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("meter-{name}.png"));
        app.snapshot(&path);
        std::fs::read(path).unwrap()
    };
    let out = shot(&mut app, "out");
    let mut later = |ms, name| {
        app.advance(Duration::from_millis(ms));
        shot(&mut app, name)
    };
    let there = later(550, "there");
    assert_ne!(out, there);
    assert_eq!(
        out,
        later(550, "turning"),
        "it is out of sight at both ends"
    );
    let back = later(550, "back");
    assert!(
        back != out && back != there,
        "its tail is on the other side"
    );
    assert_eq!(out, later(550, "again"));
    app.set_reduced_motion(true);
    app.advance(Duration::from_millis(550));
    assert_eq!(shot(&mut app, "reduced"), there, "it moves the same");
}

struct Barred(State<Theme>);

impl Component for Barred {
    type State = ();

    fn init(&self, _: &mut InitCx) {}

    fn view(&self, _: &(), cx: &mut ViewCx) -> Element {
        let theme = cx.read(&self.0);
        cx.provide(theme.clone());
        let device = item("Device")
            .access_key('v')
            .submenu([item("Pair").shortcut("mod-shift-p")]);
        let menus = standard_menus()
            .with(action::Save)
            .with(action::Settings)
            .menu(device);
        column([menu_bar(menus), text_field("words").label("field")])
            .align(Align::Start)
            .text_style(theme.text)
            .background(theme.colors.surface)
            .foreground(theme.colors.ink)
            .on_action(|_: &action::Save, _| {})
    }
}

fn show_barred() -> (TestApp, State<Theme>) {
    let theme = state(Theme::dark());
    let shown = theme.clone();
    let app = TestApp::start(move |app| {
        load_fonts(app).unwrap();
        app.open(window("Test", Barred(shown)).size(420.0, 260.0));
    });
    (app, theme)
}

#[test]
fn a_menu_bar_is_in_the_window_only_where_the_system_has_no_place_for_it() {
    let (mut app, theme) = show_barred();
    app.set_has_system_menu_bar(true);
    assert_eq!(app.find("'field'").frame().y, 0.0);
    app.set_has_system_menu_bar(false);
    assert_eq!(app.find("'field'").frame().y, 22.0);
    theme.update(|theme| theme.menu_bar.item = style().height(30.0));
    assert_eq!(app.find("menu-item 'File'").frame().height, 30.0);
    assert_eq!(app.find("'field'").frame().y, 30.0);
}

#[test]
fn menus_of_the_bar_show_keys() {
    let (mut app, _) = show_barred();
    app.set_has_system_menu_bar(false);
    app.find("menu-item 'File'").click();
    let keys = if cfg!(target_os = "macos") {
        "⌘S"
    } else {
        "Ctrl+S"
    };
    assert_eq!(app.count(&format!("text '{keys}'")), 1);
    app.find("menu-item 'Device'").hover();
    let given = if cfg!(target_os = "macos") {
        "⇧⌘P"
    } else {
        "Ctrl+Shift+P"
    };
    assert_eq!(app.count(&format!("text '{given}'")), 1);
}

struct Titled(bool);

impl Component for Titled {
    type State = ();

    fn init(&self, _: &mut InitCx) {}

    fn view(&self, _: &(), cx: &mut ViewCx) -> Element {
        let theme = Theme::light();
        cx.provide(theme.clone());
        let mut bar = title_bar("Kit").trailing([button("Share").on_press(|_| {})]);
        if self.0 {
            bar = bar.menu(standard_menus());
        }
        column([bar.label("bar"), text_field("").label("field")]).text_style(theme.text)
    }
}

fn show_titled(height: f32, menus: bool, controls: Controls) -> TestApp {
    let mut app = TestApp::start(move |app| {
        load_fonts(app).unwrap();
        let titled = window("Test", Titled(menus)).size(420.0, 260.0);
        app.open(titled.hidden_title_bar(height));
    });
    app.set_has_system_menu_bar(false);
    app.set_controls(controls);
    app
}

#[test]
fn a_title_is_as_far_from_the_side_as_from_the_top() {
    for (height, most) in [(32.0, 19.0), (44.0, 19.0), (80.0, 19.0)] {
        let mut app = show_titled(height, false, Controls::default());
        let title = app.find("text 'Kit'").frame();
        assert_eq!(app.find("'field'").frame().y, height);
        assert!((title.x - title.y.min(most)).abs() < 0.01, "{title:?}");
        assert!((title.y - (height - title.height) / 2.0).abs() < 0.01);
    }
    let controls = Controls {
        leading: 72.0,
        trailing: 0.0,
    };
    let mut app = show_titled(44.0, false, controls);
    assert_eq!(app.find("text 'Kit'").frame().x, 72.0);
    let controls = Controls {
        leading: 0.0,
        trailing: 138.0,
    };
    let mut app = show_titled(44.0, false, controls);
    let share = app.find("button 'Share'").frame();
    assert!(share.x + share.width < 420.0 - 138.0);
}

#[test]
fn a_title_bar_shows_menus_in_place_of_what_is_in_it() {
    let mut app = show_titled(44.0, true, Controls::default());
    let menu = app.find("button 'Menu'").frame();
    assert_eq!((menu.x, menu.y), (11.0, 11.0));
    assert!(app.find("text 'Kit'").frame().x > menu.x + menu.width);
    app.find("button 'Menu'").click();
    let file = app.find("menu-item 'File'");
    let frame = file.frame();
    assert_eq!((frame.x, frame.y), (11.0, 11.0));
    assert!(app.find("menu-item 'File'").is("open"));
    assert_eq!(app.count("text 'Kit'") + app.count("button 'Share'"), 0);
    app.find("'field'").click();
    assert_eq!(app.count("text 'Kit'") + app.count("button 'Share'"), 2);

    app.set_has_system_menu_bar(true);
    assert_eq!(app.count("button 'Menu'"), 0);
    assert_eq!(app.count("menu-item 'File'"), 1);
}

#[test]
fn a_menu_of_a_field_shows_the_keys_there_are() {
    let (mut app, _) = show_barred();
    app.find("'field'").secondary_click();
    let keys = if cfg!(target_os = "macos") {
        "⌘C"
    } else {
        "Ctrl+C"
    };
    assert_eq!(app.count(&format!("text '{keys}'")), 1);
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Shows {
    Meter,
    Switch(bool),
    Segmented,
}

struct Exchanged(State<Shows>);

impl Component for Exchanged {
    type State = ();

    fn init(&self, _: &mut InitCx) {}

    fn view(&self, _: &(), cx: &mut ViewCx) -> Element {
        let shown: Element = match cx.read(&self.0) {
            Shows::Meter => meter(1.0),
            Shows::Switch(on) => switch(on).on_change(|_, _| {}).label("Part"),
            Shows::Segmented => segmented(0, [choice(0, "One"), choice(1, "Two")])
                .on_change(|_, _| {})
                .label("Part"),
        };
        row([shown]).padding(8.0)
    }
}

#[test]
fn a_part_does_not_go_on_from_one_of_another_type() {
    let picture = |app: &mut TestApp| {
        let path = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("exchanged.png");
        app.snapshot(&path);
        std::fs::read(path).unwrap()
    };
    let show = |shows| {
        let shown = state(shows);
        let mut app = open(Exchanged(shown.clone()), 200.0, 50.0);
        picture(&mut app);
        (app, shown)
    };
    for (from, to) in [
        (Shows::Meter, Shows::Switch(true)),
        (Shows::Switch(true), Shows::Segmented),
    ] {
        let (mut app, shown) = show(from);
        shown.set(to);
        app.advance(Duration::ZERO);
        assert!(
            picture(&mut app) == picture(&mut show(to).0),
            "{from:?} {to:?}"
        );
    }

    let (mut app, shown) = show(Shows::Switch(false));
    app.key("tab");
    shown.set(Shows::Switch(true));
    app.advance(Duration::ZERO);
    let first = picture(&mut app);
    assert!(app.find("'Part'").is("focused"));
    app.advance(Duration::from_secs(1));
    assert!(picture(&mut app) != first, "it slides");
    shown.set(Shows::Segmented);
    assert_eq!(app.count("focused"), 0);
}

/// Parts that show `name`, on or off.
struct Named {
    name: SharedText,
    disabled: bool,
}

impl Component for Named {
    type State = ();

    fn init(&self, _: &mut InitCx) {}

    fn view(&self, _: &(), _: &mut ViewCx) -> Element {
        let (name, disabled) = (&self.name, self.disabled);
        let choices = || [choice(0, name), choice(1, "Other")];
        let parts: [Element; 9] = [
            button(name).on_press(|_| {}).disabled(disabled),
            checkbox(name, true).disabled(disabled),
            radio_group(0, choices()).disabled(disabled),
            segmented(0, choices()).disabled(disabled),
            select(0, choices()).disabled(disabled),
            select(2, choices()).placeholder(name).disabled(disabled),
            tabs(0, [tab(0, name).disabled(disabled)]).into_element(),
            text_field("").placeholder(name).disabled(disabled),
            text_area("").placeholder(name).disabled(disabled),
        ];
        column(parts).align(Align::Start).gap(4.0).padding(8.0)
    }
}

#[test]
fn parts_of_a_name_lose_their_colors_where_it_is_disabled() {
    let picture = |of: lorius_ui::Span, disabled, file: &str| {
        let name = rich_text([span("Delete "), of]).into_text();
        let mut app = open(Named { name, disabled }, 240.0, 420.0);
        assert_eq!(app.count("button 'Delete it'"), 1);
        assert_eq!(app.count("text-input 'Delete it'"), 1);
        let path = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(file);
        app.snapshot(&path);
        std::fs::read(path).unwrap()
    };
    let colored = || {
        let red = Color::rgb(0xff0000);
        span("it").foreground(red).background(red.alpha(0.2))
    };
    let on = picture(colored(), false, "named-colored.png");
    assert!(on != picture(span("it"), false, "named.png"));
    let off = picture(span("it"), true, "named-off.png");
    assert!(off == picture(colored(), true, "named-colored-off.png"));
    assert!(off != picture(colored().underline(), true, "named-underlined-off.png"));
}

struct Plain;

impl Component for Plain {
    type State = ();

    fn init(&self, _: &mut InitCx) {}

    fn view(&self, _: &(), _: &mut ViewCx) -> Element {
        row([button("Plain").on_press(|_| {})]).padding(8.0)
    }
}

#[test]
fn fonts_load() {
    TestApp::start(|app| {
        load_fonts(app).unwrap();
        app.open(window("Test", Plain));
    });
}
