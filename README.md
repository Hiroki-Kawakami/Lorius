# Lorius

A UI library for desktop apps in Rust. It draws everything itself, straight on the graphics and text APIs of the system, and looks the same on macOS and Windows.

![The parts of lorius-kit](https://raw.githubusercontent.com/Hiroki-Kawakami/Lorius/main/docs/images/kit.png)

> Lorius is young: its API changes between versions.

## Start

```toml
[dependencies]
lorius = "0.2"
```

```rust
use lorius::kit::{button, theme};
use lorius::*;

struct Counter;

impl Component for Counter {
    type State = State<i32>;

    fn init(&self, _: &mut InitCx) -> State<i32> {
        state(0)
    }

    fn view(&self, count: &State<i32>, cx: &mut ViewCx) -> Element {
        let theme = theme(cx);
        let (value, count) = (cx.read(count), count.clone());
        row([
            text(value.to_string()).grow(1.0),
            button("Add")
                .primary()
                .on_press(move |_| count.update(|n| *n += 1)),
        ])
        .gap(theme.gap)
        .padding(16.0)
        .text_style(theme.text)
        .background(theme.colors.surface)
        .foreground(theme.colors.ink)
    }
}

fn main() -> lorius::gfx::Result<()> {
    run(|app| {
        if let Err(e) = kit::load_fonts(app) {
            eprintln!("fonts: {e}");
        }
        app.open(window("Counter", Counter).size(320.0, 120.0))
    })
}
```

In a copy of this repository, `cargo run -p kit` shows every part of the kit, `-p gallery` what is below it, and `-p assets` an app with assets of its own. They are in `examples/`.

## What there is

- Buttons, text fields, sliders, choices, tabs, lists, tables, menus and dialogs, light and dark, with a theme to change them
- Menu bars, by the system on macOS and in the window on Windows, from one description
- The system's dialogs to open and save files, with reading and writing on other threads
- Components with state, which run again only where what they read changed
- Layout in rows, columns, grids and stacks, with lines that wrap, splits to drag, and elements scaled or turned
- Text by the system, with input methods, selection, many lines, and parts that look different
- Mouse, keyboard, pen and touch
- Drag and drop and the clipboard, within an app and with others, in several formats
- Lines and curves, filled or stroked, for graphs and drawings of an app's own
- Animations, scrollbars that follow the system's settings, and lists that build only what shows
- Images, icons, fonts and translations defined in one file and checked when the app is built, and a command that makes the app to give away
- Pictures an app draws on the GPU itself, amid everything else, and video from other processes without copying it
- Sound played, mixed and recorded on several devices, by a graph that changes while it plays
- Tests that use an app as a person does, without a window or permissions

It runs on macOS 15 or later and on Windows 10 22H2 or later. Linux is planned. Screen readers cannot read its windows yet.

## Crates

`lorius` brings all of them but `lorius-build`, which is for build scripts.

| Crate | What it has |
|---|---|
| `lorius-kit` | parts with a look: [the parts, themes and icons](https://github.com/Hiroki-Kawakami/Lorius/blob/main/docs/kit.md). The feature `kit`, on by default |
| `lorius-ui` | [elements, state, layout, text, input and windows](https://github.com/Hiroki-Kawakami/Lorius/blob/main/docs/ui.md) |
| `lorius-gfx` | [2D drawing on the GPU](https://github.com/Hiroki-Kawakami/Lorius/blob/main/docs/gfx.md), without windows or text |
| `lorius-audio` | [sound in and out, and graphs that change it](https://github.com/Hiroki-Kawakami/Lorius/blob/main/docs/audio.md). The feature `audio` |
| `lorius-media-interposer` | [uncompressed video between processes](https://github.com/Hiroki-Kawakami/Lorius/blob/main/docs/media-interposer.md). The feature `media-interposer` |
| `lorius-build` | [assets, translations and bundles](https://github.com/Hiroki-Kawakami/Lorius/blob/main/docs/assets.md) |

The feature `automation` lets tests and tools [use an app](https://github.com/Hiroki-Kawakami/Lorius/blob/main/docs/automation.md). `bundle` is for the command `lorius`, to put apps together.

## License

Lorius is under the [MIT license](https://github.com/Hiroki-Kawakami/Lorius/blob/main/LICENSE). `lorius-kit` comes with fonts under licenses of their own: Inter and JetBrains Mono under the SIL Open Font License 1.1, and Tabler Icons under MIT.
