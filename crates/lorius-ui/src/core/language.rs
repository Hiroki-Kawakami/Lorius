/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

//! The language of the app: the one of those it has that the user prefers, or that it was told.

use std::cell::{Cell, RefCell};
use std::sync::{PoisonError, RwLock};

const DEFAULT: &str = "en";

/// For threads that run no app.
static SHARED: RwLock<&str> = RwLock::new(DEFAULT);

thread_local! {
    static CURRENT: Cell<Option<&'static str>> = const { Cell::new(None) };
    static ADDED: RefCell<Vec<(&'static str, Strings)>> = const { RefCell::new(Vec::new()) };
}

/// By keys.
type Strings = &'static [(&'static str, &'static str)];

/// The language the app is in, one of those given to
/// [`App::set_languages`](crate::App::set_languages), or else "en". Views run again when it
/// changes.
pub fn language() -> &'static str {
    let shared = || *SHARED.read().unwrap_or_else(PoisonError::into_inner);
    CURRENT.get().unwrap_or_else(shared)
}

pub(crate) fn set(language: &'static str) {
    CURRENT.set(Some(language));
    *SHARED.write().unwrap_or_else(PoisonError::into_inner) = language;
}

/// Goes back to what there is before an app says anything.
pub(crate) fn reset() {
    CURRENT.set(Some(DEFAULT));
    ADDED.with_borrow_mut(Vec::clear);
}

pub(crate) fn add(language: &'static str, strings: Strings) {
    ADDED.with_borrow_mut(|added| added.push((language, strings)));
}

/// What the app has Lorius say for `key` in the language it is in.
pub(crate) fn lorius_string(key: &str) -> Option<&'static str> {
    let current = language();
    ADDED.with_borrow(|added| {
        let all = added
            .iter()
            .rev()
            .filter(|(language, _)| *language == current);
        let mut all = all.flat_map(|(_, strings)| *strings);
        all.find(|(known, _)| *known == key).map(|(_, text)| *text)
    })
}

/// The one of `available` that is best for who prefers `preferred`, the first most; the first of
/// `available` where none is.
pub(crate) fn choose(available: &[&'static str], preferred: &[String]) -> &'static str {
    let best = preferred.iter().find_map(|wanted| {
        let wanted = Tag::new(wanted);
        let near = available.iter().filter_map(|&tag| {
            let nearness = Tag::new(tag).nearness(&wanted)?;
            Some((nearness, tag))
        });
        // Of those as near, the first.
        near.reduce(|best, next| if next.0 > best.0 { next } else { best })
    });
    best.map(|(_, tag)| tag)
        .or(available.first().copied())
        .unwrap_or(DEFAULT)
}

#[derive(PartialEq)]
struct Tag {
    language: String,
    script: Option<String>,
    region: Option<String>,
}

impl Tag {
    fn new(tag: &str) -> Self {
        let tag = tag.to_lowercase();
        let mut parts = tag.split(['-', '_']);
        let language = parts.next().unwrap_or_default().to_owned();
        let rest: Vec<&str> = parts.collect();
        let of = |lengths: &[usize]| {
            let part = rest.iter().find(|part| lengths.contains(&part.len()));
            part.map(|part| (*part).to_owned())
        };
        let region = of(&[2, 3]);
        let script = of(&[4]).or_else(|| {
            let traditional = matches!(region.as_deref(), Some("tw" | "hk" | "mo"));
            let script = if traditional { "hant" } else { "hans" };
            (language == "zh").then(|| script.into())
        });
        Self {
            language,
            script,
            region,
        }
    }

    /// `None` for another language, else more the nearer.
    fn nearness(&self, wanted: &Self) -> Option<u8> {
        if self.language != wanted.language {
            return None;
        }
        let region = if self.region == wanted.region {
            2
        } else {
            u8::from(self.region.is_none())
        };
        Some(3 * u8::from(self.script == wanted.script) + region)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_nearest_of_what_the_user_prefers_is_chosen() {
        let chosen = |available: &[&'static str], preferred: &[&str]| {
            let preferred: Vec<String> = preferred.iter().map(|&p| p.into()).collect();
            choose(available, &preferred)
        };
        let some = ["en", "ja", "pt-BR", "zh-Hans", "zh-Hant"];
        assert_eq!(chosen(&some, &["ja-JP", "en-US"]), "ja");
        assert_eq!(chosen(&some, &["fr-FR", "ja-JP"]), "ja");
        assert_eq!(chosen(&some, &["pt-PT"]), "pt-BR");
        assert_eq!(chosen(&some, &["zh-TW"]), "zh-Hant");
        assert_eq!(chosen(&some, &["zh-Hant-HK"]), "zh-Hant");
        assert_eq!(chosen(&some, &["zh-CN"]), "zh-Hans");
        assert_eq!(chosen(&["en", "en-GB"], &["en-GB"]), "en-GB");
        assert_eq!(chosen(&["en-GB", "en"], &["en-US"]), "en");
        assert_eq!(chosen(&["ja", "en"], &["fr"]), "ja");
        assert_eq!(chosen(&[], &["fr"]), "en");
    }
}
