/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

//! The parts of lorius-kit, and what a theme changes of them.

use lorius::kit::{
    Theme, TooltipExt, actions, alert, badge, button, button_group, checkbox, choice, copy_menu,
    dialog, divider, float, heading, icons, list_row, menu, meter, radio_group, segmented, select,
    slider, split, switch, tab, table, tabs, text_area, text_field, title_bar,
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

#[derive(Clone, PartialEq)]
struct Device {
    id: u32,
    name: String,
    by: &'static str,
}

impl Keyed for Device {
    type Key = u32;

    fn key(&self) -> u32 {
        self.id
    }
}

fn devices() -> Vec<Device> {
    let device = |(id, (name, by)): (u32, (&str, _))| Device {
        id,
        name: name.into(),
        by,
    };
    let all = [
        ("Sensor A", "USB"),
        ("Sensor B", "USB"),
        ("Motor", "Serial"),
        ("Camera", "Network"),
        ("Printer", "Network"),
        ("Spare", "Serial"),
    ];
    (0..).zip(all).map(device).collect()
}

#[derive(Clone, PartialEq)]
struct Document {
    id: u32,
    name: String,
    kind: &'static str,
    kilobytes: u32,
    /// In days.
    age: u32,
}

impl Keyed for Document {
    type Key = u32;

    fn key(&self) -> u32 {
        self.id
    }
}

fn documents(sort: &Sort<&str>) -> Vec<Document> {
    let kinds = ["Text", "Image", "Sound", "Archive"];
    let document = |id: u32| Document {
        id,
        name: format!("Document {id}"),
        kind: kinds[id as usize % kinds.len()],
        kilobytes: id * 7919 % 5000 + 1,
        age: id * 31 % 90,
    };
    let mut all: Vec<Document> = (1..=200).map(document).collect();
    match sort.column {
        "kind" => all.sort_by_key(|document| document.kind),
        "size" => all.sort_by_key(|document| document.kilobytes),
        "edited" => all.sort_by_key(|document| document.age),
        _ => {}
    }
    if sort.order == SortOrder::Descending {
        all.reverse();
    }
    all
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Page {
    Home,
    File(u32),
}

#[derive(Clone, PartialEq)]
struct File {
    page: Page,
    name: String,
    unsaved: bool,
}

impl File {
    fn new(id: u32, name: &str, unsaved: bool) -> Self {
        Self {
            page: Page::File(id),
            name: name.into(),
            unsaved,
        }
    }
}

fn files() -> Vec<File> {
    let home = File {
        page: Page::Home,
        name: "Home".into(),
        unsaved: false,
    };
    vec![
        home,
        File::new(1, "main.rs", false),
        File::new(2, "Notes", true),
        File::new(3, "A name too long to show all of it", false),
    ]
}

/// The files open and the one shown.
#[derive(Clone)]
struct Files {
    open: State<Vec<File>>,
    active: State<Page>,
    added: State<u32>,
}

impl Files {
    fn new() -> Self {
        Self {
            open: state(files()),
            active: state(Page::File(1)),
            added: state(3),
        }
    }

    fn add(&self) {
        self.added.update(|n| *n += 1);
        let file = File::new(
            self.added.get(),
            &format!("File {}", self.added.get()),
            true,
        );
        self.active.set(file.page);
        self.open.update(|open| open.push(file));
    }

    /// Goes to the file after the one closed, or else before it.
    fn close(&self, page: Page) {
        let mut open = self.open.get();
        let Some(at) = open.iter().position(|file| file.page == page) else {
            return;
        };
        open.remove(at);
        if self.active.get() == page {
            let next = open[..].get(at).or(open.last()).map(|file| file.page);
            self.active.set(next.unwrap_or(Page::Home));
        }
        self.open.set(open);
    }

    fn put(&self, page: Page, before: Option<Page>) {
        self.open.update(|open| {
            let Some(from) = open.iter().position(|file| file.page == page) else {
                return;
            };
            let file = open.remove(from);
            let to = before.and_then(|before| open.iter().position(|file| file.page == before));
            open.insert(to.unwrap_or(open.len()), file);
        });
    }

    fn step(&self, by: isize) {
        let (open, active) = (self.open.get(), self.active.get());
        if let Some(at) = open.iter().position(|file| file.page == active) {
            let next = (at as isize + by).rem_euclid(open.len() as isize);
            self.active.set(open[next as usize].page);
        }
    }
}

struct Kit;

struct KitState {
    devices: State<Vec<Device>>,
    chosen: State<Selection<u32>>,
    columns: State<Vec<ColumnState<&'static str>>>,
    sort: State<Sort<&'static str>>,
    picked: State<Selection<u32>>,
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
    notes: State<String>,
    level: State<f32>,
    steps: State<f32>,
    grabbed: State<bool>,
    panes: State<Vec<PaneState>>,
    renaming: WindowHandle,
    exporting: WindowHandle,
    files: Files,
}

impl KitState {
    fn menus(&self) -> Menus {
        Menus {
            pinned: self.pinned.clone(),
            pressed: self.pressed.clone(),
        }
    }

    fn menu_bar(&self, cx: &mut ViewCx) -> StandardMenus {
        let choose = |name: &'static str| {
            let pressed = self.pressed.clone();
            item(name).on_choose(move |_| pressed.set(format!("{name} was chosen")))
        };
        let roomy = self.roomy.clone();
        let device = item("Device").access_key('d').submenu([
            choose("Connect").access_key('c'),
            item("Baud Rate")
                .access_key('b')
                .submenu([choose("9600"), choose("115200")]),
        ]);
        standard_menus()
            .with(action::New)
            .with(action::Open)
            .with(action::Save)
            .with(action::Print)
            .after(action::Save, [choose("Export…").access_key('e')])
            .before(
                action::ToggleFullScreen,
                [item("Roomy")
                    .access_key('r')
                    .checked(cx.read(&self.roomy))
                    .on_choose(move |_| roomy.update(|on| *on = !*on))],
            )
            .menu(device)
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
            devices: state(devices()),
            chosen: state(Selection::multiple()),
            columns: state(Vec::new()),
            sort: state(Sort {
                column: "name",
                order: SortOrder::Ascending,
            }),
            picked: state(Selection::multiple()),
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
            notes: state(
                "Lines break where they have no more room.\nEnter starts a new one.".into(),
            ),
            level: state(40.0),
            steps: state(3.0),
            grabbed: state(false),
            panes: state([150.0, 1.0, 120.0].map(PaneState::new).to_vec()),
            renaming: WindowHandle::new(),
            exporting: WindowHandle::new(),
            files: Files::new(),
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
        let (next, previous) = (s.files.clone(), s.files.clone());
        let (new, notes) = (s.files.clone(), s.notes.clone());
        let (opened, saved, about) = (s.pressed.clone(), s.pressed.clone(), s.pressed.clone());
        column([
            title_bar("Kit")
                .menu(s.menu_bar(cx))
                .background(theme.colors.surface),
            divider(),
            scroll(Direction::Column, self.parts(s, &theme, cx))
                .padding(16.0)
                .grow(1.0)
                .basis(0.0),
        ])
        .text_style(theme.text)
        .background(theme.colors.surface)
        .foreground(theme.colors.ink)
        .selection(theme.colors.selection())
        .on_action(move |_: &action::NextTab, _| next.step(1))
        .on_action(move |_: &action::PreviousTab, _| previous.step(-1))
        .on_action(move |_: &action::New, _| new.add())
        .on_action(move |_: &action::Open, cx| {
            cx.open(open_files(&opened));
        })
        .on_action(move |_: &action::Save, cx| {
            cx.open(save_notes(&notes, &saved));
        })
        .on_action(move |_: &action::About, _| about.set("About was chosen".into()))
    }
}

fn make_roomy(theme: &mut Theme) {
    theme.set_text_size(13.5);
    theme.gap = 10.0;
    theme.control = style().height(32.0).radius(7.0).padding_xy(13.0, 0.0);
    theme.button = style().padding_xy(15.0, 0.0);
    theme.segmented.item = style().padding_xy(13.0, 0.0).radius(5.0);
    theme.button_group.item = style().radius(5.0);
    theme.tabs.all.tab = style().padding_xy(14.0, 0.0);
    theme.tabs.all.fill = style().radius(6.0);
    theme.tabs.joined.fill = style().radius(0.0);
    theme.menu.item = style().height(28.0).padding_xy(9.0, 0.0).radius(5.0);
    theme.row = 32.0;
    theme.list_row = style().padding_xy(10.0, 0.0).gap(8.0).radius(6.0);
    theme.dialog.whole = style().padding(22.0);
    theme.dialog.actions = style().padding_insets(Insets {
        top: 12.0,
        ..Insets::ZERO
    });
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
        let (typed, delayed, noted) = (s.name.clone(), s.delay.clone(), s.notes.clone());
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
            part(
                "Group",
                theme,
                [
                    button_group([
                        button("")
                            .icon(icons::PLAYER_PLAY)
                            .label("Play")
                            .on_press(press("Play")),
                        button("")
                            .icon(icons::PLAYER_STOP)
                            .label("Stop")
                            .on_press(|_| {})
                            .disabled(true),
                        divider(),
                        button("")
                            .icon(icons::PIN)
                            .label("Pinned")
                            .selected(cx.read(&s.pinned))
                            .on_press({
                                let pinned = s.pinned.clone();
                                move |_| pinned.update(|on| *on = !*on)
                            }),
                        button("").icon(icons::DOTS).label("More to do").drop_down({
                            let of = s.menus();
                            move |cx| menu(of.items(cx))
                        }),
                    ]),
                    button_group([
                        button("Undo").on_press(press("Undo")),
                        button("Redo").on_press(press("Redo")),
                    ]),
                ],
            ),
            divider(),
            self.tabs(s, theme, cx),
            divider(),
            self.list(s, theme, cx),
            self.table(s, theme, cx),
            self.split(s, theme, cx),
            self.dialogs(s, theme),
            self.pickers(s, theme),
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
                "Text",
                theme,
                [
                    text_area(cx.read(&s.notes))
                        .placeholder("Notes")
                        .max_lines(6)
                        .on_change(move |text, _| noted.set(text.into()))
                        .on_submit(press("Mod-Enter"))
                        .scrollbar(theme.colors.ink_faint)
                        .width(220.0),
                    column([
                        text("Sensor A").into_element(),
                        text("This text can be selected and copied, together with the line above.")
                            .foreground(theme.colors.ink_secondary)
                            .into_element(),
                    ])
                    .selectable()
                    .context_menu(copy_menu)
                    .width(190.0),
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
            self.pointers(s, theme, cx),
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
                    meter(None).label("busy").width(120.0),
                ],
            ),
            divider(),
            self.choices(s, theme),
        ])
        .gap(theme.gap * 2.0)
    }

    fn list(&self, s: &KitState, theme: &Theme, cx: &mut ViewCx) -> Element {
        let selection = cx.read(&s.chosen);
        let (setting, opened) = (s.chosen.clone(), s.pressed.clone());
        let (all, chosen) = (s.devices.clone(), s.chosen.clone());
        let faint = theme.colors.ink_faint;
        let list = collection(
            cx.read(&s.devices),
            ListLayout::rows(theme.row).gap(1.0),
            move |device, _| {
                let (all, chosen) = (all.clone(), chosen.clone());
                list_row([
                    icon(icons::DEVICE_DESKTOP),
                    text(&device.name).max_lines(1).grow(1.0),
                    text(device.by).foreground(faint),
                ])
                .context_menu(move |cx| {
                    let count = cx.read(&chosen).len();
                    let (all, chosen) = (all.clone(), chosen.clone());
                    menu([item(format!("Delete {count}…"))
                        .danger()
                        .on_choose(move |cx| ask_to_delete(count, &all, &chosen, cx))])
                })
            },
        )
        .on_select(&selection, move |next, _| setting.set(next))
        .on_open(move |id, _| opened.set(format!("Device {id} was opened")))
        .label("Devices")
        .padding(5.0)
        .height(theme.row * 4.5)
        .width(230.0)
        .border(1.0, theme.colors.line)
        .scrollbar(theme.colors.ink_faint);
        let count = format!("{} selected", selection.len());
        part(
            "List",
            theme,
            [list, text(count).foreground(theme.colors.ink_secondary)],
        )
    }

    fn table(&self, s: &KitState, theme: &Theme, cx: &mut ViewCx) -> Element {
        let (columns, sorting) = (s.columns.clone(), s.sort.clone());
        let (picked, opened) = (s.picked.clone(), s.pressed.clone());
        let sort = cx.read(&s.sort);
        let faint = theme.colors.ink_secondary;
        let line = move |words: &str| text(words).max_lines(1).foreground(faint);
        let table = table(
            documents(&sort),
            &cx.read(&s.columns),
            [
                table_column("name", "Name", |of: &Document, _| {
                    text(&of.name).max_lines(1)
                })
                .width(160.0)
                .grow(1.0)
                .pinned()
                .sortable(),
                table_column("kind", "Kind", move |of: &Document, _| line(of.kind))
                    .width(90.0)
                    .sortable()
                    .hideable(),
                table_column("size", "Size", move |of: &Document, _| {
                    line(&format!("{} KB", of.kilobytes))
                })
                .width(80.0)
                .justify(Justify::End)
                .sortable_from(SortOrder::Descending)
                .hideable(),
                table_column("edited", "Edited", move |of: &Document, _| {
                    line(&format!("{} days ago", of.age))
                })
                .width(110.0)
                .sortable()
                .hideable(),
            ],
        )
        .sorted(sort)
        .on_sort(move |sort, _| sorting.set(sort))
        .on_columns_change(move |next, _| columns.set(next))
        .on_select(&cx.read(&s.picked), move |next, _| picked.set(next))
        .on_open(move |id, _| opened.set(format!("Document {id} was opened")))
        .label("Documents")
        .size(480.0, theme.row * 7.5)
        .border(1.0, theme.colors.line);
        part("Table", theme, [table])
    }

    fn split(&self, s: &KitState, theme: &Theme, cx: &mut ViewCx) -> Element {
        let states = cx.read(&s.panes);
        let turn = |at: usize| {
            let panes = s.panes.clone();
            move |_: &mut EventCx| panes.update(|panes| panes[at].closed = !panes[at].closed)
        };
        let side = |children: Vec<Element>| column([]).children(children).gap(6.0).padding(8.0);
        let files = side(vec![
            button("Files")
                .icon(icons::FOLDER)
                .quiet()
                .on_press(turn(0)),
            text_field("").placeholder("Find"),
        ]);
        let strip = side(vec![
            button("")
                .icon(icons::FOLDER)
                .label("Show files")
                .quiet()
                .on_press(turn(0)),
        ]);
        let page = side(vec![
            text("Drag the lines, or click them twice."),
            row([button("Details")
                .selected(!states[2].closed)
                .on_press(turn(2))]),
        ]);
        let details = side(vec![text("Details").foreground(theme.colors.ink_secondary)]);
        let change = s.panes.clone();
        let split = split(
            Direction::Row,
            states,
            [
                pane(files)
                    .min(100.0)
                    .max(220.0)
                    .grow(0.0)
                    .shrink(0.0)
                    .reset_to(150.0)
                    .when_collapsed(strip),
                pane(page).min(120.0),
                pane(details)
                    .min(80.0)
                    .grow(0.0)
                    .shrink(0.0)
                    .reset_to(120.0)
                    .when_collapsed(empty()),
            ],
        )
        .on_change(move |to, _| change.set(to.to_vec()))
        .label("panes")
        .size(480.0, 120.0)
        .border(1.0, theme.colors.line);
        part("Split", theme, [split])
    }

    fn dialogs(&self, s: &KitState, theme: &Theme) -> Element {
        let (name, delay, level) = (s.name.clone(), s.delay.clone(), s.level.clone());
        let pressed = s.pressed.clone();
        let (renaming, exporting) = (s.renaming.clone(), s.exporting.clone());
        part(
            "Dialog",
            theme,
            [
                button("Changes…").on_press(move |cx| {
                    cx.open(changes(&pressed));
                }),
                button("Rename…").on_press(move |cx| {
                    cx.open(rename(&name).modal().track(&renaming));
                }),
                button("Export…").on_press(move |cx| {
                    cx.open(export(&delay, &level).track(&exporting));
                }),
            ],
        )
    }

    fn pickers(&self, s: &KitState, theme: &Theme) -> Element {
        let (opened, listed, saved) = (s.pressed.clone(), s.pressed.clone(), s.pressed.clone());
        let notes = s.notes.clone();
        part(
            "Files",
            theme,
            [
                button("Open…").on_press(move |cx| {
                    cx.open(open_files(&opened));
                }),
                button("Choose a folder…").on_press(move |cx| {
                    cx.open(list_folder(&listed));
                }),
                button("Save the notes…").on_press(move |cx| {
                    cx.open(save_notes(&notes, &saved));
                }),
            ],
        )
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
                        button("Done").on_press(|cx| cx.close()),
                    ]);
                    float(content.gap(gap))
                }),
            ],
        )
    }

    fn pointers(&self, s: &KitState, theme: &Theme, cx: &mut ViewCx) -> Element {
        let ground = |name: &str, cursor: Cursor| {
            row([text(name)])
                .role("ground")
                .padding_xy(12.0, 8.0)
                .radius(4.0)
                .border(1.0, theme.colors.line)
                .cursor(cursor)
        };
        let edges = |cursors: [Cursor; 3], height: f32| {
            let [start, middle, end] = cursors;
            row([
                row([]).width(12.0).cursor(start),
                row([]).grow(1.0).cursor(middle),
                row([]).width(12.0).cursor(end),
            ])
            .height(height)
        };
        let frame = |grip| Cursor::ResizeFrame(grip);
        let grabbed = s.grabbed.clone();
        let grab = if cx.read(&s.grabbed) {
            Cursor::Grabbing
        } else {
            Cursor::Grab
        };
        column([
            part(
                "Pointer",
                theme,
                [
                    ground("Hand", Cursor::Hand),
                    ground("Crosshair", Cursor::Crosshair),
                    ground("Not allowed", Cursor::NotAllowed),
                    ground("Grab", grab).on_drag(move |drag, _| {
                        let ends = matches!(drag.phase, DragPhase::End | DragPhase::Cancel);
                        grabbed.set(!ends);
                    }),
                ],
            ),
            part(
                "Resize",
                theme,
                [
                    ground("Column", Cursor::ResizeColumn),
                    ground("Row", Cursor::ResizeRow),
                    column([
                        edges(
                            [
                                frame(Grip::TopLeft),
                                frame(Grip::Top),
                                frame(Grip::TopRight),
                            ],
                            12.0,
                        ),
                        edges([frame(Grip::Left), Cursor::Arrow, frame(Grip::Right)], 24.0),
                        edges(
                            [
                                frame(Grip::BottomLeft),
                                frame(Grip::Bottom),
                                frame(Grip::BottomRight),
                            ],
                            12.0,
                        ),
                    ])
                    .label("Frame")
                    .width(96.0)
                    .border(1.0, theme.colors.line),
                ],
            ),
        ])
        .gap(theme.gap * 2.0)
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
        let from_underlined = s.span.clone();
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
            part(
                "Underlined",
                theme,
                [
                    segmented(span, choices())
                        .underlined()
                        .label("Underlined")
                        .on_change(move |to, _| from_underlined.set(to)),
                    segmented(span, choices()).underlined().disabled(true),
                ],
            ),
        ])
        .gap(theme.gap * 2.0)
    }

    fn tabs(&self, s: &KitState, theme: &Theme, cx: &mut ViewCx) -> Element {
        let (open, active) = (cx.read(&s.files.open), cx.read(&s.files.active));
        let strip = || {
            let of_files = open.iter().map(|file| {
                let (page, files) = (file.page, s.files.clone());
                let shown = tab(page, &file.name);
                match page {
                    Page::Home => shown.icon(icons::HOME),
                    Page::File(_) => shown
                        .unsaved(file.unsaved)
                        .on_close(move |_| files.close(page)),
                }
            });
            let (choosing, moving) = (s.files.active.clone(), s.files.clone());
            tabs(active, of_files)
                .on_change(move |page, _| choosing.set(page))
                .on_reorder(move |page, before, _| moving.put(page, before))
        };
        let quiet = |shown: Icon, name: &str| button("").quiet().icon(shown).label(name);
        let (adding, stepping) = (s.files.clone(), s.files.clone());
        let shown = open.iter().find(|file| file.page == active);
        let shown = shown.map_or("Nothing is open", |file| &file.name);
        column([
            strip()
                .label("joined")
                .leading([
                    quiet(icons::CHEVRON_LEFT, "Previous tab").on_press(move |_| stepping.step(-1))
                ])
                .after([quiet(icons::PLUS, "New tab").on_press(move |_| adding.add())])
                .trailing([quiet(icons::DOTS, "All tabs").on_press(|_| {})]),
            row([text(shown).foreground(theme.colors.ink_secondary)]).padding(10.0),
            strip().underlined().label("underlined"),
            strip().filled().label("filled"),
        ])
        .gap(theme.gap)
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

fn ask_to_delete(
    count: usize,
    all: &State<Vec<Device>>,
    chosen: &State<Selection<u32>>,
    cx: &mut EventCx,
) {
    let (all, chosen) = (all.clone(), chosen.clone());
    let ask = alert(move |cx| {
        let theme = kit::theme(cx);
        let (all, chosen) = (all.clone(), chosen.clone());
        column([
            heading(format!("Delete {count} devices?")),
            text("What they recorded goes with them. This cannot be undone.")
                .foreground(theme.colors.ink_secondary),
            actions([
                button("Cancel").on_press(|cx| cx.close()),
                button("Delete").danger().on_press(move |cx| {
                    let gone = chosen.get();
                    all.update(|all| all.retain(|device| !gone.contains(&device.id)));
                    chosen.update(Selection::clear);
                    cx.close();
                }),
            ]),
        ])
        .gap(theme.gap)
    });
    cx.open(ask.width(300.0));
}

fn cancelled(told: &State<String>) -> impl Fn(&mut EventCx) + 'static {
    let told = told.clone();
    move |_| told.set("No file was chosen".into())
}

