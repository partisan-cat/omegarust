// SPDX-License-Identifier: GPL-3.0-or-later
//! What stays as it is in a text, whatever the file's format says: `{0}`, `<b>`, `[color=red]`. A rule is a regular
//! expression; what it finds becomes a tag. Rules go one after the other, and what an earlier one has found is not
//! looked at by a later one.
//!
//! The rules, their kinds and their file are those of OmegaQ's Java version (`RegexRule`, `RegexTagger`).

use std::ops::Range;

use serde::{Deserialize, Serialize};

use super::ready::HALVES;
pub use super::ready::{Group, READY, Ready};
use crate::{Error, Result, Text, segmentation::Pattern, text::PLACE};

/// What a rule finds: a half of a pair, or something that stands alone.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "UPPERCASE")]
pub enum MarkKind {
    /// As it is written, also in square and curly brackets: `</x>` closes, `<x/>` stands alone, `<x>` opens; all else
    /// stands alone. One that opens and is never closed is the same as one that stands alone.
    #[default]
    Auto,
    Opening,
    Closing,
    #[serde(rename = "STANDALONE")]
    Alone,
}

impl MarkKind {
    pub const ALL: [Self; 4] = [Self::Auto, Self::Opening, Self::Closing, Self::Alone];

    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::Opening => "opening",
            Self::Closing => "closing",
            Self::Alone => "alone",
        }
    }

    /// Never [`MarkKind::Auto`].
    pub(crate) fn of(self, code: &str) -> Self {
        match self {
            Self::Auto => {
                let inside = [('<', '>'), ('[', ']'), ('{', '}')]
                    .into_iter()
                    .find_map(|(a, z)| code.strip_prefix(a)?.strip_suffix(z));
                match inside {
                    Some(inside) if inside.starts_with('/') => Self::Closing,
                    Some(inside) if !inside.ends_with('/') => Self::Opening,
                    _ => Self::Alone,
                }
            }
            known => known,
        }
    }
}

/// A rule.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Mark {
    /// That of one of [`READY`], or what the person calls it; it may be empty.
    #[serde(default)]
    pub name: String,
    /// In Java's syntax, as every pattern here.
    pub pattern: String,
    #[serde(default)]
    pub kind: MarkKind,
    /// A rule that is off is kept, and finds nothing.
    #[serde(rename = "enabled", default = "yes")]
    pub on: bool,
}

fn yes() -> bool {
    true
}

impl From<&Ready> for Mark {
    fn from(r: &Ready) -> Self {
        Self {
            name: r.name.to_owned(),
            pattern: r.pattern.to_owned(),
            kind: r.kind,
            on: true,
        }
    }
}

impl Mark {
    /// The ready-made rule of that name.
    ///
    /// # Errors
    /// When there is none.
    pub fn ready(name: &str) -> Result<Self> {
        let half = HALVES.iter().find(|(_, half, _)| *half == name);
        let name = half.map_or(name, |(_, _, whole)| whole);
        let found = READY.iter().find(|r| r.name == name);
        found.map(Self::from).ok_or_else(|| {
            let all = READY.map(|r| r.name).join(", ");
            Error::new("marks.unknown", &[&name, &all])
        })
    }

    /// A rule of the person's own.
    ///
    /// # Errors
    /// When the pattern is not a valid one, or finds even nothing.
    pub fn own(pattern: &str) -> Result<Self> {
        let mark = Self {
            name: String::new(),
            pattern: pattern.to_owned(),
            kind: MarkKind::Auto,
            on: true,
        };
        mark.compiled()?;
        Ok(mark)
    }

    /// The ready-made rule that it is.
    #[must_use]
    pub fn as_ready(&self) -> Option<&'static Ready> {
        READY.iter().find(|r| r.pattern == self.pattern)
    }

    /// # Errors
    /// When the pattern is not a valid one, or finds even nothing: then it would be everywhere.
    pub fn compiled(&self) -> Result<Rule> {
        let pattern = Pattern::new(&self.pattern)?;
        if self.pattern.is_empty() || !pattern.find_all("").is_empty() {
            return Err(Error::new("marks.nothing", &[&self.pattern]));
        }
        Ok(Rule {
            pattern,
            kind: self.kind,
        })
    }
}

