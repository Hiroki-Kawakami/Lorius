/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

//! Assets for apps made with Lorius: a build script makes code of what `lorius.ncl` defines, by
//! calling [`build`]. See `docs/assets.md`.

mod app_icon;
#[cfg(feature = "bundle")]
pub mod bundle;
mod definition;
mod fonts;
mod icons;
mod images;
mod libraries;
mod lorius;
mod output;
mod resource;
mod strings;
#[cfg(test)]
mod testing;

use std::collections::BTreeMap;
use std::fmt::Write;
use std::path::{Path, PathBuf};
use std::process::Command;

use app_icon::Art;
use definition::{App, Definition};
use output::{Files, PLACING, Placing};
use resource::About;

pub use definition::Format;
#[doc(hidden)]
pub use lorius::english;

type Result<T> = std::result::Result<T, String>;

const DEFAULT_LANGUAGE: &str = "en";

/// Makes the module that `lorius::assets!()` adds to the app, of the `lorius.ncl` beside its
/// `Cargo.toml`. It is to be called by the build script, which fails with what is wrong.
pub fn build() {
    if let Err(e) = try_build() {
        eprintln!("{e}");
        std::process::exit(1);
    }
}

fn variable(name: &str) -> Result<String> {
    std::env::var(name).map_err(|e| format!("{name}: {e}; this is for build scripts"))
}

fn try_build() -> Result<()> {
    let directory = PathBuf::from(variable("CARGO_MANIFEST_DIR")?);
    let out = PathBuf::from(variable("OUT_DIR")?);
    let target = variable("CARGO_CFG_TARGET_OS")?;
    println!("cargo::rerun-if-env-changed={PLACING}");
    println!("cargo::rerun-if-changed={}", definition::FILE);
    let definition = Definition::load(&directory, &target)?;
    for source in &definition.sources {
        println!("cargo::rerun-if-changed={}", source.display());
    }
    let package = variable("CARGO_PKG_NAME")?;
    let placing = Placing::from_env();
    let libraries = &definition.bundle.libraries;
    libraries::link(libraries, &target, placing, &out.join("libraries"))?;
    let made = make(&definition, &package, placing, &out)?;
    for warning in made.warnings {
        println!("cargo::warning={warning}");
    }
    if target == "windows" && definition.app.is_some() {
        add_resource(definition.app.as_ref(), &package, &out)?;
    }
    write(&out.join("assets.rs"), &made.code)
}

/// Gives the executable its icon and what its properties tell.
fn add_resource(app: Option<&App>, package: &str, out: &Path) -> Result<()> {
    if variable("CARGO_CFG_TARGET_ENV")? != "msvc" {
        println!("cargo::warning=the executable has no icon: only the linker of MSVC adds it");
        return Ok(());
    }
    let icon = match app.and_then(|app| app.icon.as_deref()) {
        Some(icon) => Art::load(icon)?.windows()?,
        None => Vec::new(),
    };
    let number = |part: &str| -> Result<u16> {
        let part = format!("CARGO_PKG_VERSION_{part}");
        variable(&part)?.parse().map_err(|e| format!("{part}: {e}"))
    };
    let about = About {
        name: &app_name(app, package),
        version: &variable("CARGO_PKG_VERSION")?,
        numbers: [number("MAJOR")?, number("MINOR")?, number("PATCH")?],
    };
    let file = out.join("app.res");
    write(&file, resource::file(&icon, &about))?;
    println!("cargo::rustc-link-arg={}", file.display());
    Ok(())
}

/// What `command` prints, or why it failed.
fn run(command: &mut Command) -> Result<String> {
    let name = command.get_program().to_string_lossy().into_owned();
    let output = command.output().map_err(|e| format!("{name}: {e}"))?;
    let printed = String::from_utf8_lossy(&output.stdout).into_owned();
    if output.status.success() {
        return Ok(printed);
    }
    let errors = String::from_utf8_lossy(&output.stderr);
    Err(format!("{name}: {}\n{printed}{errors}", output.status))
}

fn write(path: &Path, content: impl AsRef<[u8]>) -> Result<()> {
    std::fs::write(path, content).map_err(|e| format!("{}: {e}", path.display()))
}

