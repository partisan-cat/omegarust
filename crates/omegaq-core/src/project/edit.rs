// SPDX-License-Identifier: GPL-3.0-or-later
//! Work on a segment: texts, drafts, confirmations, locks, comments and LQA errors.

use rusqlite::{Connection, params};

use super::{Project, Segment, SegmentId, now, tags_of, undo::Before};
use crate::{
    Error, Language, Result, Text,
    formats::{Format, is_header},
    tracked::Tracked,
    workflow::{Order, Refused, Role, Step},
};

/// Where a registered text came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Origin {
    /// It was in the document, and is still as it was there.
    File,
    /// A person wrote it.
    Typed,
    /// The program put it in: a copy of the source, a pseudo-translation.
    Program,
    /// From a TM, by pre-translation, and nobody changed it since.
    Memory,
}

impl Origin {
    pub(super) fn name(self) -> &'static str {
        match self {
            Self::File => "file",
            Self::Typed => "typed",
            Self::Program => "program",
            Self::Memory => "memory",
        }
    }

    pub(super) fn from_name(name: &str) -> Result<Self> {
        [Self::File, Self::Typed, Self::Program, Self::Memory]
            .into_iter()
            .find(|o| o.name() == name)
            .ok_or_else(|| Error::new("project.damaged", &[&name]))
    }
}

/// How bad an LQA error is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Severity {
    Neutral,
    Minor,
    Major,
    Critical,
}

impl Severity {
    pub const ALL: [Self; 4] = [Self::Neutral, Self::Minor, Self::Major, Self::Critical];

    /// Its name among the texts.
    #[must_use]
    pub fn key(self) -> &'static str {
        match self {
            Self::Neutral => "lqa.severity.neutral",
            Self::Minor => "lqa.severity.minor",
            Self::Major => "lqa.severity.major",
            Self::Critical => "lqa.severity.critical",
        }
    }

    /// Its name in files.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Neutral => "neutral",
            Self::Minor => "minor",
            Self::Major => "major",
            Self::Critical => "critical",
        }
    }

    pub(super) fn from_name(name: &str) -> Result<Self> {
        Self::ALL
            .into_iter()
            .find(|s| s.name() == name)
            .ok_or_else(|| Error::new("project.damaged", &[&name]))
    }
}

impl From<Refused> for Error {
    fn from(r: Refused) -> Self {
        let step = |s: Step| crate::message::text(s.key(), &[]);
        match r {
            Refused::LqaOnlyRecords => Self::new("workflow.lqa", &[]),
            Refused::LqaConfirmsNothing => Self::new("workflow.lqa.confirms", &[]),
            Refused::WaitingFor(s) => Self::new("workflow.waiting", &[&step(s)]),
            Refused::ConfirmedLater(s) => Self::new("workflow.later", &[&step(s)]),
        }
    }
}

/// How the history says that it was LQA; the steps are 1 to 3.
pub(super) const LQA: i64 = 4;

/// What a line of the history says.
pub(super) struct Entry<'a> {
    pub segment: SegmentId,
    pub language: i64,
    pub person: i64,
    pub what: &'a str,
    /// Who did it; nobody of these when it was the program.
    pub role: Option<Role>,
    pub text: Option<&'a Text>,
}

impl Entry<'_> {
    pub(super) fn write(&self, tx: &Connection) -> Result<()> {
        tx.prepare_cached(
            "INSERT INTO history (segment, language, at, person, what, step, text, tags) \
             VALUES (?, ?, ?, ?, ?, ?, ?, ?)",
        )?
        .execute(params![
            self.segment,
            self.language,
            now(),
            self.person,
            self.what,
            self.role.map(|r| r.step().map_or(LQA, |s| s as i64 + 1)),
            self.text.map(Text::chars),
            self.text.and_then(tags_of)
        ])?;
        Ok(())
    }
}

