/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

//! Builds an app and puts it together for others to use.

mod app;
mod archive;
mod build;
mod folder;
mod sign;
mod single;

use std::path::{Path, PathBuf};

use crate::Result;
use crate::definition::{Definition, Format};
use build::{Build, Package};

/// What to bundle, and how. What is not told is as in `lorius.ncl` or the only one there is.
#[derive(Debug, Default)]
pub struct Options {
    pub package: Option<String>,
    pub bin: Option<String>,
    pub formats: Vec<Format>,
    pub features: Vec<String>,
    /// A target triple of Rust, the one of this system by default.
    pub target: Option<String>,
    /// Builds without optimizations.
    pub debug: bool,
    /// Also makes an archive of each.
    pub zip: bool,
    /// The certificate to sign with, by its name in the keychain.
    pub sign: Option<String>,
    /// The profile in the keychain with what the notary service of Apple asks for.
    pub notarize: Option<String>,
}

/// What a format puts together.
struct Parts<'a> {
    definition: &'a Definition,
    package: &'a Package,
    /// What the app is called.
    name: &'a str,
    executable: &'a Path,
    /// Where each asset goes, and where it is from.
    assets: &'a [(String, PathBuf)],
    options: &'a Options,
    target: &'a str,
    /// Is there for as long as it is put together.
    work: &'a Path,
}

/// Returns where what it made is.
pub fn bundle(options: &Options) -> Result<Vec<PathBuf>> {
    let build = Build::new(options)?;
    let definition = Definition::load(&build.package.directory, build.system)?;
    let formats = formats(options, &definition, build.system)?;
    if build.system != "macos" && (options.sign.is_some() || options.notarize.is_some()) {
        return Err("only apps for macOS are signed: sign others with a tool for them".into());
    }
    if options.notarize.is_some() && options.sign.is_none() {
        return Err(
            "only what is signed can be notarized: tell the certificate with --sign".into(),
        );
    }
    let package = &build.package;
    let name = crate::app_name(definition.app.as_ref(), &package.name);
    if name.contains(['/', '\\', ':', '*', '?', '"', '<', '>', '|']) {
        return Err(format!("app.name: a file cannot be called {name:?}"));
    }
    let mut made = Vec::new();
    for format in formats {
        let directory = build.output.join(format.name());
        let work = directory.join(".work");
        empty(&work)?;
        let placing = format.placing();
        let assets = crate::make(&definition, &package.name, placing, &work)?;
        for warning in &assets.warnings {
            eprintln!("warning: {warning}");
        }
        let executable = build.run(format, &definition, options)?;
        let parts = Parts {
            definition: &definition,
            package,
            name: &name,
            executable: &executable,
            assets: &assets.files.beside,
            options,
            target: build.system,
            work: &work,
        };
        let bundled = match format {
            Format::App => app::make(&parts, &directory)?,
            Format::Folder => folder::make(&parts, &directory)?,
            Format::Single => single::make(&parts, &directory)?,
        };
        if options.zip {
            let archive = directory.join(format!("{name}-{}.zip", package.version));
            archive::zip(&bundled, &archive)?;
            made.push(archive);
        }
        made.push(bundled);
        remove(&work)?;
    }
    Ok(made)
}

fn formats(options: &Options, definition: &Definition, system: &str) -> Result<Vec<Format>> {
    let able: &[Format] = match system {
        "macos" => &[Format::App],
        _ => &[Format::Folder, Format::Single],
    };
    let told = Some(options.formats.clone()).filter(|formats| !formats.is_empty());
    let told = told.or_else(|| definition.bundle.formats.clone());
    let mut formats = told.unwrap_or_else(|| vec![able[0]]);
    formats.dedup();
    if formats.is_empty() {
        return Err("bundle.formats: there is none in it".into());
    }
    match formats.iter().find(|format| !able.contains(format)) {
        Some(format) => {
            let able: Vec<&str> = able.iter().map(|format| format.name()).collect();
            Err(format!(
                "the format {} is not for {system}, which has {}",
                format.name(),
                able.join(" and ")
            ))
        }
        None => Ok(formats),
    }
}

/// Copies the assets into `directory`.
fn copy_assets(parts: &Parts, directory: &Path) -> Result<()> {
    for (to, from) in parts.assets {
        copy(from, &directory.join(to))?;
    }
    Ok(())
}

fn at<T>(path: &Path, result: std::io::Result<T>) -> Result<T> {
    result.map_err(|e| format!("{}: {e}", path.display()))
}

fn copy(from: &Path, to: &Path) -> Result<()> {
    create(to.parent().unwrap_or(Path::new("")))?;
    at(from, std::fs::copy(from, to))?;
    Ok(())
}

fn create(directory: &Path) -> Result<()> {
    at(directory, std::fs::create_dir_all(directory))
}

fn remove(directory: &Path) -> Result<()> {
    if directory.exists() {
        at(directory, std::fs::remove_dir_all(directory))?;
    }
    Ok(())
}

/// Makes `directory` one with nothing in it.
fn empty(directory: &Path) -> Result<()> {
    remove(directory)?;
    create(directory)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::Directory;

    #[test]
    fn arguments_come_before_the_definition_and_that_before_the_usual() {
        let app = Directory::new("formats");
        let chosen = |definition: &str, told: &[Format], system: &str| {
            app.write("lorius.ncl", definition);
            let definition = Definition::load(app.path(), system).unwrap();
            let options = Options {
                formats: told.to_vec(),
                ..Options::default()
            };
            formats(&options, &definition, system)
        };
        use Format::{App, Folder, Single};
        assert_eq!(chosen("{}", &[], "macos"), Ok(vec![App]));
        assert_eq!(chosen("{}", &[], "windows"), Ok(vec![Folder]));
        let single = "{ bundle.formats = ['Single] }";
        assert_eq!(chosen(single, &[], "windows"), Ok(vec![Single]));
        assert_eq!(
            chosen(single, &[Folder, Single], "windows"),
            Ok(vec![Folder, Single])
        );
        assert!(chosen(single, &[], "macos").is_err());
        assert!(chosen("{}", &[App], "windows").is_err());
    }
}
