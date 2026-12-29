// SPDX-License-Identifier: GPL-3.0-or-later
//! A copy of what one person has to do in a project of a server, and how the two keep in step.
//!
//! The copy is a project file like any other, with the same ids, so that everything works on it as it always does, also
//! without the server. It has only what the person may read: it is made by putting that in, not by taking the rest out.
//! What is done in it goes to the server segment by segment, as it is in the end, with the version that the segment had
//! there. If somebody else has changed it meanwhile, both versions are kept (see `waiting.rs`): nothing that a person
//! has written is ever lost to a newer copy.

use std::{
    collections::{HashMap, HashSet},
    path::Path,
};

use rusqlite::params;
use serde::{Deserialize, Serialize};

use super::{
    Aside, Asides, Origin, Project, Segment, SegmentId, Severity, aside::LINKED, lqa::Found,
    screenshots::BY_HAND, tags_of, text_from, waiting::Waiting,
};
use crate::{
    Error, Language, Result, TagKind, Text,
    formats::Options,
    tracked::Tracked,
    wire::Noted,
    workflow::{Order, Role, Step},
};

pub(super) const KEY: &str = "away";
pub(super) const SHAPE: &str = "away_shape";
/// The same without how the texts are cut.
pub(super) const GROUND: &str = "away_ground";
/// Texts for segments that somebody else has joined or split meanwhile: see `recut.rs`.
pub(super) const LEFT: &str = "away_left";
/// Which of two versions somebody has decided on, and the server does not know it yet.
pub(super) const SETTLED: &str = "away_settled";
/// Those of them that went into their segments.
pub(super) const TAKEN: &str = "away_taken";

/// What may be changed in a copy without the server.
const OWN: [&str; 10] = [
    KEY,
    SHAPE,
    GROUND,
    LEFT,
    SETTLED,
    TAKEN,
    "waiting",
    "queries_seen",
    "queries_waiting",
    "words_since",
];

/// Where a copy belongs.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Away {
    /// The address of the server.
    pub server: String,
    /// The number of the project there.
    pub project: i64,
    /// The account, and the name that others see.
    pub user: String,
    pub name: String,
}

/// A text as it is sent.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Written(pub(super) String, pub(super) Option<String>);

impl Written {
    #[must_use]
    pub fn of(text: &Text) -> Self {
        Self(text.chars().to_owned(), tags_of(text))
    }

    /// # Errors
    /// When its tags do not fit it.
    pub fn text(&self) -> Result<Text> {
        text_from(self.0.clone(), self.1.as_deref())
    }
}

pub(super) fn of(text: Option<&Text>) -> Option<Written> {
    text.map(Written::of)
}

pub(super) fn read(text: Option<&Written>) -> Result<Option<Text>> {
    text.map(Written::text).transpose()
}

/// Something that somebody said about a segment.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Said {
    pub id: i64,
    pub at: i64,
    pub by: String,
    pub text: String,
}

/// Something that happened to a segment.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Happened {
    pub at: i64,
    pub by: Option<String>,
    pub what: String,
    pub step: Option<i64>,
    pub text: Option<Written>,
}

/// An LQA error of a segment.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Recorded {
    pub id: i64,
    pub at: i64,
    pub by: String,
    pub category: String,
    pub severity: String,
    pub note: String,
    pub before: Option<Written>,
    pub proposal: Option<Written>,
    pub state: String,
    pub answer: String,
    pub answered_by: Option<String>,
    pub answered_at: Option<i64>,
}

/// A segment as it is on the server, with everything that is beside it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct State {
    pub segment: SegmentId,
    pub version: i64,
    pub text: Option<Written>,
    pub draft: Option<Written>,
    pub origin: Option<String>,
    pub locked: bool,
    pub confirmed: [Option<(String, i64)>; 3],
    pub changed_at: i64,
    pub tracked: Option<String>,
    pub comments: Vec<Said>,
    pub history: Vec<Happened>,
    pub waiting: Vec<Waiting>,
    pub errors: Vec<Recorded>,
    pub asides: Asides,
}

