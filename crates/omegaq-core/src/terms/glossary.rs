// SPDX-License-Identifier: GPL-3.0-or-later
//! The term bases that a project uses for a language, ready to be asked about its segments.

use std::{
    collections::HashSet,
    ops::Range,
    path::{Path, PathBuf},
};

use super::{
    Base, Entry, Finder, Sought,
    find::{Cut, Index},
    place::Place,
    platform::{Platform, Platforms},
    same,
};
use crate::{
    Error, Language, Text,
    project::{Project, Segment},
};

/// How a term is to be translated.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Target {
    pub text: String,
    pub forbidden: bool,
    /// The place of its base in [`Glossary::bases`], and of its entry there.
    pub base: usize,
    pub entry: usize,
}

/// A term that a segment has.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hit {
    /// As it is in the term base.
    pub term: String,
    /// Where it is in the source.
    pub places: Vec<Range<usize>>,
    /// From all entries with this term.
    pub targets: Vec<Target>,
}

impl Hit {
    /// Those that may be used.
    pub fn good(&self) -> impl Iterator<Item = &Target> {
        self.targets.iter().filter(|t| !t.forbidden)
    }
}

/// A source term of an entry.
#[derive(Debug)]
struct Source {
    base: usize,
    entry: usize,
    term: String,
    sought: Sought,
}

/// The term bases of a language, in their order: the first ones count more.
#[derive(Debug)]
pub struct Glossary {
    from: Finder,
    to: Finder,
    /// Each term base and whether new terms go into it.
    bases: Vec<(Base, bool)>,
    sources: Vec<Source>,
    index: Index,
    /// The targets of each entry, by base and entry.
    targets: Vec<Vec<Vec<Sought>>>,
    /// For which segments each entry is, where it says so.
    places: Vec<Vec<Option<Place>>>,
    platforms: Platforms,
    /// The entries that are only for some platforms, and the names of those.
    limited: Vec<(usize, usize, String)>,
}

impl Glossary {
    /// Reads the term bases. One that cannot be read is left out, and why is told.
    #[must_use]
    pub fn open(
        source: &Language,
        target: &Language,
        files: &[(PathBuf, bool)],
    ) -> (Self, Vec<Error>) {
        let mut errors = Vec::new();
        let mut bases = Vec::new();
        for (path, writes) in files {
            match Base::open(path, source, target) {
                Ok(b) => bases.push((b, *writes)),
                Err(e) => errors.push(e),
            }
        }
        let mut out = Self {
            from: Finder::new(source),
            to: Finder::new(target),
            bases,
            sources: Vec::new(),
            index: Index::default(),
            targets: Vec::new(),
            places: Vec::new(),
            platforms: Platforms::default(),
            limited: Vec::new(),
        };
        out.prepare();
        (out, errors)
    }

    /// The same for a project with platforms, whose names the entries can have.
    #[must_use]
    pub fn with_platforms(mut self, all: &[Platform]) -> Self {
        self.platforms = Platforms::new(all);
        self.find_places();
        self
    }

    fn find_places(&mut self) {
        let all = self.bases.iter().map(|(base, _)| self.places_of(base));
        self.places = all.collect();
        self.limited.clear();
        for (b, (base, _)) in self.bases.iter().enumerate() {
            for (e, entry) in base.entries.iter().enumerate() {
                let of = self.platforms.of_term(&entry.only_for);
                if !of.is_empty() {
                    self.limited.push((b, e, of.join(", ")));
                }
            }
        }
    }

    /// For which segments each entry of a term base is.
    fn places_of(&self, base: &Base) -> Vec<Option<Place>> {
        let of = |e: &Entry| {
            let limited = !e.only_for.trim().is_empty();
            limited.then(|| self.platforms.place(&e.only_for))
        };
        base.entries.iter().map(of).collect()
    }

    /// The platforms that a segment is for.
    #[must_use]
    pub fn platforms_of(&self, ids: &[&str]) -> Vec<&str> {
        self.platforms.of(ids)
    }

