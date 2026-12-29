// SPDX-License-Identifier: GPL-3.0-or-later
//! The translated document.

use std::{cell::RefCell, collections::HashMap};

use rusqlite::params;

use super::{DocumentId, Origin, Project, Segment, from_place, text_from};
use crate::{
    Error, Language, Result, Text,
    formats::{Change, Changes, Format},
    pseudo::{Maker, Pseudo},
    segmentation::between,
    workflow::Step,
};

/// What is written where a segment is translated and nobody has confirmed it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Unconfirmed {
    /// The translation it has now, also one that was only typed.
    #[default]
    Translation,
    /// Nothing, as if it was not translated: the source stays. Translations that were in the file and that nobody
    /// changed stay as they are.
    Source,
}

/// A segment whose pseudo-translation is longer than it may be.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TooLong {
    pub document: String,
    /// The segment's number in its document, from 1.
    pub number: usize,
    pub language: Language,
    pub source: Text,
    pub length: usize,
    pub most: u32,
}

/// What the export needs of a unit.
struct Unit {
    key: String,
    source: Text,
    cut: bool,
    /// The file has a translation of it, and whether its segments got it, not as a guess.
    file: Option<(Text, bool)>,
}

impl Project {
    /// The document with its translations in it. Paragraphs that nobody worked on stay as they are in the file; if
    /// that is all of them, the file is the same to the last byte.
    ///
    /// # Errors
    /// When there is no such document or language, or the document's encoding has no room for a character.
    pub fn export(
        &self,
        document: DocumentId,
        language: &Language,
        unconfirmed: Unconfirmed,
    ) -> Result<Vec<u8>> {
        self.export_together(document, std::slice::from_ref(language), unconfirmed)
    }

    /// The document with the translations into all of these languages in it: a table with a column for each.
    ///
    /// # Errors
    /// As [`Self::export`]; and for more than one language when the document has no place for them.
    pub fn export_together(
        &self,
        document: DocumentId,
        languages: &[Language],
        unconfirmed: Unconfirmed,
    ) -> Result<Vec<u8>> {
        self.write(document, languages, unconfirmed, |language| {
            self.segments(document, language)
        })
    }

    /// The document with made-up translations of all its texts, and the ones that are longer than they may be. Nothing
    /// in the project changes.
    ///
    /// # Errors
    /// As [`Self::export_together`].
    pub fn pseudo(
        &self,
        document: DocumentId,
        languages: &[Language],
        how: Pseudo,
    ) -> Result<(Vec<u8>, Vec<TooLong>)> {
        let maker = Maker::new(how)?;
        let mut documents = self.documents()?.into_iter();
        let name = documents.find(|d| d.id == document);
        let name = name.map(|d| d.name).unwrap_or_default();
        let too_long = RefCell::new(Vec::new());
        let bytes = self.write(document, languages, Unconfirmed::Translation, |language| {
            let mut segments = self.segments(document, language)?;
            for (i, s) in segments.iter_mut().enumerate() {
                (s.draft, s.origin, s.confirmed) = (None, None, [None, None, None]);
                // it says how many plural forms there are, and must stay true
                if s.header {
                    s.translation = None;
                    continue;
                }
                let new = maker.of(&s.source);
                let length = new.length();
                let most = s
                    .max_length
                    .filter(|&m| usize::try_from(m).is_ok_and(|m| length > m));
                if let Some(most) = most {
                    too_long.borrow_mut().push(TooLong {
                        document: name.clone(),
                        number: i + 1,
                        language: language.clone(),
                        source: s.source.clone(),
                        length,
                        most,
                    });
                }
                s.translation = Some(new);
            }
            Ok(segments)
        })?;
        Ok((bytes, too_long.into_inner()))
    }

    /// The document with these segments in it.
    fn write(
        &self,
        document: DocumentId,
        languages: &[Language],
        unconfirmed: Unconfirmed,
        segments: impl Fn(&Language) -> Result<Vec<Segment>>,
    ) -> Result<Vec<u8>> {
        self.at_home()?;
        let options = self.options(document)?;
        let (format, bytes) = self.db.query_row(
            "SELECT format, bytes FROM documents WHERE id = ?",
            [document],
            |r| Ok((r.get::<_, String>(0)?, r.get::<_, Vec<u8>>(1)?)),
        )?;
        let format = Format::from_name(&format)?;
        if languages.len() > 1 && !format.holds_all(&options) {
            return Err(Error::new("export.one", &[]));
        }
        languages.iter().try_fold(bytes, |bytes, language| {
            let changes =
                self.changes(document, format, language, segments(language)?, unconfirmed)?;
            format.write(&bytes, &options, language, &changes)
        })
    }

