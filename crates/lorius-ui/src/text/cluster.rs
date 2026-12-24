/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

//! What the user takes for one character: a base with its marks, or an emoji sequence. Covers
//! combining marks, voicing marks, emoji and flags; jamo and Indic conjuncts stay apart.

const JOINER: char = '\u{200d}';

fn extends(c: char) -> bool {
    matches!(c,
        '\u{0300}'..='\u{036f}'
        | '\u{0483}'..='\u{0489}'
        | '\u{0591}'..='\u{05bd}'
        | '\u{0610}'..='\u{061a}'
        | '\u{064b}'..='\u{065f}'
        | '\u{0e31}' | '\u{0e34}'..='\u{0e3a}' | '\u{0e47}'..='\u{0e4e}'
        | '\u{1ab0}'..='\u{1aff}'
        | '\u{1dc0}'..='\u{1dff}'
        | JOINER
        | '\u{20d0}'..='\u{20ff}'
        | '\u{3099}' | '\u{309a}'
        | '\u{fe00}'..='\u{fe0f}'
        | '\u{fe20}'..='\u{fe2f}'
        | '\u{ff9e}' | '\u{ff9f}'
        | '\u{1f3fb}'..='\u{1f3ff}'
        | '\u{e0020}'..='\u{e007f}'
        | '\u{e0100}'..='\u{e01ef}')
}

fn is_flag_half(c: char) -> bool {
    matches!(c, '\u{1f1e6}'..='\u{1f1ff}')
}

/// The byte offsets characters start at, and the end of `text`.
pub(crate) fn boundaries(text: &str) -> Vec<usize> {
    let mut out = Vec::with_capacity(text.len() + 1);
    let mut before = None;
    let mut flag_halves = 0;
    for (at, c) in text.char_indices() {
        let joined = match before {
            None => false,
            Some(_) if extends(c) => true,
            Some(JOINER) => !c.is_ascii(),
            Some('\r') => c == '\n',
            Some(b) if is_flag_half(b) && is_flag_half(c) => flag_halves % 2 == 1,
            _ => false,
        };
        if !joined {
            out.push(at);
        }
        flag_halves = if is_flag_half(c) { flag_halves + 1 } else { 0 };
        before = Some(c);
    }
    out.push(text.len());
    out
}

/// The start of the character before `from`.
pub(crate) fn before(text: &str, from: usize) -> usize {
    let starts = boundaries(text);
    let before = starts.iter().rfind(|&&at| at < from);
    before.copied().unwrap_or(0)
}

/// The end of the character at `from`.
pub(crate) fn after(text: &str, from: usize) -> usize {
    let ends = boundaries(text);
    let after = ends.iter().find(|&&at| at > from);
    after.copied().unwrap_or(text.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sequences_are_one_character() {
        for (text, count) in [
            ("", 0),
            ("abc", 3),
            ("e\u{301}a", 2),
            ("か\u{3099}き", 2),
            ("👨‍👩‍👧x", 2),
            ("👍🏽👍", 2),
            ("🇯🇵🇫🇷", 2),
            ("1\u{fe0f}\u{20e3}2", 2),
        ] {
            assert_eq!(boundaries(text).len() - 1, count, "{text}");
        }
        assert_eq!(before("a👍🏽", "a👍🏽".len()), 1);
        assert_eq!(after("👍🏽a", 0), "👍🏽".len());
    }
}