fn open_files(told: &State<String>) -> FilePicker {
    let on_cancel = cancelled(told);
    let told = told.clone();
    file_picker(move |files, cx| {
        let of = files.len();
        for file in files {
            let (told, name) = (told.clone(), file.name());
            file.read(cx, move |bytes, _| {
                told.set(match bytes {
                    Ok(bytes) => format!("{name}, 1 of {of}, has {} bytes", bytes.len()),
                    Err(e) => format!("{name}: {e}"),
                });
            });
        }
    })
    .multiple()
    .filter(extensions("Text", ["txt", "md"]))
    .filter(extensions("Images", ["png", "jpg"]))
    .title("Tells how long files are")
    .on_cancel(on_cancel)
}

fn list_folder(told: &State<String>) -> FilePicker {
    let on_cancel = cancelled(told);
    let told = told.clone();
    file_picker(move |folders, cx| {
        for folder in folders {
            let (told, name) = (told.clone(), folder.name());
            folder.entries(cx, move |entries, _| {
                told.set(match entries {
                    Ok(entries) => format!("{name} has {} entries", entries.len()),
                    Err(e) => format!("{name}: {e}"),
                });
            });
        }
    })
    .filter(folders())
    .confirm_label("Choose")
    .on_cancel(on_cancel)
}

