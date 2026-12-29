// SPDX-License-Identifier: GPL-3.0-or-later
//! The project as a whole: how far its documents are, languages that come later, other names for documents, and
//! documents that are taken out and put back.
//!
//! What a language gets when it comes later is as in OmegaQ's Java version (its `LanguageAddition`).

use std::collections::HashMap;

use rusqlite::{OptionalExtension as _, params};
use serde::{Deserialize, Serialize};

use super::{
    Document, DocumentId, Project,
    documents::{Place, cut_like, put_translations},
    now, person_id,
    read::CURRENT,
};
use crate::{
    Error, Language, Result,
    formats::{Format, Options, forms::SHOWN, table::Role},
    terms::Platform,
    tm::delta::{Size, size},
};

/// How far a document is in a language.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Stand {
    pub segments: usize,
    /// They have a translation, confirmed or not.
    pub translated: usize,
    /// Something is typed that is not confirmed.
    pub drafts: usize,
    /// By the translator, reviewer 1 and reviewer 2.
    pub confirmed: [usize; 3],
}

impl Stand {
    pub fn add(&mut self, other: &Self) {
        self.segments += other.segments;
        self.translated += other.translated;
        self.drafts += other.drafts;
        for (sum, new) in self.confirmed.iter_mut().zip(other.confirmed) {
            *sum += new;
        }
    }

    /// How much of it is confirmed at a step (0 to 2), in percent. 100 only when it is all of it.
    #[must_use]
    pub fn percent(&self, step: usize) -> usize {
        let done = self.confirmed.get(step).copied().unwrap_or_default();
        done * 100 / self.segments.max(1)
    }
}

/// Whose the project is and what it is about.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Details {
    pub client: String,
    pub subject: String,
    pub domain: String,
    pub description: String,
}

/// A document that was taken out and can be put back.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Removed {
    pub id: DocumentId,
    pub name: String,
    /// When, in milliseconds since 1970.
    pub at: i64,
}

/// What came with a language that was added.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NewLanguage {
    pub language: Language,
    /// Translations into it that the documents had already.
    pub translations: usize,
}

fn count(n: i64) -> usize {
    usize::try_from(n).unwrap_or_default()
}

/// The ending of a file's name, which says what kind of file it is.
fn ending(name: &str) -> String {
    let (_, ending) = name.rsplit_once('.').unwrap_or_default();
    ending.to_lowercase()
}

/// Whether a document can have this name on every system.
pub(super) fn can_be(name: &str) -> bool {
    !name.is_empty()
        && !name.contains(|c: char| c.is_control() || "<>:\"/\\|?*".contains(c))
        && !name.ends_with(['.', ' '])
}

impl Project {
    /// # Errors
    /// When the file cannot be read.
    pub fn details(&self) -> Result<Details> {
        let of = |key| Ok::<_, Error>(self.value(key)?.unwrap_or_default());
        Ok(Details {
            client: of("client")?,
            subject: of("subject")?,
            domain: of("domain")?,
            description: of("description")?,
        })
    }

    /// # Errors
    /// When the file cannot be written.
    pub fn set_details(&mut self, details: &Details) -> Result<()> {
        for (key, value) in [
            ("client", &details.client),
            ("subject", &details.subject),
            ("domain", &details.domain),
            ("description", &details.description),
        ] {
            self.set_value(key, value.trim())?;
        }
        Ok(())
    }

    /// The platforms whose segments have terms of their own.
    ///
    /// # Errors
    /// When the file cannot be read.
    pub fn platforms(&self) -> Result<Vec<Platform>> {
        let kept = self.value("platforms")?;
        Ok(kept
            .and_then(|v| serde_json::from_str(&v).ok())
            .unwrap_or_default())
    }

