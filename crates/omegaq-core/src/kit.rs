// SPDX-License-Identifier: GPL-3.0-or-later
//! Translation kits: what one person needs to translate or review documents in another program. A zip with XLIFF files
//! that have matches in them, the same matches as TMX, and the terms that the documents have. What a kit is made of is
//! that of the Java version (`TranslationKit`); its files are OmegaQ's review files, so they are found again in the same
//! way.

use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
};

use serde::{Deserialize, Serialize};

use crate::{
    Error, Language, Result,
    files::{csv_cell, file_name},
    formats::{
        package::{Package, looks_like, made_of},
        xml::{self, Token, Tokens, local, value},
    },
    message,
    project::{DocumentId, Own, Project, Segment, SegmentId, contexts},
    review::{self, About, Back, Key, Kind, Row},
    terms::{Base, Entry as TermEntry, Glossary, Platform, bases_of},
    tm::{Entry, Offer, Shelf, Wanted, shelf::memories_of, tmx},
    tracked::Tracked,
    workflow::Step,
};

const KITS: &str = "kits";
/// What says in the zip whose kit it is.
const MANIFEST: &str = "omegaq-kit.json";
/// So many matches for a segment.
const MATCHES: usize = 3;

/// A document, or a slice of it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(default)]
pub struct Part {
    pub document: DocumentId,
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub slice: Option<String>,
}

impl Part {
    /// "story.docx (2)".
    #[must_use]
    pub fn label(&self) -> String {
        match &self.slice {
            Some(slice) => format!("{} ({slice})", self.name),
            None => self.name.clone(),
        }
    }
}

/// What came of a kit when it was back.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Returned {
    pub at: i64,
    /// Segments in the files that have a translation.
    pub rows: usize,
    pub changed: usize,
    pub confirmed: usize,
    /// They have two versions now.
    pub aside: usize,
    /// Locked, or confirmed by a later step.
    pub left: usize,
    /// The project has no such segment.
    pub missing: usize,
}

/// A kit that a project made.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Kit {
    pub id: String,
    pub project: String,
    /// Whose it is, and the step they work at.
    pub person: String,
    pub step: Step,
    pub language: Language,
    pub at: i64,
    pub by: String,
    pub parts: Vec<Part>,
    pub segments: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub back: Option<Returned>,
}

/// What a kit is to be.
#[derive(Clone, Debug)]
pub struct Wish {
    pub person: String,
    pub step: Step,
    pub language: Language,
    pub parts: Vec<Part>,
    pub kind: Kind,
    /// Matches from this rate on, 50 to 102.
    pub lowest: u8,
}

/// A file of the kit.
#[derive(Debug)]
struct File {
    about: About,
    rows: Vec<Row>,
    wanted: Vec<Wanted>,
    /// The string ID and the context, for terms that are only for some segments.
    ids: Vec<[String; 2]>,
}

/// A kit with all that is needed to make it, anywhere.
#[derive(Debug)]
pub struct Prepared {
    kit: Kit,
    kind: Kind,
    lowest: u8,
    source: Language,
    files: Vec<File>,
    own: Vec<Own>,
    tms: Vec<(PathBuf, bool)>,
    bases: Vec<(PathBuf, bool)>,
    platforms: Vec<Platform>,
}

/// A kit as it is sent.
#[derive(Clone, Debug)]
pub struct Made {
    pub kit: Kit,
    pub bytes: Vec<u8>,
    pub matches: usize,
    pub terms: usize,
}

fn text(key: &str, with: &[&dyn std::fmt::Display]) -> String {
    let with: Vec<String> = with.iter().map(ToString::to_string).collect();
    let with: Vec<&str> = with.iter().map(String::as_str).collect();
    message::text(key, &with)
}

/// The terms as a table that any program opens.
fn table(entries: &[TermEntry]) -> String {
    let heads = [
        "kit.terms.source",
        "kit.terms.target",
        "kit.terms.forbidden",
        "kit.terms.note",
    ];
    let heads = heads.map(|h| text(h, &[]));
    // Excel knows by the first character that it is UTF-8
    let mut out = format!("\u{FEFF}{}\r\n", heads.join(","));
    let yes = text("kit.terms.yes", &[]);
    for e in entries {
        for s in &e.source {
            for t in &e.target {
                let bad = s.matching.is_forbidden() || t.matching.is_forbidden();
                let bad = if bad { yes.as_str() } else { "" };
                let cells = [&s.text, &t.text, bad, &e.note].map(csv_cell);
                out += &cells.join(",");
                out += "\r\n";
            }
        }
    }
    out
}

