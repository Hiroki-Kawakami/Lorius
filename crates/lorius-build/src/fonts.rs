/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

use std::collections::BTreeMap;
use std::fmt::Write;
use std::path::Path;

use write_fonts::read::{FontRef, TableProvider};
use write_fonts::types::NameId;

use crate::Result;
use crate::definition::FontFile;
use crate::output::{Files, path};

/// Code for the value of each, and for what registers the fonts.
pub(crate) fn values(
    fonts: &BTreeMap<String, FontFile>,
    files: &mut Files,
) -> Result<(BTreeMap<String, String>, String)> {
    let (mut values, mut load) = (BTreeMap::new(), String::new());
    for (name, font) in fonts {
        let family = match &font.family {
            Some(family) => family.clone(),
            None => family(&font.file).map_err(|e| format!("fonts.{name}: {e}"))?,
        };
        let extension = font.file.extension().unwrap_or_default().to_string_lossy();
        let to = format!("{}.{extension}", path("fonts", name));
        let file = files.asset(&to, &font.file);
        values.insert(name.clone(), format!("Family::Named({family:?})"));
        let _ = writeln!(load, "register(app, {family:?}, {file})?;");
    }
    Ok((values, load))
}

/// The name systems have for the family of the font in `file`.
fn family(file: &Path) -> Result<String> {
    let data = std::fs::read(file).map_err(|e| format!("{}: {e}", file.display()))?;
    let unread = "its family is told only in TTF and OTF files: set `family`";
    let font = FontRef::new(&data).map_err(|_| unread)?;
    let names = font.name().map_err(|e| e.to_string())?;
    let named = |id: NameId| {
        let mut all: Vec<_> = names
            .name_record()
            .iter()
            .filter(|record| record.name_id() == id && record.is_unicode())
            .collect();
        // English first.
        all.sort_by_key(|record| record.language_id() != 0x409);
        let name = all.first()?.string(names.string_data()).ok()?;
        Some(name.chars().collect::<String>())
    };
    named(NameId::TYPOGRAPHIC_FAMILY_NAME)
        .or_else(|| named(NameId::FAMILY_NAME))
        .ok_or_else(|| "it has no name: set `family`".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn families_have_the_names_systems_know() {
        let fonts = Path::new(env!("CARGO_MANIFEST_DIR")).join("../lorius-kit/fonts");
        assert_eq!(
            family(&fonts.join("InterVariable.ttf")).unwrap(),
            "Inter Variable"
        );
        assert_eq!(
            family(&fonts.join("JetBrainsMono-Variable.ttf")).unwrap(),
            "JetBrains Mono"
        );
        let compressed = family(&fonts.join("tabler-icons.woff2"));
        assert!(compressed.unwrap_err().contains("set `family`"));
    }
}