    /// Keeps the platforms; those without a name are left out.
    ///
    /// # Errors
    /// When the file cannot be written.
    pub fn set_platforms(&mut self, all: &[Platform]) -> Result<()> {
        // a comma would make two names in the rule of a term
        let kept = all.iter().map(|p| Platform {
            name: p.name.replace(',', " ").trim().to_owned(),
            ids: p.ids.trim().to_owned(),
        });
        let all: Vec<Platform> = kept.filter(|p| !p.name.is_empty()).collect();
        let written = serde_json::to_string(&all).unwrap_or_default();
        self.set_value("platforms", &written)
    }

    /// How far each document is in a language.
    ///
    /// # Errors
    /// When the language is not of the project, or the file cannot be read.
    pub fn stands(&self, language: &Language) -> Result<HashMap<DocumentId, Stand>> {
        let mut q = self.db.prepare_cached(&format!(
            "SELECT u.document, count(*), count(t.text), count(t.draft), count(t.by1), count(t.by2), count(t.by3) \
             FROM units u JOIN segments s ON s.unit = u.id \
             JOIN document_languages d ON d.document = u.document AND d.language = ?1 \
             LEFT JOIN translations t ON t.segment = s.id AND t.language = ?1 \
             WHERE {SHOWN} AND {CURRENT} GROUP BY u.document"
        ))?;
        let mut rows = q.query([self.target(language)?])?;
        let mut out = HashMap::new();
        while let Some(r) = rows.next()? {
            let n = |at| r.get(at).map(count);
            let stand = Stand {
                segments: n(1)?,
                translated: n(2)?,
                drafts: n(3)?,
                confirmed: [n(4)?, n(5)?, n(6)?],
            };
            out.insert(r.get(0)?, stand);
        }
        Ok(out)
    }

    /// How long a document's source is, in the segments that a language has.
    ///
    /// # Errors
    /// When the language is not of the project, or the file cannot be read.
    pub fn size_of(&self, document: DocumentId, language: &Language) -> Result<Size> {
        let mut out = Size::default();
        for s in self.segments(document, language)? {
            if !s.header {
                let one = size(&s.source);
                out.words += one.words;
                out.characters += one.characters;
                out.tags += one.tags;
            }
        }
        Ok(out)
    }

    /// One more language to translate into: every document gets it, with the same segments as the others, and with the
    /// translations into it that the document's file has.
    ///
    /// # Errors
    /// When the project has the language, or a document cannot be read any more. The project is then as it was.
    pub fn add_language(&mut self, language: &Language) -> Result<NewLanguage> {
        self.at_home()?;
        if *language == self.source {
            return Err(Error::new("project.same_language", &[language]));
        }
        if self.targets().any(|l| l == language) {
            return Err(Error::new("project.has_language", &[language]));
        }
        let before = self.targets.len();
        let done = self.together(|p| p.bring_language(language));
        if done.is_err() {
            self.targets.truncate(before);
        }
        done
    }

    fn bring_language(&mut self, language: &Language) -> Result<NewLanguage> {
        // the one that it was made for, if it has only one
        let only = match self.targets.as_slice() {
            [(_, l)] => Some(l.clone()),
            _ => None,
        };
        self.db.execute(
            "INSERT INTO languages (code, source) VALUES (?, 0)",
            [language.code()],
        )?;
        let id = self.db.last_insert_rowid();
        self.targets.push((id, language.clone()));

        // also those that were taken out, which may come back
        let documents: Vec<(DocumentId, String, Option<i64>)> = {
            let mut q = self
                .db
                .prepare_cached("SELECT id, format, rules FROM documents ORDER BY id")?;
            let rows = q.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
            rows.collect::<rusqlite::Result<_>>()?
        };
        let mut translations = 0;
        for (document, format, rules) in documents {
            let format = Format::from_name(&format)?;
            translations +=
                self.bring_to(document, format, rules, (id, language), only.as_ref())?;
        }
        Ok(NewLanguage {
            language: language.clone(),
            translations,
        })
    }

