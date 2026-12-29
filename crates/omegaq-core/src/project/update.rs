// SPDX-License-Identifier: GPL-3.0-or-later
//! A new version of a document takes the place of the old one, and the work goes on.
//!
//! A segment that is still there, reworded or not, stays the same segment: it keeps its id, and with it its comments,
//! history, LQA errors and place in views. The old version is kept whole, as a document of its own that nobody sees
//! until they ask for it, with a copy of its translations and with the segments that the new one does not have.
//!
//! What is carried over and how comes from OmegaQ's Java version (its Translate+).

use std::collections::{HashMap, HashSet};

use rusqlite::{Connection, OptionalExtension as _, params};
use serde::{Deserialize, Serialize};

use super::{
    DocumentId, Origin, Project, SegmentId,
    documents::{Place, cut_like, cut_source, put_translations, put_unit},
    edit::Entry,
    from_place, now, person_id, place,
    read::CURRENT,
    tags_of, text_from,
};
use crate::{
    Error, Language, Result, Text,
    files::csv_cell,
    formats::{Contents, Format, Options, Unit, forms, is_header, moved::Finding},
    message::text,
    pairing::{Kind, Pair, Row, pair},
    segmentation::between,
    tm::delta::{with_tags_of, words_in},
};

/// Which translations a new revision of a finished document takes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Takes {
    /// Those that reviewer 2 confirmed.
    Reviewer2,
    /// Those that anybody confirmed.
    #[default]
    Confirmed,
    All,
}

/// How the work goes to the new version.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Choices {
    /// The translation was finished, and this is a new revision of it: the three choices below count. Otherwise the
    /// work goes on, and everything stays as it was.
    pub revision: bool,
    pub takes: Takes,
    /// What is taken is confirmed by so many steps: 1 the translator, 2 and 3 the reviewers. 0: as it was.
    pub level: u8,
    /// What is taken gets locked.
    pub lock: bool,
    /// The name decides which segment is which: the same text under another name is a new one.
    pub by_names: bool,
    /// A segment whose source changed begins with its old translation, not confirmed.
    pub keep_old: bool,
    /// The translations come from this earlier version, and not from the current one.
    pub from: Option<DocumentId>,
}

/// What became of a segment.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Fate {
    /// 102%: the same, and the ones around it too.
    Whole,
    /// 101%: the same text in the same place.
    Same,
    /// 100%: the same text, somewhere else.
    Elsewhere,
    Changed,
    New,
    Removed,
}

impl Fate {
    pub const ALL: [Self; 6] = [
        Self::Whole,
        Self::Same,
        Self::Elsewhere,
        Self::Changed,
        Self::New,
        Self::Removed,
    ];

    /// The key of its name.
    #[must_use]
    pub fn key(self) -> &'static str {
        match self {
            Self::Whole => "fate.whole",
            Self::Same => "fate.same",
            Self::Elsewhere => "fate.elsewhere",
            Self::Changed => "fate.changed",
            Self::New => "fate.new",
            Self::Removed => "fate.removed",
        }
    }

    fn of(kind: Kind) -> Self {
        match kind {
            Kind::Whole => Self::Whole,
            Kind::Same => Self::Same,
            Kind::Elsewhere => Self::Elsewhere,
            Kind::Changed(_) => Self::Changed,
            Kind::New => Self::New,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Band {
    pub segments: usize,
    pub words: usize,
}

/// How much of a document became what, in one language. The file's header does not count.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Sums {
    /// For each of [`Fate::ALL`].
    pub bands: [Band; 6],
    /// Paragraphs that somebody joined or split in, and that have changed: they are cut by the rules again.
    pub cut_again: usize,
}

impl Sums {
    #[must_use]
    pub fn of(&self, fate: Fate) -> Band {
        self.bands[fate as usize]
    }

    fn add(&mut self, fate: Fate, words: usize) {
        let band = &mut self.bands[fate as usize];
        band.segments += 1;
        band.words += words;
    }

    /// More than half of it is new or gone: it may be another document.
    #[must_use]
    pub fn is_another(&self) -> bool {
        let n = |f| self.of(f).segments;
        let all: usize = Fate::ALL.into_iter().map(n).sum();
        10 * (n(Fate::New) + n(Fate::Removed)) > 6 * all
    }
}

/// A segment as the report of an update tells it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Line {
    pub fate: Fate,
    /// How alike the two sources are, in percent.
    pub rate: u8,
    pub name: String,
    /// In the old version.
    pub segment: Option<SegmentId>,
    pub before: Option<Text>,
    pub now: Option<Text>,
}

/// A segment of a version that is in the project.
#[derive(Clone, Debug)]
struct Old {
    segment: SegmentId,
    unit: i64,
    range: std::ops::Range<usize>,
    form: Option<u8>,
    header: bool,
    row: Row,
    source: Text,
}

/// A segment of the file that comes.
#[derive(Clone, Debug)]
struct New {
    /// Its place among the file's units.
    unit: usize,
    range: std::ops::Range<usize>,
    header: bool,
    row: Row,
    source: Text,
}

/// The segments of one version of the document and what each of the new ones is of them.
#[derive(Clone, Debug, Default)]
struct Side {
    document: DocumentId,
    old: Vec<Old>,
    pairs: Vec<Pair>,
}

/// A new version of a document that was read and compared. Nothing in the project has changed.
#[derive(Clone, Debug)]
pub struct Update {
    pub document: DocumentId,
    /// Of the document in the project.
    pub name: String,
    /// Not as before in the file's columns or sheets.
    pub findings: Vec<Finding>,
    bytes: Vec<u8>,
    options: Options,
    contents: Contents,
    new: Vec<New>,
    /// The plural forms that each language has, in the old version and in the new one.
    forms: Vec<(i64, Language, [Option<u32>; 2])>,
    /// The version that is there.
    now: Side,
    /// The one that the translations come from, if it is another.
    from: Option<Side>,
    by_names: bool,
    /// For each language, the units whose own cut goes.
    cut_again: HashMap<i64, usize>,
}

/// What an update did.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Updated {
    /// The version that was there.
    pub before: DocumentId,
    pub sums: Vec<(Language, Sums)>,
    /// The new and the changed segments of each language, in the document's order.
    pub to_do: Vec<(Language, Vec<SegmentId>)>,
}

/// An earlier version of a document.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Version {
    pub id: DocumentId,
    /// When the next one took its place, and who brought that.
    pub until: i64,
    pub by: String,
    pub choices: Choices,
    pub words: usize,
    pub segments: usize,
    /// What the next one changed, by language.
    pub sums: Vec<(String, Sums)>,
}

/// The same as the project keeps it.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
struct Kept {
    choices: Choices,
    words: usize,
    segments: usize,
    sums: Vec<(String, Sums)>,
}

/// The translation that a segment had before its source changed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Earlier {
    pub source: Text,
    pub target: Text,
    pub by: String,
    /// When it was written; 0: nobody knows.
    pub at: i64,
    /// By how many steps it was confirmed.
    pub confirmed: usize,
    /// When the new version came.
    pub replaced_at: i64,
}

