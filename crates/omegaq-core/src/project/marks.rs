// SPDX-License-Identifier: GPL-3.0-or-later
//! Marking tags in a document that is already in the project.

use std::collections::HashMap;

use rusqlite::{Connection, params};

use super::{DocumentId, Project, from_place, place, tags_of, text_from};
use crate::{
    Error, Result, Text,
    formats::{Mark, Options, is_header, marks},
    segmentation::Pattern,
};

impl Project {
    /// How a document is read.
    ///
    /// # Errors
    /// When there is no such document, or the file cannot be read.
    pub fn options(&self, document: DocumentId) -> Result<Options> {
        let options: String = self.db.query_row(
            "SELECT options FROM documents WHERE id = ?",
            [document],
            |r| r.get(0),
        )?;
        serde_json::from_str(&options).map_err(|_| Error::new("project.damaged", &[&"options"]))
    }

    /// Marks tags in a document's texts by these rules, and no more by the ones it had. Sources, translations and
    /// drafts keep their characters, segments their places and confirmations. What was done before cannot be taken
    /// back any more, since it has the old tags.
    ///
    /// # Errors
    /// When a rule is not valid, or the file cannot be written.
    pub fn set_marks(&mut self, document: DocumentId, rules: &[Mark]) -> Result<()> {
        let mut options = self.options(document)?;
        if options.marks == rules {
            return Ok(());
        }
        let patterns = marks::compile(rules)?;
        options.marks = rules.to_vec();
        let (tx, _) = self.change()?;
        tx.execute(
            "UPDATE documents SET options = ? WHERE id = ?",
            params![
                serde_json::to_string(&options).unwrap_or_default(),
                document
            ],
        )?;
        let units: Vec<(i64, String, Text)> = {
            let mut q =
                tx.prepare_cached("SELECT id, key, source, tags FROM units WHERE document = ?")?;
            let mut rows = q.query([document])?;
            let mut out = Vec::new();
            while let Some(r) = rows.next()? {
                out.push((r.get(0)?, r.get(1)?, text(r, 2)?));
            }
            out
        };
        for (unit, key, source) in units {
            if !is_header(&key) {
                mark_unit(&tx, unit, &source, &patterns)?;
            }
        }
        tx.commit()?;
        self.undo.clear();
        Ok(())
    }
}

fn text(r: &rusqlite::Row<'_>, at: usize) -> Result<Text> {
    text_from(r.get(at)?, r.get::<_, Option<String>>(at + 1)?.as_deref())
}

fn mark_unit(tx: &Connection, unit: i64, old: &Text, rules: &[Pattern]) -> Result<()> {
    let segments: Vec<(i64, usize, usize)> = tx
        .prepare_cached("SELECT id, first, last FROM segments WHERE unit = ?")?
        .query_map([unit], |r| {
            Ok((r.get(0)?, from_place(r.get(1)?), from_place(r.get(2)?)))
        })?
        .collect::<rusqlite::Result<_>>()?;
    let mut cuts: Vec<usize> = segments.iter().flat_map(|&(_, a, b)| [a, b]).collect();
    cuts.sort_unstable();
    cuts.dedup();
    let (source, places) = old.marked(rules, &cuts);
    if source != *old {
        tx.prepare_cached("UPDATE units SET source = ?, tags = ? WHERE id = ?")?
            .execute(params![source.chars(), tags_of(&source), unit])?;
        let new: HashMap<usize, usize> = cuts.into_iter().zip(places).collect();
        let moved = |at: usize| place(new.get(&at).copied().unwrap_or(at));
        for &(id, first, last) in &segments {
            tx.prepare_cached("UPDATE segments SET first = ?, last = ? WHERE id = ?")?
                .execute(params![moved(first), moved(last), id])?;
        }
    }
    // the translations' marks have the numbers of the source's
    let again = |t: &Text| t.marked(rules, &[]).0.marks_like(&source);
    for (columns, table) in [
        (["text", "tags"], "file_translations"),
        (["text", "tags"], "translations"),
        (["draft", "draft_tags"], "translations"),
    ] {
        let [chars, tags] = columns;
        let (id, whose) = match table {
            "translations" => (
                "segment",
                "segment IN (SELECT id FROM segments WHERE unit = ?)",
            ),
            _ => ("unit", "unit = ?"),
        };
        let found: Vec<(i64, i64, Text)> = {
            let mut q = tx.prepare_cached(&format!(
                "SELECT {id}, language, {chars}, {tags} FROM {table} WHERE {chars} IS NOT NULL AND {whose}"
            ))?;
            let mut rows = q.query([unit])?;
            let mut out = Vec::new();
            while let Some(r) = rows.next()? {
                out.push((r.get(0)?, r.get(1)?, text(r, 2)?));
            }
            out
        };
        for (row, language, old) in found {
            let new = again(&old);
            if new != old {
                tx.prepare_cached(&format!(
                    "UPDATE {table} SET {chars} = ?, {tags} = ? WHERE {id} = ? AND language = ?"
                ))?
                .execute(params![new.chars(), tags_of(&new), row, language])?;
            }
        }
    }
    Ok(())
}