    /// Gives a document a language. Says how many segments got a translation from the file.
    fn bring_to(
        &mut self,
        document: DocumentId,
        format: Format,
        rules: Option<i64>,
        (id, language): (i64, &Language),
        only: Option<&Language>,
    ) -> Result<usize> {
        let bytes: Vec<u8> = self.db.query_row(
            "SELECT bytes FROM documents WHERE id = ?",
            [document],
            |r| r.get(0),
        )?;
        let old = self.options(document)?;
        let options = self.with_column(format, &bytes, &old, language, only)?;
        if options != old {
            self.db.execute(
                "UPDATE documents SET options = ? WHERE id = ?",
                params![
                    serde_json::to_string(&options).unwrap_or_default(),
                    document
                ],
            )?;
        }
        let forms = format.plural_forms(&bytes, &options, None, language)?;
        self.db.execute(
            "INSERT INTO document_languages VALUES (?, ?, ?)",
            params![document, id, forms],
        )?;
        let contents = format.read(&bytes, &options)?;
        if !self.takes(&contents, language) {
            return Ok(0);
        }
        let rules = rules.map(|r| self.rules(r, language)).transpose()?;
        // the units as they are in the project, by their keys in the file, with the segments of the import
        let mut places: HashMap<String, (i64, Vec<i64>)> = HashMap::new();
        {
            let mut q = self.db.prepare_cached(
                "SELECT u.key, u.id, s.id FROM units u JOIN segments s ON s.unit = u.id AND s.shared \
                 WHERE u.document = ? ORDER BY u.position, s.first",
            )?;
            let mut rows = q.query([document])?;
            while let Some(r) = rows.next()? {
                let unit = r.get(1)?;
                let of = places
                    .entry(r.get(0)?)
                    .or_insert_with(|| (unit, Vec::new()));
                of.1.push(r.get(2)?);
            }
        }
        let several = self.targets.len() > 1;
        let mut done = 0;
        for unit in &contents.units {
            let Some((unit_id, segments)) = places.get(&unit.key) else {
                continue;
            };
            let place = Place {
                unit: *unit_id,
                segments,
                language: id,
            };
            let unit = cut_like(unit, language, several);
            done += put_translations(&self.db, &unit, &place, rules.as_deref())?;
        }
        Ok(done)
    }

    /// How a table is read when it has one more language: with that language's column, if it has one that nobody uses.
    pub(super) fn with_column(
        &self,
        format: Format,
        bytes: &[u8],
        old: &Options,
        language: &Language,
        only: Option<&Language>,
    ) -> Result<Options> {
        let mut out = old.clone();
        let Some(table) = &mut out.table else {
            return Ok(out);
        };
        // a column "of the project's only language" is now of that one
        if let Some(only) = only {
            for sheet in &mut table.sheets {
                let of = sheet.columns.iter_mut();
                of.filter(|c| c.role == Role::Target && c.language.is_empty())
                    .for_each(|c| only.code().clone_into(&mut c.language));
            }
        }
        let all: Vec<Language> = self.targets().cloned().collect();
        let guess = format.table(bytes, old, &self.source, &all)?;
        for sheet in &mut table.sheets {
            let is = |c: &&crate::formats::table::Column| {
                c.role == Role::Target
                    && c.language.parse::<Language>().ok().as_ref() == Some(language)
            };
            if sheet.columns.iter().any(|c| is(&c)) {
                continue;
            }
            let found = guess.sheets.iter().find(|s| s.name == sheet.name);
            let Some(new) = found.and_then(|s| s.columns.iter().find(is)) else {
                continue;
            };
            match sheet.columns.iter_mut().find(|c| c.index == new.index) {
                None => sheet.columns.push(new.clone()),
                // a translation into some language that the project does not have
                Some(there)
                    if there.role == Role::Target
                        && there
                            .language
                            .parse::<Language>()
                            .is_ok_and(|l| !all.contains(&l) || l == *language) =>
                {
                    there.language.clone_from(&new.language);
                }
                Some(_) => {}
            }
        }
        Ok(out)
    }

