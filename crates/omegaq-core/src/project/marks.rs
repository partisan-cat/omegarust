// SPDX-License-Identifier: GPL-3.0-or-later
//! Marking tags in a document that is already in the project.

use std::collections::HashMap;

use rusqlite::{Connection, params};
use serde::{Deserialize, Serialize};

use super::{DocumentId, Origin, Project, edit::Entry, from_place, now, place, tags_of, text_from};
use crate::{
    Error, Result, TagKind, Text,
    formats::{Mark, Options, Rule, is_header},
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
        self.at_home()?;
        let mut options = self.options(document)?;
        if options.marks == rules {
            return Ok(());
        }
        options.marks = rules.to_vec();
        let patterns = options.rules()?;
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
        self.forget_undo();
        Ok(())
    }
}

/// What was taken out of translations, or would be.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct TakenOut {
    pub tags: usize,
    /// In so many translations.
    pub segments: usize,
    /// So many locked ones have some too, and keep them.
    pub locked: usize,
}

impl Project {
    /// Takes what rules have marked out of the translations of a document, in every language, and turns its rules
    /// off. Confirmations stay, since nobody has translated anything; what is locked stays as it is. With `only_count`
    /// nothing changes.
    ///
    /// # Errors
    /// When the file cannot be read or written.
    pub fn take_out_marks(&mut self, document: DocumentId, only_count: bool) -> Result<TakenOut> {
        self.at_home()?;
        // the segment and the language, the translation and the draft, whether it is locked
        type Row = ([i64; 2], [Option<Text>; 2], bool);
        let found: Vec<Row> = {
            let mut q = self.db.prepare(
                "SELECT t.segment, t.language, t.text, t.tags, t.draft, t.draft_tags, t.locked, u.key \
                 FROM translations t JOIN segments s ON s.id = t.segment JOIN units u ON u.id = s.unit \
                 WHERE u.document = ? AND (t.tags IS NOT NULL OR t.draft_tags IS NOT NULL)",
            )?;
            let mut rows = q.query([document])?;
            let mut out = Vec::new();
            while let Some(r) = rows.next()? {
                let of = |at: usize| -> Result<Option<Text>> {
                    let there: Option<String> = r.get(at)?;
                    there.map(|_| text(r, at)).transpose()
                };
                if !is_header(&r.get::<_, String>(7)?) {
                    out.push(([r.get(0)?, r.get(1)?], [of(2)?, of(4)?], r.get(6)?));
                }
            }
            out
        };
        let marks = |t: Option<&Text>| {
            let tags = t.map(Text::tags).unwrap_or_default().iter();
            tags.filter(|t| t.kind == TagKind::Marked && !t.is_break())
                .count()
        };
        let mut out = TakenOut::default();
        let mut rules = self.options(document)?.marks;
        for rule in &mut rules {
            rule.on = false;
        }
        self.together(|p| {
            for ([segment, language], [translation, draft], locked) in found {
                let n = marks(draft.as_ref().or(translation.as_ref()));
                if n + marks(translation.as_ref()) == 0 {
                    continue;
                }
                if locked {
                    out.locked += 1;
                    continue;
                }
                out.tags += n;
                out.segments += 1;
                if only_count {
                    continue;
                }
                let (tx, person) = p.change()?;
                let left = |t: &Option<Text>| t.as_ref().map(Text::without_marks);
                let (new, new_draft) = (left(&translation), left(&draft));
                let columns = |t: &Option<Text>| {
                    let tags = t.as_ref().and_then(tags_of);
                    (t.as_ref().map(|t| t.chars().to_owned()), tags)
                };
                let ((chars, tags), (draft_chars, draft_tags)) =
                    (columns(&new), columns(&new_draft));
                tx.prepare_cached(
                    "UPDATE translations SET text = ?, tags = ?, draft = ?, draft_tags = ?, \
                     origin = CASE WHEN text IS NULL THEN origin ELSE ? END, changed_by = ?, changed_at = ?, \
                     version = version + 1 WHERE segment = ? AND language = ?",
                )?
                .execute(params![
                    chars,
                    tags,
                    draft_chars,
                    draft_tags,
                    Origin::Program.name(),
                    person,
                    now(),
                    segment,
                    language
                ])?;
                if new != translation {
                    Entry {
                        segment,
                        language,
                        person,
                        what: "text",
                        role: None,
                        text: new.as_ref(),
                    }
                    .write(&tx)?;
                }
                tx.commit()?;
            }
            if !only_count {
                p.set_marks(document, &rules)?;
            }
            Ok(())
        })?;
        Ok(out)
    }

    /// The same for several documents, all of them or none.
    ///
    /// # Errors
    /// As [`Self::take_out_marks`].
    pub fn take_out_of(&mut self, documents: &[DocumentId], only_count: bool) -> Result<TakenOut> {
        let mut all = TakenOut::default();
        self.together(|p| {
            for d in documents {
                let one = p.take_out_marks(*d, only_count)?;
                all.tags += one.tags;
                all.segments += one.segments;
                all.locked += one.locked;
            }
            Ok(())
        })?;
        Ok(all)
    }
}

fn text(r: &rusqlite::Row<'_>, at: usize) -> Result<Text> {
    text_from(r.get(at)?, r.get::<_, Option<String>>(at + 1)?.as_deref())
}

fn mark_unit(tx: &Connection, unit: i64, old: &Text, rules: &[Rule]) -> Result<()> {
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
