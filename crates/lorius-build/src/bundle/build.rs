/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

//! Has cargo build the app.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use serde::Deserialize;

use super::Options;
use crate::definition::{Definition, FILE, Format};
use crate::output::PLACING;
use crate::{Result, run};

#[derive(Deserialize)]
struct Metadata {
    packages: Vec<Package>,
    target_directory: PathBuf,
}

#[derive(Deserialize)]
pub(super) struct Package {
    pub(super) name: String,
    pub(super) version: String,
    manifest_path: PathBuf,
    #[serde(skip)]
    pub(super) directory: PathBuf,
}

/// What cargo tells while it builds.
#[derive(Deserialize)]
struct Message {
    executable: Option<PathBuf>,
    target: Option<Target>,
}

#[derive(Deserialize)]
struct Target {
    kind: Vec<String>,
}

pub(super) struct Build {
    pub(super) package: Package,
    /// The target as `os` has it in a definition.
    pub(super) system: &'static str,
    /// Where bundles go.
    pub(super) output: PathBuf,
    triple: String,
    target_directory: PathBuf,
}

fn cargo() -> Command {
    // Set where this runs as a subcommand of cargo.
    Command::new(std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into()))
}

impl Build {
    pub(super) fn new(options: &Options) -> Result<Self> {
        let told = run(cargo().args(["metadata", "--no-deps", "--format-version", "1"]))?;
        let metadata: Metadata = serde_json::from_str(&told).map_err(|e| e.to_string())?;
        let package = choose(metadata.packages, options.package.as_deref())?;
        let triple = match &options.target {
            Some(target) => target.clone(),
            None => host()?,
        };
        let system = if triple.ends_with("-apple-darwin") {
            "macos"
        } else if triple.contains("-windows-") {
            "windows"
        } else {
            return Err(format!("there are no bundles for {triple}"));
        };
        let mut output = metadata.target_directory.join("bundle");
        if let Some(target) = &options.target {
            output.push(target);
        }
        Ok(Self {
            package,
            system,
            output,
            triple,
            target_directory: metadata.target_directory,
        })
    }

    /// Returns the executable.
    pub(super) fn run(
        &self,
        format: Format,
        definition: &Definition,
        options: &Options,
    ) -> Result<PathBuf> {
        let mut command = cargo();
        command
            .args(["build", "--message-format", "json-render-diagnostics"])
            .args(["--package", &self.package.name])
            .env(PLACING, format.placing().name())
            .stderr(Stdio::inherit());
        if let Some(bin) = &options.bin {
            command.args(["--bin", bin]);
        }
        if !options.debug {
            command.arg("--release");
        }
        let mut features = options.features.clone();
        if format == Format::Single {
            features.extend(definition.bundle.single.features.clone());
            self.link_runtime(&mut command);
        } else if options.target.is_some() {
            command.args(["--target", &self.triple]);
        }
        if !features.is_empty() {
            command.args(["--features", &features.join(",")]);
        }
        let output = command.output().map_err(|e| format!("cargo: {e}"))?;
        if !output.status.success() {
            return Err(format!("cargo build: {}", output.status));
        }
        let told = String::from_utf8_lossy(&output.stdout);
        let messages = told
            .lines()
            .filter_map(|line| serde_json::from_str(line).ok());
        let executables: Vec<PathBuf> = messages
            .filter(|message: &Message| {
                let target = message.target.as_ref();
                target.is_some_and(|target| target.kind.iter().any(|kind| kind == "bin"))
            })
            .filter_map(|message| message.executable)
            .collect();
        match &executables[..] {
            [one] => Ok(one.clone()),
            [] => Err(format!("{} has no executable", self.package.name)),
            _ => Err("there are many executables: tell which with --bin".into()),
        }
    }

    /// Has the C runtime be in the executable. All it is made of is built for that, and is kept
    /// apart from what cargo builds otherwise.
    fn link_runtime(&self, command: &mut Command) {
        const FLAG: &str = "target-feature=+crt-static";
        command
            .args(["--target", &self.triple])
            .arg("--target-dir")
            .arg(self.target_directory.join("single"));
        // It comes before what the configuration has.
        match std::env::var("RUSTFLAGS") {
            Ok(flags) => {
                command.env("RUSTFLAGS", format!("{flags} -C {FLAG}"));
            }
            Err(_) => {
                let flags = format!("target.{}.rustflags=[\"-C\", \"{FLAG}\"]", self.triple);
                command.args(["--config", &flags]);
            }
        }
    }
}

/// The package called `name`, or else the one of this directory, or the only one with a
/// definition.
fn choose(mut packages: Vec<Package>, name: Option<&str>) -> Result<Package> {
    for package in &mut packages {
        let directory = package.manifest_path.parent();
        package.directory = directory.unwrap_or(Path::new("")).into();
    }
    if let Some(name) = name {
        let found = packages.into_iter().find(|package| package.name == name);
        return found.ok_or_else(|| format!("there is no package {name}"));
    }
    let here = std::env::current_dir().and_then(|here| here.canonicalize());
    let here = here.map_err(|e| e.to_string())?;
    packages.retain(|package| package.directory.join(FILE).is_file());
    let of_here = |package: &Package| {
        let directory = package.directory.canonicalize();
        directory.is_ok_and(|directory| here.starts_with(directory))
    };
    if let Some(at) = packages.iter().position(of_here) {
        return Ok(packages.swap_remove(at));
    }
    match packages.len() {
        1 => Ok(packages.remove(0)),
        0 => Err(format!("no package here has a {FILE}")),
        _ => Err(format!(
            "many packages have a {FILE}: tell which with --package"
        )),
    }
}

fn host() -> Result<String> {
    let rustc = std::env::var_os("RUSTC").unwrap_or_else(|| "rustc".into());
    let told = run(Command::new(rustc).arg("-vV"))?;
    let host = told.lines().find_map(|line| line.strip_prefix("host: "));
    Ok(host.ok_or("rustc does not tell its host")?.to_owned())
}
