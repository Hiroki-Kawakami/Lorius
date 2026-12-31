# lorius-kit

Buttons, text fields, menus, checkboxes and more with a look, on top of [lorius-ui](ui.md). It comes with `lorius` as `lorius::kit`, unless the default features are off.

```rust
use lorius::kit::{button, slider, text_field, theme};
use lorius::*;

fn view(&self, s: &Settings, cx: &mut ViewCx) -> Element {
    let theme = theme(cx);
    let (typed, level) = (s.name.clone(), s.level.clone());
    column([
        text_field(cx.read(&s.name))
            .placeholder("Name")
            .on_change(move |text, _| typed.set(text.into())),
        slider(cx.read(&s.level), 0.0..=100.0)
            .step(1.0)
            .on_change(move |value, _| level.set(value)),
        button("Apply").primary().on_press(|_| apply()),
    ])
    .gap(theme.gap)
    .padding(16.0)
    .text_style(theme.text)
    .background(theme.colors.surface)
    .foreground(theme.colors.ink)
}

fn main() -> lorius::gfx::Result<()> {
    run(|app| {
        if let Err(e) = kit::load_fonts(app) {
            eprintln!("fonts: {e}");
        }
        app.open(window("Settings", Main))
    })
}
```

`cargo run -p kit` shows every part and what a theme changes.

## Parts

What can be set on any element works on all of them too, with the same methods: `button("OK").radius(12.0)`.

