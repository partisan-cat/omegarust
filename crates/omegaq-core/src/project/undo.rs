// SPDX-License-Identifier: GPL-3.0-or-later
//! Several changes as one, and going back.
//!
//! What a segment was like before each change is kept while the project is open. Going back is a change like any
//! other: it is saved, and the history says so.

use std::collections::HashMap;

use rusqlite::{Connection, OptionalExtension as _, params, types::Value};

use super::{Project, SegmentId, edit::Entry, own_cut, text_from, views::in_views};
use crate::{Result, text::Text};

/// How many changes can be taken back.
const MOST: usize = 200;

/// What was there before a change.
#[derive(Debug, Default)]
pub(super) struct Before {
    pub language: i64,
    /// The rows of `translations`, whole; `None` where there was none.
    pub rows: Vec<(SegmentId, Option<Vec<Value>>)>,
    /// The own segments of a unit in the language (none: it had the shared ones).
    pub cut: Option<(i64, Vec<SegmentId>)>,
    /// Comments and LQA errors that went to another segment: the table, the row, and where it was.
    pub moved: Vec<(&'static str, i64, SegmentId)>,
    /// Rows of the LQA errors, whole.
    pub errors: Vec<Vec<Value>>,
    /// Segments, and those that came in their place in the views.
    pub replaced: Option<(Vec<SegmentId>, Vec<SegmentId>)>,
    /// It was only a draft: the history does not tell of these.
    pub draft: bool,
}

impl Before {
    pub fn of(db: &Connection, language: i64, segments: &[SegmentId]) -> Result<Self> {
        let mut rows = Vec::with_capacity(segments.len());
        let mut q =
            db.prepare_cached("SELECT * FROM translations WHERE segment = ? AND language = ?")?;
        let count = q.column_count();
        for &id in segments {
            let row = q
                .query_row(params![id, language], |r| {
                    (0..count).map(|i| r.get(i)).collect()
                })
                .optional()?;
            rows.push((id, row));
        }
        Ok(Self {
            language,
            rows,
            ..Self::default()
        })
    }

    /// With the own segments that a unit has now.
    pub fn with_cut(mut self, db: &Connection, unit: i64) -> Result<Self> {
        let mut q =
            db.prepare_cached("SELECT segment FROM own_cuts WHERE language = ? AND unit = ?")?;
        let ids = q
            .query_map(params![self.language, unit], |r| r.get(0))?
            .collect::<rusqlite::Result<_>>()?;
        self.cut = Some((unit, ids));
        Ok(self)
    }

    /// Puts back what was there, for the segments that `wanted` says.
    pub(super) fn restore(
        &self,
        tx: &Connection,
        person: i64,
        wanted: impl Fn(SegmentId) -> bool,
    ) -> Result<()> {
        for (table, row, segment) in &self.moved {
            tx.execute(
                &format!("UPDATE {table} SET segment = ? WHERE id = ?"),
                params![segment, row],
            )?;
        }
        for row in &self.errors {
            let places = vec!["?"; row.len()].join(", ");
            tx.prepare_cached(&format!("REPLACE INTO lqa_errors VALUES ({places})"))?
                .execute(rusqlite::params_from_iter(row))?;
        }
        if let Some((old, new)) = &self.replaced {
            in_views(tx, self.language, new, old)?;
        }
        if let Some((unit, ids)) = &self.cut {
            own_cut(tx, *unit, self.language, ids.iter().copied())?;
        }
        for (segment, row) in &self.rows {
            if !wanted(*segment) {
                continue;
            }
            let now: i64 = tx
                .prepare_cached(
                    "SELECT version FROM translations WHERE segment = ? AND language = ?",
                )?
                .query_row(params![segment, self.language], |r| r.get(0))
                .optional()?
                .unwrap_or_default();
            tx.prepare_cached("DELETE FROM translations WHERE segment = ? AND language = ?")?
                .execute(params![segment, self.language])?;
            if let Some(row) = row {
                let places = vec!["?"; row.len()].join(", ");
                tx.prepare_cached(&format!("INSERT INTO translations VALUES ({places})"))?
                    .execute(rusqlite::params_from_iter(row))?;
            } else {
                tx.prepare_cached("INSERT INTO translations (segment, language) VALUES (?, ?)")?
                    .execute(params![segment, self.language])?;
            }
            // the version never goes back: whoever has the newer one must see that it is not there any more
            tx.prepare_cached(
                "UPDATE translations SET version = ? WHERE segment = ? AND language = ?",
            )?
            .execute(params![now + 1, segment, self.language])?;
            if self.draft {
                continue;
            }
            let text = tx
                .prepare_cached(
                    "SELECT text, tags FROM translations WHERE segment = ? AND language = ?",
                )?
                .query_row(params![segment, self.language], |r| {
                    Ok((
                        r.get::<_, Option<String>>(0)?,
                        r.get::<_, Option<String>>(1)?,
                    ))
                })?;
            let text = match text {
                (Some(chars), tags) => Some(text_from(chars, tags.as_deref())?),
                (None, _) => None,
            };
            Entry {
                segment: *segment,
                language: self.language,
                person,
                what: "undone",
                role: None,
                text: text.as_ref(),
            }
            .write(tx)?;
        }
        Ok(())
    }
}

impl Project {
    pub(super) fn keep(&mut self, before: Before) {
        self.drafted = None;
        self.undo.push(vec![before]);
        if self.undo.len() > MOST && !self.together {
            self.undo.remove(0);
        }
    }