/// Where a segment's translation comes from, when it is not its own.
struct Source {
    kind: Kind,
    source: Text,
    from: From,
}

enum From {
    /// What this one has.
    Segment(SegmentId),
    /// The translations of two halves together.
    Joined(Option<Text>),
}

impl Update {
    fn work(&self) -> &Side {
        self.from.as_ref().unwrap_or(&self.now)
    }

    /// Nothing says that it cannot be taken.
    #[must_use]
    pub fn is_ready(&self) -> bool {
        self.findings.iter().all(|f| !f.stops)
    }

    /// The new file is the same as the old one, letter by letter.
    #[must_use]
    pub fn is_same(&self) -> bool {
        self.now.old.len() == self.new.len() && self.now.pairs.iter().all(|p| p.kind == Kind::Whole)
    }

    /// How the new file is read.
    #[must_use]
    pub fn options(&self) -> &Options {
        &self.options
    }

    /// The languages that the document has.
    pub fn languages(&self) -> impl Iterator<Item = &Language> {
        self.forms.iter().map(|(_, l, _)| l)
    }

    fn forms(&self, language: &Language) -> [Option<u32>; 2] {
        let found = self.forms.iter().find(|(_, l, _)| l == language);
        found.map_or([None; 2], |(.., f)| *f)
    }

    /// What becomes of each segment that a language has, the removed ones last.
    #[must_use]
    pub fn lines(&self, language: &Language) -> Vec<Line> {
        let [was, is] = self.forms(language);
        let side = self.work();
        let mut used = HashSet::new();
        let mut out = Vec::new();
        for (new, pair) in self.new.iter().zip(&side.pairs) {
            used.extend(pair.old);
            let unit = &self.contents.units[new.unit];
            if new.header || !forms::is_shown(unit.form, is) {
                continue;
            }
            let old = pair.old.and_then(|i| side.old.get(i));
            out.push(Line {
                fate: Fate::of(pair.kind),
                rate: match pair.kind {
                    Kind::Whole => 102,
                    Kind::Same => 101,
                    Kind::Elsewhere => 100,
                    Kind::Changed(rate) => rate,
                    Kind::New => 0,
                },
                name: new.row.name.clone(),
                segment: old.map(|o| o.segment),
                before: old.map(|o| o.source.clone()),
                now: Some(new.source.clone()),
            });
        }
        let gone = side
            .old
            .iter()
            .enumerate()
            .filter(|(i, o)| !used.contains(i) && !o.header && forms::is_shown(o.form, was));
        out.extend(gone.map(|(_, o)| Line {
            fate: Fate::Removed,
            rate: 0,
            name: o.row.name.clone(),
            segment: Some(o.segment),
            before: Some(o.source.clone()),
            now: None,
        }));
        out
    }

    #[must_use]
    pub fn sums(&self, language: &Language) -> Sums {
        let mut out = Sums::default();
        for line in self.lines(language) {
            let text = line.now.as_ref().or(line.before.as_ref());
            out.add(line.fate, text.map_or(0, |t| words_in(t.chars())));
        }
        let id = self.forms.iter().find(|(_, l, _)| l == language);
        out.cut_again = id
            .and_then(|(id, ..)| self.cut_again.get(id))
            .copied()
            .unwrap_or_default();
        out
    }

    /// For each unit of the new file, the one that it was, if it is still whole and with the same words: with the same
    /// segments, also in the languages where somebody joined or split them.
    fn kept(&self, whole: &HashMap<i64, Text>) -> Vec<Option<i64>> {
        let mut old_parts: HashMap<i64, usize> = HashMap::new();
        for o in &self.now.old {
            *old_parts.entry(o.unit).or_default() += 1;
        }
        // of each new unit: its old one, and how many of its segments are right
        let mut found: Vec<Option<(i64, usize)>> = vec![None; self.contents.units.len()];
        let mut parts = vec![0; self.contents.units.len()];
        for (new, pair) in self.new.iter().zip(&self.now.pairs) {
            parts[new.unit] += 1;
            let old = pair.old.and_then(|i| self.now.old.get(i));
            let Some(old) = old.filter(|o| o.range == new.range) else {
                continue;
            };
            match &mut found[new.unit] {
                Some((unit, n)) if *unit == old.unit => *n += 1,
                Some(_) => {}
                empty => *empty = Some((old.unit, 1)),
            }
        }
        let units = self.contents.units.iter().zip(found.into_iter().zip(parts));
        units
            .map(|(unit, (found, parts))| {
                let (old, n) = found?;
                let same = n == parts
                    && old_parts.get(&old) == Some(&n)
                    && whole.get(&old) == Some(&unit.source);
                same.then_some(old)
            })
            .collect()
    }
}

fn row(unit: (&str, &str, Option<u8>), source: &Text) -> Row {
    let (name, context, form) = unit;
    let name = match form {
        _ if name.is_empty() => String::new(),
        Some(form) if forms::is_cut(Some(form)) => format!("{name}[{context}]"),
        Some(form) => format!("{name}[{form}]"),
        None => name.to_owned(),
    };
    Row {
        name,
        place: context.to_owned(),
        source: source.spelled(),
    }
}

