// SPDX-License-Identifier: GPL-3.0-or-later
//! Documents: put in a project, and listed.

use std::{borrow::Cow, collections::BTreeMap, path::Path};

use rusqlite::{Connection, OptionalExtension as _, params};
use serde::{Deserialize, Serialize};

use super::{DocumentId, Project, now, person_id, place, tags_of};
use crate::{
    Error, Language, Result, Text,
    formats::{Contents, Format, Options, Unit, forms::is_shown},
    segmentation::{self, OwnRules, Rules},
};

/// How a document's paragraphs are cut into segments.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Cutting {
    /// By the project's sentence rules.
    #[default]
    Sentences,
    /// Not at all: a segment for each paragraph.
    Paragraphs,
    /// By rules of its own, the contents of an SRX file. They are kept in the project under this name.
    Rules { name: String, srx: String },
    /// By rules that somebody made for these documents.
    Own(OwnRules),
}

/// What came in with a document.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Added {
    pub id: DocumentId,
    /// Paragraphs, entries or cells.
    pub units: usize,
    pub segments: usize,
    /// The language the file says it is written in, when it is not the project's.
    pub other_source: Option<Language>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Document {
    pub id: DocumentId,
    pub name: String,
    pub format: Format,
}

impl Project {
    /// Puts a file in the project, with the translations it has.
    ///
    /// # Errors
    /// When the format is unknown, the file is not valid, or there is a document of that name. The project is then as
    /// it was.
    pub fn add_document(
        &mut self,
        name: &str,
        bytes: &[u8],
        options: &Options,
        cutting: &Cutting,
    ) -> Result<Added> {
        self.at_home()?;
        let format = Format::of(Path::new(name), bytes)
            .ok_or_else(|| Error::new("document.format", &[&name]))?;
        // what is guessed now is kept, so that the file is always read the same way
        let to: Vec<Language> = self.targets.iter().map(|(_, l)| l.clone()).collect();
        let options = &format.settled(bytes, options, &self.source, &to)?;
        let contents = format.read(bytes, options)?;
        if self.document(name)?.is_some() {
            return Err(Error::new("document.twice", &[&name]));
        }

        // everything that can fail for the rules, before the project is touched
        let rules_id = self.rules_for(cutting)?;
        let source = self.source.clone();
        let source_rules = rules_id.map(|id| self.rules(id, &source)).transpose()?;
        let mut targets = Vec::new();
        for (id, language) in self.targets.clone() {
            let takes = self.takes(&contents, &language);
            let rules = match rules_id {
                Some(r) if takes => Some(self.rules(r, &language)?),
                _ => None,
            };
            let forms = format.plural_forms(bytes, options, None, &language)?;
            targets.push((id, takes, rules, forms));
        }

        let targets_of = self.targets.clone();
        let (tx, person) = self.change()?;
        tx.execute(
            "INSERT INTO documents (name, format, options, rules, added_at, added_by, bytes) VALUES (?, ?, ?, ?, ?, ?, ?)",
            params![
                name,
                format.name(),
                serde_json::to_string(options).unwrap_or_default(),
                rules_id,
                now(),
                person,
                bytes
            ],
        )?;
        let id = tx.last_insert_rowid();
        for (language, _, _, forms) in &targets {
            tx.execute(
                "INSERT INTO document_languages VALUES (?, ?, ?)",
                params![id, language, forms],
            )?;
        }
        let mut segments = 0;
        let mut counted = 0;
        for (position, unit) in contents.units.iter().enumerate() {
            let shown = targets
                .iter()
                .any(|(.., forms)| is_shown(unit.form, *forms));
            let ranges = cut_source(unit, source_rules.as_deref());
            if ranges.is_empty() {
                continue;
            }
            let unit_id = put_unit(&tx, id, position, unit)?;
            let mut ids = Vec::with_capacity(ranges.len());
            for range in &ranges {
                tx.prepare_cached(
                    "INSERT INTO segments (unit, first, last, shared) VALUES (?, ?, ?, 1)",
                )?
                .execute(params![
                    unit_id,
                    place(range.start),
                    place(range.end)
                ])?;
                ids.push(tx.last_insert_rowid());
            }
            if shown {
                counted += 1;
                segments += ids.len();
            }

            for (language, takes, rules, _) in &targets {
                let code = targets_of.iter().find(|(id, _)| id == language);
                let Some((_, code)) = code.filter(|_| *takes) else {
                    continue;
                };
                let place = Place {
                    unit: unit_id,
                    segments: &ids,
                    language: *language,
                };
                let unit = cut_like(unit, code, targets_of.len() > 1);
                put_translations(&tx, &unit, &place, rules.as_deref())?;
            }
        }
        tx.commit()?;
        Ok(Added {
            id,
            units: counted,
            segments,
            other_source: contents.source_language.filter(|l| !l.same_base(&source)),
        })
    }