/// What somebody has done to a segment since it was in step with the server.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Sent {
    pub segment: SegmentId,
    /// The version that the server had then.
    pub version: i64,
    /// `None`: its text and its state are as they were.
    pub work: Option<Worked>,
    /// New comments, and when they were written.
    pub comments: Vec<(i64, String)>,
    /// Of versions that waited beside it: whose, and from when. They do not wait any more.
    pub settled: Vec<(String, i64)>,
    /// Those of them that somebody has put into the segment.
    pub taken: Vec<(String, i64)>,
    /// What they have said about it.
    pub asides: Vec<Aside>,
}

/// A segment as somebody has left it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Worked {
    pub text: Option<Written>,
    pub draft: Option<Written>,
    pub origin: String,
    /// The steps that the person has confirmed.
    pub steps: Vec<Step>,
    pub tracked: Option<String>,
}

/// A segment of which a server and a copy ask each other whether it is the same: its version, and a number for what is
/// beside it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Mark(pub i64, pub i64);

/// Does something with the file of a copy beside the project.
fn attached<T>(project: &Project, to: &Path, work: impl FnOnce() -> Result<T>) -> Result<T> {
    let place = to
        .to_str()
        .ok_or_else(|| Error::new("file.not_written", &[&to.display(), &"name"]))?;
    project.db.execute("ATTACH ? AS other", [place])?;
    let done = work();
    let gone = project.db.execute_batch("DETACH other");
    let done = done?;
    gone?;
    Ok(done)
}

/// A number that stands for all of these (FNV-1a): the same on every computer and with every version of the program.
pub(super) struct Sum(u64);

impl Sum {
    pub fn new() -> Self {
        Self(0xcbf2_9ce4_8422_2325)
    }

    fn bytes(&mut self, bytes: &[u8]) {
        for b in bytes {
            self.0 = (self.0 ^ u64::from(*b)).wrapping_mul(0x0100_0000_01b3);
        }
    }

    pub fn number(&mut self, n: i64) {
        self.bytes(&n.to_le_bytes());
    }

    /// Nothing is another thing than an empty text.
    pub fn text(&mut self, text: Option<&str>) {
        self.number(text.map_or(-1, |t| i64::try_from(t.len()).unwrap_or_default()));
        self.bytes(text.unwrap_or_default().as_bytes());
    }

    /// Every program can keep it, also one that knows no whole numbers above 2^53.
    pub fn done(&self) -> i64 {
        i64::try_from(self.0 >> 12).unwrap_or_default()
    }
}

impl Project {
    pub(super) fn read_away(&self) -> Result<Option<Away>> {
        let kept = self.value(KEY)?;
        Ok(kept.and_then(|v| serde_json::from_str(&v).ok()))
    }

    /// Where the project belongs, if it is a copy of what somebody has to do on a server.
    #[must_use]
    pub fn away(&self) -> Option<&Away> {
        self.away.as_ref()
    }

    /// What needs the whole project is not done in a copy.
    pub(crate) fn at_home(&self) -> Result<()> {
        if self.away.is_some() {
            return Err(Error::new("project.of_server", &[]));
        }
        Ok(())
    }

    /// Whether this setting may be changed here.
    pub(super) fn may_set(&self, key: &str) -> Result<()> {
        if OWN.contains(&key) || self.may_manage(key) {
            return Ok(());
        }
        self.at_home()
    }

    // ------------------------------------------------------------------ on the server