/// Puts one rule in the place of two that are Java's for the opening and the closing tags of a kind.
#[must_use]
pub fn whole_pairs(rules: Vec<Mark>) -> Vec<Mark> {
    let mut out: Vec<Mark> = Vec::with_capacity(rules.len());
    for rule in rules {
        let half = HALVES
            .iter()
            .find(|(pattern, ..)| *pattern == rule.pattern && rule.kind != MarkKind::Alone);
        let whole = half.and_then(|(_, _, whole)| Mark::ready(whole).ok());
        let rule = match whole {
            Some(whole) => Mark {
                on: rule.on,
                ..whole
            },
            None => rule,
        };
        match out.iter_mut().find(|r| r.pattern == rule.pattern) {
            Some(there) => there.on |= rule.on,
            None => out.push(rule),
        }
    }
    out
}

/// A rule, ready to look for something.
#[derive(Debug)]
pub struct Rule {
    pub(crate) pattern: Pattern,
    pub(crate) kind: MarkKind,
}

pub(crate) fn compile(marks: &[Mark]) -> Result<Vec<Rule>> {
    marks.iter().filter(|m| m.on).map(Mark::compiled).collect()
}

/// Something that a rule found.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Span {
    pub range: Range<usize>,
    /// The rule's place among all of them.
    pub rule: usize,
}

/// What each rule finds in these characters, in their order. What would take a part of an earlier one's is not found,
/// nor anything where a tag of the file is.
#[must_use]
pub fn spans<'a>(chars: &str, rules: impl IntoIterator<Item = Option<&'a Rule>>) -> Vec<Span> {
    let mut out: Vec<Span> = Vec::new();
    let mut pieces: Vec<Range<usize>> = Vec::new();
    let mut at = 0;
    for (tag, _) in chars.match_indices(PLACE) {
        pieces.push(at..tag);
        at = tag + PLACE.len_utf8();
    }
    pieces.push(at..chars.len());
    pieces.retain(|p| !p.is_empty());
    for (i, rule) in rules.into_iter().enumerate() {
        let Some(rule) = rule else { continue };
        let before = out.len();
        for piece in &pieces {
            for (from, to) in rule.pattern.find_all(&chars[piece.clone()]) {
                let range = piece.start + from..piece.start + to;
                let mut earlier = out[..before].iter().map(|s| &s.range);
                if !range.is_empty() && !earlier.any(|r| range.start < r.end && r.start < range.end)
                {
                    out.push(Span { range, rule: i });
                }
            }
        }
    }
    out.sort_by_key(|s| s.range.start);
    out
}

/// What a rule found in many texts.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Found {
    pub tags: usize,
    pub texts: usize,
    /// The first few that differ.
    pub examples: Vec<String>,
}

/// What each rule finds when all that are on go in their order. A rule that is off or not valid finds nothing.
#[must_use]
pub fn count<'a>(rules: &[Mark], texts: impl IntoIterator<Item = &'a Text>) -> Vec<Found> {
    let compiled: Vec<Option<Rule>> = rules
        .iter()
        .map(|m| m.on.then(|| m.compiled().ok()).flatten())
        .collect();
    let mut out = vec![Found::default(); rules.len()];
    let mut last = vec![usize::MAX; rules.len()];
    for (n, text) in texts.into_iter().enumerate() {
        let text = text.unmarked();
        let chars = text.chars();
        for span in spans(chars, compiled.iter().map(Option::as_ref)) {
            let found = &mut out[span.rule];
            found.tags += 1;
            if last[span.rule] != n {
                last[span.rule] = n;
                found.texts += 1;
            }
            let example = &chars[span.range];
            if found.examples.len() < 4 && !found.examples.iter().any(|e| e == example) {
                found.examples.push(example.to_owned());
            }
        }
    }
    out
}