| Part | What it is |
|---|---|
| `button` | `primary` for what is most likely wanted, `danger` for what cannot be undone, `quiet` for one without a box. `icon` shows one before the label; without a label, `button("")` is a square, and `label` has to name it. `on_press` runs on a click, a tap, Space and Enter. `selected` shows that what a plain or quiet one stands for is on |
| `button_group` | buttons in one box, for what belongs together, with a `divider` where one is wanted. Each has a face only while it is hovered, pressed or selected |
| `text_field` | `leading` and `trailing` put an icon or a unit inside, `invalid` marks it. It has a menu to cut, copy and paste, unless `context_menu` sets another. The rest is as on `text_input` |
| `text_area` | the same for many lines, at least three unless `min_lines` says so. The rest is as on the [`text_area`](ui.md#text-input) of lorius-ui |
| `copy_menu` | a menu to copy text that is [`selectable`](ui.md#selecting-text): `context_menu(copy_menu)`. The color of what is selected is `theme.colors.selection()`, to set on the root with `selection` |
| `slider` | a value in a range, any or by `step`. Arrow keys, Home and End move it |
| `checkbox` | on or off, with text beside it that can be pressed too. While it is checked, `mixed` shows that only some of what it stands for is |
| `switch` | on or off at once. Its thumb can be slid as well as pressed. `label` has to name it |
| `radio_group` | one of several, below each other |
| `segmented` | one of several, side by side in one box, or with a line under the one chosen when `underlined` |
| `tabs` | what is open, of which one shows, as [tabs](#tabs) |
| `select` | one of several, which show when it is pressed. `placeholder` shows while none is chosen |
| `list_row` | a line of a [list](#lists), with anything in it. Alone, `on_press` makes it a button |
| `table` | many items in rows and columns, as a [table](#tables) |
| `dialog` | a [dialog](#dialogs) to work in, with a title and the system's close button, around anything |
| `alert` | a [question or a notice](#dialogs) over the dimmed window, around anything |
| `heading` | what an alert asks or tells, above the rest of it |
| `actions` | the buttons at the end of a dialog or an alert |
| `menu` | what can be done, in a `context_menu` or a `drop_down` |
| `menu_bar` | the [menu bar](#menu-bars) of the window, or of the app where the system shows it |
| `title_bar` | the [title bar](#title-bars) of a window that has its content there, with a title and the menus |
| `float` | the same surface around anything else |
| `tooltip` | set on a part or any element: words that show when a mouse rests on it |
| `badge` | a word that marks what it is beside: plain, `ok`, `warn` or `danger` |
| `meter` | a bar filled from 0 to 1. With `None`, a short bar that fades toward its tail goes to and fro, past both ends, for what goes on without telling how far it is |
| `divider` | a line between regions, across the row or column it is in. `basis` makes it thicker |
| `split` | regions with lines between them that the user can move, made with `pane` as in [ui.md](ui.md#splits) |

Text fields, a slider and a meter need a width, or `grow`, where nothing stretches them.

The words that parts show can be a [`rich_text`](ui.md#text-with-parts-that-look-different) as well as a string: `button(rich_text([span("Delete "), span("main.rs").weight(600)]))`. Its colors go before those the part has for its text, but not while the part is disabled.

A part never changes its value by itself: it tells the new one to `on_change`, and shows what the view gives it next.

`radio_group`, `segmented` and `select` take the same choices, each with a value of the app's own:

```rust
segmented(cx.read(&s.span), [
    choice(Span::Day, "Day"),
    choice(Span::Week, "Week"),
    choice(Span::Month, "Month").disabled(true),
])
.on_change(move |to, _| span.set(to))
```

With `Option`s as the values, `None` chooses nothing. `choice(…).icon(…)` shows an icon, and without text, `label` names the choice. Tab goes to all of them at once, and the arrow keys choose. In a `select` they open the list, and Enter chooses there.

A checkbox for several things is checked while any of them is, and mixed while not all are. Pressing it while mixed asks for all:

```rust
checkbox("All", any).mixed(!all).on_change(move |on, _| set_every(on))
```

## Lists

`list_row` gives the items of a [collection](ui.md#collections) their height and the looks of being hovered, selected and focused:

```rust
collection(cx.read(&s.devices), ListLayout::rows(theme.row), |device, _| {
    list_row([icon(icons::USB), text(&device.name).grow(1.0), text(device.state())])
})
.on_select(&cx.read(&s.chosen), move |next, _| chosen.set(next))
```

What is selected is gray while the focus is elsewhere.

## Tables

`table` is that of [ui.md](ui.md#tables) with a look, and takes the same columns, made with `table_column`:

```rust
table(cx.read(&s.files), &cx.read(&s.columns), [
    table_column("name", "Name", |file: &File, _| text(&file.name).max_lines(1))
        .width(200.0)
        .grow(1.0)
        .sortable(),
    table_column("kind", "Kind", |file: &File, _| text(file.kind())).hideable(),
])
.sorted(cx.read(&s.sort))
.on_sort(move |by, _| sort.set(by))
.on_columns_change(move |to, _| columns.set(to))
.on_select(&cx.read(&s.chosen), move |next, _| chosen.set(next))
```

The rows are `theme.row` high, unless `rows` sets another layout, and look as a `list_row` does when hovered, selected or focused, from one side of the table to the other. An arrow in the heading shows how the rows are sorted. The menu of the headings hides and shows the columns that are `hideable`.

## Tabs

```rust
let mut open = vec![tab(Page::Home, "Home").icon(icons::HOME)];
open.extend(files.iter().map(|file| {
    tab(Page::File(file.id), &file.name)
        .unsaved(file.unsaved)
        .on_close(close(file.id))
}));
tabs(cx.read(&s.active), open)
    .on_change(move |page, _| active.set(page))
    .on_reorder(move |page, before, _| put(page, before))
    .after([button("").quiet().icon(icons::PLUS).label("New").on_press(add)])
```

The tab selected has the background `theme.colors.surface`, and so joins what is below the tabs where that has the same. `underlined` marks it with a line instead, and `filled` with the accent. For a few choices with nothing to open or close, `segmented(…).underlined()` is simpler.

A tab is as wide as its name, which is cut at 176 points. `max_width` changes that, and `min_width` lets the tab shrink for want of room. `on_close` gives it a button, which shows while the tab is selected or hovered, and `unsaved(true)` a dot before the name. The room for both is kept while they do not show; `unsaved(false)` keeps it for the dot.

A line shows where a dragged tab would go, and also what else the tabs take with `on_drop`, such as a tab of another window. `drop_effect` says what they refuse, and there no line shows. How tabs are chosen, dragged and scrolled, and what the keys do, is in [ui.md](ui.md#tabs). For tabs of another look, `tab_strip` there takes any elements.

## Dialogs

```rust
button("Delete…").on_press(move |cx| {
    let files = files.clone();
    cx.open(alert(move |_| {
        let files = files.clone();
        column([
            heading("Delete all files?"),
            text("This cannot be undone."),
            actions([
                button("Cancel").on_press(|cx| cx.close()),
                button("Delete").danger().on_press(move |cx| {
                    files.set(Vec::new());
                    cx.close();
                }),
            ]),
        ])
    }));
})
button("Export…").on_press(|cx| {
    cx.open(dialog("Export", |cx| export_form(cx)));
})
```

An `alert` is for what is small and has to be answered first: it stays in the middle of the dimmed window. A `dialog` is for what takes work, such as an export: it can be moved, and the window behind it still be used unless it is `modal()`. What is in them is up to the app. Both can be open for as long as a [state](ui.md#popovers-and-dialogs) says, too, and with `track`, pressing the button again brings the open one to the front instead of opening another.

`actions` lines the buttons up at the right, in the order given, on every system. `leading` puts one at the left, away from the others. Enter presses the `primary` one, wherever it stands and wherever the focus is; Space presses the one with the focus. A `danger` one is never pressed by Enter, so an alert that asks before something is lost has no `primary`. What else keys do is in [ui.md](ui.md#popovers-and-dialogs).

Both are as wide as what is in them, up to 440 points, unless `width` or `max_width` is set.

## Menus

What opens and closes them is in [ui.md](ui.md#menus-drop-downs-and-hints), and so is what an `item` can be:

```rust
row([...]).context_menu(move |_| menu([
    item("Rename").on_choose(move |_| rename()),
    separator(),
    item("Delete").icon(icons::TRASH).danger().on_choose(move |_| delete()),
]))
button("Options").drop_down(move |cx| float(options(cx)))
button("").icon(icons::PLUS).label("Add").tooltip("Add another").on_press(…)
```

Where any item can be checked, all leave room for the mark. An icon stands right before the text and moves only that, so items between two separators look best with icons on all of them or on none.

`theme.menus` decides what shows the menus that parts have by themselves, such as that of a text field. It is `menu` unless set. `Menus::new` takes a function from the items to a `Flyout`, for menus drawn by something else.

## Menu bars

A window with a [title bar](#title-bars) of its own gives the menus to that. Any other has a `menu_bar` at the top of its view:

```rust
column([
    menu_bar(standard_menus().with(action::Save).with(action::Settings)),
    page,
])
.on_action(move |_: &action::Save, _| save())
.on_action(move |_: &action::Settings, cx| show_settings(cx))
```

On macOS, the system shows the menus at the top of the screen, and the element takes no room. On Windows, they show where the element is. The app writes them once: what `standard_menus` has and how to change it is in [ui.md](ui.md#menu-bars), and so is what keys do.

For a menu bar that looks different on Windows, choose with `cfg`: `window_menu_bar` and `drop_down` of lorius-ui are what to make one of.

## Title bars

`title_bar` goes over the whole width at the top of a window opened with `hidden_title_bar(height)`:

```rust
column([
    title_bar("Notes")
        .menu(standard_menus().with(action::Save))
        .trailing([button("Share").on_press(|cx| share(cx))])
        .background(theme.colors.surface),
    divider(),
    page,
])
```

`leading` puts elements before the title, `trailing` at the end. What comes first is as far from the side as from the top, but at most 19 points, or follows the window buttons where they are on that side.

On Windows, `menu` puts a button at the start. A press on it shows the titles of the menus in place of all else in the bar but the window buttons, and opens the first. F10 and Alt show them too. They go away once a choice is made, with Escape or with a click elsewhere.

It draws no background and no line below it. It needs a background where the window can be in full screen on macOS, as it [moves over the content](ui.md#title-bars) there.

For content that goes up to the top of the window, such as a sidebar, or a bar with something else in it, make one of the parts of [lorius-ui](ui.md#title-bars): its `title_bar` is a row without a look. There, a menu bar on Windows can be a single button:

```rust
window_menu_bar(standard_menus(), |item| row([text(&item.text)]), menu)
    .as_button(button("").icon(icons::MENU).quiet())
```

## Themes

Parts follow the system between light and dark. To change something, change a `Theme` and provide it in a component above them:

```rust
let system = cx.window().appearance;
let mut theme = Theme::of(cx.read(&system));
theme.set_accent(150.0);
theme.set_text_size(13.5);
theme.control = style().height(32.0).radius(7.0);
theme.button = style()
    .padding_xy(15.0, 0.0)
    .when(Condition::HOVERED, |v| v.background(hover));
cx.provide(theme);
```

`Theme::light()` and `Theme::dark()` stay as they are whatever the system does. `theme(cx)` gives the theme in force, in an `Rc`, for elements of one's own. To change only some of it for what is below, change a clone:

```rust
let mut theme = Theme::clone(&theme(cx));
theme.set_accent(25.0);
cx.provide(theme);
```

Parts move the same when the user asks the system for [less motion](ui.md#motion). To leave some of it out then, change `motion`:

```rust
let reduced = cx.window().reduced_motion;
if cx.read(&reduced) {
    theme.motion.slide = Motion::NONE;
    theme.motion.dialog = Motion::NONE;
}
```

| Field | Meaning |
|---|---|
| `colors` | by role. `set_accent` sets both accents from a hue of OKLCH in degrees, so that white text on them can be read at any |
| `gloss` | the faces, lines and light that parts share |
| `text`, `mono`, `gap` | for the app's own elements as much as for the parts. `set_text_size` sets sizes and line heights |
| `row` | the height of the rows of a `table` and of a `list_row`, for the layout of its list too |
| `icons` | what parts show by themselves: `check` in checkboxes and menus, `mixed` in checkboxes, `open` in selects, `submenu` in menus, `close` in tabs, `ascending` and `descending` in the headings of tables |
| `motion` | how long changes take, each a `Motion`: `color`, `slide` for the thumb of a switch and the line under what is chosen, `float` for menus and tooltips, `dialog`, and `meter` from one end to the other. `Motion::NONE` shows them at once |
| `control` | a `Style` for buttons, fields, selects and the box of `segmented`, which leaves its padding out. Sliders take its height |
| `button`, `field`, `select` | over `control` |
| `primary`, `danger`, `quiet` | over `button`, each for its kind |
| `selected` | over `button` and `quiet`, while selected |
| `button_group` | for `whole`, the box around the buttons, over `control`, whose padding it leaves out, and for each `item`, over `button`. With a larger radius for controls, the items want one too |
| `list_row` | a `Style` |
| `table` | for the `header` behind all headings, each `heading`, `row` and `cell`, the `handle` between headings, and the `pinned_line` beside pinned columns while others are scrolled below them. For headings and cells to be in line, `header` and `row` have no padding |
| `dialog` | also of an alert: for `whole`, for the `title` or `heading`, and for the `actions`, whose padding keeps them off what is above |
| `slider` | a `Style` each for `whole`, `track`, `filled` and `thumb` |
| `checkbox` | for `whole`, `square` and `mark` |
| `radio` | for `whole`, and for the `item`, `circle` and `dot` of each choice |
| `switch` | for `track` and `thumb` |
| `segmented` | for `whole`, over `control`, and for each `item`. With a larger radius for controls, the items want one too. `underlined` holds the same styles as a kind of `tabs` |
| `tabs` | for `joined`, `underlined` and `filled`, and for `all` under those. Each has a style for `whole`, each `tab`, the `fill` behind it, the `mark` at its edge while it is selected, and the dot when it is `unsaved`. `placed` is for the boxes around what is beside the tabs |
| `meter` | for `track` and `filled` |
| `float` | for the surface of what is over the window |
| `menu` | for `whole`, over `float`, whose padding it leaves out, and for each `item` and `separator`. The list of a select takes them too |
| `menu_bar` | for `whole`, and for the `item` that is the title of each menu, where the bar is in the window. The button for the menus in a title bar takes `item` too |
| `title_bar` | for `whole` and `title` |
| `badge`, `divider`, `tooltip` | a `Style` |
| `split` | a `Style` for its lines, over `divider`. `basis` makes them thicker |
| `menus` | what shows the [menus](#menus) of parts |

The styles are empty at first. A part makes its look from `colors`, `gloss` and `text`, then lays over it, in this order, the styles of the theme and what is set on the part itself. The faces of `primary`, `danger` and `quiet` come after `button`, so that a background for buttons leaves those apart. A field's red line when `invalid` comes after `field`.

What a style sets for one [condition](ui.md#elements) leaves the others alone: with a new background, a button still changes to its own under the pointer, unless `when` says otherwise.

A new theme alone does not run a component again whose `same` says that nothing differs. Give such a component the theme as a field, and compare it there.

The window's background, its text color and its text style are up to the app, as in the example above.

## Icons

All [Tabler Icons](https://tabler.io/icons) are in `kit::icons`, by their names there:

```rust
use lorius::kit::{button, icons};

button("Save").icon(icons::DEVICE_FLOPPY)
icon(icons::FOLDER).size(20.0, 20.0).foreground(theme.colors.accent)
```

`FOLDER_FILLED` is the filled `FOLDER`, where there is one. A name that starts with a digit has a `_` before it. The icons show once `load_fonts` ran.

Those whose names start with `BRAND_` are logos, and trademarks of their owners. The license of the icons does not cover that: what an app may do with a logo is up to its owner.

For icons of one's own, name SVG files in the [assets](assets.md#icons) of the app. A font that has them goes to `App::register_font`, and `Icon::new` names one by the font's family and the character.

The font and the names come from one version of the Tabler package. To take another, set the version and the checksum in the script and run it in the development shell:

```
tools/generate-icons.sh
```

`--check` only tells whether they are up to date. Both ways, it downloads the package.

## Fonts

Tabler Icons are under the MIT License; what follows about licenses holds for them too. Inter and JetBrains Mono are part of the crate, under the SIL Open Font License; their licenses are in `crates/lorius-kit/fonts/`. An app that is distributed has to include them. `load_fonts` makes them known. Without it, the system's fonts stand in and a message says so. Characters they lack, such as Japanese, come from the system's fonts.

## The look

- A thin line all around tells a part from what is behind it. Light only varies the line's strength and lies as a faint gradient on what can be pressed. It comes from the top left.
- Being hovered or pressed changes the face, not its relief. Fields and tracks are flat.
- The focus makes the line thicker and gives it the accent. Buttons show it only when the keyboard moved the focus.
- Regions are divided by lines, with `divider` or `split`, not by boxes with round corners.
- Only what is over the window has a shadow, a weak one.
- What the user does shows at once: the pointer on something, a press, the focus, a menu that opens. What ends fades. Dialogs grow a little as they come, and fade as they go.

The differences between states are all set with `when`, and gradients keep their angle and number of colors from one state to the next.