    /// Two numbers. The first is another one when the project has other documents than before, whatever their
    /// translations are; the second also when segments were joined or split. The settings have a number of their own:
    /// see `settings.rs`.
    ///
    /// # Errors
    /// When the file cannot be read.
    pub fn structure(&self) -> Result<(i64, i64)> {
        let mut sum = Sum::new();
        let units = "SELECT coalesce(max(id), 0) FROM units";
        sum.number(self.db.query_row(units, [], |r| r.get(0))?);
        let documents = "SELECT id, name, options, removed IS NULL AND version_of IS NULL FROM documents ORDER BY id";
        let mut q = self.db.prepare_cached(documents)?;
        let mut rows = q.query([])?;
        while let Some(r) = rows.next()? {
            sum.number(r.get(0)?);
            sum.text(Some(&r.get::<_, String>(1)?));
            sum.text(Some(&r.get::<_, String>(2)?));
            sum.number(r.get(3)?);
        }
        let forms =
            "SELECT document, language, forms FROM document_languages ORDER BY document, language";
        let mut q = self.db.prepare_cached(forms)?;
        let mut rows = q.query([])?;
        while let Some(r) = rows.next()? {
            sum.number(r.get(0)?);
            sum.number(r.get(1)?);
            sum.number(r.get::<_, Option<i64>>(2)?.unwrap_or(-1));
        }
        sum.text(self.value("slices")?.as_deref());
        let ground = sum.done();
        let numbers = "SELECT (SELECT coalesce(max(id), 0) FROM segments), (SELECT count(*) FROM own_cuts), \
                       (SELECT coalesce(sum(segment % 1000003), 0) FROM own_cuts)";
        self.db.query_row(numbers, [], |r| {
            for i in 0..3 {
                sum.number(r.get(i)?);
            }
            Ok(())
        })?;
        Ok((ground, sum.done()))
    }

    /// The first number with the segments that somebody may read: with it, a copy knows whether it still has all that it
    /// should have.
    #[must_use]
    pub fn shape_of(ground: i64, seen: &[SegmentId]) -> i64 {
        let mut sum = Sum::new();
        sum.number(ground);
        for id in seen {
            sum.number(*id);
        }
        sum.done()
    }

    /// Goes up with each change that is written to the project since it was opened.
    #[must_use]
    pub fn changes_so_far(&self) -> u64 {
        self.db.total_changes()
    }

    /// Makes a copy for somebody who may read these segments in this language, and nothing else. A manager gets the settings
    /// that are for managers too.
    ///
    /// # Errors
    /// When there is a file already, or it cannot be written.
    pub fn copy_for(
        &self,
        to: &Path,
        language: &Language,
        seen: &[SegmentId],
        ground: i64,
        manager: bool,
    ) -> Result<()> {
        let shape = Self::shape_of(ground, seen);
        let own = self.target(language)?;
        let targets = std::slice::from_ref(language);
        drop(Self::create(
            to,
            &self.name,
            &self.source,
            targets,
            &self.person,
        )?);
        let ids = serde_json::to_string(seen).unwrap_or_default();
        let among: HashSet<SegmentId> = seen.iter().copied().collect();
        let mut waiting = self.all_waiting()?;
        waiting.retain(|w| among.contains(&w.segment) && w.language == language.code());
        let mut linked = self.linked_queries()?;
        linked.retain(|_, id| among.contains(id));
        let mut shown = self.screenshots_by_hand()?;
        shown.retain(|id, _| among.contains(id));
        let mut values = self.settings(language, manager)?;
        values.extend([
            (
                "waiting".to_owned(),
                serde_json::to_string(&waiting).unwrap_or_default(),
            ),
            (
                LINKED.to_owned(),
                serde_json::to_string(&linked).unwrap_or_default(),
            ),
            (
                BY_HAND.to_owned(),
                serde_json::to_string(&shown).unwrap_or_default(),
            ),
            (SHAPE.to_owned(), shape.to_string()),
            (GROUND.to_owned(), ground.to_string()),
        ]);
        attached(self, to, || {
            let new: i64 =
                self.db
                    .query_row("SELECT id FROM other.languages WHERE source = 0", [], |r| {
                        r.get(0)
                    })?;
            self.db.execute_batch(
                "BEGIN; CREATE TEMP TABLE seen (id INTEGER PRIMARY KEY, unit INTEGER NOT NULL);",
            )?;
            let done = self.fill_copy(&ids, own, new);
            let settings = done.and_then(|()| {
                for (key, value) in &values {
                    self.db.execute(
                        "INSERT OR REPLACE INTO other.project VALUES (?, ?)",
                        [key, value],
                    )?;
                }
                Ok(())
            });
            if let Err(e) = settings {
                self.db.execute_batch("ROLLBACK")?;
                return Err(e);
            }
            Ok(self.db.execute_batch("DROP TABLE temp.seen; COMMIT")?)
        })
    }

