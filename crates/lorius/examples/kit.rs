/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

//! The parts of lorius-kit, and what a theme changes of them.

use lorius::kit::{Theme, button, divider, icons, slider, text_field};
use lorius::*;

const TITLE_BAR: f32 = 44.0;
const LABELS: f32 = 84.0;
const HUES: [f32; 4] = [255.0, 150.0, 60.0, 330.0];

struct Kit;

struct KitState {
    appearance: State<Option<Appearance>>,
    roomy: State<bool>,
    hue: State<usize>,
    pressed: State<String>,
    name: State<String>,
    delay: State<String>,
    level: State<f32>,
    steps: State<f32>,
}

impl Component for Kit {
    type State = KitState;

    fn init(&self, _: &mut InitCx) -> KitState {
        KitState {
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
                        .on_press(press("Add")),
                    button("")
                        .icon(icons::DOTS)
                        .label("Options")
                        .quiet()
                        .on_press(press("Options")),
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
            self.choices(s, theme),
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
            .size(660.0, 440.0)
            .min_size(480.0, 240.0)
            .content_title_bar(TITLE_BAR);
        app.open(options, Kit)
    })
}
