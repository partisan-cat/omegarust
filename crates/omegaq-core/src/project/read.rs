// SPDX-License-Identifier: GPL-3.0-or-later
//! What is in a project: its segments and what happened to them.

use std::{collections::HashMap, rc::Rc};

use rusqlite::{OptionalExtension as _, Row, params};

use super::{DocumentId, Origin, Project, SegmentId, Severity, from_place, text_from};
use crate::{
    Error, Face, Language, Result, Text,
    formats::{Note, is_header},
    limits::{About, Room},
    tracked::Tracked,
    workflow::{Confirmations, Step},
};

/// Who confirmed, and when.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Confirmed {
    pub by: String,
    /// Milliseconds since 1970.
    pub at: i64,
}

/// A segment in one language.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Segment {
    pub id: SegmentId,
    /// The paragraph, entry or cell it is part of.
    pub unit: i64,
    /// It is the first of its unit.
    pub starts: bool,
    pub source: Text,
    /// How all of its text looks, where no tag says something else.
    pub face: Face,
    /// What is registered: this is exported and goes to the memory.
    pub translation: Option<Text>,
    /// What was typed and not confirmed.
    pub draft: Option<Text>,
    /// The text that the cell shows, with its tracked changes, if it has any.
    pub tracked: Option<Tracked>,
    pub origin: Option<Origin>,
    /// By the translator, reviewer 1 and reviewer 2.
    pub confirmed: [Option<Confirmed>; 3],
    pub locked: bool,
    /// Goes up with each change.
    pub version: i64,
    /// When its text or its state changed last; 0: never.
    pub changed_at: i64,
    pub name: String,
    pub context: String,
    pub form: Option<u8>,
    /// It is the file's header, which is no text like the others.
    pub header: bool,
    pub notes: Rc<[Note]>,
    /// The most characters, as the file or a rule of the project says.
    pub max_length: Option<u32>,
    /// The same in pixels: where it is shown.
    pub room: Room,
    /// The source that the file's translation was made for, if it has changed.
    pub previous: Option<String>,
    /// The project lets an earlier role change what a later one has confirmed.
    pub open_to_earlier: bool,
}

impl Segment {
    /// What the translation cell shows.
    #[must_use]
    pub fn target(&self) -> Option<&Text> {
        self.draft.as_ref().or(self.translation.as_ref())
    }

    #[must_use]
    pub fn confirmations(&self) -> Confirmations {
        Confirmations::from_steps(self.confirmed.each_ref().map(Option::is_some))
            .open_to_earlier(self.open_to_earlier)
    }
}