/// Makes sure there is a row to change, and says who changed it.
pub(super) fn touch(tx: &Connection, segment: SegmentId, language: i64, person: i64) -> Result<()> {
    tx.prepare_cached(
        "INSERT INTO translations (segment, language, changed_by, changed_at) VALUES (?, ?, ?, ?) \
         ON CONFLICT DO UPDATE SET changed_by = excluded.changed_by, changed_at = excluded.changed_at, \
         version = version + 1",
    )?
    .execute(params![segment, language, person, now()])?;
    Ok(())
}

pub(super) fn set_text(
    tx: &Connection,
    segment: SegmentId,
    language: i64,
    text: Option<&Text>,
    origin: Origin,
    tracked: Option<&Tracked>,
) -> Result<()> {
    tx.prepare_cached(
        "UPDATE translations SET text = ?, tags = ?, origin = ?, draft = NULL, draft_tags = NULL, tracked = ? \
         WHERE segment = ? AND language = ?",
    )?
    .execute(params![
        text.map(Text::chars),
        text.and_then(tags_of),
        origin.name(),
        tracked.map(Tracked::to_json),
        segment,
        language
    ])?;
    Ok(())
}

/// Takes back the confirmations of a role's step and of all after it. LQA comes after all: it takes back none.
fn reopen(tx: &Connection, segment: SegmentId, language: i64, role: Role) -> Result<()> {
    let Some(from) = role.step() else {
        return Ok(());
    };
    let columns = Step::ALL
        .into_iter()
        .filter(|&s| s >= from)
        .map(|s| s as usize + 1)
        .map(|n| format!("by{n} = NULL, at{n} = NULL"))
        .collect::<Vec<_>>()
        .join(", ");
    tx.prepare_cached(&format!(
        "UPDATE translations SET {columns} WHERE segment = ? AND language = ?"
    ))?
    .execute(params![segment, language])?;
    Ok(())
}

impl Project {
    /// The segment, if this role may change it now.
    pub(super) fn to_change(
        &self,
        id: SegmentId,
        language: &Language,
        role: Role,
    ) -> Result<Segment> {
        if !self.closed.is_empty() {
            let of = self.documents_of(&[id])?;
            if let Some(why) = of.iter().find_map(|d| self.closed.get(d)) {
                return Err(why.clone());
            }
        }
        let segment = self.segment(id, language)?;
        segment.confirmations().may_change(role)?;
        if segment.locked {
            return Err(Error::new("segment.locked", &[]));
        }
        Ok(segment)
    }

    /// Keeps what was typed, without registering it: it is not exported, and takes back nothing.
    ///
    /// # Errors
    /// When the role may not change the segment now, or it is locked.
    pub fn keep_draft(
        &mut self,
        id: SegmentId,
        language: &Language,
        role: Role,
        text: &Text,
    ) -> Result<()> {
        let old = self.to_change(id, language, role)?;
        if old.target().map_or(text.is_empty(), |t| t == text) {
            return Ok(());
        }
        // back to the registered text: there is no draft any more
        let was = old.draft.clone();
        let draft = (old.translation.as_ref() != Some(text)
            && !(text.is_empty() && old.translation.is_none()))
        .then_some(text);
        let tracked = self.tracked_after(&old, Some(text), role, Origin::Typed);
        let language = self.target(language)?;
        let before = Before {
            draft: true,
            ..Before::of(&self.db, language, &[id])?
        };
        let (tx, person) = self.change()?;
        touch(&tx, id, language, person)?;
        tx.prepare_cached(
            "UPDATE translations SET draft = ?, draft_tags = ?, tracked = ? WHERE segment = ? AND language = ?",
        )?
        .execute(params![
            draft.map(Text::chars),
            draft.and_then(tags_of),
            tracked.as_ref().map(Tracked::to_json),
            id,
            language
        ])?;
        tx.commit()?;
        self.keep_typed(before, id, was, draft);
        Ok(())
    }

    /// Keeps new texts for many segments as if somebody had typed them, as one change that can be taken back.
    ///
    /// # Errors
    /// When the role may not change one of the segments now, or one is locked.
    pub fn keep_drafts<'a>(
        &mut self,
        language: &Language,
        role: Role,
        texts: impl IntoIterator<Item = (SegmentId, &'a Text)>,
    ) -> Result<()> {
        self.together(|p| {
            for (id, text) in texts {
                p.draft_done();
                p.keep_draft(id, language, role, text)?;
            }
            // what is typed after it is another change
            p.draft_done();
            Ok(())
        })
    }