    /// Whether one file can hold the document in all languages.
    ///
    /// # Errors
    /// When there is no such document.
    pub fn holds_all(&self, document: DocumentId) -> Result<bool> {
        let format: String = self.db.query_row(
            "SELECT format FROM documents WHERE id = ?",
            [document],
            |r| r.get(0),
        )?;
        Ok(Format::from_name(&format)?.holds_all(&self.options(document)?))
    }

    fn changes(
        &self,
        document: DocumentId,
        format: Format,
        language: &Language,
        mut segments: Vec<Segment>,
        unconfirmed: Unconfirmed,
    ) -> Result<Changes> {
        let target = self.target(language)?;
        let units = self.units(document, target)?;
        let places = self.places(document)?;
        let levels = format.has_levels();
        for s in &mut segments {
            let guess = units.get(&s.unit).and_then(|u| u.file.as_ref());
            as_exported(s, guess.map(|(text, _)| text), unconfirmed);
        }
        let mut changes = Changes::new();
        for of_unit in segments.chunk_by(|a, b| a.unit == b.unit) {
            let Some(unit) = of_unit.first().and_then(|s| units.get(&s.unit)) else {
                continue;
            };
            if let Some(change) = change(unit, of_unit, &places, levels, &self.source, language) {
                changes.insert(unit.key.clone(), change);
            }
        }
        Ok(changes)
    }

    /// The source and the translation of whole units, with these segments, as they are in a file.
    pub(super) fn whole_texts(
        &self,
        document: DocumentId,
        language: &Language,
        segments: &[Segment],
    ) -> Result<HashMap<i64, (String, String)>> {
        let units = self.units(document, self.target(language)?)?;
        let places = self.places(document)?;
        let mut out = HashMap::new();
        for of_unit in segments.chunk_by(|a, b| a.unit == b.unit) {
            let Some((id, unit)) = of_unit
                .first()
                .and_then(|s| Some((s.unit, units.get(&s.unit)?)))
            else {
                continue;
            };
            let new = change(unit, of_unit, &places, false, &self.source, language);
            let text = match new {
                Some(new) => new.parts.iter().flatten().map(Text::written).collect(),
                None => unit
                    .file
                    .as_ref()
                    .map_or_else(String::new, |(t, _)| t.written()),
            };
            out.insert(id, (unit.source.written(), text));
        }
        Ok(out)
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

/// Leaves in a segment the translation that goes in the file.
fn as_exported(s: &mut Segment, file: Option<&Text>, unconfirmed: Unconfirmed) {
    let confirmed = s.confirmed.iter().any(Option::is_some);
    match unconfirmed {
        Unconfirmed::Translation => {
            // a guess of the file that nobody touched stays the guess it is there
            let draft = s.draft.take().filter(|d| {
                let guess = s.translation.is_none() && s.origin == Some(Origin::File);
                !(guess && file.is_some_and(|f| f.chars().contains(d.chars())))
            });
            if let Some(draft) = draft.filter(|d| s.translation.as_ref() != Some(d)) {
                s.translation = Some(draft).filter(|d| !d.is_empty());
                s.origin = Some(Origin::Typed);
                s.confirmed = [None, None, None];
            }
        }
        Unconfirmed::Source => {
            s.draft = None;
            if !confirmed && s.origin != Some(Origin::File) {
                s.translation = None;
            }
        }
    }
}

/// The unit's translation, if somebody worked on it.
fn change(
    unit: &Unit,
    segments: &[Segment],
    places: &HashMap<i64, (usize, usize)>,
    levels: bool,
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
    let by = usize::from(level)
        .checked_sub(1)
        .and_then(|step| segments.first()?.confirmed[step].as_ref())
        .map(|c| c.by.clone())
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
            by,
            more: Vec::new(),
        });
    }
    if segments.iter().all(|s| s.translation.is_none()) {
        // it had one, and somebody took it out
        return was_placed.then(|| Change {
            parts: vec![None],
            complete: false,
            level: 0,
            by,
            more: Vec::new(),
        });
    }
    if as_in_file && complete {
        // confirmed as it was: the same characters, also between the sentences
        return unit
            .file
            .as_ref()
            .filter(|_| level > 0 || levels)
            .map(|(text, _)| Change {
                parts: vec![Some(text.clone())],
                complete,
                level,
                by,
                more: Vec::new(),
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
        by,
        more: Vec::new(),
    })
}