    fn fill_copy(&self, ids: &str, own: i64, new: i64) -> Result<()> {
        let db = &self.db;
        db.execute(
            "INSERT INTO temp.seen SELECT s.id, s.unit FROM main.segments s \
             WHERE s.id IN (SELECT value FROM json_each(?))",
            [ids],
        )?;
        db.execute(
            "INSERT OR IGNORE INTO other.people SELECT id, name FROM main.people WHERE id IN (\
             SELECT by1 FROM main.translations t JOIN temp.seen v ON v.id = t.segment WHERE t.language = ?1 UNION \
             SELECT by2 FROM main.translations t JOIN temp.seen v ON v.id = t.segment WHERE t.language = ?1 UNION \
             SELECT by3 FROM main.translations t JOIN temp.seen v ON v.id = t.segment WHERE t.language = ?1 UNION \
             SELECT changed_by FROM main.translations t JOIN temp.seen v ON v.id = t.segment WHERE t.language = ?1 UNION \
             SELECT person FROM main.earlier t JOIN temp.seen v ON v.id = t.segment WHERE t.language = ?1 UNION \
             SELECT person FROM main.history t JOIN temp.seen v ON v.id = t.segment WHERE t.language = ?1 UNION \
             SELECT person FROM main.comments t JOIN temp.seen v ON v.id = t.segment WHERE t.language = ?1 UNION \
             SELECT person FROM main.lqa_errors t JOIN temp.seen v ON v.id = t.segment WHERE t.language = ?1 UNION \
             SELECT answered_by FROM main.lqa_errors t JOIN temp.seen v ON v.id = t.segment WHERE t.language = ?1 UNION \
             SELECT person FROM main.qa_ignored t JOIN temp.seen v ON v.id = t.segment WHERE t.language = ?1)",
            [own],
        )?;
        // without the files: they have the other languages, and the parts of others
        let documents: Vec<(i64, String)> = {
            let mut q = db.prepare(
                "SELECT id, options FROM main.documents WHERE id IN (SELECT u.document FROM main.units u \
                 JOIN temp.seen v ON v.unit = u.id)",
            )?;
            let rows = q.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?;
            rows.collect::<rusqlite::Result<_>>()?
        };
        for (id, options) in documents {
            let mut options: Options = serde_json::from_str(&options)
                .map_err(|_| Error::new("project.damaged", &[&"options"]))?;
            // where the columns of the other languages are
            options.table = None;
            let options = serde_json::to_string(&options).unwrap_or_default();
            db.execute(
                "INSERT INTO other.documents (id, name, format, options, added_at, bytes) \
                 SELECT id, name, format, ?2, added_at, x'' FROM main.documents WHERE id = ?1",
                params![id, options],
            )?;
        }
        db.execute(
            "INSERT INTO other.document_languages SELECT document, ?2, forms FROM main.document_languages \
             WHERE language = ?1 AND document IN (SELECT id FROM other.documents)",
            [own, new],
        )?;
        db.execute_batch(
            "INSERT INTO other.units (id, document, position, key, name, context, form, source, tags, previous, notes, \
             max_length, cut, look, room) SELECT id, document, position, key, name, context, form, source, tags, previous, \
             notes, max_length, cut, look, room FROM main.units WHERE id IN (SELECT unit FROM temp.seen) ORDER BY id; \
             INSERT INTO other.segments (id, unit, first, last, shared) SELECT s.id, s.unit, s.first, s.last, 1 \
             FROM main.segments s JOIN temp.seen v ON v.id = s.id ORDER BY s.id;",
        )?;
        db.execute(
            "INSERT INTO other.file_translations (unit, language, text, tags, fuzzy, placed) \
             SELECT unit, ?2, text, tags, fuzzy, placed FROM main.file_translations \
             WHERE language = ?1 AND unit IN (SELECT unit FROM temp.seen)",
            [own, new],
        )?;
        // these belong to a segment in a language
        for (table, columns) in [
            (
                "translations",
                "text, tags, origin, draft, draft_tags, locked, by1, at1, by2, at2, by3, at3, changed_by, changed_at, \
                 version, tracked",
            ),
            (
                "earlier",
                "source, source_tags, text, tags, person, at, confirmed, replaced_at",
            ),
            ("history", "id, at, person, what, step, text, tags"),
            ("comments", "id, at, person, text"),
            (
                "lqa_errors",
                "id, at, person, category, severity, note, before, before_tags, proposal, proposal_tags, state, answer, \
                 answered_by, answered_at",
            ),
            ("qa_ignored", "what, detail, target, person, at"),
        ] {
            db.execute(
                &format!(
                    "INSERT INTO other.{table} (segment, language, {columns}) SELECT segment, ?2, {columns} \
                     FROM main.{table} WHERE language = ?1 AND segment IN (SELECT id FROM temp.seen)"
                ),
                [own, new],
            )?;
        }
        Ok(())
    }

