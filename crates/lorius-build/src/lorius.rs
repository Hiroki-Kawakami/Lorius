/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

//! What Lorius says itself, in languages that apps can add to.

use std::collections::BTreeMap;
use std::fmt::Write;

use serde_json::{Map, Value};

use crate::Result;
use crate::definition::{SYSTEMS, check_name, evaluate};
use crate::strings::Template;

/// The name for what is of Lorius among what is of the app.
pub(crate) const NAME: &str = "lorius";

const ENGLISH: &str = "en";

/// By language, as Nickel.
pub(crate) const STRINGS: [(&str, &str); 2] = [
    (ENGLISH, include_str!("../strings/en.ncl")),
    ("ja", include_str!("../strings/ja.ncl")),
];

/// What the app has Lorius say, apart from what it says by itself.
#[derive(Debug, Default)]
pub(crate) struct Own {
    /// What there is to say, in English.
    pub(crate) known: BTreeMap<String, String>,
    /// By language, what the app says in place of it.
    pub(crate) given: BTreeMap<String, Value>,
}

impl Own {
    /// Code that has Lorius say what is in `strings` for `languages`, but for what it says in
    /// English by itself.
    pub(crate) fn code(
        &self,
        strings: &BTreeMap<String, Map<String, Value>>,
        languages: &[&str],
        warnings: &mut Vec<String>,
    ) -> Result<String> {
        let mut code = String::new();
        for &language in languages {
            self.check(language, warnings)?;
            let said = strings[language].get(NAME).and_then(Value::as_object);
            let differs = |(key, text): &(&String, &Value)| {
                let english = self.known.get(*key).map(String::as_str);
                text.as_str() != english
            };
            let said: Vec<_> = said
                .into_iter()
                .flatten()
                .filter(differs)
                .filter_map(|(key, text)| Some((key, text.as_str()?)))
                .collect();
            if !said.is_empty() {
                let _ = writeln!(code, "app.add_lorius_strings({language:?}, &{said:?});");
            }
        }
        Ok(code)
    }

    fn check(&self, language: &str, warnings: &mut Vec<String>) -> Result<()> {
        let nothing = Value::Object(Map::new());
        let given = self.given.get(language).unwrap_or(&nothing);
        let given = given.as_object().ok_or_else(|| {
            format!("strings.{language}.{NAME}: it is for what Lorius says, by keys")
        })?;
        for (key, text) in given {
            let at = |e: &str| format!("strings.{language}.{NAME}.{key}: {e}");
            let known = self.known.get(key);
            let known = known.ok_or_else(|| at("Lorius says no such thing"))?;
            let known = Template::parse(known)?;
            let text = text
                .as_str()
                .ok_or_else(|| at("it has to be one string, as no argument of it is a number"))?;
            let arguments = known.arguments();
            if Template::parse(text).map_err(|e| at(&e))?.arguments() != arguments {
                return Err(at(&format!("its arguments are {arguments:?}")));
            }
        }
        let base = language.split('-').next().unwrap_or_default();
        if STRINGS.iter().any(|(known, _)| *known == base) {
            return Ok(());
        }
        let missing = self.known.keys().filter(|key| !given.contains_key(*key));
        let missing: Vec<&str> = missing.map(String::as_str).collect();
        if !missing.is_empty() {
            warnings.push(format!(
                "strings.{language}.{NAME} lacks what Lorius then says in English: {}",
                missing.join(", ")
            ));
        }
        Ok(())
    }
}

/// Functions for what Lorius says in English, or as an app has it say.
#[doc(hidden)]
pub fn english() -> Result<String> {
    let [macos, windows] = SYSTEMS.map(|system| Ok(evaluate("{}", system)?.own.known));
    let (macos, windows): (Result<_>, Result<_>) = (macos, windows);
    let (macos, windows) = (macos?, windows?);
    let mut code = String::new();
    for (key, text) in &macos {
        check_name(key)?;
        let other = windows
            .get(key)
            .ok_or_else(|| format!("{key} is missing"))?;
        let template = Template::parse(text)?;
        let arguments = template.arguments();
        if Template::parse(other)?.arguments() != arguments {
            return Err(format!("{key} has other arguments on another system"));
        }
        let english = if text == other {
            format!("{text:?}")
        } else {
            format!("if cfg!(target_os = \"macos\") {{ {text:?} }} else {{ {other:?} }}")
        };
        let list: Vec<String> = arguments.iter().map(|a| format!("{a}: &str")).collect();
        let returned = if list.is_empty() {
            "&'static str"
        } else {
            "String"
        };
        let _ = write!(
            code,
            "\npub fn {key}({}) -> {returned} {{\nlorius_string({key:?}).unwrap_or({english})",
            list.join(", ")
        );
        for argument in arguments {
            let _ = write!(code, ".replace(\"{{{argument}}}\", {argument})");
        }
        code.push_str("\n}\n");
    }
    Ok(code)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_language_says_all_there_is() {
        for system in SYSTEMS {
            for (language, _) in STRINGS {
                let definition = format!("{{ strings.{language} = {{}} }}");
                let evaluated = evaluate(&definition, system).unwrap();
                let said = &evaluated.value["strings"][language][NAME];
                let mut own = evaluated.own;
                own.given = BTreeMap::from([(language.into(), said.clone())]);
                own.check(language, &mut Vec::new()).unwrap();
                let said: Vec<_> = said.as_object().unwrap().keys().collect();
                assert_eq!(said, own.known.keys().collect::<Vec<_>>());
            }
        }
    }
}
