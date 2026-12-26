// SPDX-License-Identifier: GPL-3.0-or-later
//! An entry of a term base: terms of the source language and of the target language that mean the same, and what is
//! known about them. In a file, an entry is one line for each source and target term, with the same ID and the same
//! data in each. The columns are those of the Java version, so both read each other's term bases.

use std::collections::BTreeMap;

use unicode_normalization::UnicodeNormalization;

use super::{
    matching::{Matching, Way, has_wildcards, without_wildcards},
    place,
};
use crate::{Error, Result};

/// The columns of a line, by their place.
pub(super) mod column {
    pub const SOURCE: usize = 0;
    pub const TARGET: usize = 1;
    pub const NOTE: usize = 2;
    pub const MADE_BY: usize = 3;
    pub const MADE_ON: usize = 4;
    pub const CHANGED_BY: usize = 5;
    pub const CHANGED_ON: usize = 6;
    pub const SOURCE_MATCHING: usize = 7;
    pub const TARGET_MATCHING: usize = 8;
    pub const ID: usize = 9;
    pub const SOURCE_INFO: usize = 10;
    pub const TARGET_INFO: usize = 11;
    pub const DATA: usize = 12;
    pub const IMAGE: usize = 13;
    pub const ALL: usize = 14;
}
use column as c;

/// A line of a term base.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Line(pub [String; c::ALL]);

impl Line {
    /// `None` if there is no source term, or only one column.
    pub fn new(columns: impl Iterator<Item = String>) -> Option<Self> {
        let mut out = Self::default();
        let mut count = 0;
        for (place, column) in out.0.iter_mut().zip(columns) {
            column.trim().clone_into(place);
            count += 1;
        }
        (count > 1 && !out.0[c::SOURCE].is_empty()).then_some(out)
    }

    /// Its columns without the empty ones at the end, and with no tabs or line breaks in them.
    pub fn columns(&self) -> Vec<String> {
        let last = (2..c::ALL).rfind(|&i| !self.0[i].is_empty()).unwrap_or(1);
        self.0[..=last]
            .iter()
            .map(|s| s.replace(['\t', '\r', '\n'], " ").trim().to_owned())
            .collect()
    }
}

/// `name=value; name=value`; a semicolon in a value has a backslash before it.
fn cell<'a>(values: impl IntoIterator<Item = (&'a str, &'a str)>) -> String {
    values
        .into_iter()
        .filter(|(_, v)| !v.trim().is_empty())
        .map(|(k, v)| {
            let v = v.trim().replace('\\', r"\\").replace(';', r"\;");
            format!("{k}={}", v.replace(['\t', '\r', '\n'], " "))
        })
        .collect::<Vec<_>>()
        .join("; ")
}

fn values(cell: &str) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    let mut part = String::new();
    let mut chars = cell.chars();
    loop {
        let next = chars.next();
        match next {
            Some('\\') => part.extend(chars.next()),
            Some(';') | None => {
                if let Some((k, v)) = part.split_once('=')
                    && !k.trim().is_empty()
                    && !v.trim().is_empty()
                {
                    out.insert(k.trim().to_lowercase(), v.trim().to_owned());
                }
                part.clear();
            }
            Some(c) => part.push(c),
        }
        if next.is_none() {
            return out;
        }
    }
}

/// A term of one of the two languages.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Term {
    pub text: String,
    pub matching: Matching,
    pub part_of_speech: String,
    pub gender: String,
    pub number: String,
    pub example: String,
}

impl Term {
    /// A new one, as people type it: `glorif|y` is "glorify" and a pattern. It is found with half of the word after it.
    #[must_use]
    pub fn typed(text: &str) -> Self {
        let mut out = Self::written(text, "", "");
        if out.matching.way != Way::Custom {
            out.matching.way = Way::Prefix;
        }
        out
    }