    /// The segments of a language that somebody has ever touched, each with its mark; the others have none.
    ///
    /// # Errors
    /// When the language is not of the project, or the file cannot be read.
    pub fn marks_of(&self, language: &Language) -> Result<HashMap<SegmentId, Mark>> {
        self.marks(language, None)
    }

    /// The same for some segments.
    ///
    /// # Errors
    /// As [`Self::marks_of`].
    pub fn marks_among(
        &self,
        language: &Language,
        these: &[SegmentId],
    ) -> Result<HashMap<SegmentId, Mark>> {
        self.marks(language, Some(these))
    }

    fn marks(
        &self,
        language: &Language,
        these: Option<&[SegmentId]>,
    ) -> Result<HashMap<SegmentId, Mark>> {
        let target = self.target(language)?;
        let ids = these.map(|t| serde_json::to_string(t).unwrap_or_default());
        let among = if ids.is_some() {
            "segment IN (SELECT value FROM json_each(?2))"
        } else {
            "?2 IS NULL"
        };
        let of = params![target, ids];
        let mut out: HashMap<SegmentId, Mark> = HashMap::new();
        let mut q = self.db.prepare_cached(&format!(
            "SELECT segment, version FROM translations WHERE language = ?1 AND {among}"
        ))?;
        let mut rows = q.query(of)?;
        while let Some(r) = rows.next()? {
            out.insert(r.get(0)?, Mark(r.get(1)?, 0));
        }
        let mut beside: HashMap<SegmentId, Sum> = HashMap::new();
        // those of a copy that the server does not have yet are below 0
        let mut q = self.db.prepare_cached(&format!(
            "SELECT segment, max(id) FROM comments WHERE language = ?1 AND id > 0 AND {among} GROUP BY segment"
        ))?;
        let mut rows = q.query(of)?;
        while let Some(r) = rows.next()? {
            let sum = beside.entry(r.get(0)?).or_insert_with(Sum::new);
            sum.number(r.get(1)?);
        }
        let mut q = self.db.prepare_cached(&format!(
            "SELECT segment, id, state, coalesce(answered_at, 0), category, severity, note, proposal, answer \
             FROM lqa_errors WHERE language = ?1 AND {among} ORDER BY id"
        ))?;
        let mut rows = q.query(of)?;
        while let Some(r) = rows.next()? {
            let sum = beside.entry(r.get(0)?).or_insert_with(Sum::new);
            sum.number(r.get(1)?);
            sum.number(r.get(3)?);
            for column in [2, 4, 5, 6, 7, 8] {
                sum.text(r.get::<_, Option<String>>(column)?.as_deref());
            }
        }
        for w in self.all_waiting()? {
            if w.language == language.code() {
                let sum = beside.entry(w.segment).or_insert_with(Sum::new);
                sum.text(Some(&w.by));
                sum.number(w.at);
            }
        }
        self.sum_asides(target, ids.as_deref(), &mut beside)?;
        // what is kept for all segments together is there for the others too
        let asked: Option<HashSet<SegmentId>> = these.map(|t| t.iter().copied().collect());
        beside.retain(|id, _| asked.as_ref().is_none_or(|a| a.contains(id)));
        for (id, sum) in beside {
            out.entry(id).or_default().1 = sum.done();
        }
        Ok(out)
    }

