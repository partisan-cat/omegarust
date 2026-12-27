// SPDX-License-Identifier: GPL-3.0-or-later
//! Finds words in a text and puts others in their place. Tags are never touched: what would take one with it is not
//! found.

use std::ops::Range;

use crate::{
    Error, Result, Text,
    segmentation::Pattern,
    text::{PLACE, Piece},
};

/// What is looked for.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Wanted {
    pub find: String,
    pub replace: String,
    pub match_case: bool,
    pub whole_words: bool,
    /// `find` is a regular expression, and `$1` in `replace` what its first group found.
    pub regex: bool,
}

/// A place where it is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hit {
    /// In [`Text::chars`].
    pub range: Range<usize>,
    /// What goes in its place.
    pub new: String,
}

/// Ready to look in many texts.
#[derive(Debug)]
pub struct Search {
    pattern: Pattern,
    replace: String,
    regex: bool,
}

impl Search {
    /// # Errors
    /// When there is nothing to look for, the expression is not valid, or the replacement asks for a group that it
    /// does not have.
    pub fn new(wanted: &Wanted) -> Result<Self> {
        if wanted.find.is_empty() {
            return Err(Error::new("search.nothing", &[]));
        }
        let mut pattern = if wanted.regex {
            wanted.find.clone()
        } else {
            regex::escape(&wanted.find)
        };
        if wanted.whole_words {
            const WORD: &str = r"[\p{L}\p{M}\p{N}_]";
            pattern = format!("(?<!{WORD})(?:{pattern})(?!{WORD})");
        }
        if !wanted.match_case {
            pattern.insert_str(0, "(?i)");
        }
        // the message shows what the person wrote
        let compiled = Pattern::new(&pattern).map_err(|e| {
            let why = e.with.last().cloned().unwrap_or_default();
            Error::new("pattern.wrong", &[&wanted.find, &why])
        })?;
        if wanted.regex {
            let mut chars = wanted.replace.chars().peekable();
            while let Some(c) = chars.next() {
                if c == '\\' {
                    chars.next();
                } else if c == '$' {
                    let group = chars.peek().and_then(|c| c.to_digit(10));
                    if group.is_none_or(|g| g as usize > compiled.groups()) {
                        return Err(Error::new("search.group", &[]));
                    }
                }
            }
        }
        Ok(Self {
            pattern: compiled,
            replace: wanted.replace.clone(),
            regex: wanted.regex,
        })
    }

    /// Whether characters that are no text with tags have it.
    #[must_use]
    pub fn is_in(&self, chars: &str) -> bool {
        self.pattern.find_all(chars).iter().any(|(a, b)| b > a)
    }

    #[must_use]
    pub fn hits(&self, text: &Text) -> Vec<Hit> {
        let chars = text.chars();
        self.pattern
            .find_groups(chars)
            .into_iter()
            .filter_map(|groups| {
                let (start, end) = (*groups.first()?)?;
                let good = end > start && !chars[start..end].contains(PLACE);
                good.then(|| Hit {
                    range: start..end,
                    new: self.new_for(chars, &groups),
                })
            })
            .collect()
    }

    /// Where it is when the tags count as they are written: `{name}`, `<b>`. A place that has a part of a tag has all of
    /// it. This only finds: a tag that was changed would not be the source's any more.
    #[must_use]
    pub fn hits_with_tags(&self, text: &Text) -> Vec<Hit> {
        let mut written = String::new();
        // where each piece begins, as written and in the text
        let mut pieces = Vec::new();
        let mut at = 0;
        for piece in text.pieces() {
            let (code, len) = match piece {
                Piece::Tag(t) => (t.code.as_str(), None),
                Piece::Chars(s) => (s, Some(s.len())),
            };
            pieces.push((written.len(), at, len));
            written.push_str(code);
            at += len.unwrap_or(PLACE.len_utf8());
        }
        let place = |written: usize, end: bool| {
            let before = |p: &&(usize, usize, Option<usize>)| {
                if end { p.0 < written } else { p.0 <= written }
            };
            let Some(&(from, at, len)) = pieces.iter().rev().find(before) else {
                return 0;
            };
            match len {
                Some(_) => at + written - from,
                None if end => at + PLACE.len_utf8(),
                None => at,
            }
        };
        let mut out: Vec<Hit> = Vec::new();
        for (a, b) in self.pattern.find_all(&written) {
            let range = place(a, false)..place(b, true);
            // two in one tag are one place
            let new = out.last().is_none_or(|h| h.range.end <= range.start);
            if b > a && new {
                out.push(Hit {
                    range,
                    new: String::new(),
                });
            }
        }
        out
    }