    /// Whether the file's translations are for this language.
    pub(super) fn takes(&self, contents: &Contents, target: &Language) -> bool {
        // a table says for each translation which language it is
        if contents.units.iter().any(|u| !u.targets.is_empty()) {
            return true;
        }
        match &contents.target_language {
            // es-AR goes to es-AR if the project has it, else to every Spanish
            Some(l) if self.targets.iter().any(|(_, t)| t == l) => l == target,
            Some(l) => l.same_base(target),
            // the file does not say, so only when there is no doubt
            None => self.targets.len() == 1,
        }
    }

    /// The id of the rules, which are put in the project if they are new.
    fn rules_for(&mut self, cutting: &Cutting) -> Result<Option<i64>> {
        let own;
        let (name, srx) = match cutting {
            Cutting::Own(rules) if rules.is_empty() => ("default", None),
            Cutting::Own(rules) => {
                own = (rules.name(), rules.srx()?);
                (own.0.as_str(), Some(&own.1))
            }
            Cutting::Paragraphs => return Ok(None),
            Cutting::Sentences => ("default", None),
            Cutting::Rules { name, srx } => (name.as_str(), Some(srx)),
        };
        let found: Option<(i64, String)> = self
            .db
            .query_row("SELECT id, srx FROM rules WHERE name = ?", [name], |r| {
                Ok((r.get(0)?, r.get(1)?))
            })
            .optional()?;
        match (found, srx) {
            (Some((id, _)), None) => Ok(Some(id)),
            (Some((id, old)), Some(new)) if old == *new => Ok(Some(id)),
            (Some(_), Some(_)) => Err(Error::new("rules.twice", &[&name])),
            (None, Some(srx)) => {
                // refused here if they are not valid
                segmentation::RulesFile::read(srx)?.for_language(&self.source)?;
                if let Cutting::Own(rules) = cutting {
                    // as they were made, since an SRX file does not say it
                    let mut all = self.own_rules()?;
                    all.insert(name.to_owned(), rules.clone());
                    let json = serde_json::to_string(&all).unwrap_or_default();
                    self.set_value("cuts", &json)?;
                }
                self.db.execute(
                    "INSERT INTO rules (name, srx) VALUES (?, ?)",
                    params![name, srx],
                )?;
                Ok(Some(self.db.last_insert_rowid()))
            }
            (None, None) => Err(Error::new("project.damaged", &[&"rules"])),
        }
    }

    fn own_rules(&self) -> Result<BTreeMap<String, OwnRules>> {
        self.value("cuts")?.map_or_else(
            || Ok(BTreeMap::new()),
            |json| {
                serde_json::from_str(&json).map_err(|_| Error::new("project.damaged", &[&"cuts"]))
            },
        )
    }

    /// The rules of one's own that a document was cut by; `None` when it was not cut at all.
    ///
    /// # Errors
    /// When there is no such document, or the file cannot be read.
    pub fn cutting(&self, document: DocumentId) -> Result<Option<OwnRules>> {
        let name: Option<String> = self.db.query_row(
            "SELECT r.name FROM documents d LEFT JOIN rules r ON r.id = d.rules WHERE d.id = ?",
            [document],
            |r| r.get(0),
        )?;
        let Some(name) = name else {
            return Ok(None);
        };
        Ok(Some(self.own_rules()?.remove(&name).unwrap_or_default()))
    }

    /// The documents, in the order they came in.
    ///
    /// # Errors
    /// When the project file cannot be read.
    pub fn documents(&self) -> Result<Vec<Document>> {
        let mut q = self.db.prepare_cached(
            "SELECT id, name, format FROM documents WHERE removed IS NULL ORDER BY id",
        )?;
        let mut rows = q.query([])?;
        let mut out = Vec::new();
        while let Some(r) = rows.next()? {
            out.push(Document {
                id: r.get(0)?,
                name: r.get(1)?,
                format: Format::from_name(&r.get::<_, String>(2)?)?,
            });
        }
        Ok(out)
    }

    /// The document with a name.
    ///
    /// # Errors
    /// When the project file cannot be read.
    pub fn document(&self, name: &str) -> Result<Option<Document>> {
        Ok(self.documents()?.into_iter().find(|d| d.name == name))
    }
}