    /// Some segments as they are, with what is beside them. Those that the language does not have are left out.
    ///
    /// # Errors
    /// When the language is not of the project, or the file cannot be read.
    pub fn states(&self, language: &Language, ids: &[SegmentId]) -> Result<Vec<State>> {
        let target = self.target(language)?;
        let waiting = self.all_waiting()?;
        let mut out = Vec::with_capacity(ids.len());
        for &id in ids {
            let s = match self.segment(id, language) {
                Ok(s) => s,
                Err(e) if e.key == "segment.missing" => continue,
                Err(e) => return Err(e),
            };
            let mut comments = self.db.prepare_cached(
                "SELECT c.id, c.at, coalesce(p.name, ''), c.text FROM comments c LEFT JOIN people p ON p.id = c.person \
                 WHERE c.segment = ? AND c.language = ? ORDER BY c.id",
            )?;
            let comments = comments.query_map(params![id, target], |r| {
                Ok(Said {
                    id: r.get(0)?,
                    at: r.get(1)?,
                    by: r.get(2)?,
                    text: r.get(3)?,
                })
            })?;
            let mut history = self.db.prepare_cached(
                "SELECT h.at, p.name, h.what, h.step, h.text, h.tags FROM history h LEFT JOIN people p ON p.id = h.person \
                 WHERE h.segment = ? AND h.language = ? ORDER BY h.id",
            )?;
            let history = history.query_map(params![id, target], |r| {
                let text: Option<String> = r.get(4)?;
                let tags = r.get(5)?;
                Ok(Happened {
                    at: r.get(0)?,
                    by: r.get(1)?,
                    what: r.get(2)?,
                    step: r.get(3)?,
                    text: text.map(|t| Written(t, tags)),
                })
            })?;
            let mine = |w: &&Waiting| w.segment == id && w.language == language.code();
            out.push(State {
                segment: id,
                version: s.version,
                text: of(s.translation.as_ref()),
                draft: of(s.draft.as_ref()),
                origin: s.origin.map(|o| o.name().to_owned()),
                locked: s.locked,
                confirmed: s
                    .confirmed
                    .map(|c| c.map(|c: super::Confirmed| (c.by, c.at))),
                changed_at: s.changed_at,
                tracked: s.tracked.as_ref().map(Tracked::to_json),
                comments: comments.collect::<rusqlite::Result<_>>()?,
                history: history.collect::<rusqlite::Result<_>>()?,
                waiting: waiting.iter().filter(mine).cloned().collect(),
                errors: self.recorded(id, target)?,
                asides: self.asides_of(id, target)?,
            });
        }
        Ok(out)
    }