impl Prepared {
    /// How many steps it has, to show how far it is.
    #[must_use]
    pub fn size(&self) -> usize {
        self.files.iter().map(|f| f.rows.len()).sum()
    }

    /// Makes it. `step` is told of each segment, and says whether to go on. `None`: it was stopped.
    ///
    /// # Errors
    /// When there is nothing in it, or a TM cannot be read.
    pub fn run(self, step: &dyn Fn() -> bool) -> Result<Option<Made>> {
        let kit = self.kit;
        let to = &kit.language;
        let (mut shelf, _) = Shelf::open(&self.source, to, &self.tms, self.own)?;
        let (glossary, _) = Glossary::open(&self.source, to, &self.bases);
        let glossary = glossary.with_platforms(&self.platforms);
        let mut parts: Vec<(String, String)> = Vec::new();
        let mut names = HashSet::new();
        let mut matches: Vec<Entry> = Vec::new();
        let mut seen = HashSet::new();
        let mut terms: Vec<TermEntry> = Vec::new();
        let mut found = HashSet::new();
        for file in &self.files {
            let mut offers: HashMap<SegmentId, Vec<Offer>> = HashMap::new();
            for (w, ids) in file.wanted.iter().zip(&file.ids) {
                if !step() {
                    return Ok(None);
                }
                let of = shelf.find(w, self.lowest, MATCHES)?;
                for o in &of {
                    let e = &o.found.entry;
                    if seen.insert((e.source.spelled(), e.target.spelled())) {
                        matches.push(e.clone());
                    }
                }
                offers.insert(w.segment, of);
                let [name, context] = ids;
                for hit in glossary.terms_of(w.source.chars(), &[name, context]) {
                    for t in &hit.targets {
                        if found.insert((t.base, t.entry))
                            && let Some((_, entry)) = glossary.entry(t.base, t.entry)
                        {
                            terms.push(entry.clone());
                        }
                    }
                }
            }
            let more = review::More {
                kit: &kit.id,
                offers: &offers,
            };
            let xliff = review::write_xliff(&file.rows, &file.about, self.kind, Some(more))?;
            let mut name = file_name(&file.about.document);
            while !names.insert(name.to_lowercase()) {
                name.insert(0, '_');
            }
            parts.push((format!("xliff/{name}.xlf"), xliff));
        }
        if !matches.is_empty() {
            let mut out = Vec::new();
            tmx::export_entries(&matches, &self.source, to, &mut out)?;
            parts.push((
                "tm/matches.tmx".to_owned(),
                String::from_utf8_lossy(&out).into_owned(),
            ));
        }
        if !terms.is_empty() {
            let name = "terms/terms.tbx";
            let tbx = Base::written(&terms, [&self.source, to], Path::new(name))?;
            parts.push((name.to_owned(), tbx));
            parts.push(("terms/terms.csv".to_owned(), table(&terms)));
        }
        let mut read_me = vec![
            text("kit.readme.title", &[&kit.project]),
            text(
                "kit.readme.for",
                &[
                    &kit.person,
                    &message::text(kit.step.key(), &[]),
                    &self.source,
                    to,
                ],
            ),
            String::new(),
            text("kit.readme.xliff", &[&self.files.len(), &kit.segments]),
        ];
        if !matches.is_empty() {
            read_me.push(text("kit.readme.tm", &[]));
        }
        if !terms.is_empty() {
            read_me.push(text("kit.readme.terms", &[]));
        }
        read_me.push(String::new());
        read_me.push(text("kit.readme.how", &[]));
        read_me.push(text("kit.readme.back", &[]));
        read_me.push(text("kit.readme.manifest", &[&MANIFEST]));
        parts.push(("README.txt".to_owned(), read_me.join("\r\n") + "\r\n"));
        let manifest = serde_json::to_string_pretty(&kit).unwrap_or_default();
        parts.push((MANIFEST.to_owned(), manifest));
        Ok(Some(Made {
            bytes: made_of(&parts)?,
            matches: matches.len(),
            terms: terms.len(),
            kit,
        }))
    }
}

/// What a kit has when it comes back.
#[derive(Clone, Debug, Default)]
pub struct Files {
    /// Which kit it is, if the files say it.
    pub kit: Option<String>,
    pub rows: Vec<Back>,
}

