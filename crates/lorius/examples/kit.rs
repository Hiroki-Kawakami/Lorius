/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

//! The parts of lorius-kit, and what a theme changes of them.

use lorius::kit::{
    Theme, TooltipExt, badge, button, checkbox, choice, divider, float, icons, menu, meter,
    radio_group, segmented, select, slider, switch, text_field,
};
use lorius::*;

const TITLE_BAR: f32 = 44.0;
const LABELS: f32 = 84.0;
const HUES: [f32; 4] = [255.0, 150.0, 60.0, 330.0];

#[derive(Clone, Copy, PartialEq)]
enum Span {
    Day,
    Week,
    Month,
}

struct Kit;

struct KitState {
    span: State<Span>,
    checked: State<[bool; 2]>,
    on: State<bool>,
    pinned: State<bool>,
    appearance: State<Option<Appearance>>,
    roomy: State<bool>,
    hue: State<usize>,
    pressed: State<String>,
    name: State<String>,
    delay: State<String>,
    level: State<f32>,
    steps: State<f32>,
}

impl KitState {
    fn menus(&self) -> Menus {
        Menus {
            pinned: self.pinned.clone(),
            pressed: self.pressed.clone(),
        }
    }
}

struct Menus {
    pinned: State<bool>,
    pressed: State<String>,
}

impl Menus {
    fn items(&self, cx: &mut ViewCx) -> Vec<MenuItem> {
        let choose = |name: &'static str| {
            let pressed = self.pressed.clone();
            item(name).on_choose(move |_| pressed.set(format!("{name} was chosen")))
        };
        let pinned = self.pinned.clone();
        vec![
            choose("Rename").shortcut("enter"),
            item("Pin")
                .checked(cx.read(&self.pinned))
                .on_choose(move |_| pinned.update(|on| *on = !*on)),
            item("Sort by").submenu([choose("Name"), choose("Date"), choose("Size")]),
            choose("Restore").disabled(true),
            separator(),
            choose("Export…")
                .shortcut("mod-shift-e")
                .icon(icons::DOWNLOAD),
            choose("Delete").icon(icons::TRASH).danger(),
        ]
    }
}

impl Component for Kit {
    type State = KitState;

    fn init(&self, _: &mut InitCx) -> KitState {
        KitState {
            span: state(Span::Week),
            checked: state([true, false]),
            on: state(true),
            pinned: state(true),
            appearance: state(None),
            roomy: state(false),
            hue: state(0),
            pressed: state("Nothing yet".into()),
            name: state("Filled in".into()),
            delay: state("250".into()),
            level: state(40.0),
            steps: state(3.0),
        }
    }

    fn view(&self, s: &KitState, cx: &mut ViewCx) -> Element {
        let system = cx.window().appearance;
        let system = cx.read(&system);
        let mut theme = Theme::of(cx.read(&s.appearance).unwrap_or(system));
        theme.set_accent(HUES[cx.read(&s.hue)]);
        if cx.read(&s.roomy) {
            make_roomy(&mut theme);
        }
        cx.provide(theme.clone());
        column([
            title_bar([text("Kit").grow(1.0)]).padding_xy(12.0, 0.0),
            divider(),
            scroll(Direction::Column, self.parts(s, &theme, cx))
                .padding(16.0)
                .grow(1.0)
                .basis(0.0),
        ])
        .text_style(theme.text)
        .background(theme.colors.surface)
        .foreground(theme.colors.ink)
    }
}

fn make_roomy(theme: &mut Theme) {
    theme.set_text_size(13.5);
    theme.gap = 10.0;
    theme.control = style().height(32.0).radius(7.0).padding_xy(13.0, 0.0);
    theme.button = style().padding_xy(15.0, 0.0);
    theme.segmented.item = style().padding_xy(13.0, 0.0).radius(5.0);
    theme.menu.item = style().height(28.0).padding_xy(9.0, 0.0).radius(5.0);
}

fn part<const N: usize>(label: &str, theme: &Theme, children: [Element; N]) -> Element {
    row([
        text(label)
            .width(LABELS)
            .foreground(theme.colors.ink_secondary),
        row(children).gap(theme.gap + 2.0).align(Align::Center),
    ])
    .align(Align::Center)
}

