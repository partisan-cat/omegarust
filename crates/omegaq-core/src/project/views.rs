// SPDX-License-Identifier: GPL-3.0-or-later
//! The views of a project: segments of several documents as one list. The segments stay in their documents; a view has
//! only their ids. Each person sees their own.

use std::collections::{HashMap, HashSet};

use rusqlite::{Connection, params};

use super::{DocumentId, Project, SegmentId, now, person_id};
use crate::{Error, Language, Result, view::Conditions};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct View {
    pub id: i64,
    pub name: String,
    pub conditions: Conditions,
    /// In the view's order. Some may not be there any more.
    pub segments: Vec<SegmentId>,
    /// Of their sources, when it was made.
    pub words: usize,
    /// When it was made, or made again.
    pub at: i64,
}

fn damaged<E>(_: E) -> Error {
    Error::new("project.damaged", &[&"views"])
}

fn ids(json: &str) -> Result<Vec<SegmentId>> {
    serde_json::from_str(json).map_err(damaged)
}

impl Project {
    /// The views of the person who works, the oldest first.
    ///
    /// # Errors
    /// When the language is not of the project, or the file cannot be read.
    pub fn views(&self, language: &Language) -> Result<Vec<View>> {
        let mut q = self.db.prepare_cached(
            "SELECT v.id, v.name, v.conditions, v.segments, v.words, v.made_at FROM views v \
             JOIN people p ON p.id = v.person WHERE v.language = ? AND p.name = ? ORDER BY v.id",
        )?;
        let mut rows = q.query(params![self.target(language)?, self.person])?;
        let mut out = Vec::new();
        while let Some(r) = rows.next()? {
            out.push(View {
                id: r.get(0)?,
                name: r.get(1)?,
                conditions: serde_json::from_str(&r.get::<_, String>(2)?).map_err(damaged)?,
                segments: ids(&r.get::<_, String>(3)?)?,
                words: usize::try_from(r.get::<_, i64>(4)?).unwrap_or_default(),
                at: r.get(5)?,
            });
        }
        Ok(out)
    }

    /// The name as it is kept, if it can be the one of a view. `but`: the view that has it already may keep it.
    fn view_name(&self, language: &Language, name: &str, but: Option<i64>) -> Result<String> {
        let name = name.trim();
        if name.is_empty() {
            return Err(Error::new("view.no_name", &[]));
        }
        let same = |v: &View| Some(v.id) != but && v.name.to_lowercase() == name.to_lowercase();
        if self.views(language)?.iter().any(same) {
            return Err(Error::new("view.name_taken", &[&name]));
        }
        Ok(name.to_owned())
    }

    /// Keeps a view for the person who works. Gives its id.
    ///
    /// # Errors
    /// When there is no segment, the name is empty or taken, or the file cannot be written.
    pub fn add_view(
        &mut self,
        language: &Language,
        name: &str,
        conditions: &Conditions,
        segments: &[SegmentId],
        words: usize,
    ) -> Result<i64> {
        if segments.is_empty() {
            return Err(Error::new("view.empty", &[]));
        }
        let name = self.view_name(language, name, None)?;
        let person = person_id(&self.db, &self.person)?;
        self.db.execute(
            "INSERT INTO views (language, person, name, conditions, segments, words, made_at) \
             VALUES (?, ?, ?, ?, ?, ?, ?)",
            params![
                self.target(language)?,
                person,
                name,
                serde_json::to_string(conditions).map_err(damaged)?,
                serde_json::to_string(segments).map_err(damaged)?,
                super::place(words),
                now()
            ],
        )?;
        Ok(self.db.last_insert_rowid())
    }

    /// Other segments for a view that is made again.
    ///
    /// # Errors
    /// When there is no segment, or the file cannot be written.
    pub fn renew_view(&mut self, id: i64, segments: &[SegmentId], words: usize) -> Result<()> {
        if segments.is_empty() {
            return Err(Error::new("view.empty", &[]));
        }
        self.db.execute(
            "UPDATE views SET segments = ?, words = ?, made_at = ? WHERE id = ?",
            params![
                serde_json::to_string(segments).map_err(damaged)?,
                super::place(words),
                now(),
                id
            ],
        )?;
        Ok(())
    }