pub(crate) struct Made {
    code: String,
    #[cfg_attr(not(feature = "bundle"), allow(dead_code))]
    files: Files,
    warnings: Vec<String>,
}

/// The languages of the app, with the one for those who prefer none of them first.
fn languages(definition: &Definition) -> Result<Vec<&str>> {
    let mut all: Vec<&str> = definition.strings.keys().map(String::as_str).collect();
    let told = definition
        .app
        .as_ref()
        .and_then(|app| app.language.as_deref());
    let first = told.unwrap_or(DEFAULT_LANGUAGE);
    match all.iter().position(|language| *language == first) {
        Some(at) => all[..=at].rotate_right(1),
        None if all.is_empty() && told.is_none() => {}
        None => {
            return Err(format!(
                "app.language: there are no strings in {first:?}, the language for who prefers none of the app's"
            ));
        }
    }
    Ok(all)
}

/// Makes the code of the assets for `package`, and in `out` the files that only it needs.
fn make(definition: &Definition, package: &str, placing: Placing, out: &Path) -> Result<Made> {
    let mut files = Files::new(placing);
    let languages = languages(definition)?;
    let images = images::values(&definition.images, &languages, &mut files)?;
    let (fonts, mut load) = fonts::values(&definition.fonts, &mut files)?;
    let family = icons::family(package);
    if !definition.icons.is_empty() {
        let font = out.join("icons.ttf");
        icons::write(&definition.icons, &family, &font)?;
        let file = files.asset("icons.ttf", &font);
        let _ = writeln!(load, "register(app, {family:?}, {file})?;");
    }
    let icons = icons::values(&definition.icons, &family);
    let mut warnings = Vec::new();
    let said = &definition.strings;
    let own = definition.lorius.code(said, &languages, &mut warnings)?;
    let strings = strings::code(said, &languages)?;
    if !languages.is_empty() {
        load.push_str("app.set_languages(strings::LANGUAGES);\n");
    }
    load.push_str(&own);
    let others = other_files(definition, &mut files);

    let mut code = String::new();
    code += &output::module("images", &["Image", "Appearance", "Variant"], &images);
    code += &output::module("fonts", &["Family"], &fonts);
    code += &output::module("icons", &["Icon"], &icons);
    code += &output::module("files", &["AssetFile"], &others);
    let _ = writeln!(code, "pub mod strings {{\n{strings}}}\n");
    code.push_str(include_str!("load.rs"));
    let _ = writeln!(
        code,
        "\n/// Makes the fonts, icons and languages known to the app.\n\
         pub fn load(app: &mut lorius::App) -> Result<(), String> {{\n\
         use lorius::AssetFile;\n{load}Ok(())\n}}"
    );
    Ok(Made {
        code,
        files,
        warnings,
    })
}

fn other_files(definition: &Definition, files: &mut Files) -> BTreeMap<String, String> {
    let mut values = BTreeMap::new();
    for (name, file) in &definition.bundle.files {
        let extension = file.extension().map(|e| e.to_string_lossy());
        let extension = extension.map(|e| format!(".{e}")).unwrap_or_default();
        let value = if files.placing == Placing::Development {
            format!("AssetFile::at({:?})", file.to_string_lossy())
        } else {
            let to = output::path("files", name);
            files.asset(&format!("{to}{extension}"), file)
        };
        values.insert(name.clone(), value);
    }
    values
}

