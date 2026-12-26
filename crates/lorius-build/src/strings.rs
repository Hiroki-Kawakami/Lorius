/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

//! Makes a function of each string, which says it in the language the app is in.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write;

use serde::Deserialize;
use serde_json::{Map, Value};

use crate::Result;
use crate::definition::check_name;

/// Short for the numbers from 0 on, in this order.
const NAMED: [&str; 3] = ["zero", "one", "two"];

#[derive(Debug, Clone, PartialEq)]
enum Part {
    Text(String),
    Argument(String),
}

#[derive(Debug, PartialEq)]
pub(crate) struct Template(Vec<Part>);

#[derive(Debug, PartialEq)]
enum Said {
    Always(Template),
    /// As the first condition that the argument `by`, an integer, meets.
    By {
        by: String,
        cases: Vec<(Condition, Template)>,
        other: Template,
    },
}

/// Code that tells whether `__n` is a number it is for.
#[derive(Debug, PartialEq)]
struct Condition(String);

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Case {
    when: String,
    text: String,
}

enum Entry<'a> {
    Said(Said),
    Group(&'a Map<String, Value>),
}

impl Template {
    pub(crate) fn parse(text: &str) -> Result<Self> {
        let mut parts = Vec::new();
        let mut plain = String::new();
        let mut rest = text;
        while let Some(at) = rest.find(['{', '}']) {
            plain.push_str(&rest[..at]);
            let brace = &rest[at..=at];
            rest = &rest[at + 1..];
            if let Some(after) = rest.strip_prefix(brace) {
                plain.push_str(brace);
                rest = after;
                continue;
            }
            let argument = rest.split_once('}').filter(|_| brace == "{");
            let Some((argument, after)) = argument else {
                return Err(format!(
                    "{text:?} has a {brace} alone: write {brace}{brace} for one that shows"
                ));
            };
            check_name(argument)?;
            if !plain.is_empty() {
                parts.push(Part::Text(std::mem::take(&mut plain)));
            }
            parts.push(Part::Argument(argument.into()));
            rest = after;
        }
        plain.push_str(rest);
        if !plain.is_empty() || parts.is_empty() {
            parts.push(Part::Text(plain));
        }
        Ok(Self(parts))
    }

    pub(crate) fn arguments(&self) -> BTreeSet<&str> {
        let arguments = self.0.iter().filter_map(|part| match part {
            Part::Argument(name) => Some(name.as_str()),
            Part::Text(_) => None,
        });
        arguments.collect()
    }

    /// For a string without arguments.
    fn plain(&self) -> String {
        let text = self.0.iter().map(|part| match part {
            Part::Text(text) | Part::Argument(text) => text.as_str(),
        });
        text.collect()
    }

    fn format(&self) -> String {
        let mut text = String::new();
        for part in &self.0 {
            match part {
                Part::Text(plain) => text += &plain.replace('{', "{{").replace('}', "}}"),
                Part::Argument(name) => {
                    let _ = write!(text, "{{{name}}}");
                }
            }
        }
        format!("format!({text:?})")
    }
}

impl Condition {
    fn parse(text: &str) -> Result<Self> {
        let any: Result<Vec<String>> = text.split('|').map(|one| Self::one(one.trim())).collect();
        let e = |e| format!("{text:?} is no condition: {e}");
        Ok(Self(any.map_err(e)?.join(" || ")))
    }

    fn one(text: &str) -> Result<String> {
        if let Some(end) = text.strip_prefix('*') {
            let digits = !end.is_empty() && end.chars().all(|c| c.is_ascii_digit());
            let number = end.parse::<u64>().ok().filter(|_| digits);
            let of = u32::try_from(end.len()).ok();
            let of = of.and_then(|digits| 10_u64.checked_pow(digits));
            let (Some(number), Some(of)) = (number, of) else {
                return Err(format!("{end:?} after * has to be a few digits"));
            };
            return Ok(format!("__n.unsigned_abs() % {of} == {number}"));
        }
        let signs = [">=", "<=", ">", "<"];
        let compared = signs.iter().find_map(|&s| Some((s, text.strip_prefix(s)?)));
        let (sign, number) = compared.unwrap_or(("==", text));
        let number: i64 = number.trim().parse().map_err(|_| {
            format!("{text:?} has to be as 1, *1, >1, >=1, <1 or <=1, with | between many")
        })?;
        Ok(format!("__n {sign} {number}"))
    }
}

impl Said {
    fn arguments(&self) -> BTreeSet<&str> {
        match self {
            Self::Always(template) => template.arguments(),
            Self::By { by, cases, other } => {
                let texts = cases.iter().map(|(_, text)| text).chain([other]);
                let shown = texts.flat_map(Template::arguments);
                shown.chain([by.as_str()]).collect()
            }
        }
    }