impl Kit {
    fn parts(&self, s: &KitState, theme: &Theme, cx: &mut ViewCx) -> Element {
        let press = |name: &'static str| {
            let pressed = s.pressed.clone();
            move |_: &mut EventCx| pressed.set(format!("{name} was pressed"))
        };
        let (typed, delayed) = (s.name.clone(), s.delay.clone());
        let (level, steps) = (cx.read(&s.level), cx.read(&s.steps));
        let (sliding, stepping) = (s.level.clone(), s.steps.clone());
        let delay = cx.read(&s.delay);
        let numeric = delay.parse::<u32>().is_ok();
        column([
            part(
                "Button",
                theme,
                [
                    button("Normal").on_press(press("Normal")),
                    button("Disabled").on_press(|_| {}).disabled(true),
                    button("Round").radius(16.0).on_press(press("Round")),
                ],
            ),
            part(
                "Primary",
                theme,
                [
                    button("Apply").primary().on_press(press("Apply")),
                    button("Disabled").primary().on_press(|_| {}).disabled(true),
                ],
            ),
            part(
                "Danger",
                theme,
                [
                    button("Delete").danger().on_press(press("Delete")),
                    button("Disabled").danger().on_press(|_| {}).disabled(true),
                ],
            ),
            part(
                "Quiet",
                theme,
                [
                    button("More").quiet().on_press(press("More")),
                    button("Disabled").quiet().on_press(|_| {}).disabled(true),
                    text(cx.read(&s.pressed))
                        .label("pressed")
                        .foreground(theme.colors.ink_secondary),
                ],
            ),
            part(
                "Icon",
                theme,
                [
                    button("Record")
                        .icon(icons::PLAYER_RECORD_FILLED)
                        .primary()
                        .on_press(press("Record")),
                    button("Save")
                        .icon(icons::DEVICE_FLOPPY)
                        .on_press(press("Save")),
                    button("")
                        .icon(icons::PLUS)
                        .label("Add")
                        .on_press(press("Add"))
                        .tooltip("Add another"),
                    button("")
                        .icon(icons::DOTS)
                        .label("Options")
                        .quiet()
                        .drop_down({
                            let of = s.menus();
                            move |cx| menu(of.items(cx))
                        })
                        .tooltip("More that can be done"),
                    button("")
                        .icon(icons::TRASH)
                        .label("Remove")
                        .on_press(|_| {})
                        .disabled(true),
                    icon(icons::FOLDER),
                    icon(icons::FOLDER_FILLED)
                        .size(24.0, 24.0)
                        .foreground(theme.colors.accent),
                ],
            ),
            divider(),
            part(
                "Field",
                theme,
                [
                    text_field("")
                        .placeholder("Empty")
                        .leading(icon(icons::SEARCH))
                        .width(112.0),
                    text_field(cx.read(&s.name))
                        .placeholder("Name")
                        .on_change(move |text, _| typed.set(text.into()))
                        .width(112.0),
                    text_field(delay)
                        .placeholder("Delay")
                        .invalid(!numeric)
                        .trailing(text("ms"))
                        .on_change(move |text, _| delayed.set(text.into()))
                        .width(80.0),
                    text_field("Disabled").disabled(true).width(90.0),
                ],
            ),
            part(
                "Slider",
                theme,
                [
                    slider(level, 0.0..=100.0)
                        .label("level")
                        .on_change(move |value, _| sliding.set(value))
                        .width(190.0),
                    text(format!("{level:.1}"))
                        .text_style(theme.mono)
                        .width(40.0),
                    slider(30.0, 0.0..=100.0).disabled(true).width(80.0),
                ],
            ),
            part(
                "In steps",
                theme,
                [
                    slider(steps, 0.0..=10.0)
                        .step(1.0)
                        .label("steps")
                        .on_change(move |value, _| stepping.set(value))
                        .width(190.0),
                    text(steps.to_string()).text_style(theme.mono).width(40.0),
                ],
            ),
            divider(),
            self.menus(s, theme),
            divider(),
            self.toggles(s, theme, cx),
            self.spans(s, theme, cx),
            divider(),
            part(
                "Badge",
                theme,
                [
                    badge("BETA"),
                    badge("Connected").ok(),
                    badge("Slow").warn(),
                    badge("Failed").danger(),
                ],
            ),
            part(
                "Meter",
                theme,
                [
                    meter(level / 100.0).label("level shown").width(190.0),
                    meter(1.0).width(80.0),
                ],
            ),
            divider(),
            self.choices(s, theme),
        ])
        .gap(theme.gap * 2.0)
    }

    fn menus(&self, s: &KitState, theme: &Theme) -> Element {
        let ground = |name: &str| {
            row([text(name)])
                .role("ground")
                .padding_xy(12.0, 8.0)
                .radius(4.0)
                .border(1.0, theme.colors.line)
        };
        let of = s.menus();
        let level = s.level.clone();
        part(
            "Click right",
            theme,
            [
                ground("A menu").context_menu(move |cx| menu(of.items(cx))),
                ground("Anything").context_menu(move |cx| {
                    let (shown, sliding) = (cx.read(&level), level.clone());
                    let gap = kit::theme(cx).gap;
                    let content = column([
                        text(format!("Level {shown:.0}")),
                        slider(shown, 0.0..=100.0)
                            .on_change(move |value, _| sliding.set(value))
                            .width(160.0),
                        button("Done").on_press(|cx| cx.close_popover()),
                    ]);
                    float(content.gap(gap))
                }),
            ],
        )
    }

    fn toggles(&self, s: &KitState, theme: &Theme, cx: &mut ViewCx) -> Element {
        let checked = cx.read(&s.checked);
        let check = |name: &str, at: usize| {
            let all = s.checked.clone();
            checkbox(name, checked[at]).on_change(move |on, _| all.update(|c| c[at] = on))
        };
        let (every, turned, pinned) = (s.checked.clone(), s.on.clone(), s.pinned.clone());
        column([
            part(
                "Checkbox",
                theme,
                [
                    checkbox("All", checked.contains(&true))
                        .mixed(checked.contains(&false))
                        .on_change(move |on, _| every.set([on; 2])),
                    check("Warnings", 0),
                    check("Errors", 1),
                    checkbox("Disabled", true).disabled(true),
                    checkbox("Disabled", false).disabled(true),
                ],
            ),
            part(
                "Switch",
                theme,
                [
                    switch(cx.read(&s.on))
                        .label("Automatic")
                        .on_change(move |on, _| turned.set(on)),
                    switch(true).label("Fixed on").disabled(true),
                    switch(false).label("Fixed off").disabled(true),
                    button("Pin")
                        .icon(icons::PIN)
                        .selected(cx.read(&s.pinned))
                        .on_press(move |_| pinned.update(|on| *on = !*on)),
                ],
            ),
        ])
        .gap(theme.gap * 2.0)
    }

    fn spans(&self, s: &KitState, theme: &Theme, cx: &mut ViewCx) -> Element {
        let span = cx.read(&s.span);
        let choices = || {
            [
                choice(Span::Day, "Day"),
                choice(Span::Week, "Week"),
                choice(Span::Month, "Month"),
            ]
        };
        let (from_group, from_segments) = (s.span.clone(), s.span.clone());
        let from_select = s.span.clone();
        column([
            part(
                "Select",
                theme,
                [
                    select(span, choices())
                        .label("Span")
                        .on_change(move |to, _| from_select.set(to))
                        .width(112.0),
                    select(0, (1..=40).map(|n| choice(n, format!("Channel {n}"))))
                        .placeholder("None")
                        .label("Channel"),
                    select(span, choices()).label("Fixed").disabled(true),
                ],
            ),
            part(
                "Radio",
                theme,
                [
                    radio_group(span, choices()).on_change(move |to, _| from_group.set(to)),
                    radio_group(span, choices()).disabled(true),
                ],
            ),
            part(
                "Segmented",
                theme,
                [
                    segmented(span, choices()).on_change(move |to, _| from_segments.set(to)),
                    segmented(
                        true,
                        [
                            choice(true, "").icon(icons::LIST).label("List"),
                            choice(false, "")
                                .icon(icons::LAYOUT_GRID)
                                .label("Grid")
                                .disabled(true),
                        ],
                    ),
                    segmented(span, choices()).disabled(true),
                ],
            ),
        ])
        .gap(theme.gap * 2.0)
    }

    fn choices(&self, s: &KitState, theme: &Theme) -> Element {
        let appear = |name: &str, appearance: Option<Appearance>| {
            let chosen = s.appearance.clone();
            button(name).on_press(move |_| chosen.set(appearance))
        };
        let space = |name: &str, roomy: bool| {
            let chosen = s.roomy.clone();
            button(name).on_press(move |_| chosen.set(roomy))
        };
        let hue = s.hue.clone();
        part(
            "Theme",
            theme,
            [
                appear("System", None),
                appear("Light", Some(Appearance::Light)),
                appear("Dark", Some(Appearance::Dark)),
                space("Compact", false),
                space("Roomy", true),
                button("Next accent")
                    .on_press(move |_| hue.update(|at| *at = (*at + 1) % HUES.len())),
            ],
        )
    }
}

fn main() -> lorius::gfx::Result<()> {
    run(|app| {
        if let Err(e) = kit::load_fonts(app) {
            eprintln!("fonts: {e}");
        }
        let options = window("Kit")
            .size(660.0, 700.0)
            .min_size(480.0, 240.0)
            .content_title_bar(TITLE_BAR);
        app.open(options, Kit)
    })
}