fn save_notes(notes: &State<String>, told: &State<String>) -> SavePicker {
    let on_cancel = cancelled(told);
    let (notes, told) = (notes.clone(), told.clone());
    save_picker("Notes.txt", move |file, cx| {
        let (told, name) = (told.clone(), file.name());
        file.write(notes.get(), cx, move |written, _| {
            told.set(match written {
                Ok(()) => format!("{name} was saved"),
                Err(e) => format!("{name}: {e}"),
            });
        });
    })
    .modal()
    .filter(extensions("Text", ["txt"]))
    .filter(extensions("Markdown", ["md"]))
    .on_cancel(on_cancel)
}

fn changes(pressed: &State<String>) -> Alert {
    let pressed = pressed.clone();
    let ask = alert(move |cx| {
        let theme = kit::theme(cx);
        let answer = |name: &'static str| {
            let pressed = pressed.clone();
            button(name).on_press(move |cx| {
                pressed.set(format!("{name} was pressed"));
                cx.close();
            })
        };
        column([
            heading("Save the changes?"),
            text("The settings of “Sensor A” were changed.").foreground(theme.colors.ink_secondary),
            actions([answer("Cancel"), answer("Save").primary()]).leading(answer("Don’t save")),
        ])
        .gap(theme.gap)
    });
    ask.width(330.0)
}