    fn code(&self) -> String {
        match self {
            Self::Always(template) if template.arguments().is_empty() => {
                format!("{:?}", template.plain())
            }
            Self::Always(template) => template.format(),
            Self::By { cases, other, .. } if cases.is_empty() => other.format(),
            Self::By { by, cases, other } => {
                let mut code = format!(
                    "{{ let __n: i128 = ::std::convert::TryInto::try_into({by})\
                     .unwrap_or(i128::MAX); "
                );
                for (Condition(condition), text) in cases {
                    let _ = write!(code, "if {condition} {{ {} }} else ", text.format());
                }
                code + &format!("{{ {} }} }}", other.format())
            }
        }
    }
}

fn entry(value: &Value) -> Result<Entry<'_>> {
    let fields = match value {
        Value::String(text) => return Ok(Entry::Said(Said::Always(Template::parse(text)?))),
        Value::Object(fields) => fields,
        other => return Err(format!("{other} is no string")),
    };
    let chosen = |key: &String| {
        let key = key.as_str();
        key == "other" || key == "cases" || NAMED.contains(&key)
    };
    let Some(Value::String(by)) = fields.get("by").filter(|_| fields.keys().any(chosen)) else {
        return Ok(Entry::Group(fields));
    };
    check_name(by)?;
    if let Some(key) = fields.keys().find(|key| *key != "by" && !chosen(key)) {
        return Err(format!(
            "it has {key:?}, where only {}, cases and other can be",
            NAMED.join(", ")
        ));
    }
    let text = |key: &str| {
        let text = fields.get(key).map(|text| {
            let text = text.as_str().ok_or_else(|| format!("{key} is no string"))?;
            Template::parse(text)
        });
        text.transpose()
    };
    let mut cases = Vec::new();
    for (number, name) in NAMED.iter().enumerate() {
        if let Some(text) = text(name)? {
            cases.push((Condition(format!("__n == {number}")), text));
        }
    }
    if let Some(given) = fields.get("cases") {
        let given = Vec::<Case>::deserialize(given).map_err(|e| format!("cases: {e}"))?;
        for case in given {
            cases.push((Condition::parse(&case.when)?, Template::parse(&case.text)?));
        }
    }
    Ok(Entry::Said(Said::By {
        by: by.clone(),
        cases,
        other: text("other")?.ok_or("it has no other, for all other numbers")?,
    }))
}

/// Code for the strings of `languages`, the first of which is for all others.
pub(crate) fn code(
    strings: &BTreeMap<String, Map<String, Value>>,
    languages: &[&str],
) -> Result<String> {
    // Under a name that no string has.
    let mut code = String::from("use super::lorius as __lorius;\n");
    let _ = writeln!(code, "pub const LANGUAGES: &[&str] = &{languages:?};");
    if !languages.is_empty() {
        let all: Vec<_> = languages.iter().map(|&l| (l, &strings[l])).collect();
        group(&all, "", &mut code)?;
    }
    Ok(code)
}

fn group(all: &[(&str, &Map<String, Value>)], path: &str, code: &mut String) -> Result<()> {
    let keys: BTreeSet<&String> = all.iter().flat_map(|(_, map)| map.keys()).collect();
    for key in keys {
        let whole = format!("{path}{key}");
        let at = |language: &str, e: String| format!("strings.{language}.{whole}: {e}");
        check_name(key).map_err(|e| format!("strings: {e}"))?;
        let mut said = Vec::new();
        let mut groups = Vec::new();
        for (language, map) in all {
            let value = map
                .get(key)
                .ok_or_else(|| at(language, "it is missing".into()))?;
            match entry(value).map_err(|e| at(language, e))? {
                Entry::Said(one) => said.push((*language, one)),
                Entry::Group(fields) => groups.push((*language, fields)),
            }
        }
        if said.is_empty() {
            let _ = writeln!(code, "pub mod {key} {{\nuse super::__lorius;");
            group(&groups, &format!("{whole}."), code)?;
            code.push_str("}\n");
        } else if let Some((language, _)) = groups.first() {
            let e = "it is a group of strings, and not in another language";
            return Err(at(language, e.into()));
        } else {
            function(key, &said, code).map_err(|(language, e)| at(language, e))?;
        }
    }
    Ok(())
}