    fn recorded(&self, id: SegmentId, target: i64) -> Result<Vec<Recorded>> {
        let mut q = self.db.prepare_cached(
            "SELECT e.id, e.at, coalesce(p.name, ''), e.category, e.severity, e.note, e.before, e.before_tags, e.proposal, \
             e.proposal_tags, e.state, e.answer, a.name, e.answered_at FROM lqa_errors e \
             LEFT JOIN people p ON p.id = e.person LEFT JOIN people a ON a.id = e.answered_by \
             WHERE e.segment = ? AND e.language = ? ORDER BY e.id",
        )?;
        let rows = q.query_map([id, target], |r| {
            let text = |at: usize| -> rusqlite::Result<Option<Written>> {
                let chars: Option<String> = r.get(at)?;
                let tags = r.get(at + 1)?;
                Ok(chars.map(|c| Written(c, tags)))
            };
            Ok(Recorded {
                id: r.get(0)?,
                at: r.get(1)?,
                by: r.get(2)?,
                category: r.get(3)?,
                severity: r.get(4)?,
                note: r.get(5)?,
                before: text(6)?,
                proposal: text(8)?,
                state: r.get(10)?,
                answer: r.get(11)?,
                answered_by: r.get(12)?,
                answered_at: r.get(13)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// The texts that somebody has sent, if they can be a translation of this segment: a tag has to be in the source, or
    /// in the translation that is there. Otherwise a copy could put anything into the file that the client gets.
    pub(super) fn sent_texts(&self, now: &Segment, work: &Worked) -> Result<[Option<Text>; 2]> {
        let mut texts = [read(work.text.as_ref())?, read(work.draft.as_ref())?];
        let long = |t: &Text| t.chars().chars().count() > 100_000;
        if texts.iter().flatten().any(long) {
            return Err(Error::new("server.too_long", &[]));
        }
        let document = self
            .documents_of(&[now.id])?
            .into_iter()
            .next()
            .unwrap_or_default();
        let format = self.documents()?.into_iter().find(|d| d.id == document);
        let options = self.options(document)?;
        let faces = format.is_some_and(|d| d.format.has_faces(&options));
        // the rules can be others than when it was written
        let marked = |t: &Text| t.tags().iter().any(|t| t.kind == TagKind::Marked);
        if !options.marks.is_empty() || texts.iter().flatten().any(marked) {
            let rules = options.rules()?;
            for text in texts.iter_mut().flatten() {
                *text = text.marked(&rules, &[]).0.marks_like(&now.source);
            }
        }
        let there = [now.translation.as_ref(), now.draft.as_ref()];
        let known = |tag: &crate::Tag| {
            let all = there.into_iter().flatten().chain([&now.source]);
            let mut all = all.flat_map(|t| t.tags());
            all.any(|t| t.kind == tag.kind && t.code == tag.code)
                || faces && tag.turn().is_some_and(|t| t.whole)
        };
        let tracked = work.tracked.as_deref().and_then(Tracked::from_json);
        let pieces = tracked.iter().flat_map(|t| t.pieces().iter());
        let all = texts.iter().flatten().chain(pieces.map(|p| &p.text));
        if all.flat_map(|t| t.tags()).all(known) {
            Ok(texts)
        } else {
            Err(Error::new("server.odd_tags", &[]))
        }
    }

    /// An LQA error that somebody has filled in elsewhere, if it can be one of this segment.
    ///
    /// # Errors
    /// When a tag of the proposal is not in the segment, or there is no such severity.
    pub fn noted(&self, id: SegmentId, language: &Language, noted: &Noted) -> Result<Found> {
        let now = self.segment(id, language)?;
        let work = Worked {
            text: noted.proposal.clone(),
            ..Worked::default()
        };
        let [proposal, _] = self.sent_texts(&now, &work)?;
        Ok(Found {
            category: noted.category.chars().take(200).collect(),
            severity: Severity::from_name(&noted.severity)?,
            note: noted.note.chars().take(10_000).collect(),
            proposal,
        })
    }

    /// Does to a segment what somebody has done to it in a copy, as this role. A step that is among those they have
    /// confirmed is confirmed.
    ///
    /// # Errors
    /// When the role may not do it now, the segment is locked, or what was sent does not fit it.
    pub fn do_work(
        &mut self,
        id: SegmentId,
        language: &Language,
        role: Role,
        order: Order,
        work: &Worked,
    ) -> Result<()> {
        let before = self.segment(id, language)?;
        let [text, draft] = self.sent_texts(&before, work)?;
        let origin = Origin::from_name(&work.origin).unwrap_or(Origin::Typed);
        self.together(|p| {
            let confirms = role.step().filter(|s| work.steps.contains(s));
            if let Some(step) = confirms {
                let has = before.confirmations().has(step);
                if !has || before.translation != text {
                    p.confirm(id, language, role, order, text.as_ref())?;
                }
            } else {
                if role
                    .step()
                    .is_some_and(|s| before.confirmations().has(s) && before.translation == text)
                {
                    p.take_back(id, language, role)?;
                }
                if before.translation != text {
                    p.register(id, language, role, text.as_ref(), origin)?;
                }
            }
            let now = p.segment(id, language)?;
            if now.draft != draft {
                // without a draft, what is registered is shown again
                let shown = draft
                    .clone()
                    .or(now.translation.clone())
                    .unwrap_or_default();
                p.keep_draft(id, language, role, &shown)?;
            }
            p.take_tracked(id, language, &before, work.tracked.as_deref())
        })
    }

    /// Whose changes are where in the text, as the copy says it, if it names nobody else than were there or the person.
    fn take_tracked(
        &self,
        id: SegmentId,
        language: &Language,
        before: &Segment,
        sent: Option<&str>,
    ) -> Result<()> {
        let now = self.segment(id, language)?;
        let sent = sent.and_then(Tracked::from_json);
        if now.tracked == sent {
            return Ok(());
        }
        let shown = now.target().cloned().unwrap_or_default();
        let fits = sent.as_ref().is_none_or(|t| {
            let marks = |t: &Tracked| -> Vec<crate::tracked::Mark> {
                let all = t.pieces().iter();
                all.flat_map(|p| p.added.iter().chain(&p.taken))
                    .cloned()
                    .collect()
            };
            let known = before.tracked.as_ref().map(marks).unwrap_or_default();
            let mut all = marks(t).into_iter();
            t.text() == shown && all.all(|m| m.by == self.person || known.contains(&m))
        });
        if fits {
            self.db.execute(
                "UPDATE translations SET tracked = ? WHERE segment = ? AND language = ?",
                params![
                    sent.as_ref()
                        .filter(|t| t.has_changes())
                        .map(Tracked::to_json),
                    id,
                    self.target(language)?
                ],
            )?;
        }
        Ok(())
    }

    /// Whether a segment is already as somebody has left it.
    ///
    /// # Errors
    /// When there is no such segment.
    pub fn has_work(&self, id: SegmentId, language: &Language, work: &Worked) -> Result<bool> {
        let s = self.segment(id, language)?;
        let same = of(s.translation.as_ref()) == work.text && of(s.draft.as_ref()) == work.draft;
        Ok(same && work.steps.iter().all(|step| s.confirmations().has(*step)))
    }

    /// Keeps what somebody has written for a segment beside it, because it could not go into it.
    ///
    /// # Errors
    /// When there is no such segment, what was sent does not fit it, or the file cannot be written.
    pub fn put_beside(
        &mut self,
        id: SegmentId,
        language: &Language,
        step: Step,
        work: &Worked,
    ) -> Result<()> {
        let now = self.segment(id, language)?;
        let [text, draft] = self.sent_texts(&now, work)?;
        let Some(theirs) = draft.or(text).filter(|t| !t.is_blank()) else {
            return Ok(());
        };
        if now.target() == Some(&theirs) {
            return Ok(());
        }
        let documents = self.documents_of(&[id])?;
        let document = self.documents()?.into_iter();
        let mut document = document.filter(|d| documents.contains(&d.id));
        let document = document.next().map(|d| d.name).unwrap_or_default();
        let by = self.person.clone();
        let confirmed = work.steps.contains(&step);
        let one = Self::waiting_of(&now, language, (theirs, &by), (step, confirmed), document);
        self.set_aside(vec![one])
    }

    /// The same for versions that a manager has put into the segment: they are the work of whoever wrote them, with the
    /// confirmation that those had given.
    ///
    /// # Errors
    /// When the file cannot be written.
    pub fn take_versions(
        &mut self,
        id: SegmentId,
        language: &Language,
        these: &[(String, i64)],
    ) -> Result<()> {
        let mut all = self.all_waiting()?;
        all.retain(|w| {
            let one = w.segment == id && w.language == language.code();
            one && these.iter().any(|(by, at)| *by == w.by && *at == w.at)
        });
        if !all.is_empty() {
            self.choose(&all, true)?;
        }
        Ok(())
    }

    /// Takes away versions that waited beside a segment, as somebody has decided.
    ///
    /// # Errors
    /// When the file cannot be written.
    pub fn settle_versions(
        &mut self,
        id: SegmentId,
        language: &Language,
        these: &[(String, i64)],
    ) -> Result<()> {
        let mut all = self.all_waiting()?;
        let before = all.len();
        all.retain(|w| {
            let one = w.segment == id && w.language == language.code();
            !(one && these.iter().any(|(by, at)| *by == w.by && *at == w.at))
        });
        if all.len() == before {
            return Ok(());
        }
        self.keep_waiting(&all)
    }
}