    pub(super) fn written(text: &str, matching: &str, info: &str) -> Self {
        let mut matching = Matching::read(matching);
        let mut text = text.trim().to_owned();
        if has_wildcards(&text) {
            if matching.pattern.is_empty() {
                matching.way = Way::Custom;
                matching.pattern.clone_from(&text);
            }
            text = without_wildcards(&text);
        }
        let mut info = values(info);
        let mut take = |name: &str| info.remove(name).unwrap_or_default();
        Self {
            text,
            matching,
            part_of_speech: take("pos"),
            gender: take("gender"),
            number: take("number"),
            example: take("example"),
        }
    }

    fn info(&self) -> String {
        cell([
            ("pos", self.part_of_speech.as_str()),
            ("gender", &self.gender),
            ("number", &self.number),
            ("example", &self.example),
        ])
    }
}

/// An entry of a term base.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Entry {
    /// Empty: an entry of one line that came without one.
    pub id: String,
    pub note: String,
    /// For which segments it is, by their ID (see [`super::place`]); empty: for all.
    pub only_for: String,
    pub project: String,
    pub client: String,
    pub domain: String,
    pub subject: String,
    /// By language, in small letters.
    pub definitions: BTreeMap<String, String>,
    pub image: String,
    pub made_by: String,
    pub made_on: String,
    pub changed_by: String,
    pub changed_on: String,
    pub source: Vec<Term>,
    pub target: Vec<Term>,
}

/// Terms are the same without regard to capitals and spaces.
#[must_use]
pub fn same(a: &str, b: &str) -> bool {
    key(a) == key(b)
}

pub(super) fn key(s: &str) -> String {
    let words: Vec<&str> = s.split_whitespace().collect();
    words.join(" ").nfc().collect::<String>().to_lowercase()
}

impl Entry {
    /// Whether it can be kept.
    ///
    /// # Errors
    /// When there is no term on one side, or one has a pattern that is not valid.
    pub fn check(&self) -> Result<()> {
        if self.source.is_empty() || self.target.is_empty() {
            return Err(Error::new("term.both_sides", &[]));
        }
        for t in self.source.iter().chain(&self.target) {
            t.matching.check()?;
        }
        Ok(())
    }

    /// Whether it has one of these terms on the same side.
    #[must_use]
    pub fn shares(&self, other: &Self) -> bool {
        let any =
            |a: &[Term], b: &[Term]| a.iter().any(|x| b.iter().any(|y| same(&x.text, &y.text)));
        any(&self.source, &other.source) || any(&self.target, &other.target)
    }

    pub(super) fn lines(&self) -> Vec<Line> {
        let mut data = vec![
            ("project".to_owned(), self.project.as_str()),
            ("client".to_owned(), &self.client),
            ("domain".to_owned(), &self.domain),
            ("subject".to_owned(), &self.subject),
        ];
        data.extend(
            self.definitions
                .iter()
                .map(|(l, d)| (format!("def.{l}"), d.as_str())),
        );
        let data = cell(data.iter().map(|(k, v)| (k.as_str(), *v)));
        let note = place::with_rule(&self.note, &self.only_for);
        let pairs = self
            .source
            .iter()
            .flat_map(|s| self.target.iter().map(move |t| (s, t)));
        pairs
            .map(|(s, t)| {
                Line([
                    s.text.clone(),
                    t.text.clone(),
                    note.clone(),
                    self.made_by.clone(),
                    self.made_on.clone(),
                    self.changed_by.clone(),
                    self.changed_on.clone(),
                    s.matching.cell(),
                    t.matching.cell(),
                    self.id.clone(),
                    s.info(),
                    t.info(),
                    data.clone(),
                    self.image.clone(),
                ])
            })
            .collect()
    }