/// A new unit of a document. Gives its id.
pub(super) fn put_unit(
    tx: &Connection,
    document: DocumentId,
    position: usize,
    unit: &Unit,
) -> Result<i64> {
    tx.prepare_cached(
        "INSERT INTO units (document, position, key, name, context, form, source, tags, previous, notes, \
         max_length, cut, look, room) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
    )?
    .execute(params![
        document,
        place(position),
        unit.key,
        unit.id,
        unit.context,
        unit.form,
        unit.source.chars(),
        tags_of(&unit.source),
        unit.previous,
        (!unit.notes.is_empty()).then(|| serde_json::to_string(&unit.notes).unwrap_or_default()),
        unit.max_length,
        !unit.parts.is_empty(),
        (!unit.face.is_plain()).then(|| unit.face.names()),
        (!unit.room.is_empty()).then(|| serde_json::to_string(&unit.room).unwrap_or_default())
    ])?;
    Ok(tx.last_insert_rowid())
}

/// Where a unit's translation into a language goes.
pub(super) struct Place<'a> {
    pub unit: i64,
    pub segments: &'a [i64],
    pub language: i64,
}

/// A row of a table with the translation into this language only; every other unit as it is.
pub(super) fn cut_like<'a>(unit: &'a Unit, language: &Language, several: bool) -> Cow<'a, Unit> {
    if unit.targets.is_empty() {
        return Cow::Borrowed(unit);
    }
    let of = |l: &Option<Language>| l.as_ref().map_or(!several, |l| l == language);
    let target = unit.targets.iter().find(|(l, _)| of(l));
    Cow::Owned(Unit {
        target: target.map(|(_, t)| t.clone()),
        ..unit.clone()
    })
}

/// Puts the translation of a unit that was in the file in its segments. Says how many got one.
pub(super) fn put_translations(
    tx: &Connection,
    unit: &Unit,
    place: &Place<'_>,
    rules: Option<&Rules>,
) -> Result<usize> {
    let Some((whole, parts)) = translations(unit, place.segments.len(), rules) else {
        return Ok(0);
    };
    tx.prepare_cached("INSERT INTO file_translations VALUES (?, ?, ?, ?, ?, ?)")?
        .execute(params![
            place.unit,
            place.language,
            whole.chars(),
            tags_of(&whole),
            unit.fuzzy,
            parts.is_some()
        ])?;
    // a guess of the file is a draft: it is not exported, and does not go to the memory
    let columns = if unit.fuzzy {
        "draft, draft_tags"
    } else {
        "text, tags"
    };
    let mut done = 0;
    let mut by = None;
    for (segment, part) in place.segments.iter().zip(parts.into_iter().flatten()) {
        let Some(part) = part else {
            continue;
        };
        tx.prepare_cached(&format!(
            "INSERT INTO translations (segment, language, origin, {columns}) VALUES (?, ?, 'file', ?, ?) \
             ON CONFLICT DO UPDATE SET origin = excluded.origin, text = excluded.text, tags = excluded.tags, \
             draft = excluded.draft, draft_tags = excluded.draft_tags, version = version + 1 \
             WHERE text IS NULL AND draft IS NULL"
        ))?
        .execute(params![segment, place.language, part.chars(), tags_of(&part)])?;
        // a new version of a document brings only what is not there yet
        if tx.changes() == 0 {
            continue;
        }
        done += 1;
        // confirmed in the file: by whom it says, and by those before
        for step in 1..=unit.level.min(3) {
            let by = match by {
                Some(by) => by,
                None => *by.insert(person_id(tx, &unit.by)?),
            };
            tx.prepare_cached(&format!(
                "UPDATE translations SET by{step} = ?, at{step} = ? WHERE segment = ? AND language = ?"
            ))?
            .execute(params![by, now(), segment, place.language])?;
        }
    }
    Ok(done)
}

pub(crate) fn cut_source(unit: &Unit, rules: Option<&Rules>) -> Vec<std::ops::Range<usize>> {
    if unit.parts.is_empty() {
        let rules = rules.filter(|_| !unit.whole);
        segmentation::cut(&unit.source, rules, &[], &[])
    } else {
        unit.parts.iter().map(|p| p.source.clone()).collect()
    }
}

/// The file's translation, and what each segment gets of it: nothing if it is not clear which part is whose.
fn translations(
    unit: &Unit,
    segments: usize,
    rules: Option<&Rules>,
) -> Option<(Text, Option<Vec<Option<Text>>>)> {
    if !unit.parts.is_empty() {
        let parts: Vec<Option<Text>> = unit.parts.iter().map(|p| p.target.clone()).collect();
        let mut whole = Text::default();
        for part in parts.iter().flatten() {
            whole.push_text(part);
        }
        return (!whole.is_empty()).then_some((whole, Some(parts)));
    }
    let whole = unit.target.clone()?;
    // made for another source: a match for the memory to offer, not a translation of this one
    if unit.previous.is_some() {
        return Some((whole, None));
    }
    let rules = if segments > 1 { rules } else { None };
    let parts = segmentation::cut(&whole, rules, &[], &[]);
    let parts = (parts.len() == segments)
        .then(|| parts.into_iter().map(|r| Some(whole.slice(r))).collect());
    Some((whole, parts))
}