/// The kit that an XLIFF file says it is of.
fn kit_of(bytes: &[u8]) -> Result<Option<String>> {
    let text = xml::decode(bytes)?.text;
    let mut tokens = Tokens::new(&text);
    let mut here = false;
    while let Some((token, _)) = tokens.next()? {
        match token {
            Token::Start { name, tag, .. } => match local(name) {
                "file" => {
                    if let Some(id) = value(tag, "build-num").filter(|id| !id.is_empty()) {
                        return Ok(Some(id));
                    }
                }
                "note" => here = value(tag, "category").as_deref() == Some(review::KIT),
                // what comes now is no head any more
                "unit" | "trans-unit" => return Ok(None),
                _ => {}
            },
            Token::Text { text, .. } if here => return Ok(Some(text.trim().to_owned())),
            _ => {}
        }
    }
    Ok(None)
}

/// Reads a kit that came back: the zip, whatever else is in it now, or one of its XLIFF files.
///
/// # Errors
/// When it cannot be read, or has no file of a kit.
pub fn read(bytes: &[u8]) -> Result<Files> {
    let mut out = Files::default();
    let take = |bytes: &[u8], out: &mut Files| -> Result<()> {
        if let Some(kit) = kit_of(bytes)? {
            out.kit.get_or_insert(kit);
        }
        out.rows.extend(review::read(bytes)?);
        Ok(())
    };
    if !looks_like(bytes) {
        take(bytes, &mut out)?;
        return Ok(out);
    }
    let mut zip = Package::open(bytes)?;
    let mut any = false;
    for name in zip.names() {
        let end = name.rsplit('.').next().unwrap_or_default().to_lowercase();
        // what a Mac puts beside each file is none
        let hidden = name.rsplit('/').next().is_some_and(|n| n.starts_with('.'));
        if name.ends_with(MANIFEST) && !hidden {
            let part = zip.part(&name)?.unwrap_or_default();
            if let Ok(kit) = serde_json::from_slice::<Kit>(&part) {
                out.kit = Some(kit.id);
            }
        } else if matches!(end.as_str(), "xlf" | "xliff") && !hidden {
            let part = zip.part(&name)?.unwrap_or_default();
            match take(&part, &mut out) {
                Ok(()) => any = true,
                // a file with no translation yet
                Err(e) if e.key == "review.not_one" => {}
                Err(e) => return Err(e),
            }
        }
    }
    if any {
        Ok(out)
    } else {
        Err(Error::new("kit.not_one", &[]))
    }
}

impl Project {
    /// The kits that this project made, the last one first.
    ///
    /// # Errors
    /// When the file cannot be read.
    pub fn kits(&self) -> Result<Vec<Kit>> {
        let kept = self.value(KITS)?;
        let read = kept.and_then(|v| serde_json::from_str(&v).ok());
        Ok(read.unwrap_or_default())
    }

    fn set_kits(&mut self, all: &[Kit]) -> Result<()> {
        let written = serde_json::to_string(all).unwrap_or_default();
        self.set_value(KITS, &written)
    }

    /// Keeps a kit in the list, once it has been written.
    ///
    /// # Errors
    /// When the file cannot be written.
    pub fn keep_kit(&mut self, kit: &Kit) -> Result<()> {
        let mut all = self.kits()?;
        all.retain(|k| k.id != kit.id);
        all.insert(0, kit.clone());
        self.set_kits(&all)
    }

    /// Takes a kit out of the list. Its files can still be taken back, as somebody's review files.
    ///
    /// # Errors
    /// When the file cannot be written.
    pub fn forget_kit(&mut self, id: &str) -> Result<()> {
        let mut all = self.kits()?;
        all.retain(|k| k.id != id);
        self.set_kits(&all)
    }

