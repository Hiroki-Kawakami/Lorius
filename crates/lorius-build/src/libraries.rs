/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

//! Links libraries that are not of Rust to an app, and has them found when it runs.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::definition::Library;
use crate::output::Placing;
use crate::{Result, run};

/// Has cargo link the libraries, with copies in `directory` for an app that cargo runs.
pub(crate) fn link(
    libraries: &BTreeMap<String, Library>,
    target: &str,
    placing: Placing,
    directory: &Path,
) -> Result<()> {
    let link = |file: &Path| println!("cargo::rustc-link-arg={}", file.display());
    let (dynamic, fixed) = choose(libraries, placing)?;
    fixed.into_iter().for_each(link);
    if dynamic.is_empty() {
        return Ok(());
    }
    place(&dynamic, target, directory)?;
    for library in dynamic {
        match (&library.import, &library.dynamic) {
            (Some(import), _) => link(import),
            (None, Some(_)) if target == "windows" => {
                return Err(
                    "bundle.libraries: a DLL needs the file to link for it as `\"import\"`".into(),
                );
            }
            (None, Some(dynamic)) => link(&directory.join(file_name(dynamic))),
            (None, None) => {}
        }
    }
    if target == "macos" {
        let places = match placing {
            Placing::Development => directory.to_string_lossy().into_owned(),
            _ => "@executable_path/../Frameworks".into(),
        };
        println!("cargo::rustc-link-arg=-Wl,-rpath,{places}");
    } else {
        // Cargo has what it runs look for DLLs there.
        println!("cargo::rustc-link-search=native={}", directory.display());
    }
    Ok(())
}

/// Those to come with the app, and those to be in it.
fn choose(
    libraries: &BTreeMap<String, Library>,
    placing: Placing,
) -> Result<(Vec<&Library>, Vec<&Path>)> {
    let (mut dynamic, mut all_fixed) = (Vec::new(), Vec::new());
    for (name, library) in libraries {
        let fixed = library.fixed.as_deref();
        match (placing, &library.dynamic, fixed) {
            (Placing::Inside, _, Some(fixed)) | (_, None, Some(fixed)) => all_fixed.push(fixed),
            (Placing::Inside, Some(_), None) => {
                return Err(format!(
                    "bundle.libraries.{name}: it has no `static` file, which an app in a single \
                     file needs: add one, or use the format 'Folder"
                ));
            }
            (_, Some(_), _) => dynamic.push(library),
            // For another system.
            (_, None, None) => {}
        }
    }
    Ok((dynamic, all_fixed))
}

fn file_name(path: &Path) -> &std::ffi::OsStr {
    path.file_name().unwrap_or_default()
}

/// Copies the libraries an app with these comes with to `directory`, where they find each other.
#[cfg(feature = "bundle")]
pub(crate) fn bundle(
    libraries: &BTreeMap<String, Library>,
    target: &str,
    directory: &Path,
) -> Result<Vec<PathBuf>> {
    let (dynamic, _) = choose(libraries, Placing::Beside)?;
    place(&dynamic, target, directory)
}

fn place(libraries: &[&Library], target: &str, directory: &Path) -> Result<Vec<PathBuf>> {
    let files: Vec<&PathBuf> = libraries
        .iter()
        .filter_map(|l| l.dynamic.as_ref())
        .collect();
    if files.is_empty() {
        return Ok(Vec::new());
    }
    std::fs::create_dir_all(directory).map_err(|e| format!("{}: {e}", directory.display()))?;
    let mut copies = Vec::new();
    for file in &files {
        let to = directory.join(file_name(file));
        if copies.contains(&to) {
            let name = file_name(file).display();
            return Err(format!("bundle.libraries: two have the file name {name}"));
        }
        // The copy may be there and one that cannot be written to.
        let _ = std::fs::remove_file(&to);
        let data = std::fs::read(file).map_err(|e| format!("{}: {e}", file.display()))?;
        std::fs::write(&to, data).map_err(|e| format!("{}: {e}", to.display()))?;
        copies.push(to);
    }
    if target == "macos" {
        rename(&copies)?;
    }
    Ok(copies)
}

/// Has each library go by its file name wherever the app says libraries are, for the app and
/// for the others of `files`.
fn rename(files: &[PathBuf]) -> Result<()> {
    let mut names = Vec::new();
    for file in files {
        let told = run(Command::new("otool").arg("-D").arg(file))?;
        let own = told.lines().rfind(|line| !line.ends_with(':'));
        let own = own.ok_or_else(|| format!("{} is no library", file.display()))?;
        let new = format!("@rpath/{}", file_name(file).to_string_lossy());
        names.push((own.trim().to_owned(), new));
    }
    for (file, (own, new)) in files.iter().zip(&names) {
        let mut command = Command::new("install_name_tool");
        let mut changed = own != new;
        command.args(["-id", new]);
        let uses = run(Command::new("otool").arg("-L").arg(file))?;
        for (old, new) in &names {
            let used = |line: &str| line.trim().starts_with(&format!("{old} "));
            if old != new && uses.lines().any(used) {
                command.args(["-change", old, new]);
                changed = true;
            }
        }
        if changed {
            run(command.arg(file))?;
            // What is signed no longer fits, and would not be loaded.
            run(Command::new("codesign")
                .args(["--force", "--sign", "-"])
                .arg(file))?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn library(dynamic: Option<&str>, fixed: Option<&str>) -> BTreeMap<String, Library> {
        let library = Library {
            dynamic: dynamic.map(Into::into),
            import: None,
            fixed: fixed.map(Into::into),
        };
        BTreeMap::from([("foo".into(), library)])
    }

    #[test]
    fn a_single_file_takes_static_libraries() {
        let count = |libraries, placing| {
            let (dynamic, fixed) = choose(&libraries, placing)?;
            Ok((dynamic.len(), fixed.len()))
        };
        let both = || library(Some("foo.dll"), Some("foo.lib"));
        assert_eq!(count(both(), Placing::Development), Ok((1, 0)));
        assert_eq!(count(both(), Placing::Beside), Ok((1, 0)));
        assert_eq!(count(both(), Placing::Inside), Ok((0, 1)));
        let fixed = library(None, Some("foo.lib"));
        assert_eq!(count(fixed, Placing::Beside), Ok((0, 1)));
        assert_eq!(count(library(None, None), Placing::Inside), Ok((0, 0)));
        let error: Result<_> = count(library(Some("foo.dll"), None), Placing::Inside);
        assert!(
            error
                .unwrap_err()
                .starts_with("bundle.libraries.foo: it has no `static`")
        );
    }
}