    /// Nothing that was done until now can be taken back any more.
    pub(super) fn forget_undo(&mut self) {
        self.undo.clear();
        self.cuts.clear();
    }

    /// How many changes can be taken back.
    #[must_use]
    pub fn undo_steps(&self) -> usize {
        self.undo.len()
    }

    /// Somebody else works now: of what `person` has done, only joining and splitting can still be taken back.
    pub(super) fn keep_cuts(&mut self, person: &str) {
        for mut all in self.undo.drain(..) {
            if all.len() == 1 && all[0].replaced.is_some() {
                self.cuts.extend(all.pop().map(|b| (person.to_owned(), b)));
            }
        }
        let over = self.cuts.len().saturating_sub(MOST);
        self.cuts.drain(..over);
    }

    /// Does several changes as one: all of them, or none if one fails. They are also taken back as one.
    ///
    /// # Errors
    /// The one of `changes`, or when the project file cannot be written.
    pub fn together<T>(&mut self, changes: impl FnOnce(&mut Self) -> Result<T>) -> Result<T> {
        if self.together {
            return changes(self);
        }
        self.db.execute_batch("BEGIN IMMEDIATE")?;
        self.together = true;
        let from = self.undo.len();
        let done = changes(self).and_then(|v| {
            self.db
                .execute_batch("COMMIT")
                .map(|()| v)
                .map_err(Into::into)
        });
        self.together = false;
        match done {
            Ok(v) => {
                // marking tags forgets all that was before
                let from = from.min(self.undo.len());
                let all: Vec<Before> = self.undo.drain(from..).flatten().collect();
                if !all.is_empty() {
                    self.undo.push(all);
                    if self.undo.len() > MOST {
                        self.undo.remove(0);
                    }
                }
                Ok(v)
            }
            Err(e) => {
                self.undo.truncate(from);
                self.db.execute_batch("ROLLBACK")?;
                Err(e)
            }
        }
    }

    /// Keeps what was there before a draft: the row, and the draft `was` there. While somebody types, it is saved now
    /// and then: all of that is one change, and none if it is as it was in the end.
    pub(super) fn keep_typed(
        &mut self,
        before: Before,
        segment: SegmentId,
        was: Option<Text>,
        now: Option<&Text>,
    ) {
        match &self.drafted {
            Some((s, l, first)) if (*s, *l) == (segment, before.language) => {
                if first.as_ref() == now {
                    self.undo.pop();
                    self.drafted = None;
                }
            }
            _ => {
                let language = before.language;
                self.keep(before);
                self.drafted = Some((segment, language, was));
            }
        }
    }

    /// Somebody goes to another segment: what is typed after that is another change.
    pub fn draft_done(&mut self) {
        self.drafted = None;
    }

    /// Whether [`Self::undo`] has something to do.
    #[must_use]
    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    /// Takes back the last draft, registering, confirming, locking, joining or splitting since the project was opened. Gives
    /// one of the segments that are there again, or `None` when there was nothing to take back.
    ///
    /// # Errors
    /// When the project file cannot be written.
    pub fn undo(&mut self) -> Result<Option<SegmentId>> {
        self.drafted = None;
        let Some(changes) = self.undo.pop() else {
            return Ok(None);
        };
        let (tx, person) = self.change()?;
        // of a segment that was changed several times, only what was there before the first
        let mut first: HashMap<(i64, SegmentId), usize> = HashMap::new();
        for (i, before) in changes.iter().enumerate() {
            for (id, _) in &before.rows {
                first.entry((before.language, *id)).or_insert(i);
            }
        }
        for (i, before) in changes.iter().enumerate().rev() {
            let wanted = |id| first.get(&(before.language, id)) == Some(&i);
            before.restore(&tx, person, wanted)?;
        }
        tx.commit()?;
        let first = changes.first().and_then(|b| {
            // only an LQA error, without its segment's text
            let of_error = b.errors.first().and_then(|row| match row.get(1) {
                Some(Value::Integer(segment)) => Some(*segment),
                _ => None,
            });
            b.rows.first().map(|(id, _)| *id).or(of_error)
        });
        for before in &changes {
            for (id, _) in &before.rows {
                self.header_changed(*id, before.language)?;
            }
        }
        Ok(first)
    }
}