    /// Terms in a translation that are only for other platforms than those of the segment, and for which ones they are.
    /// Nothing for a segment whose ID names no platform.
    #[must_use]
    pub fn of_other_platforms(&self, ids: &[&str], text: &Cut) -> Vec<(&str, String)> {
        if self.limited.is_empty() || self.platforms.of(ids).is_empty() {
            return Vec::new();
        }
        let mut found: Vec<(&str, String)> = Vec::new();
        for (b, e, of) in &self.limited {
            if self.places[*b][*e].as_ref().is_none_or(|p| p.accepts(ids)) {
                continue;
            }
            let entry = &self.bases[*b].0.entries[*e];
            for (t, sought) in entry.target.iter().zip(&self.targets[*b][*e]) {
                let new = !found.iter().any(|(text, _)| *text == t.text);
                if new && !t.matching.is_forbidden() && !sought.find(text).is_empty() {
                    found.push((&t.text, of.clone()));
                }
            }
        }
        if found.is_empty() {
            return found;
        }
        // the same words may be right here by another entry
        let right = |text: &str| {
            let all = self.bases.iter().zip(&self.places);
            let mut all = all.flat_map(|((base, _), places)| base.entries.iter().zip(places));
            all.any(|(entry, place)| {
                let mut targets = entry.target.iter();
                place.as_ref().is_none_or(|p| p.accepts(ids))
                    && targets.any(|t| !t.matching.is_forbidden() && same(&t.text, text))
            })
        };
        found.retain(|(t, _)| !right(t));
        found
    }

    /// Makes the terms ready to be found.
    fn prepare(&mut self) {
        for (b, (base, _)) in self.bases.iter().enumerate() {
            let mut targets = Vec::with_capacity(base.entries.len());
            for (e, entry) in base.entries.iter().enumerate() {
                for term in entry.source.iter().filter(|t| !t.matching.is_forbidden()) {
                    let sought = self.from.sought(&term.text, &term.matching);
                    self.index.add(self.sources.len(), &sought);
                    self.sources.push(Source {
                        base: b,
                        entry: e,
                        term: term.text.clone(),
                        sought,
                    });
                }
                targets.push(
                    entry
                        .target
                        .iter()
                        .map(|t| self.to.sought(&t.text, &t.matching))
                        .collect(),
                );
            }
            self.targets.push(targets);
        }
        self.find_places();
    }

    pub fn bases(&self) -> impl Iterator<Item = (&Base, bool)> {
        self.bases.iter().map(|(b, w)| (b, *w))
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.sources.is_empty()
    }

    #[must_use]
    pub fn entry(&self, base: usize, entry: usize) -> Option<(&Path, &Entry)> {
        let (b, _) = self.bases.get(base)?;
        Some((&b.path, b.entries.get(entry)?))
    }

    /// Whether somebody changed one of the files since they were read.
    #[must_use]
    pub fn is_old(&self) -> bool {
        self.bases.iter().any(|(b, _)| b.is_old())
    }

    /// The terms of a source text, in its order. `ids` say which segment it is, for terms that are only for some.
    #[must_use]
    pub fn terms_of(&self, source: &str, ids: &[&str]) -> Vec<Hit> {
        if self.sources.is_empty() {
            return Vec::new();
        }
        let text = self.from.cut(source);
        let mut found: Vec<(&Source, Vec<Range<usize>>)> = Vec::new();
        // source terms that have a translation of their own for this segment
        let mut special: HashSet<String> = HashSet::new();
        for i in self.index.candidates(&text) {
            let s = &self.sources[i];
            let place = &self.places[s.base][s.entry];
            if place.as_ref().is_some_and(|p| !p.accepts(ids)) {
                continue;
            }
            let places = s.sought.find(&text);
            if !places.is_empty() {
                if place.is_some() {
                    special.insert(s.term.to_lowercase());
                }
                found.push((s, places));
            }
        }
        let mut out: Vec<Hit> = Vec::new();
        for (s, places) in found {
            if self.places[s.base][s.entry].is_none() && special.contains(&s.term.to_lowercase()) {
                continue;
            }
            let entry = &self.bases[s.base].0.entries[s.entry];
            let targets = entry.target.iter().map(|t| Target {
                text: t.text.clone(),
                forbidden: t.matching.is_forbidden(),
                base: s.base,
                entry: s.entry,
            });
            if let Some(hit) = out.iter_mut().find(|h| h.term == s.term) {
                for t in targets {
                    if !hit
                        .targets
                        .iter()
                        .any(|x| x.text == t.text && x.forbidden == t.forbidden)
                    {
                        hit.targets.push(t);
                    }
                }
                hit.places.extend(places);
                hit.places.sort_by_key(|r| (r.start, r.end));
                hit.places.dedup();
            } else {
                out.push(Hit {
                    term: s.term.clone(),
                    places,
                    targets: targets.collect(),
                });
            }
        }
        out.sort_by_key(|h| {
            h.places.first().map_or((0, std::cmp::Reverse(0)), |r| {
                (r.start, std::cmp::Reverse(r.end))
            })
        });
        out
    }

    /// The terms of a segment.
    #[must_use]
    pub fn of(&self, segment: &Segment) -> Vec<Hit> {
        self.terms_of(segment.source.chars(), &[&segment.name, &segment.context])
    }

