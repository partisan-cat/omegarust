// SPDX-License-Identifier: GPL-3.0-or-later
//! Terms that are only for some segments, chosen by the segment's ID. The rule is in the term's note, so that any term
//! base can hold it: `[ID: PS, PlayStation]`. An ID is cut into words, so "PS" is in "PS5_Stick" and "menuPSButton" but
//! not in "Steps". The rules come from OmegaQ's Java version (`GlossaryContext`).

use std::{ops::Range, sync::LazyLock};

use regex::Regex;

use crate::segmentation::Pattern;

static RULE: LazyLock<Option<Regex>> =
    LazyLock::new(|| Regex::new(r"(?i)\[\s*ID\s*:([^\]]*)\]").ok());

/// For which segments a term is.
#[derive(Debug, Default)]
pub struct Place {
    /// Each without the spaces between its words.
    words: Vec<String>,
    patterns: Vec<Pattern>,
}

/// The rule in a note, without its brackets; empty if there is none.
#[must_use]
pub fn rule(note: &str) -> String {
    let Some(rule) = RULE.as_ref() else {
        return String::new();
    };
    let all: Vec<&str> = rule
        .captures_iter(note)
        .filter_map(|c| c.get(1))
        .flat_map(|m| m.as_str().split(','))
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect();
    all.join(", ")
}

#[must_use]
pub fn without_rule(note: &str) -> String {
    let rest = RULE
        .as_ref()
        .map_or(note.into(), |rule| rule.replace_all(note, ""));
    rest.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// A note with the rule at its end.
#[must_use]
pub fn with_rule(note: &str, rule: &str) -> String {
    let note = without_rule(note);
    match rule.trim() {
        "" => note,
        rule => format!("{note} [ID: {rule}]").trim_start().to_owned(),
    }
}

impl Place {
    /// `None`: the term is for every segment. A rule with nothing in it is for none.
    #[must_use]
    pub fn of(note: &str) -> Option<Self> {
        if !note.contains('[') || !RULE.as_ref()?.is_match(note) {
            return None;
        }
        let mut out = Self::default();
        for item in rule(note).split(", ") {
            if item.len() > 2 && item.starts_with('/') && item.ends_with('/') {
                let pattern = format!("(?i){}", &item[1..item.len() - 1]);
                out.patterns.extend(Pattern::new(&pattern).ok());
            } else {
                let word = words(item).concat();
                if !word.is_empty() {
                    out.words.push(word);
                }
            }
        }
        Some(out)
    }

    /// Whether a segment with this ID, or this context, is one of them.
    #[must_use]
    pub fn accepts(&self, ids: &[&str]) -> bool {
        ids.iter().any(|id| {
            let parts = words(id);
            self.patterns.iter().any(|p| !p.find_all(id).is_empty())
                || self.words.iter().any(|w| has(&parts, w))
        })
    }
}

/// Whether some words in a row, joined, are this one.
fn has(parts: &[String], word: &str) -> bool {
    (0..parts.len()).any(|i| {
        let mut rest = word;
        for part in &parts[i..] {
            match rest.strip_prefix(part.as_str()) {
                Some("") => return true,
                Some(r) => rest = r,
                None => return false,
            }
        }
        false
    })
}

/// The words of an ID in small letters: `menuPSButton5` is menu, ps, button, 5.
fn words(id: &str) -> Vec<String> {
    let chars: Vec<(usize, char)> = id.char_indices().collect();
    let mut out: Vec<Range<usize>> = Vec::new();
    let mut open = false;
    for (i, &(at, c)) in chars.iter().enumerate() {
        if !c.is_alphanumeric() {
            open = false;
            continue;
        }
        let end = at + c.len_utf8();
        let before = if open { chars[i - 1].1 } else { ' ' };
        let cut = !open
            || before.is_numeric() != c.is_numeric()
            || (before.is_lowercase() && c.is_uppercase())
            || (before.is_uppercase()
                && c.is_uppercase()
                && chars
                    .get(i + 1)
                    .is_some_and(|(_, next)| next.is_lowercase()));
        match out.last_mut() {
            Some(last) if !cut => last.end = end,
            _ => out.push(at..end),
        }
        open = true;
    }
    out.into_iter().map(|r| id[r].to_lowercase()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn segments_by_their_id() {
        let place = Place::of("Only here [ID: PS, PlayStation, /^ns_/]").unwrap();
        for yes in [
            "PS5_Stick_Left",
            "menuPSButton",
            "Play_Station.menu",
            "ns_a",
        ] {
            assert!(place.accepts(&["", yes]), "{yes}");
        }
        for no in ["Steps", "xns_a", "", "Play"] {
            assert!(!place.accepts(&[no]), "{no}");
        }
        assert!(Place::of("nothing [here]").is_none());
        assert!(!Place::of("[ID: ]").unwrap().accepts(&["x"]));
    }

    #[test]
    fn the_note_without_it() {
        assert_eq!(rule("a [id:PS,Xbox One] b"), "PS, Xbox One");
        assert_eq!(without_rule("a [id:PS] b"), "a b");
        assert_eq!(with_rule("a [ID: PS]", "Xbox"), "a [ID: Xbox]");
        assert_eq!(with_rule("", "Xbox"), "[ID: Xbox]");
        assert_eq!(with_rule("a", " "), "a");
    }
}
