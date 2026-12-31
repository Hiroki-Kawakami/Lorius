# Assets and bundles

An app says in one file which images, icons, fonts and strings it has, what it is called and how it is put together for others to use. A build script makes code of that, so a name that is wrong, a translation that is missing or a file that is not there stops the build. `lorius bundle` makes the app that is given away.

```toml
[dependencies]
lorius = "0.2"

[build-dependencies]
lorius-build = "0.2"
```

```rust
// build.rs
fn main() {
    lorius_build::build();
}
```

```nickel
# lorius.ncl, beside Cargo.toml
{
  app = { name = "Notes", id = "com.example.notes", icon = "assets/app/icon.svg" },
  images.logo = "assets/images/logo.svg",
  icons.settings = "assets/icons/settings.svg",
  fonts.body = "assets/fonts/Body.ttf",
  strings.en = { greeting = "Hello, {name}" },
}
```

```rust
lorius::assets!();

fn view(&self, _: &(), _: &mut ViewCx) -> Element {
    column([
        image(assets::images::LOGO),
        icon(assets::icons::SETTINGS),
        text(assets::strings::greeting("Lori")),
    ])
}

fn main() -> lorius::gfx::Result<()> {
    run(|app| {
        if let Err(e) = assets::load(app) {
            eprintln!("assets: {e}");
        }
        app.open(window("Notes", Main))
    })
}
```

`examples/assets` is an app with assets of every kind. `cargo run -p assets` shows it.

## The definition