fn app_name(app: Option<&App>, package: &str) -> String {
    let named = app.and_then(|app| app.name.clone());
    named.unwrap_or_else(|| package.into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::Directory;

    fn made(definition: &str, placing: Placing) -> Result<Made> {
        let app = Directory::new("app");
        app.write("lorius.ncl", definition);
        app.write("a.txt", "");
        let definition = Definition::load(app.path(), "macos")?;
        make(&definition, "app", placing, app.path())
    }

    #[test]
    fn files_are_where_the_format_has_them() {
        let definition = r#"{ images.a = "a.txt", bundle.files.a = "a.txt" }"#;
        for (placing, image, file, beside) in [
            (
                Placing::Development,
                "Image::embedded(",
                "AssetFile::at(",
                0,
            ),
            (
                Placing::Inside,
                "Image::embedded(",
                "AssetFile::embedded(",
                0,
            ),
            (
                Placing::Beside,
                r#"Image::bundled("images/a.txt")"#,
                r#"AssetFile::bundled("files/a.txt")"#,
                2,
            ),
        ] {
            let made = made(definition, placing).unwrap();
            assert!(made.code.contains(&format!("A: Image = {image}")));
            assert!(made.code.contains(&format!("A: AssetFile = {file}")));
            assert_eq!(made.files.beside.len(), beside);
        }
    }

    #[test]
    fn groups_become_modules_and_directories() {
        let definition = r#"{
            images = { a = "a.txt", b = { c.d = "a.txt", e = "a.txt" } },
            bundle.files.b.a = "a.txt",
        }"#;
        let made = made(definition, Placing::Beside).unwrap();
        for part in [
            "pub mod b {\nuse super::{Image, Appearance, Variant};\npub const E: Image = \
             Image::bundled(\"images/b/e.txt\");\npub mod c {\nuse super::{Image, Appearance, \
             Variant};\npub const D: Image = Image::bundled(\"images/b/c/d.txt\");\n}\n}\n",
            "pub const A: AssetFile = AssetFile::bundled(\"files/b/a.txt\");",
        ] {
            assert!(made.code.contains(part), "{part}\n\n{}", made.code);
        }
    }

    #[test]
    fn lorius_says_what_the_app_has_it_say() {
        let definition = r#"fun { os, .. } => { strings = {
            en = { menu.lorius = "mine", lorius.copy = "Take" },
            ja.menu.lorius = "",
            ja.lorius = { edit = "へんしゅう", copy = os { windows = "?" } },
        } }"#;
        let made = made(definition, Placing::Development).unwrap();
        assert!(made.warnings.is_empty());
        let code = &made.code;
        assert!(code.contains(r#"app.add_lorius_strings("en", &[("copy", "Take")]);"#));
        let start = code.find(r#"app.add_lorius_strings("ja""#).unwrap();
        let japanese = code[start..].lines().next().unwrap();
        for part in [
            r#"("edit", "へんしゅう")"#,
            r#"("copy", "コピー")"#,
            r#"("cut", "カット")"#,
        ] {
            assert!(japanese.contains(part), "{part}\n{japanese}");
        }
        let start = code.find("pub mod lorius {").unwrap();
        for part in [
            "pub fn copy() -> &'static str {\nmatch __lorius::language() {\n\
             \"ja\" => \"コピー\",\n_ => \"Take\",",
            "pub fn about(app: impl ::std::fmt::Display) -> String {",
        ] {
            assert!(code[start..].contains(part), "{part}\n\n{code}");
        }
    }

    #[test]
    fn languages_and_what_lorius_says_are_checked() {
        let french = |strings: &str| {
            let definition = format!(
                "{{ app.language = \"fr\", strings = {{ en = {{}}, fr.lorius = {strings} }} }}"
            );
            made(&definition, Placing::Development)
        };
        let some = french(r#"{ edit = "Édition", about = "À propos de {app}" }"#).unwrap();
        assert!(some.code.contains(r#"LANGUAGES: &[&str] = &["fr", "en"]"#));
        let passed =
            r#"add_lorius_strings("fr", &[("about", "À propos de {app}"), ("edit", "Édition")])"#;
        assert!(some.code.contains(passed), "{}", some.code);
        assert!(!some.code.contains(r#"add_lorius_strings("en""#));
        let [warning] = &some.warnings[..] else {
            panic!("{:?}", some.warnings);
        };
        assert!(warning.contains("undo") && !warning.contains("edit,"));

        let failed = |result: Result<Made>| result.err().unwrap();
        for (strings, told) in [
            (r#"{ edits = "" }"#, "fr.lorius.edits: Lorius says no such"),
            (r#"{ about = "?" }"#, "fr.lorius.about: its arguments are"),
            (
                r#"{ edit = { by = "n", other = "" } }"#,
                "edit: it has to be one string",
            ),
            (r#""Édition""#, "fr.lorius: it is for what Lorius says"),
        ] {
            let error = failed(french(strings));
            assert!(error.contains(told), "{told}\n{error}");
        }
        let german = made("{ strings.de = {} }", Placing::Development);
        assert!(failed(german).contains("no strings in \"en\""));
    }
}