impl Project {
    /// Reads a new version of a document and compares it with the one that is there. The project stays as it is.
    /// `how`: somebody has said how the new file is read, as its columns are other ones.
    ///
    /// # Errors
    /// When it is another kind of file, or cannot be read.
    pub fn read_update(
        &mut self,
        document: DocumentId,
        file: &str,
        bytes: &[u8],
        how: Option<&Options>,
        choices: &Choices,
    ) -> Result<Update> {
        self.at_home()?;
        let documents = self.documents()?;
        let there = documents.into_iter().find(|d| d.id == document);
        let there = there.ok_or_else(|| Error::new("document.missing", &[]))?;
        let format = Format::of(std::path::Path::new(file), bytes);
        if format != Some(there.format) {
            return Err(Error::new("update.format", &[&file, &there.name]));
        }
        let (old_bytes, rules): (Vec<u8>, Option<i64>) = self.db.query_row(
            "SELECT bytes, rules FROM documents WHERE id = ?",
            [document],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?;
        // the version that the translations come from says how it was read
        let was = self.options(choices.from.unwrap_or(document))?;
        let (mut options, findings) = match (how, choices.from) {
            (Some(how), _) => {
                // the rest is as it was
                let how = Options {
                    table: how.table.clone(),
                    fields: how.fields.clone(),
                    encoding: how.encoding.clone(),
                    ..was
                };
                (how, Vec::new())
            }
            (None, Some(v)) => there.format.follow(&self.bytes_of(v)?, bytes, &was)?,
            (None, None) => there.format.follow(&old_bytes, bytes, &was)?,
        };
        // a column for a language that it did not have
        if how.is_none() {
            for language in self.targets().cloned().collect::<Vec<_>>() {
                options = self.with_column(there.format, bytes, &options, &language, None)?;
            }
        }
        let to: Vec<Language> = self.targets().cloned().collect();
        let options = there.format.settled(bytes, &options, &self.source, &to)?;
        let mut contents = there.format.read(bytes, &options)?;

        let source = self.source.clone();
        let rules = rules.map(|id| self.rules(id, &source)).transpose()?;
        let mut new = Vec::new();
        let mut units = Vec::new();
        for unit in std::mem::take(&mut contents.units) {
            let ranges = cut_source(&unit, rules.as_deref());
            if ranges.is_empty() {
                continue;
            }
            for range in ranges {
                let source = unit.source.slice(range.clone());
                new.push(New {
                    unit: units.len(),
                    range,
                    header: is_header(&unit.key),
                    row: row((&unit.id, &unit.context, unit.form), &source),
                    source,
                });
            }
            units.push(unit);
        }
        contents.units = units;
        let mut forms = Vec::new();
        for (id, language) in &self.targets {
            let was: Option<Option<u32>> = self
                .db
                .query_row(
                    "SELECT forms FROM document_languages WHERE document = ? AND language = ?",
                    params![document, id],
                    |r| r.get(0),
                )
                .optional()?;
            if let Some(was) = was {
                let is = there.format.plural_forms(bytes, &options, None, language)?;
                forms.push((*id, language.clone(), [was, is]));
            }
        }
        let mut out = Update {
            document,
            name: there.name,
            findings,
            bytes: bytes.to_vec(),
            options,
            contents,
            new,
            forms,
            now: Side::default(),
            from: None,
            by_names: false,
            cut_again: HashMap::new(),
        };
        self.compare_update(&mut out, choices)?;
        Ok(out)
    }

    fn bytes_of(&self, document: DocumentId) -> Result<Vec<u8>> {
        Ok(self.db.query_row(
            "SELECT bytes FROM documents WHERE id = ?",
            [document],
            |r| r.get(0),
        )?)
    }

    /// Compares it anew, by other choices.
    fn compare_update(&self, update: &mut Update, choices: &Choices) -> Result<()> {
        let new: Vec<Row> = update.new.iter().map(|n| n.row.clone()).collect();
        let side = |document| {
            let old = self.old_segments(document)?;
            let rows: Vec<Row> = old.iter().map(|o| o.row.clone()).collect();
            Ok::<_, Error>(Side {
                document,
                pairs: pair(&rows, &new, choices.by_names),
                old,
            })
        };
        update.now = side(update.document)?;
        update.from = match choices.from {
            Some(version) => {
                self.version(update.document, version)?;
                Some(side(version)?)
            }
            None => None,
        };
        update.by_names = choices.by_names;
        let kept: HashSet<i64> = update
            .kept(&self.whole_sources(update.document)?)
            .into_iter()
            .flatten()
            .collect();
        update.cut_again.clear();
        let mut q = self.db.prepare_cached(
            "SELECT DISTINCT o.language, o.unit FROM own_cuts o JOIN units u ON u.id = o.unit \
             WHERE u.document = ?",
        )?;
        let mut rows = q.query([update.document])?;
        while let Some(r) = rows.next()? {
            if choices.from.is_some() || !kept.contains(&r.get(1)?) {
                *update.cut_again.entry(r.get(0)?).or_default() += 1;
            }
        }
        Ok(())
    }

    fn whole_sources(&self, document: DocumentId) -> Result<HashMap<i64, Text>> {
        let mut q = self
            .db
            .prepare_cached("SELECT id, source, tags FROM units WHERE document = ?")?;
        let mut rows = q.query([document])?;
        let mut out = HashMap::new();
        while let Some(r) = rows.next()? {
            let text = text_from(r.get(1)?, r.get::<_, Option<String>>(2)?.as_deref())?;
            out.insert(r.get(0)?, text);
        }
        Ok(out)
    }

    /// The segments of the import, which every language has that did not join or split any.
    fn old_segments(&self, document: DocumentId) -> Result<Vec<Old>> {
        let whole = self.whole_sources(document)?;
        let mut q = self.db.prepare_cached(
            "SELECT s.id, s.unit, s.first, s.last, u.form, u.key, u.name, u.context FROM segments s \
             JOIN units u ON u.id = s.unit WHERE u.document = ? AND s.shared ORDER BY u.position, s.first",
        )?;
        let mut rows = q.query([document])?;
        let mut out = Vec::new();
        while let Some(r) = rows.next()? {
            let unit = r.get(1)?;
            let range = from_place(r.get(2)?)..from_place(r.get(3)?);
            let source = whole
                .get(&unit)
                .map(|t| t.slice(range.clone()))
                .unwrap_or_default();
            let form = r.get(4)?;
            let text = |at| r.get_ref(at).map(|v| v.as_str().unwrap_or_default());
            out.push(Old {
                segment: r.get(0)?,
                unit,
                range,
                form,
                header: is_header(text(5)?),
                row: row((text(6)?, text(7)?, form), &source),
                source,
            });
        }
        Ok(out)
    }

    /// What an update would do, as a table for Excel: every segment but those that stay as they are.
    ///
    /// # Errors
    /// When the file cannot be read.
    pub fn update_report(&self, updates: &[&Update]) -> Result<String> {
        let mut out = String::from('\u{FEFF}');
        let mut line = |cells: &[&str]| {
            let cells = cells.iter().map(|c| csv_cell(c));
            out.push_str(&cells.collect::<Vec<_>>().join(","));
            out.push_str("\r\n");
        };
        let heads = [
            "update.head.document",
            "update.head.language",
            "update.head.fate",
            "update.head.rate",
            "update.head.name",
            "update.head.before",
            "update.head.now",
            "update.head.translation",
        ]
        .map(|key| text(key, &[]));
        line(&heads.each_ref().map(String::as_str));
        let spelled = |t: Option<&Text>| t.map(Text::spelled).unwrap_or_default();
        for update in updates {
            for (_, language, _) in &update.forms {
                let there = self.segments(update.work().document, language)?;
                let translated: HashMap<SegmentId, &Text> = there
                    .iter()
                    .filter_map(|s| Some((s.id, s.target()?)))
                    .collect();
                for l in update.lines(language) {
                    if matches!(l.fate, Fate::Whole | Fate::Same) {
                        continue;
                    }
                    let target = l.segment.and_then(|s| translated.get(&s).copied());
                    line(&[
                        &update.name,
                        language.code(),
                        &text(l.fate.key(), &[]),
                        &l.rate.to_string(),
                        &l.name,
                        &spelled(l.before.as_ref()),
                        &spelled(l.now.as_ref()),
                        &spelled(target),
                    ]);
                }
            }
        }
        Ok(out)
    }

    /// Puts the new version in the place of the old one, which is kept. What was done before cannot be taken back any
    /// more, but by going back to the old version.
    ///
    /// # Errors
    /// When the document is not as it was when the new version was read, or the file cannot be written. The project is
    /// then as it was.
    pub fn update_document(&mut self, update: &Update, choices: &Choices) -> Result<Updated> {
        self.at_home()?;
        if !update.is_ready() {
            return Err(Error::new("update.not_ready", &[]));
        }
        let mut again;
        let update = if choices.by_names == update.by_names
            && choices.from == update.from.as_ref().map(|f| f.document)
        {
            update
        } else {
            again = update.clone();
            self.compare_update(&mut again, choices)?;
            &again
        };
        let done = self.together(|p| p.take_update(update, choices))?;
        self.forget_undo();
        self.drafted = None;
        Ok(done)
    }

    fn take_update(&mut self, u: &Update, c: &Choices) -> Result<Updated> {
        let there = self.old_segments(u.document)?;
        let same = |(a, b): (&Old, &Old)| a.segment == b.segment && a.row == b.row;
        if there.len() != u.now.old.len() || !there.iter().zip(&u.now.old).all(same) {
            return Err(Error::new("update.changed", &[]));
        }
        let person = person_id(&self.db, &self.person)?;
        let sums: Vec<(Language, Sums)> = u
            .forms
            .iter()
            .map(|(_, l, _)| (l.clone(), u.sums(l)))
            .collect();
        let before = self.keep_version(u, c, &sums, person)?;
        let mut kept = u.kept(&self.whole_sources(u.document)?);

        // where the translations come from, while everything is still in its place
        let mut sources = Vec::new();
        for (id, language, _) in &u.forms {
            let of = self.sources(u, (*id, language), &kept)?;
            sources.push(of);
        }
        if c.from.is_some() {
            // cut like that version, in every language
            self.db.execute(
                "DELETE FROM own_cuts WHERE unit IN (SELECT id FROM units WHERE document = ?)",
                [u.document],
            )?;
        }
        let ids = self.put_new_segments(u, &mut kept)?;
        let old: Vec<i64> = u.now.old.iter().map(|o| o.unit).collect();
        let origins = u.now.pairs.iter().map(|p| p.old);
        let new: Vec<_> = ids.iter().copied().zip(origins).collect();
        self.slices_follow(u.document, &old, &new)?;
        self.drop_the_rest(u, &kept, &ids, c.from.is_some())?;

        for ((language, _, [_, forms]), sources) in u.forms.iter().zip(sources) {
            self.db.execute(
                "UPDATE document_languages SET forms = ? WHERE document = ? AND language = ?",
                params![forms, u.document, language],
            )?;
            if c.from.is_some() {
                for table in ["translations", "earlier"] {
                    self.db.execute(
                        &format!(
                            "DELETE FROM {table} WHERE language = ? AND segment IN (SELECT s.id FROM segments s \
                             JOIN units u ON u.id = s.unit WHERE u.document = ?)"
                        ),
                        params![language, u.document],
                    )?;
                }
            }
            let carry = Carry {
                db: &self.db,
                language: *language,
                person,
                choices: c,
                now: now(),
            };
            for (at, source) in sources {
                let (segment, new) = match at {
                    Target::New(n) => (ids[n], &u.new[n]),
                    // a segment that somebody made in a paragraph that has not changed
                    Target::Own(segment, n) => (segment, &u.new[n]),
                };
                let header = new.header;
                carry.one(segment, &new.source, &source, header)?;
            }
        }
        self.put_file_translations(u, &ids)?;
        self.db.execute(
            "UPDATE documents SET bytes = ?, options = ? WHERE id = ?",
            params![
                u.bytes,
                serde_json::to_string(&u.options).unwrap_or_default(),
                u.document
            ],
        )?;
        let to_do = u.forms.iter().map(|(_, language, [_, forms])| {
            let all = u.new.iter().zip(&u.work().pairs).zip(&ids);
            let new = all.filter(|((n, p), _)| {
                matches!(p.kind, Kind::New | Kind::Changed(_))
                    && !n.header
                    && forms::is_shown(u.contents.units[n.unit].form, *forms)
            });
            (language.clone(), new.map(|(_, id)| *id).collect())
        });
        Ok(Updated {
            before,
            to_do: to_do.collect(),
            sums,
        })
    }

    /// The old version as a document of its own, with a copy of all its rows. Which new row is a copy of which stays
    /// in two tables until the next time.
    fn keep_version(
        &mut self,
        u: &Update,
        c: &Choices,
        sums: &[(Language, Sums)],
        person: i64,
    ) -> Result<DocumentId> {
        let first = self.targets.first().map(|(_, l)| l.clone());
        let words = match &first {
            Some(l) => self.words_in(l)?.get(&u.document).copied(),
            None => None,
        };
        let kept = Kept {
            choices: c.clone(),
            words: words.unwrap_or_default(),
            segments: u.now.old.len(),
            sums: sums
                .iter()
                .map(|(l, s)| (l.code().to_owned(), s.clone()))
                .collect(),
        };
        self.db.execute(
            "INSERT INTO documents (name, format, options, rules, added_at, added_by, bytes, removed, removed_at, \
             removed_by, version_of, version) SELECT '//' || (SELECT max(id) + 1 FROM documents), format, options, \
             rules, added_at, added_by, bytes, name, ?1, ?2, id, ?3 FROM documents WHERE id = ?4",
            params![
                now(),
                person,
                serde_json::to_string(&kept).unwrap_or_default(),
                u.document
            ],
        )?;
        let version = self.db.last_insert_rowid();
        self.db.execute_batch(
            "CREATE TEMP TABLE IF NOT EXISTS old_units (old INTEGER PRIMARY KEY, new INTEGER NOT NULL); \
             CREATE TEMP TABLE IF NOT EXISTS old_segments (old INTEGER PRIMARY KEY, new INTEGER NOT NULL); \
             CREATE TEMP TABLE IF NOT EXISTS gone (id INTEGER PRIMARY KEY); \
             DELETE FROM old_units; DELETE FROM old_segments; DELETE FROM gone;",
        )?;
        self.db.execute(
            "INSERT INTO old_units SELECT id, (SELECT max(id) FROM units) + row_number() OVER (ORDER BY id) \
             FROM units WHERE document = ?",
            [u.document],
        )?;
        self.db.execute(
            "INSERT INTO old_segments SELECT s.id, (SELECT max(id) FROM segments) + row_number() OVER (ORDER BY s.id) \
             FROM segments s JOIN old_units o ON o.old = s.unit",
            [],
        )?;
        self.db.execute(
            "INSERT INTO units (id, document, position, key, name, context, form, source, tags, previous, notes, \
             max_length, cut, look, room) SELECT o.new, ?, position, key, name, context, form, source, tags, previous, \
             notes, max_length, cut, look, room FROM units u JOIN old_units o ON o.old = u.id",
            [version],
        )?;
        self.db.execute(
            "INSERT INTO document_languages SELECT ?, language, forms FROM document_languages WHERE document = ?",
            params![version, u.document],
        )?;
        self.db.execute_batch(
            "INSERT INTO segments (id, unit, first, last, shared) SELECT o.new, w.new, first, last, shared \
             FROM segments s JOIN old_segments o ON o.old = s.id JOIN old_units w ON w.old = s.unit; \
             INSERT INTO own_cuts SELECT c.language, w.new, o.new FROM own_cuts c JOIN old_units w ON w.old = c.unit \
             JOIN old_segments o ON o.old = c.segment; \
             INSERT INTO file_translations SELECT w.new, language, text, tags, fuzzy, placed FROM file_translations f \
             JOIN old_units w ON w.old = f.unit;",
        )?;
        for (table, columns) in [("translations", TRANSLATION), ("earlier", EARLIER)] {
            self.db.execute(
                &format!(
                    "INSERT INTO {table} (segment, language, {columns}) SELECT o.new, language, {columns} \
                     FROM {table} t JOIN old_segments o ON o.old = t.segment"
                ),
                [],
            )?;
        }
        Ok(version)
    }

    /// Where the translation of each new segment comes from in a language. Those that keep their own, as it is, are
    /// there too, since the choices may say something about them.
    fn sources(
        &self,
        u: &Update,
        (language, code): (i64, &Language),
        kept: &[Option<i64>],
    ) -> Result<Vec<(Target, Source)>> {
        let side = u.work();
        let current = u.from.is_none();
        // the segments of the units where this language has its own
        let mut own: HashMap<i64, Vec<Own>> = HashMap::new();
        {
            let mut q = self.db.prepare_cached(
                "SELECT s.unit, s.id, s.first, s.last, t.text, t.tags, t.draft, t.draft_tags FROM own_cuts o \
                 JOIN segments s ON s.id = o.segment JOIN units u ON u.id = o.unit \
                 LEFT JOIN translations t ON t.segment = s.id AND t.language = o.language \
                 WHERE o.language = ? AND u.document = ? ORDER BY s.unit, s.first",
            )?;
            let mut rows = q.query(params![language, side.document])?;
            while let Some(r) = rows.next()? {
                let text = |at: usize| -> Result<Option<Text>> {
                    let Some(chars) = r.get::<_, Option<String>>(at)? else {
                        return Ok(None);
                    };
                    let tags = r.get::<_, Option<String>>(at + 1)?;
                    text_from(chars, tags.as_deref()).map(Some)
                };
                own.entry(r.get(0)?).or_default().push(Own {
                    segment: r.get(1)?,
                    range: from_place(r.get(2)?)..from_place(r.get(3)?),
                    target: match text(6)? {
                        Some(t) => Some(t),
                        None => text(4)?,
                    },
                });
            }
        }
        let whole = if own.is_empty() {
            HashMap::new()
        } else {
            self.whole_sources(side.document)?
        };
        // a segment of the old version by the id that it has for good
        let mut out = Vec::new();
        let mut done: HashSet<i64> = HashSet::new();
        for (n, (new, pair)) in u.new.iter().zip(&side.pairs).enumerate() {
            let Some(old) = pair.old.and_then(|i| side.old.get(i)) else {
                continue;
            };
            let Some(parts) = own.get(&old.unit) else {
                out.push((
                    Target::New(n),
                    Source {
                        kind: pair.kind,
                        source: old.source.clone(),
                        from: From::Segment(old.segment),
                    },
                ));
                continue;
            };
            let slice = |r: &std::ops::Range<usize>| {
                whole
                    .get(&old.unit)
                    .map(|t| t.slice(r.clone()))
                    .unwrap_or_default()
            };
            if current && kept[new.unit] == Some(old.unit) {
                // the paragraph is as it was, and so are its segments; it may be somewhere else
                if done.insert(old.unit) {
                    out.extend(parts.iter().map(|p| {
                        let source = Source {
                            kind: pair.kind,
                            source: slice(&p.range),
                            from: From::Segment(p.segment),
                        };
                        (Target::Own(p.segment, n), source)
                    }));
                }
                continue;
            }
            let over: Vec<&Own> = parts
                .iter()
                .filter(|p| p.range.start < old.range.end && old.range.start < p.range.end)
                .collect();
            let source = match over.as_slice() {
                [one] if one.segment == old.segment => Source {
                    kind: pair.kind,
                    source: old.source.clone(),
                    from: From::Segment(one.segment),
                },
                // joined with another: its text was longer
                [one] => {
                    let source = slice(&one.range);
                    let kind = if source.spelled() == new.row.source {
                        Kind::Same
                    } else {
                        Kind::Changed(0)
                    };
                    Source {
                        kind,
                        source,
                        from: From::Segment(one.segment),
                    }
                }
                // split: its parts together again
                parts => {
                    let space = parts.windows(2).map(|w| {
                        let chars = whole.get(&old.unit).map_or("", |t| t.chars());
                        let gap = chars.get(w[0].range.end..w[1].range.start);
                        between(gap.unwrap_or_default(), &self.source, code)
                    });
                    let mut spaces = space.collect::<Vec<_>>().into_iter();
                    let mut text = Some(Text::default());
                    for part in parts {
                        text = match (text, &part.target) {
                            (Some(mut all), Some(t)) => {
                                if !all.is_empty() {
                                    all.push_str(spaces.next().unwrap_or(" "));
                                }
                                all.push_text(t);
                                Some(all)
                            }
                            _ => None,
                        };
                    }
                    Source {
                        kind: match pair.kind {
                            Kind::Changed(rate) => Kind::Changed(rate),
                            _ => Kind::Elsewhere,
                        },
                        source: old.source.clone(),
                        from: From::Joined(text),
                    }
                }
            };
            out.push((Target::New(n), source));
        }
        // they will not have that id any more: the kept version has the copy
        if current {
            let mut q = self
                .db
                .prepare_cached("SELECT new FROM old_segments WHERE old = ?")?;
            for (target, source) in &mut out {
                let From::Segment(id) = &mut source.from else {
                    continue;
                };
                let stays = match target {
                    Target::Own(..) => true,
                    Target::New(n) => {
                        let old = side.pairs[*n].old.and_then(|i| side.old.get(i));
                        old.is_some_and(|o| o.segment == *id)
                    }
                };
                if !stays {
                    *id = q.query_row([*id], |r| r.get(0))?;
                }
            }
        }
        Ok(out)
    }

    /// The units and segments of the new version. A segment that was there is moved to its new place. Gives the ids of
    /// the segments.
    fn put_new_segments(&mut self, u: &Update, kept: &mut [Option<i64>]) -> Result<Vec<SegmentId>> {
        // their keys are free for others
        self.db.execute(
            "UPDATE units SET key = char(1) || id WHERE document = ?",
            [u.document],
        )?;
        let mut units = Vec::with_capacity(kept.len());
        for (position, (unit, old)) in u.contents.units.iter().zip(kept.iter()).enumerate() {
            let Some(old) = *old else {
                units.push(put_unit(&self.db, u.document, position, unit)?);
                continue;
            };
            self.update_unit(old, position, unit)?;
            units.push(old);
        }
        let mut ids = Vec::with_capacity(u.new.len());
        for (new, pair) in u.new.iter().zip(&u.now.pairs) {
            let at = params![
                units[new.unit],
                place(new.range.start),
                place(new.range.end)
            ];
            let id = if let Some(old) = pair.old.and_then(|i| u.now.old.get(i)) {
                self.db
                    .prepare_cached(
                        "UPDATE segments SET unit = ?, first = ?, last = ? WHERE id = ?",
                    )?
                    .execute(params![
                        units[new.unit],
                        place(new.range.start),
                        place(new.range.end),
                        old.segment
                    ])?;
                old.segment
            } else {
                self.db
                    .prepare_cached(
                        "INSERT INTO segments (unit, first, last, shared) VALUES (?, ?, ?, 1)",
                    )?
                    .execute(at)?;
                self.db.last_insert_rowid()
            };
            ids.push(id);
        }
        Ok(ids)
    }

    /// Everything of a unit but its source, which is the same.
    fn update_unit(&self, id: i64, position: usize, unit: &Unit) -> Result<()> {
        self.db
            .prepare_cached(
                "UPDATE units SET position = ?, key = ?, name = ?, context = ?, form = ?, previous = ?, notes = ?, \
                 max_length = ?, cut = ?, look = ?, room = ? WHERE id = ?",
            )?
            .execute(params![
                place(position),
                unit.key,
                unit.id,
                unit.context,
                unit.form,
                unit.previous,
                (!unit.notes.is_empty())
                    .then(|| serde_json::to_string(&unit.notes).unwrap_or_default()),
                unit.max_length,
                !unit.parts.is_empty(),
                (!unit.face.is_plain()).then(|| unit.face.names()),
                (!unit.room.is_empty())
                    .then(|| serde_json::to_string(&unit.room).unwrap_or_default()),
                id
            ])?;
        Ok(())
    }

    /// The segments and units that the new version does not have. What belongs to them goes to their copies in the kept
    /// version; of those that somebody had joined or split, to the segment that has their text now.
    fn drop_the_rest(
        &mut self,
        u: &Update,
        kept: &[Option<i64>],
        ids: &[SegmentId],
        all_cuts: bool,
    ) -> Result<()> {
        let stay: HashSet<i64> = kept.iter().flatten().copied().collect();
        let old_units: HashSet<i64> = u.now.old.iter().map(|o| o.unit).collect();
        let used: HashSet<SegmentId> = ids.iter().copied().collect();
        {
            let mut q = self.db.prepare(
                "SELECT s.id, s.unit, s.shared FROM segments s JOIN units u ON u.id = s.unit WHERE u.document = ?",
            )?;
            let mut put = self.db.prepare("INSERT INTO gone VALUES (?)")?;
            let mut rows = q.query([u.document])?;
            while let Some(r) = rows.next()? {
                let (id, unit, shared): (SegmentId, i64, bool) = (r.get(0)?, r.get(1)?, r.get(2)?);
                if !used.contains(&id) && (!stay.contains(&unit) || all_cuts && !shared) {
                    put.execute([id])?;
                }
            }
        }
        // the new segment with the text of one that somebody had made
        let mut heirs: HashMap<(i64, SegmentId), SegmentId> = HashMap::new();
        {
            let mut q = self.db.prepare(
                "SELECT c.language, o.old, s.unit, s.first, s.last FROM own_cuts c JOIN segments s ON s.id = c.segment \
                 JOIN old_segments o ON o.new = c.segment JOIN gone g ON g.id = o.old ORDER BY s.first",
            )?;
            let mut places: HashMap<i64, Vec<(&Old, SegmentId)>> = HashMap::new();
            for (pair, id) in u.now.pairs.iter().zip(ids) {
                if let Some(old) = pair.old.and_then(|i| u.now.old.get(i)) {
                    places.entry(old.unit).or_default().push((old, *id));
                }
            }
            let mut back = self.db.prepare("SELECT old FROM old_units WHERE new = ?")?;
            let mut rows = q.query([])?;
            while let Some(r) = rows.next()? {
                let unit: i64 = back.query_row([r.get::<_, i64>(2)?], |r| r.get(0))?;
                let (first, last) = (from_place(r.get(3)?), from_place(r.get(4)?));
                let over =
                    |(o, _): &&(&Old, SegmentId)| o.range.start < last && first < o.range.end;
                let found = places.get(&unit).and_then(|p| p.iter().find(over));
                if let Some((_, id)) = found {
                    heirs.insert((r.get(0)?, r.get(1)?), *id);
                }
            }
        }
        for ((language, old), new) in &heirs {
            for table in ["comments", "lqa_errors", "highlights"] {
                self.db.execute(
                    &format!("UPDATE {table} SET segment = ? WHERE segment = ? AND language = ?"),
                    params![new, old, language],
                )?;
            }
            // its history is the new one's too
            self.db.execute(
                "INSERT OR IGNORE INTO segment_origins SELECT ?, new FROM old_segments WHERE old = ?",
                params![new, old],
            )?;
        }
        self.follow_in_views(&heirs)?;
        for table in [
            "comments",
            "lqa_errors",
            "highlights",
            "history",
            "qa_ignored",
        ] {
            self.db.execute(
                &format!(
                    "UPDATE {table} SET segment = (SELECT new FROM old_segments WHERE old = segment) \
                     WHERE segment IN (SELECT id FROM gone)"
                ),
                [],
            )?;
        }
        self.db
            .execute("DELETE FROM segments WHERE id IN (SELECT id FROM gone)", [])?;
        let mut q = self.db.prepare("DELETE FROM units WHERE id = ?")?;
        for unit in old_units.difference(&stay) {
            q.execute([unit])?;
        }
        Ok(())
    }

    /// Views lose the segments that are gone.
    fn follow_in_views(&self, heirs: &HashMap<(i64, SegmentId), SegmentId>) -> Result<()> {
        let mut gone = HashSet::new();
        {
            let mut q = self.db.prepare("SELECT id FROM gone")?;
            for id in q.query_map([], |r| r.get::<_, SegmentId>(0))? {
                gone.insert(id?);
            }
        }
        let damaged = |_| Error::new("project.damaged", &[&"views"]);
        let views: Vec<(i64, i64, String)> = {
            let mut q = self
                .db
                .prepare("SELECT id, language, segments FROM views")?;
            let rows = q.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
            rows.collect::<rusqlite::Result<_>>()?
        };
        for (id, language, json) in views {
            let all: Vec<SegmentId> = serde_json::from_str(&json).map_err(damaged)?;
            if !all.iter().any(|s| gone.contains(s)) {
                continue;
            }
            let mut seen = HashSet::new();
            let new = all.iter().filter_map(|s| {
                let now = if gone.contains(s) {
                    *heirs.get(&(language, *s))?
                } else {
                    *s
                };
                seen.insert(now).then_some(now)
            });
            let new: Vec<SegmentId> = new.collect();
            self.db.execute(
                "UPDATE views SET segments = ? WHERE id = ?",
                params![serde_json::to_string(&new).map_err(damaged)?, id],
            )?;
        }
        Ok(())
    }

    /// The translations that the new file brings, for the segments that have none.
    fn put_file_translations(&mut self, u: &Update, ids: &[SegmentId]) -> Result<()> {
        self.db.execute(
            "DELETE FROM file_translations WHERE unit IN (SELECT id FROM units WHERE document = ?)",
            [u.document],
        )?;
        let rules: Option<i64> = self.db.query_row(
            "SELECT rules FROM documents WHERE id = ?",
            [u.document],
            |r| r.get(0),
        )?;
        let mut units: HashMap<String, i64> = HashMap::new();
        {
            let mut q = self
                .db
                .prepare("SELECT key, id FROM units WHERE document = ?")?;
            for row in q.query_map([u.document], |r| Ok((r.get(0)?, r.get(1)?)))? {
                let (key, id) = row?;
                units.insert(key, id);
            }
        }
        let mut segments: Vec<Vec<SegmentId>> = vec![Vec::new(); u.contents.units.len()];
        for (new, id) in u.new.iter().zip(ids) {
            segments[new.unit].push(*id);
        }
        let several = self.targets.len() > 1;
        for (language, code, _) in &u.forms {
            if !self.takes(&u.contents, code) {
                continue;
            }
            let rules = rules.map(|r| self.rules(r, code)).transpose()?;
            for (unit, segments) in u.contents.units.iter().zip(&segments) {
                let Some(id) = units.get(&unit.key) else {
                    continue;
                };
                let place = Place {
                    unit: *id,
                    segments,
                    language: *language,
                };
                let unit = cut_like(unit, code, several);
                put_translations(&self.db, &unit, &place, rules.as_deref())?;
            }
        }
        Ok(())
    }

    /// The earlier versions of a document, the last one first.
    ///
    /// # Errors
    /// When the file cannot be read.
    pub fn versions(&self, document: DocumentId) -> Result<Vec<Version>> {
        let mut q = self.db.prepare_cached(
            "SELECT d.id, coalesce(d.removed_at, 0), coalesce(p.name, ''), coalesce(d.version, '') FROM documents d \
             LEFT JOIN people p ON p.id = d.removed_by WHERE d.version_of = ? ORDER BY d.id DESC",
        )?;
        let mut rows = q.query([document])?;
        let mut out = Vec::new();
        while let Some(r) = rows.next()? {
            let kept: Kept = serde_json::from_str(r.get_ref(3)?.as_str().unwrap_or_default())
                .unwrap_or_default();
            out.push(Version {
                id: r.get(0)?,
                until: r.get(1)?,
                by: r.get(2)?,
                choices: kept.choices,
                words: kept.words,
                segments: kept.segments,
                sums: kept.sums,
            });
        }
        Ok(out)
    }

    fn version(&self, document: DocumentId, version: DocumentId) -> Result<Version> {
        let mut all = self.versions(document)?.into_iter();
        all.find(|v| v.id == version)
            .ok_or_else(|| Error::new("update.no_version", &[]))
    }

    /// The file of an earlier version, as it came.
    ///
    /// # Errors
    /// When the document has no such version, or the file cannot be read.
    pub fn version_file(&self, document: DocumentId, version: DocumentId) -> Result<Vec<u8>> {
        self.version(document, version)?;
        self.bytes_of(version)
    }

    /// Deletes an earlier version for good. The document stays as it is.
    ///
    /// # Errors
    /// When the document has no such version, or the file cannot be written.
    pub fn delete_version(&mut self, document: DocumentId, version: DocumentId) -> Result<()> {
        self.at_home()?;
        self.version(document, version)?;
        self.db
            .execute("DELETE FROM documents WHERE id = ?", [version])?;
        // gives its room on the disk back; without it the file is only larger
        let _ = self.db.execute_batch("VACUUM");
        Ok(())
    }

    /// The translations that segments of a document had before their source changed.
    pub(super) fn earlier_of(
        &self,
        language: i64,
        only: &str,
        id: i64,
    ) -> Result<HashMap<SegmentId, Earlier>> {
        let mut q = self.db.prepare_cached(&format!(
            "SELECT e.segment, e.source, e.source_tags, e.text, e.tags, coalesce(p.name, ''), coalesce(e.at, 0), \
             e.confirmed, e.replaced_at FROM earlier e JOIN segments s ON s.id = e.segment \
             JOIN units u ON u.id = s.unit LEFT JOIN people p ON p.id = e.person \
             WHERE e.language = ?1 AND {only} AND {CURRENT}"
        ))?;
        let mut rows = q.query(params![language, id])?;
        let mut out = HashMap::new();
        while let Some(r) = rows.next()? {
            let text =
                |at: usize| text_from(r.get(at)?, r.get::<_, Option<String>>(at + 1)?.as_deref());
            out.insert(
                r.get(0)?,
                Earlier {
                    source: text(1)?,
                    target: text(3)?,
                    by: r.get(5)?,
                    at: r.get(6)?,
                    confirmed: from_place(r.get(7)?),
                    replaced_at: r.get(8)?,
                },
            );
        }
        Ok(out)
    }
}

/// All of a row but which one it is.
const TRANSLATION: &str = "text, tags, origin, draft, draft_tags, locked, by1, at1, by2, at2, by3, at3, changed_by, \
     changed_at, version, tracked";
const EARLIER: &str = "source, source_tags, text, tags, person, at, confirmed, replaced_at";

/// A segment that somebody made by joining or splitting.
struct Own {
    segment: SegmentId,
    range: std::ops::Range<usize>,
    target: Option<Text>,
}

enum Target {
    /// By its place among the new segments.
    New(usize),
    /// One that somebody made, and a new segment of the same paragraph.
    Own(SegmentId, usize),
}

/// Puts translations in the segments of a language.
struct Carry<'a> {
    db: &'a Connection,
    language: i64,
    person: i64,
    choices: &'a Choices,
    now: i64,
}