    /// # Errors
    /// When the name is empty or taken, or the file cannot be written.
    pub fn rename_view(&mut self, language: &Language, id: i64, name: &str) -> Result<()> {
        let name = self.view_name(language, name, Some(id))?;
        self.db
            .execute("UPDATE views SET name = ? WHERE id = ?", params![name, id])?;
        Ok(())
    }

    /// Takes a view away. Its segments, and the work on them, stay in their documents.
    ///
    /// # Errors
    /// When the file cannot be written.
    pub fn remove_view(&mut self, id: i64) -> Result<()> {
        self.db.execute("DELETE FROM views WHERE id = ?", [id])?;
        Ok(())
    }

    /// The documents that segments are of.
    ///
    /// # Errors
    /// When the file cannot be read.
    pub fn documents_of(&self, segments: &[SegmentId]) -> Result<HashSet<DocumentId>> {
        let mut q = self.db.prepare_cached(
            "SELECT DISTINCT u.document FROM segments s JOIN units u ON u.id = s.unit \
             WHERE s.id IN (SELECT value FROM json_each(?))",
        )?;
        let ids = serde_json::to_string(segments).map_err(damaged)?;
        let rows = q.query_map([ids], |r| r.get(0))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// The segments of a language that a step has confirmed.
    ///
    /// # Errors
    /// When the language is not of the project, or the file cannot be read.
    pub fn confirmed_at(
        &self,
        language: &Language,
        step: crate::workflow::Step,
    ) -> Result<HashSet<SegmentId>> {
        let by = step as usize + 1;
        let mut q = self.db.prepare_cached(&format!(
            "SELECT segment FROM translations WHERE language = ? AND by{by} IS NOT NULL"
        ))?;
        let rows = q.query_map([self.target(language)?], |r| r.get(0))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// The segments that somebody has translated or confirmed in a language: whether there is a text, and which steps have
    /// confirmed it. Without reading the segments themselves, which takes long in a large project.
    ///
    /// # Errors
    /// When the language is not of the project, or the file cannot be read.
    pub fn standing(&self, language: &Language) -> Result<HashMap<SegmentId, (bool, [bool; 3])>> {
        let mut q = self.db.prepare_cached(
            "SELECT segment, coalesce(draft, text), by1 IS NOT NULL, by2 IS NOT NULL, by3 IS NOT NULL \
             FROM translations WHERE language = ?",
        )?;
        let rows = q.query_map([self.target(language)?], |r| {
            let text = r.get_ref(1)?.as_str_or_null()?;
            let has_text = text.is_some_and(|t| !t.trim().is_empty());
            Ok((r.get(0)?, (has_text, [r.get(2)?, r.get(3)?, r.get(4)?])))
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }
}

/// After joining or splitting: the new segments are in the views where the old ones were.
pub(super) fn in_views(
    tx: &Connection,
    language: i64,
    old: &[SegmentId],
    new: &[SegmentId],
) -> Result<()> {
    let mut q = tx.prepare_cached("SELECT id, segments FROM views WHERE language = ?")?;
    let rows = q.query_map([language], |r| Ok((r.get(0)?, r.get(1)?)))?;
    let all: Vec<(i64, String)> = rows.collect::<rusqlite::Result<_>>()?;
    for (id, json) in all {
        let mut segments = ids(&json)?;
        let Some(at) = segments.iter().position(|s| old.contains(s)) else {
            continue;
        };
        segments.splice(at..=at, new.iter().copied());
        let mut place = 0;
        segments.retain(|s| {
            place += 1;
            (at + 1..=at + new.len()).contains(&place) || !old.contains(s)
        });
        tx.prepare_cached("UPDATE views SET segments = ? WHERE id = ?")?
            .execute(params![
                serde_json::to_string(&segments).map_err(damaged)?,
                id
            ])?;
    }
    Ok(())
}