/// Something that was done to a segment.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Event {
    pub at: i64,
    pub by: String,
    /// "text", "confirmed", "reopened", "locked", "unlocked", "joined", "split".
    pub what: String,
    pub step: Option<Step>,
    pub text: Option<Text>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Comment {
    pub at: i64,
    pub by: String,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LqaError {
    pub at: i64,
    pub by: String,
    pub category: String,
    pub severity: Severity,
    pub note: String,
}

/// The segments a language has: those of its own cut, or the shared ones.
pub(super) const CURRENT: &str = "(CASE WHEN EXISTS (SELECT 1 FROM own_cuts o WHERE o.language = ?1 AND o.unit = u.id) \
     THEN EXISTS (SELECT 1 FROM own_cuts o WHERE o.language = ?1 AND o.unit = u.id AND o.segment = s.id) \
     ELSE s.shared END)";

/// The text of a unit, read once for all its segments.
type Units = HashMap<i64, (Text, Rc<[Note]>)>;

impl Project {
    /// The segments of a document in a language, in order.
    ///
    /// # Errors
    /// When the language is not of the project, or the file cannot be read.
    pub fn segments(&self, document: DocumentId, language: &Language) -> Result<Vec<Segment>> {
        self.select(language, "u.document = ?2", document)
    }

    /// One segment.
    ///
    /// # Errors
    /// When the language has no such segment, or not any more: it was joined or split.
    pub fn segment(&self, id: SegmentId, language: &Language) -> Result<Segment> {
        self.select(language, "s.id = ?2", id)?
            .pop()
            .ok_or_else(|| Error::new("segment.missing", &[&id]))
    }

    /// The segments of a unit in a language, in order.
    pub(super) fn of_unit(&self, unit: i64, language: &Language) -> Result<Vec<Segment>> {
        self.select(language, "u.id = ?2", unit)
    }

    fn select(&self, language: &Language, only: &str, id: i64) -> Result<Vec<Segment>> {
        let mut q = self.db.prepare_cached(&format!(
            "SELECT s.id, u.id, s.first, s.last, t.text, t.tags, t.draft, t.draft_tags, t.origin, \
             p1.name, t.at1, p2.name, t.at2, p3.name, t.at3, coalesce(t.locked, 0), coalesce(t.version, 0), \
             u.name, u.context, u.form, u.max_length, u.previous, u.source, u.tags, u.notes, \
             NOT EXISTS (SELECT 1 FROM segments s2 WHERE s2.unit = u.id AND s2.first < s.first), u.key, u.look, coalesce(t.changed_at, 0), u.room, u.document, t.tracked \
             FROM units u JOIN segments s ON s.unit = u.id \
             JOIN document_languages d ON d.document = u.document AND d.language = ?1 \
             LEFT JOIN translations t ON t.segment = s.id AND t.language = ?1 \
             LEFT JOIN people p1 ON p1.id = t.by1 LEFT JOIN people p2 ON p2.id = t.by2 \
             LEFT JOIN people p3 ON p3.id = t.by3 \
             WHERE {only} AND (u.form IS NULL OR d.forms IS NULL OR u.form < d.forms) AND {CURRENT} \
             ORDER BY u.position, s.first"
        ))?;
        // the rules may be for one document only
        let names: Vec<_> = if self.finder.is_empty() {
            Vec::new()
        } else {
            let all = self.documents()?.into_iter();
            all.map(|d| (d.id, d.name)).collect()
        };
        let mut rows = q.query(params![self.target(language)?, id])?;
        let mut units = Units::new();
        let mut out = Vec::new();
        while let Some(r) = rows.next()? {
            let mut one = segment(r, &mut units)?;
            one.open_to_earlier = self.open_to_earlier;
            if !self.finder.is_empty() && !one.header {
                let document: DocumentId = r.get(30)?;
                let name = names.iter().find(|(id, _)| *id == document);
                let about = About {
                    document: name.map_or("", |(_, name)| name),
                    name: &one.name,
                    context: &one.context,
                    notes: &one.notes,
                };
                one.max_length = one.max_length.or_else(|| self.finder.characters(about));
                self.finder.room(about, &mut one.room);
            }
            out.push(one);
        }
        Ok(out)
    }

    /// What was done to a segment and to the ones it was made of, the oldest first.
    ///
    /// # Errors
    /// When the language is not of the project, or the file cannot be read.
    pub fn history(&self, id: SegmentId, language: &Language) -> Result<Vec<Event>> {
        let mut q = self.db.prepare_cached(
            "WITH RECURSIVE all_of(id) AS (SELECT ?1 UNION SELECT o.origin FROM segment_origins o \
             JOIN all_of a ON o.segment = a.id) \
             SELECT h.at, coalesce(p.name, ''), h.what, h.step, h.text, h.tags FROM history h \
             JOIN all_of a ON a.id = h.segment LEFT JOIN people p ON p.id = h.person \
             WHERE h.language = ?2 ORDER BY h.id",
        )?;
        let mut rows = q.query(params![id, self.target(language)?])?;
        let mut out = Vec::new();
        while let Some(r) = rows.next()? {
            out.push(Event {
                at: r.get(0)?,
                by: r.get(1)?,
                what: r.get(2)?,
                step: r
                    .get::<_, Option<i64>>(3)?
                    .and_then(|n| Step::ALL.into_iter().find(|s| *s as i64 + 1 == n)),
                text: optional_text(r, 4)?,
            });
        }
        Ok(out)
    }

    /// # Errors
    /// When the language is not of the project, or the file cannot be read.
    pub fn comments(&self, id: SegmentId, language: &Language) -> Result<Vec<Comment>> {
        let mut q = self.db.prepare_cached(
            "SELECT c.at, coalesce(p.name, ''), c.text FROM comments c LEFT JOIN people p ON p.id = c.person \
             WHERE c.segment = ? AND c.language = ? ORDER BY c.id",
        )?;
        let rows = q.query_map(params![id, self.target(language)?], |r| {
            Ok(Comment {
                at: r.get(0)?,
                by: r.get(1)?,
                text: r.get(2)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// What all comments in a language say, by their segments.
    ///
    /// # Errors
    /// When the language is not of the project, or the file cannot be read.
    pub fn all_comments(&self, language: &Language) -> Result<HashMap<SegmentId, Vec<String>>> {
        let mut q = self
            .db
            .prepare_cached("SELECT segment, text FROM comments WHERE language = ? ORDER BY id")?;
        let mut rows = q.query([self.target(language)?])?;
        let mut out: HashMap<SegmentId, Vec<String>> = HashMap::new();
        while let Some(r) = rows.next()? {
            out.entry(r.get(0)?).or_default().push(r.get(1)?);
        }
        Ok(out)
    }

    /// # Errors
    /// When the language is not of the project, or the file cannot be read.
    pub fn lqa_errors(&self, id: SegmentId, language: &Language) -> Result<Vec<LqaError>> {
        let mut q = self.db.prepare_cached(
            "SELECT e.at, coalesce(p.name, ''), e.category, e.severity, e.note FROM lqa_errors e \
             LEFT JOIN people p ON p.id = e.person WHERE e.segment = ? AND e.language = ? ORDER BY e.id",
        )?;
        let mut rows = q.query(params![id, self.target(language)?])?;
        let mut out = Vec::new();
        while let Some(r) = rows.next()? {
            out.push(LqaError {
                at: r.get(0)?,
                by: r.get(1)?,
                category: r.get(2)?,
                severity: Severity::from_name(&r.get::<_, String>(3)?)?,
                note: r.get(4)?,
            });
        }
        Ok(out)
    }

    /// The translation the file had for a unit, whether its segments got it or not.
    ///
    /// # Errors
    /// When the language is not of the project, or the file cannot be read.
    pub fn file_translation(&self, unit: i64, language: &Language) -> Result<Option<Text>> {
        let mut q = self.db.prepare_cached(
            "SELECT text, tags FROM file_translations WHERE unit = ? AND language = ?",
        )?;
        let found = q
            .query_row(params![unit, self.target(language)?], |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, Option<String>>(1)?))
            })
            .optional()?;
        found
            .map(|(chars, tags)| text_from(chars, tags.as_deref()))
            .transpose()
    }
}

fn optional_text(r: &Row<'_>, at: usize) -> Result<Option<Text>> {
    let Some(chars) = r.get::<_, Option<String>>(at)? else {
        return Ok(None);
    };
    let tags = r.get::<_, Option<String>>(at + 1)?;
    text_from(chars, tags.as_deref()).map(Some)
}

/// Tracked changes for the text that is there now: something else may have changed it, as rules for tags do.
fn tracked_now(mut tracked: Tracked, now: Option<&Text>) -> Option<Tracked> {
    let now = now.cloned().unwrap_or_default();
    if tracked.text() != now {
        tracked.change(&now, None);
    }
    tracked.has_changes().then_some(tracked)
}

fn segment(r: &Row<'_>, units: &mut Units) -> Result<Segment> {
    let unit: i64 = r.get(1)?;
    let (whole, notes) = match units.entry(unit) {
        std::collections::hash_map::Entry::Occupied(e) => e.into_mut(),
        std::collections::hash_map::Entry::Vacant(e) => {
            let whole = text_from(r.get(22)?, r.get::<_, Option<String>>(23)?.as_deref())?;
            let notes: Vec<Note> = match r.get::<_, Option<String>>(24)? {
                Some(json) => serde_json::from_str(&json)
                    .map_err(|_| Error::new("project.damaged", &[&"notes"]))?,
                None => Vec::new(),
            };
            e.insert((whole, notes.into()))
        }
    };
    let confirmed = |at: usize| -> rusqlite::Result<Option<Confirmed>> {
        Ok(match (r.get(at)?, r.get(at + 1)?) {
            (Some(by), Some(at)) => Some(Confirmed { by, at }),
            _ => None,
        })
    };
    let (translation, draft) = (optional_text(r, 4)?, optional_text(r, 6)?);
    let now = draft.as_ref().or(translation.as_ref());
    let tracked = r
        .get::<_, Option<String>>(31)?
        .and_then(|json| Tracked::from_json(&json))
        .and_then(|t| tracked_now(t, now));
    Ok(Segment {
        id: r.get(0)?,
        unit,
        starts: r.get(25)?,
        source: whole.slice(from_place(r.get(2)?)..from_place(r.get(3)?)),
        translation,
        draft,
        tracked,
        origin: r
            .get::<_, Option<String>>(8)?
            .map(|o| Origin::from_name(&o))
            .transpose()?,
        confirmed: [confirmed(9)?, confirmed(11)?, confirmed(13)?],
        locked: r.get(15)?,
        version: r.get(16)?,
        changed_at: r.get(28)?,
        name: r.get(17)?,
        context: r.get(18)?,
        form: r.get(19)?,
        header: is_header(r.get_ref(26)?.as_str().unwrap_or_default()),
        notes: Rc::clone(notes),
        max_length: r.get(20)?,
        room: r
            .get::<_, Option<String>>(29)?
            .and_then(|json| serde_json::from_str(&json).ok())
            .unwrap_or_default(),
        previous: r.get(21)?,
        // the project says it
        open_to_earlier: false,
        face: r
            .get::<_, Option<String>>(27)?
            .map(|names| Face::of_names(&names))
            .unwrap_or_default(),
    })
}