    fn new_for(&self, chars: &str, groups: &[Option<(usize, usize)>]) -> String {
        if !self.regex {
            return self.replace.clone();
        }
        let mut out = String::new();
        let mut rest = self.replace.chars();
        while let Some(c) = rest.next() {
            match c {
                '\\' => match rest.next() {
                    Some('n') => out.push('\n'),
                    Some('t') => out.push('\t'),
                    Some(c) => out.push(c),
                    None => out.push('\\'),
                },
                '$' => {
                    let group = rest.next().and_then(|c| c.to_digit(10));
                    let found = group.and_then(|g| groups.get(g as usize).copied().flatten());
                    if let Some((a, b)) = found {
                        // a group may have what the whole has, which has no tag
                        out.push_str(&chars[a..b]);
                    }
                }
                c => out.push(c),
            }
        }
        out
    }
}

/// The text with the new words, its tags in their places.
#[must_use]
pub fn replaced(text: &Text, hits: &[Hit]) -> Text {
    let mut out = Text::default();
    let mut at = 0;
    for hit in hits {
        out.push_text(&text.slice(at..hit.range.start));
        out.push_str(&hit.new);
        at = hit.range.end;
    }
    out.push_text(&text.slice(at..text.chars().len()));
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::TagKind;

    fn search(find: &str, replace: &str, how: &str) -> Result<Search> {
        Search::new(&Wanted {
            find: find.into(),
            replace: replace.into(),
            match_case: how.contains('c'),
            whole_words: how.contains('w'),
            regex: how.contains('r'),
        })
    }

    fn all(text: &Text, find: &str, replace: &str, how: &str) -> String {
        let hits = search(find, replace, how).unwrap().hits(text);
        replaced(text, &hits).spelled()
    }

    #[test]
    fn words_are_replaced_and_tags_stay() {
        let mut t = Text::from("Save the ");
        t.push_numbered(TagKind::Open, "<b>", 1);
        t.push_str("saved");
        t.push_numbered(TagKind::Close, "</b>", 1);
        t.push_str(" game. (save)");
        assert_eq!(
            all(&t, "save", "Load", ""),
            "Load the <g1>Loadd</g1> game. (Load)"
        );
        assert_eq!(
            all(&t, "save", "Load", "w"),
            "Load the <g1>saved</g1> game. (Load)"
        );
        assert_eq!(
            all(&t, "save", "x", "cw"),
            "Save the <g1>saved</g1> game. (x)"
        );
        assert_eq!(
            all(&t, "(save)", "$1", ""),
            "Save the <g1>saved</g1> game. $1"
        );
        assert_eq!(
            all(&t, r"(\w+) the", r"$1 \$ a\n", "r"),
            "Save $ a\n <g1>saved</g1> game. (save)"
        );
        // it would take the tag with it
        assert_eq!(all(&t, "the .aved", "x", "r"), t.spelled());
    }

    #[test]
    fn inside_of_tags() {
        let mut t = Text::from("é ");
        t.push_numbered(TagKind::Marked, "{name}", 1);
        t.push_numbered(TagKind::Open, "<a href=\"name\">", 2);
        t.push_str("name it");
        t.push_numbered(TagKind::Close, "</a>", 2);
        let found = |find: &str| {
            let hits = search(find, "", "").unwrap().hits_with_tags(&t);
            hits.iter()
                .map(|h| t.slice(h.range.clone()).spelled())
                .collect::<Vec<_>>()
        };
        assert_eq!(search("name", "", "").unwrap().hits(&t).len(), 1);
        assert_eq!(found("name").len(), 3);
        assert_eq!(found("é {na"), ["é {name}"]);
        assert_eq!(found("t</a>"), ["t</g2>"]);
        assert_eq!(found("it"), ["it"]);
        assert!(found("nothing").is_empty());
    }

    #[test]
    fn what_cannot_be_looked_for() {
        assert_eq!(search("", "", "").unwrap_err().key, "search.nothing");
        let wrong = search("(a", "", "rw").unwrap_err();
        assert_eq!((wrong.key, wrong.with[0].as_str()), ("pattern.wrong", "(a"));
        assert_eq!(search("(a)", "$2", "r").unwrap_err().key, "search.group");
        assert_eq!(search("a", "$", "r").unwrap_err().key, "search.group");
        assert!(search("a", "$", "").is_ok() && search("a", r"\$", "r").is_ok());
    }
}