    /// Where a translation of a term is in a text.
    pub(super) fn places_in(&self, target: &Target, text: &Cut) -> Vec<Range<usize>> {
        let entry = &self.bases[target.base].0.entries[target.entry];
        let at = entry.target.iter().position(|x| x.text == target.text);
        let sought = at.and_then(|i| self.targets[target.base][target.entry].get(i));
        sought.map(|s| s.find(text)).unwrap_or_default()
    }

    /// Which of a term's translations are in a text: those that may be used, or those that may not.
    #[must_use]
    pub fn used<'a>(&self, hit: &'a Hit, text: &Cut, forbidden: bool) -> Vec<&'a str> {
        hit.targets
            .iter()
            .filter(|t| t.forbidden == forbidden)
            .filter(|t| !self.places_in(t, text).is_empty())
            .map(|t| t.text.as_str())
            .collect()
    }

    /// A translation, cut to look for terms in it.
    #[must_use]
    pub fn cut(&self, translation: &Text) -> Cut {
        self.to.cut(translation.chars())
    }
}

/// The files of the term bases that a project uses for a language, and whether new terms go into them.
///
/// # Errors
/// When the language is not of the project, or the project cannot be read.
pub fn bases_of(
    project: &Project,
    path: &Path,
    target: &Language,
) -> crate::Result<Vec<(PathBuf, bool)>> {
    let folder = path.parent().unwrap_or(Path::new(""));
    let all = project.term_bases(target)?.into_iter();
    Ok(all.map(|a| (folder.join(a.path), a.writes)).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_terms_of_a_segment() {
        let folder = std::env::temp_dir().join(format!("omegaq-glossary-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let (a, b) = (folder.join("a.tsv"), folder.join("b.tsv"));
        std::fs::write(
            &a,
            "button\tbotón\nbutton\tbotonera\nplay\tjugar\nplay\treproducir\t[ID: media]\nplay button\tbotón de inicio\n",
        )
        .unwrap();
        std::fs::write(
            &b,
            "button\tbotón\nbutton\tpulsador\t\t\t\t\t\t\tstatus=forbidden\n",
        )
        .unwrap();
        let files = [
            (a.clone(), true),
            (b, false),
            (folder.join("no.tsv"), false),
        ];
        let (en, es) = ("en".parse().unwrap(), "es".parse().unwrap());
        let (g, errors) = Glossary::open(&en, &es, &files);
        assert_eq!(errors.len(), 1);
        let told = |hits: &[Hit]| -> Vec<String> {
            hits.iter()
                .map(|h| {
                    let t: Vec<&str> = h.targets.iter().map(|t| t.text.as_str()).collect();
                    format!("{}: {}", h.term, t.join(", "))
                })
                .collect()
        };
        let hits = g.terms_of("Play Buttons", &["menu"]);
        assert_eq!(
            told(&hits),
            [
                "play button: botón de inicio",
                "play: jugar",
                "button: botón, botonera, pulsador"
            ]
        );
        assert_eq!(
            told(&g.terms_of("Play", &["media.play"])),
            ["play: reproducir"]
        );
        let text = g.cut(&"Los botones y el pulsador".into());
        assert_eq!(g.used(&hits[2], &text, false), ["botón"]);
        assert_eq!(g.used(&hits[2], &text, true), ["pulsador"]);
        assert!(g.terms_of("nothing", &[]).is_empty());
        assert!(!g.is_old());

        let c = folder.join("c.tsv");
        std::fs::write(
            &c,
            "stick\tstick izquierdo\t[ID: PlayStation]\nstick\tpalanca\t[ID: Xbox]\ncross\tcruz\t[ID: PlayStation]\nD-pad\tcruz\n",
        )
        .unwrap();
        let (h, _) = Glossary::open(&en, &es, &[(c, false)]);
        assert!(h.terms_of("stick", &["ui.PS5.a"]).is_empty());
        let h = h.with_platforms(&Platform::usual());
        assert_eq!(
            told(&h.terms_of("stick", &["ui.PS5.a"])),
            ["stick: stick izquierdo"]
        );
        let wrong = |id: &str, text: &str| -> Vec<(String, String)> {
            let all = h
                .of_other_platforms(&[id, ""], &h.cut(&text.into()))
                .into_iter();
            all.map(|(t, of)| (t.to_owned(), of)).collect()
        };
        let one = [("palanca".to_owned(), "Xbox".to_owned())];
        assert_eq!(wrong("ui.PS5.a", "Mueve la palanca"), one);
        assert!(wrong("ui.XB1.a", "Mueve la palanca").is_empty());
        // nobody knows what it is for
        assert!(wrong("ui.a", "Mueve la palanca").is_empty());
        // the word is right everywhere by another entry
        assert!(wrong("ui.XB1.a", "Pulsa la cruz").is_empty());
        std::fs::write(&a, "exit\tsalir\n").unwrap();
        assert!(g.is_old());
    }
}