    /// Registers a text, or none, without confirming it. If it is another one than before, the confirmations of this
    /// step and of the later ones go.
    ///
    /// # Errors
    /// When the role may not change the segment now, or it is locked.
    pub fn register(
        &mut self,
        id: SegmentId,
        language: &Language,
        role: Role,
        text: Option<&Text>,
        origin: Origin,
    ) -> Result<()> {
        self.register_all(language, role, origin, [(id, text.cloned())])
    }

    /// Registers many texts as one change: all of them, or none if one cannot be. [`Self::register`] says the rest.
    ///
    /// # Errors
    /// When the role may not change one of the segments now, or one is locked.
    pub fn register_all(
        &mut self,
        language: &Language,
        role: Role,
        origin: Origin,
        texts: impl IntoIterator<Item = (SegmentId, Option<Text>)>,
    ) -> Result<()> {
        let mut changes = Vec::new();
        for (id, text) in texts {
            let old = self.to_change(id, language, role)?;
            if old.draft.is_some() || old.translation != text {
                let tracked = self.tracked_after(&old, text.as_ref(), role, origin);
                changes.push((old, text, tracked));
            }
        }
        if changes.is_empty() {
            return Ok(());
        }
        let language = self.target(language)?;
        let ids: Vec<SegmentId> = changes.iter().map(|(old, ..)| old.id).collect();
        let before = Before::of(&self.db, language, &ids)?;
        let (tx, person) = self.change()?;
        for (old, text, tracked) in changes {
            let (id, text, tracked) = (old.id, text.as_ref(), tracked.as_ref());
            touch(&tx, id, language, person)?;
            if old.translation.as_ref() == text {
                // only the draft goes
                let origin = old.origin.unwrap_or(origin);
                set_text(&tx, id, language, text, origin, tracked)?;
                continue;
            }
            set_text(&tx, id, language, text, origin, tracked)?;
            reopen(&tx, id, language, role)?;
            Entry {
                segment: id,
                language,
                person,
                what: "text",
                role: Some(role),
                text,
            }
            .write(&tx)?;
        }
        tx.commit()?;
        self.keep(before);
        for id in ids {
            self.header_changed(id, language)?;
        }
        Ok(())
    }

    /// The translation of a file's header may change how many plural forms the language has there: they are
    /// shown from now on, or not any more.
    pub(super) fn header_changed(&mut self, id: SegmentId, language: i64) -> Result<()> {
        // a copy does not have the file; the server sees it
        if self.away.is_some() {
            return Ok(());
        }
        let (key, unit): (String, i64) = self
            .db
            .prepare_cached(
                "SELECT u.key, u.id FROM units u JOIN segments s ON s.unit = u.id WHERE s.id = ?",
            )?
            .query_row([id], |r| Ok((r.get(0)?, r.get(1)?)))?;
        if !is_header(&key) {
            return Ok(());
        }
        let (document, format, bytes): (i64, String, Vec<u8>) = self.db.query_row(
            "SELECT d.id, d.format, d.bytes FROM documents d JOIN units u ON u.document = d.id WHERE u.id = ?",
            [unit],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )?;
        let Some((_, code)) = self.targets.iter().find(|(l, _)| *l == language).cloned() else {
            return Ok(());
        };
        let segments = self.of_unit(unit, &code)?;
        // the whole header, or it is as if nobody had translated it
        let header: Option<Vec<String>> = segments
            .iter()
            .map(|s| s.translation.as_ref().map(Text::spelled))
            .collect();
        let header = header.map(|h| h.join("\n"));
        let options = self.options(document)?;
        let forms =
            Format::from_name(&format)?.plural_forms(&bytes, &options, header.as_deref(), &code)?;
        self.db.execute(
            "UPDATE document_languages SET forms = ? WHERE document = ? AND language = ?",
            params![forms, document, language],
        )?;
        Ok(())
    }