fn function<'a>(
    name: &str,
    said: &[(&'a str, Said)],
    code: &mut String,
) -> std::result::Result<(), (&'a str, String)> {
    let (first, known) = &said[0];
    let arguments = known.arguments();
    for (language, one) in said {
        let own = one.arguments();
        if own != arguments {
            let e = format!("it has the arguments {own:?}, and {arguments:?} in {first:?}");
            return Err((language, e));
        }
    }
    let decides = |argument: &str| {
        let mut said = said.iter();
        said.any(|(_, one)| matches!(one, Said::By { by, .. } if by == argument))
    };
    let list: Vec<String> = arguments
        .iter()
        .map(|argument| {
            let number = if decides(argument) {
                " + Copy + TryInto<i128>"
            } else {
                ""
            };
            format!("{argument}: impl ::std::fmt::Display{number}")
        })
        .collect();
    let returned = if list.is_empty() {
        "&'static str"
    } else {
        "String"
    };
    let _ = writeln!(
        code,
        "pub fn {name}({}) -> {returned} {{\nmatch __lorius::language() {{",
        list.join(", ")
    );
    for (language, one) in &said[1..] {
        let _ = writeln!(code, "{language:?} => {},", one.code());
    }
    let _ = writeln!(code, "_ => {},\n}}\n}}", known.code());
    Ok(())
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn made(strings: Value, languages: &[&str]) -> Result<String> {
        code(&serde_json::from_value(strings).unwrap(), languages)
    }

    #[test]
    fn strings_become_functions() {
        let strings = json!({
            "en": {
                "hello": "Hello, {name}",
                "files": { "by": "count", "one": "{count} file", "other": "{count} files" },
                "menu": { "export": "Export {{all}}…" },
            },
            "ja": {
                "hello": "こんにちは、{name}さん",
                "files": { "by": "count", "other": "{count}個のファイル" },
                "menu": { "export": "すべて書き出す…" },
            },
        });
        let code = made(strings, &["en", "ja"]).unwrap();
        for part in [
            "pub fn hello(name: impl ::std::fmt::Display) -> String {\nmatch __lorius::language() {\n\
             \"ja\" => format!(\"こんにちは、{name}さん\"),\n_ => format!(\"Hello, {name}\"),",
            "\"ja\" => format!(\"{count}個のファイル\"),",
            "pub fn files(count: impl ::std::fmt::Display + Copy + TryInto<i128>) -> String {",
            "if __n == 1 { format!(\"{count} file\") } else { format!(\"{count} files\") } }",
            "pub mod menu {\nuse super::__lorius;\npub fn export() -> &'static str {",
            "_ => \"Export {all}…\",",
        ] {
            assert!(code.contains(part), "{part}\n\n{code}");
        }
    }

    #[test]
    fn numbers_choose_what_is_said() {
        let strings = json!({ "en": { "shared": {
            "by": "count",
            "cases": [
                { "when": "*11 | *012", "text": "{name}: ends" },
                { "when": ">= 10|<-2", "text": "many" },
            ],
            "other": "{count}",
            "two": "two",
            "zero": "none",
        } } });
        let code = made(strings, &["en"]).unwrap();
        for part in [
            "(count: impl ::std::fmt::Display + Copy + TryInto<i128>, name: impl ::std::fmt::Display)",
            "if __n == 0 { format!(\"none\") } else if __n == 2 { format!(\"two\") } else \
             if __n.unsigned_abs() % 100 == 11 || __n.unsigned_abs() % 1000 == 12 \
             { format!(\"{name}: ends\") } else if __n >= 10 || __n < -2 { format!(\"many\") } \
             else { format!(\"{count}\") } }",
        ] {
            assert!(code.contains(part), "{part}\n\n{code}");
        }
        for wrong in [
            "",
            "*",
            "*x",
            "*-1",
            "1.5",
            "=1",
            "1 |",
            "*99999999999999999999",
        ] {
            let error = Condition::parse(wrong).unwrap_err();
            assert!(error.contains("is no condition"), "{error}");
        }
    }

    #[test]
    fn languages_have_to_say_the_same() {
        for (english, japanese, told) in [
            (json!({"a": ""}), json!({}), "strings.ja.a: it is missing"),
            (json!({}), json!({"a": ""}), "strings.en.a: it is missing"),
            (
                json!({"m": {"a": ""}}),
                json!({"m": {}}),
                "strings.ja.m.a: it is missing",
            ),
            (
                json!({"a": "{x}"}),
                json!({"a": "{y}"}),
                "strings.ja.a: it has the arguments {\"y\"}, and {\"x\"} in \"en\"",
            ),
            (json!({"a": "{"}), json!({"a": ""}), "a { alone"),
            (json!({"a": "}"}), json!({"a": ""}), "a } alone"),
            (
                json!({"a": "{x:?}"}),
                json!({"a": ""}),
                "\"x:?\" cannot be a name",
            ),
            (json!({"a": 1}), json!({"a": ""}), "1 is no string"),
            (
                json!({"a": {"by": "n", "few": "", "other": ""}}),
                json!({"a": ""}),
                "it has \"few\", where only",
            ),
            (
                json!({"a": {"by": "n", "one": ""}}),
                json!({"a": ""}),
                "it has no other",
            ),
            (
                json!({"a": {"by": "n", "cases": [{"when": "1"}], "other": ""}}),
                json!({"a": ""}),
                "cases: missing field `text`",
            ),
            (json!({"a": {"b": ""}}), json!({"a": ""}), "it is a group"),
        ] {
            let error = made(json!({"en": english, "ja": japanese}), &["en", "ja"]).unwrap_err();
            assert!(error.contains(told), "{told}\n{error}");
        }
    }
}