    /// Takes out of the project what a kit needs. `path` is where the project is.
    ///
    /// # Errors
    /// When there is no segment in it, or the project cannot be read.
    pub fn prepare_kit(&self, path: &Path, wish: &Wish) -> Result<Prepared> {
        self.at_home()?;
        let language = &wish.language;
        let at = Self::time();
        let slices = self.slices()?;
        let mut files = Vec::new();
        let mut segments = 0;
        for part in &wish.parts {
            let all = self.segments(part.document, language)?;
            let within = match &part.slice {
                Some(name) => {
                    let of = slices.get(&part.document).map_or(&[][..], Vec::as_slice);
                    let i = of.iter().position(|s| s.name == *name);
                    let i = i.ok_or_else(|| Error::new("kit.no_slice", &[&part.name, name]))?;
                    let begins = |i: usize| -> Option<usize> {
                        let first = of.get(i)?.first;
                        all.iter().position(|s| s.unit == first)
                    };
                    let from = if i == 0 { 0 } else { begins(i).unwrap_or(0) };
                    from..begins(i + 1).unwrap_or(all.len())
                }
                None => 0..all.len(),
            };
            let around = contexts(&all);
            let mut file = File {
                about: About {
                    project: self.name().to_owned(),
                    document: part.label(),
                    source: self.source().clone(),
                    target: language.clone(),
                    person: self.person().to_owned(),
                    at,
                },
                rows: Vec::new(),
                wanted: Vec::new(),
                ids: Vec::new(),
            };
            for (i, s) in all.iter().enumerate() {
                if s.header || !within.contains(&i) {
                    continue;
                }
                file.rows.push(self.kit_row(s, i + 1, language, wish.step)?);
                file.wanted.push(Wanted {
                    segment: s.id,
                    source: s.source.clone(),
                    context: around[i].clone(),
                });
                file.ids.push([s.name.clone(), s.context.clone()]);
            }
            segments += file.rows.len();
            if !file.rows.is_empty() {
                files.push(file);
            }
        }
        if files.is_empty() {
            return Err(Error::new("review.nothing", &[]));
        }
        let (y, m, d, s) = tmx::date(at);
        let stamp = format!(
            "{y:04}{m:02}{d:02}-{:02}{:02}{:02}",
            s / 3600,
            s / 60 % 60,
            s % 60
        );
        let base = format!("{stamp}-{}-{language}", file_name(&wish.person));
        let there = self.kits()?;
        let mut id = base.clone();
        for n in 2.. {
            if !there.iter().any(|k| k.id == id) {
                break;
            }
            id = format!("{base}-{n}");
        }
        Ok(Prepared {
            kit: Kit {
                id,
                project: self.name().to_owned(),
                person: wish.person.clone(),
                step: wish.step,
                language: language.clone(),
                at,
                by: self.person().to_owned(),
                parts: wish.parts.clone(),
                segments,
                back: None,
            },
            kind: wish.kind,
            lowest: wish.lowest,
            source: self.source().clone(),
            files,
            own: self.own_work(language)?,
            tms: memories_of(self, path, language)?,
            bases: bases_of(self, path, language)?,
            platforms: self.platforms()?,
        })
    }

    /// A segment as a kit has it: it counts as confirmed if the step of the kit's person, or a later one, has
    /// confirmed it. So a reviewer sees what is still to be reviewed.
    fn kit_row(&self, s: &Segment, number: usize, language: &Language, step: Step) -> Result<Row> {
        let place = step as usize;
        let done = s.confirmed[place..].iter().any(Option::is_some);
        let mut steps = [false; 3];
        steps[place] = done;
        let comments = self.comments(s.id, language)?.into_iter();
        let target = s.target().cloned().unwrap_or_default();
        Ok(Row {
            key: Key::new(s.id, s.version, &s.source),
            number,
            name: s.name.clone(),
            source: s.source.clone(),
            target: Tracked::of(&target),
            highlights: Vec::new(),
            comments: comments.map(|c| (c.by, c.at, c.text)).collect(),
            steps,
            locked: s.locked,
        })
    }

    /// Takes what came back of a kit, as the work of its person at their step, and as one change that can be taken
    /// back. Where somebody has changed a segment here since the kit was made, both versions are kept.
    ///
    /// # Errors
    /// When the language is not of the project any more, or the file cannot be written.
    pub fn take_kit(&mut self, kit: &Kit, rows: &[Back]) -> Result<(Kit, crate::project::Taken)> {
        let taken = self.take_work(&kit.language, kit.step, rows, &kit.person)?;
        let mut kit = kit.clone();
        kit.back = Some(Returned {
            at: Self::time(),
            rows: taken.rows,
            changed: taken.changed,
            confirmed: taken.confirmed,
            aside: taken.newer.len(),
            left: taken.left,
            missing: taken.missing,
        });
        let mut all = self.kits()?;
        if let Some(k) = all.iter_mut().find(|k| k.id == kit.id) {
            k.clone_from(&kit);
            self.set_kits(&all)?;
        }
        Ok((kit, taken))
    }
}