    /// Another name for a document, under which it is exported too.
    ///
    /// # Errors
    /// When there is a document of that name, a file cannot have it, or its ending is that of another kind of file.
    pub fn rename_document(&mut self, id: DocumentId, name: &str) -> Result<()> {
        self.at_home()?;
        let name = name.trim();
        let documents = self.documents()?;
        let old = documents.iter().find(|d| d.id == id);
        let old = old.ok_or_else(|| Error::new("document.missing", &[]))?;
        if old.name == name {
            return Ok(());
        }
        if !can_be(name) {
            return Err(Error::new("document.bad_name", &[&name]));
        }
        if ending(name) != ending(&old.name) {
            return Err(Error::new("document.ending", &[&ending(&old.name)]));
        }
        self.free(&documents, id, name)?;
        self.db.execute(
            "UPDATE documents SET name = ? WHERE id = ?",
            params![name, id],
        )?;
        Ok(())
    }

    /// That no other document has the name, capitals or not: they would be the same file on Windows.
    fn free(&self, documents: &[Document], id: DocumentId, name: &str) -> Result<()> {
        let same = |d: &&Document| d.id != id && d.name.to_lowercase() == name.to_lowercase();
        match documents.iter().find(same) {
            Some(d) => Err(Error::new("document.twice", &[&d.name])),
            None => Ok(()),
        }
    }

    /// Takes a document out of the project. It stays in the file, with all the work on it, until
    /// [`Self::delete_document`]. What was done before cannot be taken back any more.
    ///
    /// # Errors
    /// When it is not there, or the file cannot be written.
    pub fn remove_document(&mut self, id: DocumentId) -> Result<()> {
        self.at_home()?;
        let person = person_id(&self.db, &self.person)?;
        // its name is free for another one
        let done = self.db.execute(
            "UPDATE documents SET removed = name, name = '/' || id, removed_at = ?, removed_by = ? \
             WHERE id = ? AND removed IS NULL",
            params![now(), person, id],
        )?;
        if done == 0 {
            return Err(Error::new("document.missing", &[]));
        }
        self.forget_undo();
        Ok(())
    }

    /// The documents that were taken out, the last one first.
    ///
    /// # Errors
    /// When the file cannot be read.
    pub fn removed_documents(&self) -> Result<Vec<Removed>> {
        let mut q = self.db.prepare_cached(
            "SELECT id, removed, coalesce(removed_at, 0) FROM documents WHERE removed IS NOT NULL \
             AND version_of IS NULL ORDER BY removed_at DESC, id DESC",
        )?;
        let rows = q.query_map([], |r| {
            Ok(Removed {
                id: r.get(0)?,
                name: r.get(1)?,
                at: r.get(2)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    fn removed_name(&self, id: DocumentId) -> Result<String> {
        self.db
            .query_row(
                "SELECT removed FROM documents WHERE id = ? AND removed IS NOT NULL AND version_of IS NULL",
                [id],
                |r| r.get(0),
            )
            .optional()?
            .ok_or_else(|| Error::new("document.missing", &[]))
    }

    /// Puts a document back as it was.
    ///
    /// # Errors
    /// When there is another one of its name now, or the file cannot be written.
    pub fn put_back_document(&mut self, id: DocumentId) -> Result<()> {
        self.at_home()?;
        let name = self.removed_name(id)?;
        self.free(&self.documents()?, id, &name)?;
        self.db.execute(
            "UPDATE documents SET name = removed, removed = NULL, removed_at = NULL, removed_by = NULL WHERE id = ?",
            [id],
        )?;
        Ok(())
    }

    /// Deletes a document that was taken out, with all the work on it. This cannot be taken back.
    ///
    /// # Errors
    /// When it was not taken out, or the file cannot be written.
    pub fn delete_document(&mut self, id: DocumentId) -> Result<()> {
        self.at_home()?;
        self.remember_document(id)?;
        self.removed_name(id)?;
        self.db
            .execute("DELETE FROM documents WHERE id = ?", [id])?;
        // gives its room on the disk back; without it the file is only larger
        let _ = self.db.execute_batch("VACUUM");
        Ok(())
    }
}