`lorius.ncl` is in [Nickel](https://nickel-lang.org), which is JSON with functions, imports and comments. Names are in lower case with digits and `_`, as in code; constants have them in upper case. Paths start at the directory of `lorius.ncl`, also those in files it imports.

| Field | Meaning |
|---|---|
| `app` | `name`, `id`, `icon`, and `language`, the one for who prefers none there is, "en" by default. The version is the one of `Cargo.toml` |
| `images` | [images](#images) |
| `icons` | [icons](#icons), from SVG files |
| `fonts` | [fonts](#fonts) |
| `strings` | [what the app says](#strings), by language, and [what Lorius says](#what-lorius-says) |
| `bundle` | [how it is put together](#bundles) |

### Differences between systems

Make the definition a function, and `os` picks a value anywhere in it:

```nickel
fun { os, .. } => {
  app.icon = os { macos = "assets/app/mac.svg", windows = "assets/app/windows.svg" },
  icons.finder = os { macos = "assets/icons/finder.svg" },
}
```

What has no value for a system is not there at all when building for it, so only code for the others can name it.

### Groups

What is in `images`, `icons`, `fonts`, `strings` and `bundle.files` can be in groups, which can be in others:

```nickel
{
  images = {
    logo = "assets/images/logo.svg",
    setup = { welcome = "assets/images/setup/welcome.svg" },
  },
}
```

They are modules in code: `assets::images::setup::WELCOME`. A record of `images` or `fonts` that has a `file` is one image or font, not a group. The name `lorius` is kept for what Lorius has itself, but only in the outermost place: `setup.lorius` is a name as any other.

### Many files

Any part can be a file of its own, a group too. Where that is a function as above, it is given the same `os`.

```nickel
{
  images = import "assets/images.ncl",
  strings = { en = import "assets/strings/en.ncl", ja = import "assets/strings/ja.ncl" },
}
```

```nickel
# assets/images.ncl
{
  logo = "assets/images/logo.svg",
  setup = import "images/setup.ncl",
}
```

The path after `import` starts at the file it is in, unlike all others.

Records can also be joined with `&`, where two of the same name are an error. Functions cannot, so call them first: `fun args => ((import "a.ncl") args) & ((import "b.ncl") args)`.

### Where files go

Nothing asks for it, but this is a layout to start from:

```
Cargo.toml
build.rs
lorius.ncl
assets/
  app/           the icon of the app
  images.ncl     and images/
  icons.ncl      and icons/
  fonts/         with their licenses
  strings/       en.ncl, ja.ncl
```

Name variants `name[-dark][-language][@2x]`, such as `banner-dark@2x.png`. The names are for people: what a file is for is only what the definition says. Once there are many images, give each part of the app a group with a file and a directory, such as `images/setup.ncl` and `images/setup/`.

## Images

```nickel
let photo = fun name => [
  { file = "%{name}.png" },
  { file = "%{name}@2x.png", scale = 2 },
] in
{
  logo = "assets/images/logo.svg",
  cat = photo "assets/images/cat",
  banner = [
    { file = "assets/images/banner.svg" },
    { file = "assets/images/banner-dark.svg", appearance = 'Dark },
    { file = "assets/images/banner-ja.svg", language = "ja" },
  ],
}
```

Each is an [`Image`](ui.md#images). Of many files, every window shows the one for it: first by `language`, then by `appearance`, `'Light` or `'Dark`, then by `scale`. It changes with the window. For a scale that has no file, the next larger one shows, or else the largest.

## Icons

Icons are for `icon`, which shows them in the color of text at any size. They are made a font, `viewBox` in the middle of a square. Lines become outlines, so their width goes with the size. Colors do not matter, only what is painted.

What is not one shape in one color is an error: gradients, clips, masks, filters, text, and anything translucent. So are paths that cross themselves where that leaves holes. Such pictures are for `images`.

## Fonts

Each is a `Family` for a `TextStyle`: `assets::fonts::BODY`. The name of the family is read from TTF and OTF files. For others, tell it: `{ file = "Body.woff2", family = "Body" }`.

## Strings

```nickel
{
  greeting = "Hello, {name}",
  files = { by = "count", one = "{count} file", other = "{count} files" },
  menu = { export = "Export…", import_all = "Import All…" },
}
```

These are the functions `greeting(name)`, `files(count)` and `menu::export()` in `assets::strings`. They take anything that can be displayed, and say it in the language the app is in. `{{` and `}}` show as `{` and `}`.

A string can differ `by` one of its arguments, which then has to be an integer:

```nickel
items = {
  by = "count",
  zero = "No items",
  one = "{count} item",
  cases = [{ when = ">=100", text = "Many items" }],
  other = "{count} items",
}
```

`zero`, `one` and `two` are for exactly 0, 1 and 2, in every language. Then the first of `cases` whose `when` fits is taken, and `other`, which has to be there, for all else. Not all of them have to show every argument, and each language has those it needs.

| `when` | |
|---|---|
| `12` | exactly 12 |
| `*1` | ends in 1, as 1, 11 and 21 do; `*11` ends in 11 |
| `>=10` | also `>`, `<` and `<=` |
| `*2 \| *3` | either |

The order matters where numbers fit many, as in Russian. A function keeps such rules in one place:

```nickel
let counted = fun one few many => {
  by = "count",
  cases = [
    { when = "*11 | *12 | *13 | *14", text = many },
    { when = "*1", text = one },
    { when = "*2 | *3 | *4", text = few },
  ],
  other = many,
} in
{
  files = counted "{count} файл" "{count} файла" "{count} файлов",
}
```

All languages have the same strings with the same arguments. Their names are as in BCP 47, such as `en` or `"zh-Hant"`.

An app is in the language the user prefers in the settings of the system. `EventCx::set_language` changes it, or goes back to that with `None`, and every view runs again. Text kept in a state stays as it is, so keep what it is about instead. `ViewCx::set_title` titles a window from its view.

### What Lorius says

Standard menus and a few words of the kit are the strings in `lorius`. They are there in English and Japanese. An app says those it wants to be otherwise, and all of them in another language:

```nickel
# assets/strings/fr.ncl
{
  greeting = "Bonjour, {name}",
  lorius = { edit = "Édition", about = "À propos de {app}" },
}
```

Their names are those in [`en.ncl`](../crates/lorius-build/strings/en.ncl) of `lorius-build`. In a language that is not there, those left out are in English, and the build warns of them. Each is one string, as none has a number to differ by.

An app can say them too, as in a menu of its own: `assets::strings::lorius::copy()`.

`lorius-ui` has them in English for apps without `lorius-build`, which can give others to `App::add_lorius_strings`. After a change to `en.ncl`, run `tools/generate-strings.sh` for that; `--check` only tells whether it is up to date.

## Bundles

```
cargo install lorius --features bundle
lorius bundle
```

It builds the app and prints where it is, below `target/bundle`.

| Format | System | What it makes |
|---|---|---|
| `app` | macOS | `Notes.app`, with assets in `Contents/Resources` and libraries in `Contents/Frameworks` |
| `folder` | Windows, by default | `Notes.exe`, with `assets` and DLLs beside it |
| `single` | Windows | `Notes.exe`, with everything in it |

```nickel
bundle = {
  formats = os { macos = ['App], windows = ['Folder, 'Single] },
  files.model = "models/base.bin",
}
```

`formats` is what is made when the command is not told: `lorius bundle --format single` makes that alone. `--zip` also makes an archive. `lorius` alone lists all options.

`files` are for anything else that comes with the app. `assets::files::MODEL.read()` works in every format, while `path()` is `None` where the file is in the executable. With `cargo run`, they are read where they are. Strings are always in the executable; images, fonts and icons are where the format says, and with `cargo run` in the executable.

### Libraries

Libraries in other languages than Rust are linked and come along:

```nickel
fun { os, .. } => {
  bundle.libraries.foo = os {
    macos = { dynamic = "vendor/libfoo.dylib" },
    windows = {
      dynamic = "vendor/foo.dll",
      "import" = "vendor/foo.lib",
      static = "vendor/foo-static.lib",
    },
  },
}
```

`"import"` is the file to link for a DLL, quoted as it is a word of Nickel. Code declares what it calls in an `extern "C"` block without `#[link]`. A dylib that says it is somewhere else, such as in `/usr/local/lib`, is changed in the copy that comes along.

A single file has no place for DLLs, so `static` is linked for it, and a library without one is an error. The C runtime is linked too, so build these with `/MT`. Where a crate links the library by itself, have a feature do so:

```nickel
bundle.single.features = ["foo-static"],
```

It is on only for `single`.

> Linking a library into an app can ask for more than coming along with it. Under the LGPL, for one, people have to be able to put another version of the library in. Read its license before choosing `single`.

### The icon

`icon` is an SVG or PNG file, square and painted to its edges, at least 1024 pixels wide as PNG.

On macOS, it is cut to the shape all icons have, with the margin around it. From macOS 26 on, the system adds its light and shadow. For layers of glass, `icon` can also be an `.icon` of Icon Composer, which takes Xcode 26 to bundle.

On Windows, it shows as it is, on the executable and on windows. The executable also tells the name and version of the app. Both need the MSVC toolchain, but not a resource compiler.

### Signing for macOS

```
lorius bundle --sign "Developer ID Application: …" --notarize my-profile --zip
```

`--sign` takes the name of a certificate in the keychain. `--notarize` has Apple check the app, by a profile that `xcrun notarytool store-credentials` keeps, and staples the result to it. Neither belongs in `lorius.ncl`. Without them, the app runs on the Mac that made it, and others warn of it.

Apps for Windows are not signed: use `signtool` on what is made.
