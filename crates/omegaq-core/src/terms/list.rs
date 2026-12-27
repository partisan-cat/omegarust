// SPDX-License-Identifier: GPL-3.0-or-later
//! The entries of a term base as a list that a person looks through and tidies up.
//!
//! What can be asked for follows OmegaQ's Java version (its `EntryFilter` and `Duplicates`), whose entries have one term
//! on each side; here an entry can have several.

use std::collections::HashMap;

use super::entry::{Entry, Term, key, same};

/// Which entries are wanted, besides those with the words.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Show {
    #[default]
    All,
    /// The same term with the same translation more than once, for the same segments.
    Duplicates,
    /// The same term in several entries with different translations.
    Different,
    /// With a translation that must not be used.
    Forbidden,
}

impl Show {
    pub const ALL: [Self; 4] = [
        Self::All,
        Self::Duplicates,
        Self::Different,
        Self::Forbidden,
    ];

    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::All => "all",
            Self::Duplicates => "duplicates",
            Self::Different => "different",
            Self::Forbidden => "forbidden",
        }
    }

    /// Whether the entries come in groups, of which all belong together.
    #[must_use]
    pub fn in_groups(self) -> bool {
        matches!(self, Self::Duplicates | Self::Different)
    }
}

/// What is asked for. Empty parts take everything.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Filter {
    /// In a term, the note or the subject; capitals do not matter.
    pub words: String,
    /// Who made it or changed it last.
    pub person: Option<String>,
    pub show: Show,
}

/// An entry of the list, by its place in the term base.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Listed {
    pub at: usize,
    /// It belongs to the same group as the one above; the first one of a group is the newest.
    pub with_above: bool,
}

fn date(e: &Entry) -> &str {
    if e.changed_on.is_empty() {
        &e.made_on
    } else {
        &e.changed_on
    }
}

impl Filter {
    #[must_use]
    pub fn takes(&self, e: &Entry) -> bool {
        let words = self.words.trim().to_lowercase();
        let has = |s: &str| s.to_lowercase().contains(&words);
        let mut terms = e.source.iter().chain(&e.target);
        let by = |p: &String| *p == e.made_by || *p == e.changed_by;
        self.person.as_ref().is_none_or(by)
            && (self.show != Show::Forbidden || e.target.iter().any(|t| t.matching.is_forbidden()))
            && (words.is_empty()
                || terms.any(|t| has(&t.text))
                || [&e.note, &e.domain, &e.subject, &e.only_for]
                    .into_iter()
                    .any(|s| has(s)))
    }

    /// The entries that it takes. Of a group with one that it takes, all are given.
    #[must_use]
    pub fn list(&self, entries: &[Entry]) -> Vec<Listed> {
        if !self.show.in_groups() {
            let all = entries.iter().enumerate();
            return all
                .filter(|(_, e)| self.takes(e))
                .map(|(at, _)| Listed {
                    at,
                    with_above: false,
                })
                .collect();
        }
        // entries that share something are in one group, also over a third one
        let mut leader: Vec<usize> = (0..entries.len()).collect();
        let mut first: HashMap<(String, String, &str), usize> = HashMap::new();
        for (at, e) in entries.iter().enumerate() {
            for s in &e.source {
                let targets: Vec<String> = match self.show {
                    Show::Duplicates => e.target.iter().map(|t| key(&t.text)).collect(),
                    _ => vec![String::new()],
                };
                for t in targets {
                    let there = *first
                        .entry((key(&s.text), t, e.only_for.trim()))
                        .or_insert(at);
                    let (a, b) = (top(&leader, there), top(&leader, at));
                    leader[a.max(b)] = a.min(b);
                }
            }
        }
        let mut places: HashMap<usize, usize> = HashMap::new();
        let mut groups: Vec<Vec<usize>> = Vec::new();
        for at in 0..entries.len() {
            let place = *places.entry(top(&leader, at)).or_insert_with(|| {
                groups.push(Vec::new());
                groups.len() - 1
            });
            groups[place].push(at);
        }
        let texts = |at: usize| {
            let mut all: Vec<String> = entries[at].target.iter().map(|t| key(&t.text)).collect();
            all.sort();
            all
        };
        let mut out = Vec::new();
        for mut group in groups {
            let enough = match self.show {
                Show::Different => group.iter().any(|&at| texts(at) != texts(group[0])),
                _ => group.len() > 1,
            };
            if !enough || !group.iter().any(|&at| self.takes(&entries[at])) {
                continue;
            }
            group.sort_by_key(|&at| std::cmp::Reverse((date(&entries[at]), at)));
            let all = group.into_iter().enumerate();
            out.extend(all.map(|(i, at)| Listed {
                at,
                with_above: i > 0,
            }));
        }
        out
    }
}

fn top(leader: &[usize], mut at: usize) -> usize {
    while leader[at] != at {
        at = leader[at];
    }
    at
}

/// Several entries as one: the first with the terms of the others that it does not have, and with what is said only there.
#[must_use]
pub fn merged(entries: &[&Entry]) -> Entry {
    let Some((first, others)) = entries.split_first() else {
        return Entry::default();
    };
    let mut out = (*first).clone();
    for e in others {
        let add = |to: &mut Vec<Term>, from: &[Term]| {
            for t in from {
                if !to.iter().any(|x| same(&x.text, &t.text)) {
                    to.push(t.clone());
                }
            }
        };
        add(&mut out.source, &e.source);
        add(&mut out.target, &e.target);
        for (to, from) in [
            (&mut out.note, &e.note),
            (&mut out.project, &e.project),
            (&mut out.client, &e.client),
            (&mut out.domain, &e.domain),
            (&mut out.subject, &e.subject),
            (&mut out.image, &e.image),
        ] {
            if to.is_empty() {
                to.clone_from(from);
            }
        }
        for (language, text) in &e.definitions {
            let to = out.definitions.entry(language.clone()).or_default();
            if to.is_empty() {
                to.clone_from(text);
            }
        }
    }
    out
}

/// Everybody who made or changed an entry, by name.
#[must_use]
pub fn people(entries: &[Entry]) -> Vec<String> {
    let mut out: Vec<String> = entries
        .iter()
        .flat_map(|e| [&e.made_by, &e.changed_by])
        .filter(|p| !p.is_empty())
        .cloned()
        .collect();
    out.sort_by_cached_key(|p| (p.to_lowercase(), p.clone()));
    out.dedup();
    out
}