/// What a segment has.
struct Has {
    target: Option<Text>,
    confirmed: [bool; 3],
    by: Option<i64>,
    at: Option<i64>,
}

impl Carry<'_> {
    fn one(&self, segment: SegmentId, source: &Text, from: &Source, header: bool) -> Result<()> {
        match &from.from {
            From::Segment(old) if *old == segment => {
                let sure = matches!(from.kind, Kind::Whole | Kind::Same);
                if sure && !self.choices.revision {
                    return Ok(());
                }
            }
            From::Segment(old) => self.copy(*old, segment)?,
            From::Joined(text) => self.put(segment, text.as_ref())?,
        }
        let Some(has) = self.has(segment)? else {
            return Ok(());
        };
        // the header of a PO is translated once, and only its dates change
        let kind = match from.kind {
            Kind::Changed(_) if header => Kind::Elsewhere,
            kind => kind,
        };
        if let Kind::Changed(_) = kind {
            return self.changed(segment, source, from, &has);
        }
        let Some(target) = &has.target else {
            return Ok(());
        };
        let c = self.choices;
        let takes = !c.revision
            || match c.takes {
                Takes::Reviewer2 => has.confirmed[2],
                Takes::Confirmed => has.confirmed.contains(&true),
                Takes::All => true,
            };
        if !takes {
            self.earlier(segment, &from.source, target, &has)?;
            return self.clear(segment, None);
        }
        let given = if c.revision { c.level.min(3) } else { 0 };
        if given > 0 {
            let steps = (1..=3).map(|step| {
                if step <= given {
                    format!("by{step} = coalesce(by{step}, ?1), at{step} = coalesce(at{step}, ?2)")
                } else {
                    format!("by{step} = NULL, at{step} = NULL")
                }
            });
            let steps = steps.collect::<Vec<_>>().join(", ");
            self.db
                .prepare_cached(&format!(
                    "UPDATE translations SET {steps}, text = coalesce(draft, text), \
                     tags = CASE WHEN draft IS NULL THEN tags ELSE draft_tags END, draft = NULL, \
                     draft_tags = NULL WHERE segment = ?3 AND language = ?4"
                ))?
                .execute(params![self.person, self.now, segment, self.language])?;
        } else if kind == Kind::Elsewhere && has.confirmed.contains(&true) {
            // somebody has to look at it in its new place
            self.db
                .prepare_cached(
                    "UPDATE translations SET by1 = NULL, at1 = NULL, by2 = NULL, at2 = NULL, by3 = NULL, at3 = NULL, \
                     version = version + 1 WHERE segment = ? AND language = ?",
                )?
                .execute(params![segment, self.language])?;
            self.record(segment, "moved", Some(target))?;
        }
        if c.revision && c.lock {
            self.db
                .prepare_cached(
                    "UPDATE translations SET locked = 1 WHERE segment = ? AND language = ?",
                )?
                .execute(params![segment, self.language])?;
        }
        Ok(())
    }

    fn has(&self, segment: SegmentId) -> Result<Option<Has>> {
        let mut q = self.db.prepare_cached(
            "SELECT text, tags, draft, draft_tags, by1 IS NOT NULL, by2 IS NOT NULL, by3 IS NOT NULL, changed_by, \
             changed_at FROM translations WHERE segment = ? AND language = ?",
        )?;
        let mut rows = q.query(params![segment, self.language])?;
        let Some(r) = rows.next()? else {
            return Ok(None);
        };
        let text = |at: usize| -> Result<Option<Text>> {
            let Some(chars) = r.get::<_, Option<String>>(at)? else {
                return Ok(None);
            };
            text_from(chars, r.get::<_, Option<String>>(at + 1)?.as_deref()).map(Some)
        };
        Ok(Some(Has {
            target: match text(2)? {
                Some(draft) => Some(draft),
                None => text(0)?,
            },
            confirmed: [r.get(4)?, r.get(5)?, r.get(6)?],
            by: r.get(7)?,
            at: r.get(8)?,
        }))
    }

    /// The row of another segment, instead of what this one has.
    fn copy(&self, from: SegmentId, to: SegmentId) -> Result<()> {
        for (table, columns) in [("translations", TRANSLATION), ("earlier", EARLIER)] {
            self.db
                .prepare_cached(&format!(
                    "DELETE FROM {table} WHERE segment = ? AND language = ?"
                ))?
                .execute(params![to, self.language])?;
            self.db
                .prepare_cached(&format!(
                    "INSERT INTO {table} (segment, language, {columns}) SELECT ?, language, {columns} FROM {table} \
                     WHERE segment = ? AND language = ?"
                ))?
                .execute(params![to, from, self.language])?;
        }
        Ok(())
    }

    /// A text that nobody confirmed, instead of what the segment has.
    fn put(&self, segment: SegmentId, text: Option<&Text>) -> Result<()> {
        self.db
            .prepare_cached("DELETE FROM translations WHERE segment = ? AND language = ?")?
            .execute(params![segment, self.language])?;
        let Some(text) = text.filter(|t| !t.is_empty()) else {
            return Ok(());
        };
        self.db
            .prepare_cached(
                "INSERT INTO translations (segment, language, text, tags, origin, changed_by, changed_at) \
                 VALUES (?, ?, ?, ?, ?, ?, ?)",
            )?
            .execute(params![
                segment,
                self.language,
                text.chars(),
                tags_of(text),
                Origin::Typed.name(),
                self.person,
                self.now
            ])?;
        Ok(())
    }

    /// Another source: the segment begins again, and the old translation can still be seen.
    fn changed(&self, segment: SegmentId, source: &Text, from: &Source, has: &Has) -> Result<()> {
        let Some(target) = &has.target else {
            // one from before, that is still not translated, keeps the translation that it had then
            return Ok(());
        };
        self.earlier(segment, &from.source, target, has)?;
        self.record(segment, "source", Some(&from.source))?;
        let start = self
            .choices
            .keep_old
            .then(|| with_tags_of(target, &from.source, source));
        self.clear(segment, start.as_ref())
    }

    fn earlier(&self, segment: SegmentId, source: &Text, target: &Text, has: &Has) -> Result<()> {
        self.db
            .prepare_cached(&format!(
                "INSERT OR REPLACE INTO earlier (segment, language, {EARLIER}) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?)"
            ))?
            .execute(params![
                segment,
                self.language,
                source.chars(),
                tags_of(source),
                target.chars(),
                tags_of(target),
                has.by,
                has.at,
                place(has.confirmed.iter().filter(|c| **c).count()),
                self.now
            ])?;
        Ok(())
    }

    /// Nothing confirmed, no draft, no tracked changes; and this text or none. A lock stays.
    fn clear(&self, segment: SegmentId, text: Option<&Text>) -> Result<()> {
        self.db
            .prepare_cached(
                "UPDATE translations SET text = ?, tags = ?, origin = ?, draft = NULL, draft_tags = NULL, by1 = NULL, \
                 at1 = NULL, by2 = NULL, at2 = NULL, by3 = NULL, at3 = NULL, changed_by = ?, changed_at = ?, \
                 version = version + 1, tracked = NULL WHERE segment = ? AND language = ?",
            )?
            .execute(params![
                text.map(Text::chars),
                text.and_then(tags_of),
                text.map(|_| Origin::Memory.name()),
                self.person,
                self.now,
                segment,
                self.language
            ])?;
        Ok(())
    }

    fn record(&self, segment: SegmentId, what: &str, text: Option<&Text>) -> Result<()> {
        Entry {
            segment,
            language: self.language,
            person: self.person,
            what,
            role: None,
            text,
        }
        .write(self.db)
    }
}