/// Puts a rule where it belongs among others, so that none before it takes what it is for: `{{name}}` before `{name}`.
/// Where it is then.
pub fn add_rule(rules: &mut Vec<Mark>, new: Mark) -> usize {
    let mut all: Vec<Placed<Mark>> = rules.drain(..).map(Placed::new).collect();
    let at = add_among(&mut all, Placed::new(new));
    rules.extend(all.into_iter().map(|p| p.what));
    at
}

/// A rule as what it is for and as what it finds, and what it is the rule of.
pub(super) struct Placed<T> {
    ready: Option<&'static Ready>,
    rule: Option<Rule>,
    pub what: T,
}

impl<T: AsRef<Mark>> Placed<T> {
    pub fn new(what: T) -> Self {
        let mark = what.as_ref();
        Self {
            ready: mark.as_ready(),
            rule: mark.compiled().ok(),
            what,
        }
    }

    fn takes(&self, example: &str) -> bool {
        let rule = self.rule.as_ref();
        rule.is_some_and(|r| !r.pattern.find_all(example).is_empty())
    }

    /// Whether it must be before another one, or lose tags to it.
    fn before(&self, other: &Self) -> bool {
        let example = |a: &Self| a.ready.map(|r| r.example).unwrap_or_default();
        let holds = |a: &Self| a.ready.map(holds).unwrap_or_default();
        other.takes(holds(self))
            || !self.takes(holds(other))
                && other.takes(example(self))
                && !self.takes(example(other))
    }
}

impl AsRef<Self> for Mark {
    fn as_ref(&self) -> &Self {
        self
    }
}

pub(super) fn add_among<T: AsRef<Mark>>(rules: &mut Vec<Placed<T>>, new: Placed<T>) -> usize {
    let at = rules.iter().position(|old| new.before(old));
    // those that must be before it, and are not
    let (mut earlier, later): (Vec<_>, Vec<_>) = rules
        .drain(at.unwrap_or(rules.len())..)
        .partition(|old| old.before(&new));
    rules.append(&mut earlier);
    rules.push(new);
    let at = rules.len() - 1;
    rules.extend(later);
    at
}

/// Tags with others in them, which would not be found any more if those were found first.
fn holds(rule: &Ready) -> &'static str {
    match rule.name {
        "html" => {
            r#"<a href="{0}">  <a href="{{x}}">  <a href="%{x}">  <a href="%s">  <a href="${x}">  <a href="https://x.org/x">"#
        }
        "urls" => {
            "https://x.org/{0}  https://x.org/%{x}  https://x.org/%s  https://x.org/${x}/x.png"
        }
        "square" => "[url={0}]  [url=%s]  [url=https://x.org/x]",
        _ => "",
    }
}

/// A file of rules, as the Java version keeps them in its library.
#[derive(Serialize, Deserialize)]
struct File {
    #[serde(default)]
    name: String,
    #[serde(default)]
    rules: Vec<Mark>,
    /// Those of a whole project, in its `regex-filters.json`.
    #[serde(default, skip_serializing)]
    attachments: Vec<File>,
}

/// The rules of a file.
///
/// # Errors
/// When it is no such file, or one of its rules is not valid.
pub fn read_rules(json: &[u8]) -> Result<Vec<Mark>> {
    let wrong = |e: &serde_json::Error| Error::new("marks.no_rules", &[e]);
    let file: File = serde_json::from_slice(json).map_err(|e| wrong(&e))?;
    let mut out: Vec<Mark> = Vec::new();
    for rule in [file.rules]
        .into_iter()
        .chain(file.attachments.into_iter().map(|a| a.rules))
        .flatten()
    {
        rule.compiled()?;
        if !out.iter().any(|r| r.pattern == rule.pattern) {
            out.push(rule);
        }
    }
    if out.is_empty() {
        return Err(Error::new("marks.no_rules", &[&""]));
    }
    Ok(whole_pairs(out))
}

