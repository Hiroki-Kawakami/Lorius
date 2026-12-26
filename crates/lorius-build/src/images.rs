/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

use std::collections::BTreeMap;
use std::fmt::Write;

use crate::Result;
use crate::definition::{Appearance, ImageFile};
use crate::output::{Files, path};

/// Code for the value of each.
pub(crate) fn values(
    images: &BTreeMap<String, Vec<ImageFile>>,
    languages: &[&str],
    files: &mut Files,
) -> Result<BTreeMap<String, String>> {
    let mut values = BTreeMap::new();
    for (name, variants) in images {
        let mut all = Vec::new();
        for (at, variant) in variants.iter().enumerate() {
            let extension = variant.file.extension().unwrap_or_default();
            let number = if at == 0 {
                String::new()
            } else {
                format!("-{}", at + 1)
            };
            let to = path("images", name);
            let to = format!("{to}{number}.{}", extension.to_string_lossy());
            let image = match files.add(&to, &variant.file) {
                Some(data) => format!("Image::embedded({to:?}, {data})"),
                None => format!("Image::bundled({to:?})"),
            };
            all.push((image, conditions(variant, languages, name)?));
        }
        let value = match &all[..] {
            [(image, conditions)] if conditions.is_empty() => image.clone(),
            all => {
                let mut value = format!("{{ static ALL: [Variant; {}] = [", all.len());
                for (image, conditions) in all {
                    let _ = write!(value, "Variant::new({image}){conditions}, ");
                }
                value + "]; Image::from_static(&ALL) }"
            }
        };
        values.insert(name.clone(), value);
    }
    Ok(values)
}

fn conditions(variant: &ImageFile, languages: &[&str], name: &str) -> Result<String> {
    let mut conditions = String::new();
    if let Some(scale) = variant.scale {
        if !(scale.is_finite() && scale > 0.0) {
            return Err(format!("images.{name}: a scale is above 0"));
        }
        let _ = write!(conditions, ".scale({scale:?})");
    }
    if let Some(appearance) = variant.appearance {
        let appearance = match appearance {
            Appearance::Light => "Light",
            Appearance::Dark => "Dark",
        };
        let _ = write!(conditions, ".appearance(Appearance::{appearance})");
    }
    if let Some(language) = &variant.language {
        if !languages.contains(&&**language) {
            return Err(format!(
                "images.{name}: there are no strings in {language:?}"
            ));
        }
        let _ = write!(conditions, ".language({language:?})");
    }
    Ok(conditions)
}
