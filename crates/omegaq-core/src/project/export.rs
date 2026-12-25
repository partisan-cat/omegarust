// SPDX-License-Identifier: GPL-3.0-or-later
//! The translated document.

use std::collections::HashMap;

use rusqlite::params;

use super::{DocumentId, Origin, Project, Segment, from_place, text_from};
use crate::{
    Error, Language, Result, Text,
    formats::{Change, Changes, Format, Options},
    segmentation::between,
    workflow::Step,
};

/// What the export needs of a unit.
struct Unit {
    key: String,
    source: Text,
    cut: bool,
    /// The file has a translation of it, and whether its segments got it, not as a guess.
    file: Option<(Text, bool)>,
}

impl Project {
    /// The document with its registered translations in it. Drafts are not. Paragraphs that nobody worked on stay as
    /// they are in the file; if that is all of them, the file is the same to the last byte.
    ///
    /// # Errors
    /// When there is no such document or language, or the document's encoding has no room for a character.
    pub fn export(&self, document: DocumentId, language: &Language) -> Result<Vec<u8>> {
        let target = self.target(language)?;
        let (format, options, bytes) = self.db.query_row(
            "SELECT format, options, bytes FROM documents WHERE id = ?",
            [document],
            |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, Vec<u8>>(2)?,
                ))
            },
        )?;
        let format = Format::from_name(&format)?;
        let options: Options = serde_json::from_str(&options)
            .map_err(|_| Error::new("project.damaged", &[&"options"]))?;

        let units = self.units(document, target)?;
        let places = self.places(document)?;
        let segments = self.segments(document, language)?;
        let mut changes = Changes::new();
        for of_unit in segments.chunk_by(|a, b| a.unit == b.unit) {
            let Some(unit) = of_unit.first().and_then(|s| units.get(&s.unit)) else {
                continue;
            };
            if let Some(change) = change(unit, of_unit, &places, &self.source, language) {
                changes.insert(unit.key.clone(), change);
            }
        }
        format.write(&bytes, &options, language, &changes)
    }

    fn units(&self, document: DocumentId, target: i64) -> Result<HashMap<i64, Unit>> {
        let mut q = self.db.prepare_cached(
            "SELECT u.id, u.key, u.source, u.tags, u.cut, f.text, f.tags, f.placed AND NOT f.fuzzy FROM units u \
             LEFT JOIN file_translations f ON f.unit = u.id AND f.language = ? WHERE u.document = ?",
        )?;
        let mut rows = q.query(params![target, document])?;
        let mut out = HashMap::new();
        while let Some(r) = rows.next()? {
            let source = text_from(r.get(2)?, r.get::<_, Option<String>>(3)?.as_deref())?;
            let file = match r.get::<_, Option<String>>(5)? {
                Some(chars) => Some((
                    text_from(chars, r.get::<_, Option<String>>(6)?.as_deref())?,
                    r.get(7)?,
                )),
                None => None,
            };
            out.insert(
                r.get(0)?,
                Unit {
                    key: r.get(1)?,
                    source,
                    cut: r.get(4)?,
                    file,
                },
            );
        }
        Ok(out)
    }

    /// Where each segment is in its unit.
    fn places(&self, document: DocumentId) -> Result<HashMap<i64, (usize, usize)>> {
        let mut q = self.db.prepare_cached(
            "SELECT s.id, s.first, s.last FROM segments s JOIN units u ON u.id = s.unit WHERE u.document = ?",
        )?;
        let rows = q.query_map([document], |r| {
            Ok((r.get(0)?, (from_place(r.get(1)?), from_place(r.get(2)?))))
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }
}

/// The unit's translation, if somebody worked on it.
fn change(
    unit: &Unit,
    segments: &[Segment],
    places: &HashMap<i64, (usize, usize)>,
    source: &Language,
    target: &Language,
) -> Option<Change> {
    let complete = segments.iter().all(|s| s.translation.is_some());
    let level = Step::ALL
        .into_iter()
        .filter(|&step| segments.iter().all(|s| s.confirmations().has(step)))
        .map(|step| step as u8 + 1)
        .max()
        .unwrap_or_default();
    let as_in_file = segments
        .iter()
        .all(|s| s.translation.is_none() || s.origin == Some(Origin::File));
    let was_placed = unit.file.as_ref().is_some_and(|(_, placed)| *placed);
    if unit.cut {
        let parts: Vec<Option<Text>> = segments.iter().map(|s| s.translation.clone()).collect();
        let worked = parts.iter().any(Option::is_some) || was_placed;
        return (worked && !(as_in_file && level == 0)).then_some(Change {
            parts,
            complete,
            level,
        });
    }
    if segments.iter().all(|s| s.translation.is_none()) {
        // it had one, and somebody took it out
        return was_placed.then(|| Change {
            parts: vec![None],
            complete: false,
            level: 0,
        });
    }
    if as_in_file && complete {
        // confirmed as it was: the same characters, also between the sentences
        return unit
            .file
            .as_ref()
            .filter(|_| level > 0)
            .map(|(text, _)| Change {
                parts: vec![Some(text.clone())],
                complete,
                level,
            });
    }
    let mut whole = Text::default();
    let mut at = 0;
    for s in segments {
        let &(first, last) = places.get(&s.id)?;
        let space = unit.source.slice(at..first);
        if at == 0 {
            whole.push_text(&space);
        } else {
            whole.push_str(between(space.chars(), source, target));
        }
        // a sentence still to be translated stays in the source language
        whole.push_text(s.translation.as_ref().unwrap_or(&s.source));
        at = last;
    }
    whole.push_text(&unit.source.slice(at..unit.source.chars().len()));
    Some(Change {
        parts: vec![Some(whole)],
        complete,
        level,
    })
}