fn rename(name: &State<String>) -> Dialog {
    let (name, draft) = (name.clone(), state(name.get()));
    let content = move |cx: &mut ViewCx| {
        let theme = kit::theme(cx);
        let (typing, typed, name) = (draft.clone(), draft.clone(), name.clone());
        let draft = cx.read(&draft);
        let nothing = draft.is_empty();
        column([
            text_field(draft)
                .placeholder("New name")
                .on_change(move |text, _| typing.set(text.into())),
            text("It shows in the field of the window.").foreground(theme.colors.ink_faint),
            actions([
                button("Cancel").on_press(|cx| cx.close()),
                button("Rename")
                    .primary()
                    .disabled(nothing)
                    .on_press(move |cx| {
                        name.set(typed.get());
                        cx.close();
                    }),
            ]),
        ])
        .gap(theme.gap)
    };
    dialog("Rename", content).width(300.0)
}

fn export(delay: &State<String>, level: &State<f32>) -> Dialog {
    let (delay, level) = (delay.clone(), level.clone());
    let content = move |cx: &mut ViewCx| {
        let theme = kit::theme(cx);
        let (typing, sliding) = (delay.clone(), level.clone());
        let (first_delay, first_level) = (delay.clone(), level.clone());
        column([
            part(
                "Delay",
                &theme,
                [text_field(cx.read(&delay))
                    .placeholder("Delay of the export")
                    .trailing(text("ms"))
                    .on_change(move |text, _| typing.set(text.into()))
                    .width(120.0)],
            ),
            part(
                "Format",
                &theme,
                [select(0, [choice(0, "CSV"), choice(1, "JSON")])
                    .label("Format")
                    .width(120.0)],
            ),
            part(
                "Level",
                &theme,
                [slider(cx.read(&level), 0.0..=100.0)
                    .label("Level of the export")
                    .on_change(move |value, _| sliding.set(value))
                    .width(200.0)],
            ),
            actions([
                button("Cancel").on_press(|cx| cx.close()),
                button("Export").primary().on_press(|cx| cx.close()),
            ])
            .leading(button("Defaults").on_press(move |_| {
                first_delay.set("250".into());
                first_level.set(40.0);
            })),
        ])
        .gap(theme.gap)
    };
    dialog("Export", content).width(440.0)
}

fn main() -> lorius::gfx::Result<()> {
    run(|app| {
        if let Err(e) = kit::load_fonts(app) {
            eprintln!("fonts: {e}");
        }
        let kit = window("Kit", Kit)
            .size(660.0, 700.0)
            .min_size(480.0, 240.0)
            .hidden_title_bar(TITLE_BAR);
        app.open(kit)
    })
}