    /// The entry that some lines with the same ID are, or one line without.
    fn of(lines: &[&Line]) -> Self {
        let Some(first) = lines.first() else {
            return Self::default();
        };
        let mut data = values(&first.0[c::DATA]);
        let mut take = |name: &str| data.remove(name).unwrap_or_default();
        let mut out = Self {
            id: first.0[c::ID].clone(),
            note: place::without_rule(&first.0[c::NOTE]),
            only_for: place::rule(&first.0[c::NOTE]),
            project: take("project"),
            client: take("client"),
            domain: take("domain"),
            subject: take("subject"),
            image: first.0[c::IMAGE].clone(),
            made_by: first.0[c::MADE_BY].clone(),
            made_on: first.0[c::MADE_ON].clone(),
            ..Self::default()
        };
        out.definitions = data
            .into_iter()
            .filter_map(|(k, v)| Some((k.strip_prefix("def.")?.to_owned(), v)))
            .collect();
        for Line(l) in lines {
            if l[c::CHANGED_ON] > out.changed_on || out.changed_by.is_empty() {
                l[c::CHANGED_BY].clone_into(&mut out.changed_by);
                l[c::CHANGED_ON].clone_into(&mut out.changed_on);
            }
            for (side, text, matching, info) in [
                (
                    &mut out.source,
                    &l[c::SOURCE],
                    &l[c::SOURCE_MATCHING],
                    &l[c::SOURCE_INFO],
                ),
                (
                    &mut out.target,
                    &l[c::TARGET],
                    &l[c::TARGET_MATCHING],
                    &l[c::TARGET_INFO],
                ),
            ] {
                let term = Term::written(text, matching, info);
                if !term.text.is_empty() && !side.iter().any(|t| same(&t.text, &term.text)) {
                    side.push(term);
                }
            }
        }
        out
    }

    /// The entries of the lines, in order; and which lines each is made of.
    pub(super) fn group(lines: &[Line]) -> Vec<(Self, Vec<usize>)> {
        let mut places: std::collections::HashMap<&str, usize> = std::collections::HashMap::new();
        let mut groups: Vec<Vec<usize>> = Vec::new();
        for (i, line) in lines.iter().enumerate() {
            let id = line.0[c::ID].as_str();
            if let Some(&at) = places.get(id).filter(|_| !id.is_empty()) {
                groups[at].push(i);
                continue;
            }
            places.insert(id, groups.len());
            groups.push(vec![i]);
        }
        groups
            .into_iter()
            .map(|g| {
                let own: Vec<&Line> = g.iter().map(|&i| &lines[i]).collect();
                (Self::of(&own), g)
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_entry_and_its_lines() {
        let mut entry = Entry {
            id: "tb-1".into(),
            note: "Not a drink; a weapon".into(),
            only_for: "PS".into(),
            client: r"A;B\C".into(),
            source: vec![Term::typed("shot"), Term::typed("sho|ot")],
            target: vec![Term::typed("tiro"), Term::typed("disparo")],
            ..Entry::default()
        };
        entry.definitions.insert("en".into(), "One = two".into());
        entry.target[1].matching = Matching::read("status=forbidden");
        entry.target[0].gender = "m".into();
        let lines = entry.lines();
        assert_eq!(lines.len(), 4);
        assert_eq!(lines[0].0[c::NOTE], "Not a drink; a weapon [ID: PS]");
        let back = Entry::group(&lines);
        assert_eq!(back.len(), 1);
        assert_eq!(back[0].0, entry);
        assert_eq!(back[0].1, [0, 1, 2, 3]);
    }

    #[test]
    fn lines_without_an_id_are_entries_of_their_own() {
        let line = |s: &str| Line::new(s.split('\t').map(str::to_owned)).unwrap();
        let lines = [line("tid*\ttiempo"), line("a\tb"), line("a\tc")];
        let all = Entry::group(&lines);
        assert_eq!(all.len(), 3);
        assert_eq!(all[0].0.source[0].text, "tid");
        assert_eq!(all[0].0.source[0].matching.pattern, "tid*");
        assert!(Line::new(["alone".to_owned()].into_iter()).is_none());
    }
}
