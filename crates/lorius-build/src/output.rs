/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

//! The files an app comes with, and how its code gets at them.

use std::collections::BTreeMap;
use std::fmt::Write;
use std::path::{Path, PathBuf};

/// Where the files an app comes with are.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Placing {
    /// As cargo runs it: in the executable, but for `bundle.files`, which stay where they are.
    Development,
    /// Among the assets beside the executable.
    Beside,
    /// In the executable.
    Inside,
}

/// Tells a build script how the app is bundled.
pub(crate) const PLACING: &str = "LORIUS_PLACING";

impl Placing {
    /// As [`PLACING`] tells it.
    pub(crate) fn from_env() -> Self {
        match std::env::var(PLACING).as_deref() {
            Ok("beside") => Self::Beside,
            Ok("inside") => Self::Inside,
            _ => Self::Development,
        }
    }

    #[cfg(feature = "bundle")]
    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::Development => "",
            Self::Beside => "beside",
            Self::Inside => "inside",
        }
    }
}

pub(crate) struct Files {
    pub(crate) placing: Placing,
    /// Where each goes among the assets, and where it is from.
    pub(crate) beside: Vec<(String, PathBuf)>,
}

impl Files {
    pub(crate) fn new(placing: Placing) -> Self {
        Self {
            placing,
            beside: Vec::new(),
        }
    }

    /// Has the file `from` come with the app at `to`. Returns code for what is in it, unless it is
    /// beside the executable.
    pub(crate) fn add(&mut self, to: &str, from: &Path) -> Option<String> {
        if self.placing == Placing::Beside {
            self.beside.push((to.into(), from.into()));
            None
        } else {
            Some(format!("include_bytes!({:?})", from.to_string_lossy()))
        }
    }

    /// Code for an `AssetFile`.
    pub(crate) fn asset(&mut self, to: &str, from: &Path) -> String {
        match self.add(to, from) {
            Some(data) => format!("AssetFile::embedded({data})"),
            None => format!("AssetFile::bundled({to:?})"),
        }
    }
}

/// Where among the assets goes what the definition calls `name`.
pub(crate) fn path(section: &str, name: &str) -> String {
    format!("{section}/{}", name.replace('.', "/"))
}

/// A module with a constant for each of `values`, by their names, and modules for groups. The
/// constants are of the first type in `uses`, which has all that is needed for them.
pub(crate) fn module(name: &str, uses: &[&str], values: &BTreeMap<String, String>) -> String {
    let values: Vec<_> = values.iter().map(|(n, v)| (n.as_str(), v)).collect();
    nested(name, "super::lorius", uses, &values)
}

fn nested(name: &str, from: &str, uses: &[&str], values: &[(&str, &String)]) -> String {
    let mut code = format!("pub mod {name} {{\nuse {from}::{{{}}};\n", uses.join(", "));
    let mut groups: BTreeMap<&str, Vec<(&str, &String)>> = BTreeMap::new();
    for (name, value) in values {
        if let Some((group, name)) = name.split_once('.') {
            groups.entry(group).or_default().push((name, value));
        } else {
            let kind = uses[0];
            let name = name.to_uppercase();
            let _ = writeln!(code, "pub const {name}: {kind} = {value};");
        }
    }
    for (name, values) in groups {
        code += &nested(name, "super", uses, &values);
    }
    code + "}\n"
}