    /// Confirms a segment: registers `text`, or else its draft, or keeps the text it has.
    ///
    /// # Errors
    /// When the role may not confirm the segment now, it is locked, or there is no translation.
    pub fn confirm(
        &mut self,
        id: SegmentId,
        language: &Language,
        role: Role,
        order: Order,
        text: Option<&Text>,
    ) -> Result<()> {
        let old = self.to_change(id, language, role)?;
        let text = text
            .or(old.target())
            .filter(|t| !t.is_blank())
            .ok_or_else(|| Error::new("segment.empty", &[]))?;
        let changed = old.translation.as_ref() != Some(text);
        let mut confirmations = old.confirmations();
        if changed {
            confirmations.text_changed(role)?;
        }
        confirmations.confirm(role, order)?;
        let tracked = self.tracked_after(&old, Some(text), role, Origin::Typed);
        let language = self.target(language)?;
        let before = Before::of(&self.db, language, &[id])?;
        let (tx, person) = self.change()?;
        touch(&tx, id, language, person)?;
        let origin = if changed {
            Origin::Typed
        } else {
            old.origin.unwrap_or(Origin::Typed)
        };
        set_text(&tx, id, language, Some(text), origin, tracked.as_ref())?;
        if changed {
            reopen(&tx, id, language, role)?;
        }
        let step = role.step();
        if let Some(step) = step {
            let n = step as usize + 1;
            tx.prepare_cached(&format!(
                "UPDATE translations SET by{n} = ?, at{n} = ? WHERE segment = ? AND language = ?"
            ))?
            .execute(params![person, now(), id, language])?;
        }
        if step.is_some() || changed {
            Entry {
                segment: id,
                language,
                person,
                what: if step.is_some() { "confirmed" } else { "text" },
                role: Some(role),
                text: Some(text),
            }
            .write(&tx)?;
        }
        tx.commit()?;
        self.keep(before);
        self.header_changed(id, language)?;
        Ok(())
    }

    /// Takes back the role's own confirmation.
    ///
    /// # Errors
    /// When a later step has confirmed, the segment is locked, or the role confirms nothing.
    pub fn take_back(&mut self, id: SegmentId, language: &Language, role: Role) -> Result<()> {
        let step = role.step().ok_or(Refused::LqaConfirmsNothing)?;
        let old = self.to_change(id, language, role)?;
        if !old.confirmations().has(step) {
            return Ok(());
        }
        let language = self.target(language)?;
        let before = Before::of(&self.db, language, &[id])?;
        let (tx, person) = self.change()?;
        touch(&tx, id, language, person)?;
        reopen(&tx, id, language, role)?;
        let what = "reopened";
        Entry {
            segment: id,
            language,
            person,
            what,
            role: Some(role),
            text: None,
        }
        .write(&tx)?;
        tx.commit()?;
        self.keep(before);
        Ok(())
    }

    /// Locks or unlocks a segment. Nobody changes a locked one.
    ///
    /// # Errors
    /// When there is no such segment.
    pub fn set_locked(&mut self, id: SegmentId, language: &Language, locked: bool) -> Result<()> {
        self.at_home()?;
        if self.segment(id, language)?.locked == locked {
            return Ok(());
        }
        let language = self.target(language)?;
        let before = Before::of(&self.db, language, &[id])?;
        let (tx, person) = self.change()?;
        touch(&tx, id, language, person)?;
        tx.execute(
            "UPDATE translations SET locked = ? WHERE segment = ? AND language = ?",
            params![locked, id, language],
        )?;
        let what = if locked { "locked" } else { "unlocked" };
        Entry {
            segment: id,
            language,
            person,
            what,
            role: None,
            text: None,
        }
        .write(&tx)?;
        tx.commit()?;
        self.keep(before);
        Ok(())
    }

    /// Adds a comment. Anyone may, LQA too, and on locked segments; it takes back nothing.
    ///
    /// # Errors
    /// When there is no such segment.
    pub fn comment(&mut self, id: SegmentId, language: &Language, text: &str) -> Result<()> {
        self.segment(id, language)?;
        let person = self.person.clone();
        self.add_comment(id, self.target(language)?, &person, now(), text)
    }
}
