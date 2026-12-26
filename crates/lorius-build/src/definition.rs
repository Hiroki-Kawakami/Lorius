/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

//! `lorius.ncl`, which defines the assets of an app and how it is bundled.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use nickel_lang::ErrorFormat;
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Map, Value};

use crate::Result;
use crate::lorius::{self, Own};

pub(crate) const FILE: &str = "lorius.ncl";

/// The names `os` has for systems, which are those of cargo.
pub(crate) const SYSTEMS: [&str; 2] = ["macos", "windows"];

/// Names of what is in groups have those of the groups before them, as in "setup.welcome".
#[derive(Debug)]
pub(crate) struct Definition {
    pub(crate) app: Option<App>,
    pub(crate) images: BTreeMap<String, Vec<ImageFile>>,
    pub(crate) fonts: BTreeMap<String, FontFile>,
    pub(crate) icons: BTreeMap<String, PathBuf>,
    pub(crate) strings: BTreeMap<String, Map<String, Value>>,
    pub(crate) lorius: Own,
    pub(crate) bundle: Bundle,
    /// What it was made of, for a build to notice changes.
    pub(crate) sources: BTreeSet<PathBuf>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct App {
    pub(crate) name: Option<String>,
    #[cfg_attr(not(feature = "bundle"), allow(dead_code))]
    pub(crate) id: Option<String>,
    pub(crate) icon: Option<PathBuf>,
    /// The language for those who prefer none the app has.
    pub(crate) language: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
pub(crate) enum Appearance {
    Light,
    Dark,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ImageFile {
    pub(crate) file: PathBuf,
    pub(crate) scale: Option<f32>,
    pub(crate) appearance: Option<Appearance>,
    pub(crate) language: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct FontFile {
    pub(crate) file: PathBuf,
    pub(crate) family: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub(crate) struct Bundle {
    pub(crate) formats: Option<Vec<Format>>,
    pub(crate) libraries: BTreeMap<String, Library>,
    #[serde(skip)]
    pub(crate) files: BTreeMap<String, PathBuf>,
    pub(crate) single: Single,
}

/// How what an app is made of comes together.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
pub enum Format {
    /// An app bundle of macOS.
    App,
    /// An executable with all else beside it.
    Folder,
    /// An executable with everything in it.
    Single,
}

#[cfg(feature = "bundle")]
impl Format {
    pub fn named(name: &str) -> Option<Self> {
        let all = [Self::App, Self::Folder, Self::Single];
        all.into_iter().find(|format| format.name() == name)
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::App => "app",
            Self::Folder => "folder",
            Self::Single => "single",
        }
    }

    pub(crate) fn placing(self) -> crate::output::Placing {
        match self {
            Self::App | Self::Folder => crate::output::Placing::Beside,
            Self::Single => crate::output::Placing::Inside,
        }
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Library {
    pub(crate) dynamic: Option<PathBuf>,
    /// What to link for the dynamic one, where that is another file.
    pub(crate) import: Option<PathBuf>,
    #[serde(rename = "static")]
    pub(crate) fixed: Option<PathBuf>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub(crate) struct Single {
    pub(crate) features: Vec<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, default)]
#[derive(Default)]
struct Sections {
    app: Option<Value>,
    images: Map<String, Value>,
    fonts: Map<String, Value>,
    icons: Map<String, Value>,
    strings: BTreeMap<String, Map<String, Value>>,
    bundle: Option<Value>,
}

/// A definition as Nickel leaves it.
pub(crate) struct Evaluated {
    pub(crate) value: Value,
    pub(crate) own: Own,
}

impl Definition {
    /// Of the app in `directory`, built for `target`. Paths in it are made absolute.
    pub(crate) fn load(directory: &Path, target: &str) -> Result<Self> {
        let file = directory.join(FILE);
        if !file.is_file() {
            return Err(format!("there is no file {}", file.display()));
        }
        let import = format!("import {}", quoted(&file.to_string_lossy()));
        let Evaluated {
            mut value,
            own: lorius,
        } = evaluate(&import, target)?;
        drop_nulls(&mut value);
        let Sections {
            app,
            images,
            fonts,
            icons,
            strings,
            mut bundle,
        } = serde_json::from_value(value).map_err(|e| e.to_string())?;

        let has_file = |fields: &Map<String, Value>| fields.contains_key("file");
        let mut images = entries("images", images, has_file, |value| {
            let all = match value {
                Value::Array(all) => all,
                one => vec![one],
            };
            let files = all.into_iter().map(|one| parse(as_file(one)));
            files.collect::<Result<Vec<ImageFile>>>()
        })?;
        let mut fonts = entries("fonts", fonts, has_file, |value| {
            parse::<FontFile>(as_file(value))
        })?;
        let mut icons = entries("icons", icons, |_| false, parse::<PathBuf>)?;
        let mut app: Option<App> = app
            .map(parse)
            .transpose()
            .map_err(|e| format!("app: {e}"))?;
        let files = bundle.as_mut().and_then(Value::as_object_mut);
        let files = files.and_then(|bundle| bundle.remove("files"));
        let files = files.map(parse).transpose();
        let files = files.map_err(|e| format!("bundle.files: {e}"))?;
        let mut bundle: Bundle = bundle
            .map(parse)
            .transpose()
            .map_err(|e| format!("bundle: {e}"))?
            .unwrap_or_default();
        bundle.files = entries(
            "bundle.files",
            files.unwrap_or_default(),
            |_| false,
            parse::<PathBuf>,
        )?;

        let mut sources = BTreeSet::new();
        find_sources(&file, &mut sources);
        let mut find = |of: String, path: &mut PathBuf| -> Result<()> {
            *path = directory.join(&*path);
            // An icon of Icon Composer is a directory.
            let is_there = match path.extension() {
                Some(extension) if extension == "icon" => path.is_dir(),
                _ => path.is_file(),
            };
            if !is_there {
                return Err(format!("{of}: there is no file {}", path.display()));
            }
            sources.insert(path.clone());
            Ok(())
        };
        for (name, files) in &mut images {
            if files.is_empty() {
                return Err(format!("images.{name}: there is no file for it"));
            }
            for file in files {
                find(format!("images.{name}"), &mut file.file)?;
            }
        }
        for (name, font) in &mut fonts {
            find(format!("fonts.{name}"), &mut font.file)?;
        }
        for (name, icon) in &mut icons {
            find(format!("icons.{name}"), icon)?;
        }
        if let Some(icon) = app.as_mut().and_then(|app| app.icon.as_mut()) {
            find("app.icon".into(), icon)?;
        }
        for (name, library) in &mut bundle.libraries {
            let files = [
                &mut library.dynamic,
                &mut library.import,
                &mut library.fixed,
            ];
            for file in files.into_iter().flatten() {
                find(format!("bundle.libraries.{name}"), file)?;
            }
        }
        for (name, file) in &mut bundle.files {
            find(format!("bundle.files.{name}"), file)?;
        }
        Ok(Self {
            app,
            images,
            fonts,
            icons,
            strings,
            lorius,
            bundle,
            sources,
        })
    }
}

fn parse<T: DeserializeOwned>(value: Value) -> Result<T> {
    serde_json::from_value(value).map_err(|e| e.to_string())
}

/// What is in `values` and in groups there, which are all records but those that `is_entry` takes.
/// The names of groups come before those in them, each with a dot.
fn entries<T>(
    section: &str,
    values: Map<String, Value>,
    is_entry: impl Fn(&Map<String, Value>) -> bool,
    parse: impl Fn(Value) -> Result<T>,
) -> Result<BTreeMap<String, T>> {
    if values.contains_key(lorius::NAME) {
        let name = lorius::NAME;
        return Err(format!(
            "{section}: {name:?} is kept for what Lorius has itself"
        ));
    }
    let mut entries = BTreeMap::new();
    let mut groups = vec![(String::new(), values)];
    while let Some((path, values)) = groups.pop() {
        for (name, value) in values {
            check_name(&name).map_err(|e| format!("{section}: {e}"))?;
            let name = format!("{path}{name}");
            match value {
                Value::Object(fields) if !is_entry(&fields) => {
                    groups.push((format!("{name}."), fields));
                }
                value => {
                    let entry = parse(value).map_err(|e| format!("{section}.{name}: {e}"))?;
                    entries.insert(name, entry);
                }
            }
        }
    }
    Ok(entries)
}

/// A path alone stands for a record with nothing but the file.
fn as_file(value: Value) -> Value {
    match value {
        Value::String(_) => Value::Object(Map::from_iter([("file".into(), value)])),
        value => value,
    }
}

/// Takes away what there is not for the target.
fn drop_nulls(value: &mut Value) {
    match value {
        Value::Object(fields) => {
            fields.retain(|_, value| !value.is_null());
            fields.values_mut().for_each(drop_nulls);
        }
        Value::Array(items) => {
            items.retain(|value| !value.is_null());
            items.iter_mut().for_each(drop_nulls);
        }
        _ => {}
    }
}

/// Words of Rust that no name can be.
const RESERVED: [&str; 52] = [
    "abstract", "as", "async", "await", "become", "box", "break", "const", "continue", "crate",
    "do", "dyn", "else", "enum", "extern", "false", "final", "fn", "for", "gen", "if", "impl",
    "in", "let", "loop", "macro", "match", "mod", "move", "mut", "override", "priv", "pub", "ref",
    "return", "self", "static", "struct", "super", "trait", "true", "try", "type", "typeof",
    "unsafe", "unsized", "use", "virtual", "where", "while", "yield", "_",
];

/// Whether code can have `name` for a constant, a function or an argument.
pub(crate) fn check_name(name: &str) -> Result<()> {
    let starts = |c: char| c.is_ascii_lowercase() || c == '_';
    let fits = name.starts_with(starts)
        && name.chars().all(|c| starts(c) || c.is_ascii_digit())
        && !RESERVED.contains(&name);
    if fits {
        Ok(())
    } else {
        Err(format!(
            "{name:?} cannot be a name in code: use lower case letters, digits and _"
        ))
    }
}

/// `text` as Nickel has it.
fn quoted(text: &str) -> String {
    Value::from(text).to_string().replace("%{", "\\%{")
}

/// Evaluates `definition`, which is in Nickel, together with what Lorius says.
pub(crate) fn evaluate(definition: &str, target: &str) -> Result<Evaluated> {
    let said = lorius::STRINGS.map(|(language, strings)| format!("{language} = ({strings}),\n"));
    let source = format!(
        "({}) {} {{\n{}}} ({definition})",
        include_str!("definition.ncl"),
        quoted(target),
        said.concat(),
    );
    let mut nickel = nickel_lang::Context::new().with_source_name("lorius-build".into());
    let json = nickel
        .eval_deep_for_export(&source)
        .and_then(|value| nickel.expr_to_json(&value))
        .map_err(|e| {
            let mut text = Vec::new();
            match e.format(&mut text, ErrorFormat::Text) {
                Ok(()) => String::from_utf8_lossy(&text).into_owned(),
                Err(e) => e.to_string(),
            }
        })?;
    #[derive(Deserialize)]
    struct Whole {
        definition: Value,
        known: BTreeMap<String, String>,
        given: BTreeMap<String, Value>,
    }
    let whole: Whole = serde_json::from_str(&json).map_err(|e| e.to_string())?;
    Ok(Evaluated {
        value: whole.definition,
        own: Own {
            known: whole.known,
            given: whole.given,
        },
    })
}

/// Adds `file` and what it imports. Nickel does not tell, so this looks for `import "…"`, in
/// comments too.
fn find_sources(file: &Path, found: &mut BTreeSet<PathBuf>) {
    if !file.is_file() || !found.insert(file.into()) {
        return;
    }
    let Ok(text) = std::fs::read_to_string(file) else {
        return;
    };
    let directory = file.parent().unwrap_or(Path::new(""));
    for after in text.split("import").skip(1) {
        let path = after.trim_start().strip_prefix('"');
        if let Some((path, _)) = path.and_then(|rest| rest.split_once('"')) {
            find_sources(&directory.join(path), found);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::Directory;

    #[test]
    fn a_definition_can_be_in_many_files_and_differ_by_system() {
        let app = Directory::new("definition");
        app.write(
            "lorius.ncl",
            r#"fun { os, .. } => {
                app = { name = "Notes", id = "com.example.notes" },
                images = (import "assets/images.ncl") & { logo = "assets/logo.svg" },
                icons = import "assets/icons.ncl",
                strings.en = fun { os, .. } => { quit = os { macos = "Quit", windows = "Exit" } },
                bundle.formats = os { macos = ['App], windows = ['Single, 'Folder] },
            }"#,
        );
        app.write(
            "assets/images.ncl",
            r#"{ cat = [
                { file = "assets/cat.png" },
                { file = "assets/cat@2x.png", scale = 2, appearance = 'Dark },
            ] }"#,
        );
        app.write(
            "assets/icons.ncl",
            r#"fun { os, .. } => {
                finder = os { macos = "assets/finder.svg" },
                explorer = os { windows = "assets/explorer.svg" },
            }"#,
        );
        for file in [
            "logo.svg",
            "cat.png",
            "cat@2x.png",
            "finder.svg",
            "explorer.svg",
        ] {
            app.write(&format!("assets/{file}"), "");
        }
        let mac = Definition::load(app.path(), "macos").unwrap();
        assert_eq!(
            mac.images["logo"][0].file,
            app.path().join("assets/logo.svg")
        );
        assert_eq!(mac.images["cat"][1].scale, Some(2.0));
        assert_eq!(mac.images["cat"][1].appearance, Some(Appearance::Dark));
        assert_eq!(mac.icons.keys().collect::<Vec<_>>(), ["finder"]);
        assert_eq!(mac.strings["en"]["quit"], "Quit");
        assert_eq!(mac.bundle.formats, Some(vec![Format::App]));
        assert!(mac.sources.contains(&app.path().join("assets/icons.ncl")));
        let windows = Definition::load(app.path(), "windows").unwrap();
        assert_eq!(windows.icons.keys().collect::<Vec<_>>(), ["explorer"]);
        assert_eq!(
            windows.bundle.formats,
            Some(vec![Format::Single, Format::Folder])
        );
    }

    #[test]
    fn groups_can_be_in_groups_and_functions_anywhere() {
        let app = Directory::new("groups");
        app.write(
            "lorius.ncl",
            r#"{
                images = {
                    lorius_logo = "a.txt",
                    setup = import "setup.ncl",
                },
                icons.a.lorius = "a.txt",
                strings.en.menu = fun { os, .. } => { quit = os { macos = "Quit" } },
                bundle.files.data.a = "a.txt",
            }"#,
        );
        app.write(
            "setup.ncl",
            r#"fun { os, .. } => {
                welcome = [{ file = "a.txt" }, { file = "a.txt", scale = 2 }],
                steps = fun { os, .. } => { first = os { macos = "a.txt" } },
            }"#,
        );
        app.write("a.txt", "");
        let mac = Definition::load(app.path(), "macos").unwrap();
        let names: Vec<_> = mac.images.keys().collect();
        assert_eq!(names, ["lorius_logo", "setup.steps.first", "setup.welcome"]);
        assert_eq!(mac.images["setup.welcome"].len(), 2);
        assert!(mac.icons.contains_key("a.lorius"));
        assert!(mac.bundle.files.contains_key("data.a"));
        assert_eq!(mac.strings["en"]["menu"]["quit"], "Quit");
        let windows = Definition::load(app.path(), "windows").unwrap();
        assert!(!windows.images.contains_key("setup.steps.first"));
    }

    #[test]
    fn mistakes_are_told() {
        for (definition, told) in [
            ("{ image = {} }", "unknown field `image`"),
            (
                r#"{ images.cat = "no.png" }"#,
                "images.cat: there is no file",
            ),
            (
                r#"{ images.cat = { file = "", path = "" } }"#,
                "images.cat: unknown field",
            ),
            ("{ images.cat = { scale = 2 } }", "images.cat.scale: "),
            (
                r#"{ icons.a.b."c-d" = "lorius.ncl" }"#,
                "\"c-d\" cannot be a name",
            ),
            (
                r#"{ bundle.files.lorius.a = "lorius.ncl" }"#,
                "bundle.files: \"lorius\" is kept",
            ),
            ("{ images.cat = [] }", "images.cat: there is no file for it"),
            (
                r#"{ icons."a-b" = "lorius.ncl" }"#,
                "\"a-b\" cannot be a name",
            ),
            (
                r#"{ fonts.type = "lorius.ncl" }"#,
                "\"type\" cannot be a name",
            ),
            (
                "fun { os, .. } => { images = os { darwin = {} } }",
                "not darwin",
            ),
            ("{ bundle.formats = ['Zip] }", "bundle: unknown variant"),
            ("{ images = ", "unexpected end of file"),
        ] {
            let app = Directory::new("mistakes");
            app.write("lorius.ncl", definition);
            let error = Definition::load(app.path(), "macos").unwrap_err();
            assert!(error.contains(told), "{definition}: {error}");
        }
    }
}
