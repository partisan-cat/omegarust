// SPDX-License-Identifier: GPL-3.0-or-later
//! Cutting a paragraph into sentences.
//!
//! Follows OmegaT's `Segmenter` (see [`srx`] for its authors), so that both programs cut alike.

pub mod own;
mod pattern;
pub mod srx;

use std::{collections::BTreeSet, ops::Range};

pub use own::{After, OwnRules, SplitRule};
pub use pattern::Pattern;
pub use srx::{Rules, RulesFile};

use crate::{Language, Text};

/// Where the segments of a text are. Between them is only white space.
///
/// With no rules, the whole text is one segment. `removed` are cuts not to make (segments joined by hand), `added`
/// are cuts to make besides (segments split by hand).
#[must_use]
pub fn cut(
    text: &Text,
    rules: Option<&Rules>,
    added: &[usize],
    removed: &[usize],
) -> Vec<Range<usize>> {
    let chars = text.chars();
    let (first, last) = trimmed(chars, 0..chars.len());
    if first == last {
        return Vec::new();
    }
    let mut breaks: BTreeSet<usize> = BTreeSet::new();
    if let Some(rules) = rules {
        // the rules see the tags spelled out, without the white space around the text
        let inner = text.slice(first..last);
        let (spelled, places) = inner.spelled_with_places();
        breaks.extend(
            rules
                .breaks(&spelled)
                .into_iter()
                .map(|b| first + places[b]),
        );
    }
    for r in removed {
        breaks.remove(r);
    }
    breaks.extend(added.iter().filter(|&&a| chars.is_char_boundary(a)));

    let mut out: Vec<Range<usize>> = Vec::new();
    let mut start = first;
    for end in breaks
        .into_iter()
        .filter(|&b| first < b && b < last)
        .chain([last])
    {
        let (from, to) = trimmed(chars, start..end);
        if from < to {
            out.push(from..to);
        }
        start = end;
    }
    out
}

/// The part of a range without the white space at its ends. Tags are not white space.
fn trimmed(chars: &str, range: Range<usize>) -> (usize, usize) {
    let part = &chars[range.clone()];
    let from = range.start + (part.len() - part.trim_start_matches(is_space).len());
    let part = &chars[from..range.end];
    (from, from + part.trim_end_matches(is_space).len())
}

/// White space, also the kind that keeps words together.
#[must_use]
pub fn is_space(c: char) -> bool {
    c.is_whitespace() || matches!(c, '\u{1C}'..='\u{1F}')
}

/// What goes between two sentences of a translation, given what was between them in the source.
#[must_use]
pub fn between<'a>(space: &'a str, source: &Language, target: &Language) -> &'a str {
    let line = space.contains(['\n', '\t', '\r']);
    if target.spaced() {
        if space.is_empty() && !source.spaced() {
            return " ";
        }
        space
    } else if line {
        space
    } else {
        ""
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::TagKind;

    fn rules(lang: &str) -> Rules {
        RulesFile::read(srx::DEFAULT)
            .and_then(|f| f.for_language(&lang.parse()?))
            .unwrap()
    }

    fn pieces(text: &Text, added: &[usize], removed: &[usize]) -> Vec<String> {
        cut(text, Some(&rules("en")), added, removed)
            .into_iter()
            .map(|r| text.slice(r).spelled())
            .collect()
    }

    #[test]
    fn sentences_without_the_space_around() {
        let t = Text::from("  One. Two?\n Three\u{A0}");
        assert_eq!(pieces(&t, &[], &[]), ["One.", "Two?", "Three"]);
        assert_eq!(pieces(&Text::from(" \n "), &[], &[]), [""; 0]);
        assert_eq!(cut(&t, None, &[], &[]).len(), 1);
    }

    #[test]
    fn joined_and_split_by_hand() {
        let t = Text::from("One. Two and a half.");
        assert_eq!(pieces(&t, &[], &[4]), ["One. Two and a half."]);
        assert_eq!(pieces(&t, &[8], &[]), ["One.", "Two", "and a half."]);
    }

    #[test]
    fn a_tag_is_never_cut() {
        let mut t = Text::from("One");
        t.push_tag(TagKind::Alone, "<x a='. B'/>");
        t.push_str(". ");
        t.push_tag(TagKind::Open, "<b>");
        t.push_str("Two");
        assert_eq!(pieces(&t, &[], &[]), ["One<x1/>.", "<g2>Two"]);
    }

    #[test]
    fn the_space_between_sentences() {
        let (es, ja) = ("es".parse().unwrap(), "ja".parse().unwrap());
        assert_eq!(between("  ", &es, &es), "  ");
        assert_eq!(between(" ", &es, &ja), "");
        assert_eq!(between("\n", &es, &ja), "\n");
        assert_eq!(between("", &ja, &es), " ");
    }
}