/// A file with these rules, which the Java version reads too.
#[must_use]
pub fn write_rules(name: &str, rules: &[Mark]) -> String {
    let file = File {
        name: name.to_owned(),
        rules: rules.to_vec(),
        attachments: Vec::new(),
    };
    serde_json::to_string_pretty(&file).unwrap_or_default() + "\n"
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_ready_made_rules_find_their_examples() {
        for r in &READY {
            let found = count(&[Mark::from(r)], [&Text::from(r.example)]);
            assert_eq!(
                found[0].tags,
                r.example.split("  ").count(),
                "{}: {found:?}",
                r.name
            );
            assert!(READY.iter().filter(|o| o.name == r.name).count() == 1);
        }
        let sure: Vec<Mark> = READY.iter().filter(|r| r.sure).map(Mark::from).collect();
        let text = Text::from("A 50% discount for you, 100%. a < b, b > a [see below], 5 $ and $5");
        assert!(count(&sure, [&text]).iter().all(|f| f.tags == 0));
        assert!(Mark::ready("html").is_ok() && Mark::ready("nothing").is_err());
        assert!(Mark::own("(").is_err() && Mark::own("a*").is_err() && Mark::own("").is_err());
    }

    #[test]
    fn a_rule_goes_before_those_that_would_take_its_tags() {
        // however they are picked
        for reversed in [false, true] {
            let mut names = vec![
                "braces",
                "triple-braces",
                "html",
                "double-braces",
                "double-square",
                "icu",
                "square-small",
                "angle",
                "square-capitals",
                "ruby",
                "urls",
                "printf",
                "dollar",
            ];
            if reversed {
                names.reverse();
            }
            let mut rules: Vec<Mark> = Vec::new();
            for name in names {
                add_rule(&mut rules, Mark::ready(name).unwrap());
            }
            let text = Text::from(r#"<a href="https://a.org/%{x}">%1$s</a> https://a.org/{0} $x"#);
            let found = count(&rules, [&text]);
            let tags: Vec<_> = found.iter().flat_map(|f| f.examples.clone()).collect();
            assert_eq!(tags.len(), 5, "{tags:?}");
            for r in rules.iter().filter(|r| r.name != "ruby") {
                let example = r.as_ready().unwrap().example;
                let found = count(&rules, [&Text::from(example)]);
                let at = rules.iter().position(|o| o == r).unwrap();
                assert_eq!(found[at].tags, example.split("  ").count(), "{}", r.name);
            }
        }
    }

    #[test]
    fn rules_go_to_a_file_and_come_back() {
        let mut rules = vec![
            Mark {
                kind: MarkKind::Opening,
                ..Mark::own(r"\[a\]").unwrap()
            },
            Mark::own(r"~[a-z]~").unwrap(),
        ];
        rules[1].on = false;
        let file = write_rules("Mine", &rules);
        assert!(file.contains("\"kind\": \"OPENING\"") && file.contains("\"enabled\": false"));
        assert_eq!(read_rules(file.as_bytes()).unwrap(), rules);
        // Java's two halves of a pair are one rule here
        let halves = br#"{"rules": [{"pattern": "\\[[A-Za-z][A-Za-z0-9_]*(=[^\\[\\]]*)?\\]", "kind": "OPENING"},
            {"pattern": "x+"}, {"pattern": "\\[/[A-Za-z][A-Za-z0-9_]*\\]", "kind": "CLOSING"}]}"#;
        let halves = read_rules(halves).unwrap();
        assert_eq!(halves.len(), 2);
        assert_eq!(halves[0], Mark::ready("square-close").unwrap());
        // a project's of the Java version
        let java = br#"{"format": 1, "attachments": [{"filter": "*", "template": "Game", "rules":
            [{"name": "x", "pattern": "x+", "kind": "STANDALONE", "enabled": true}]}], "untagged": []}"#;
        assert_eq!(read_rules(java).unwrap()[0].kind, MarkKind::Alone);
        assert!(read_rules(b"{}").is_err() && read_rules(b"no").is_err());
        assert!(read_rules(br#"{"rules": [{"pattern": "("}]}"#).is_err());
    }
}
