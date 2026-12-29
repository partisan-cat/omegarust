// SPDX-License-Identifier: GPL-3.0-or-later
//! What a project has to do with terms and QA: its term bases, what is checked in it, and which findings somebody said
//! are right as they are.

use std::collections::{BTreeSet, HashMap, HashSet};

use rusqlite::{OptionalExtension as _, params};

use super::{Aside, Attached, DocumentId, Project, SegmentId, now, person_id};
use crate::{
    Error, Language, Result, Text,
    limits::Limits,
    qa::{Check, Finding, Item, Profiles, Severity},
    tm::words::number,
};

/// The findings that are not told any more, in one language.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Ignored {
    /// By segment: the check, the detail and the translation's number.
    one: HashMap<SegmentId, Vec<(String, String, i64)>>,
    /// Kinds of warnings.
    pub kinds: HashSet<String>,
}

/// What a translation is known by: when it changes, what was ignored in it is told again.
fn mark(target: Option<&Text>) -> i64 {
    target.map_or(0, |t| i64::from(number(&t.spelled())))
}

impl Ignored {
    #[must_use]
    pub fn has(&self, finding: &Finding, target: Option<&Text>) -> bool {
        // a word that is ignored is right, however serious others are
        let may = finding.severity == Severity::Warning || finding.check == Check::Spelling;
        (may && !self.kinds.is_empty() && self.kinds.contains(&finding.kind()))
            || self.has_one(finding, target)
    }

    /// Whether this finding itself is ignored, and not only its kind.
    #[must_use]
    pub fn has_one(&self, finding: &Finding, target: Option<&Text>) -> bool {
        self.one.get(&finding.segment).is_some_and(|all| {
            let now = mark(target);
            all.iter().any(|(what, detail, then)| {
                *then == now && *what == finding.check.name() && *detail == finding.detail
            })
        })
    }
}

impl Project {
    /// The term bases in use for a language, in their order.
    ///
    /// # Errors
    /// When the language is not of the project, or the file cannot be read.
    pub fn term_bases(&self, language: &Language) -> Result<Vec<Attached>> {
        let mut q = self.db.prepare_cached(
            "SELECT id, path, writes FROM term_bases WHERE language = ? ORDER BY id",
        )?;
        let rows = q.query_map([self.target(language)?], |r| {
            Ok(Attached {
                id: r.get(0)?,
                path: r.get::<_, String>(1)?.into(),
                writes: r.get(2)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Uses a term base for a language, or says anew whether new terms go into it: they go into one only.
    ///
    /// # Errors
    /// When the language is not of the project, or the file cannot be written.
    pub fn attach_terms(
        &mut self,
        language: &Language,
        path: &std::path::Path,
        writes: bool,
    ) -> Result<()> {
        let language = self.target(language)?;
        let tx = self.db.savepoint()?;
        if writes {
            tx.execute(
                "UPDATE term_bases SET writes = 0 WHERE language = ?",
                [language],
            )?;
        }
        tx.execute(
            "INSERT INTO term_bases (language, path, writes) VALUES (?, ?, ?) \
             ON CONFLICT DO UPDATE SET writes = excluded.writes",
            params![language, path.to_string_lossy(), writes],
        )?;
        tx.commit()?;
        Ok(())
    }

    /// Does not use a term base any more. The file itself stays.
    ///
    /// # Errors
    /// When the file cannot be written.
    pub fn detach_terms(&mut self, id: i64) -> Result<()> {
        self.db
            .execute("DELETE FROM term_bases WHERE id = ?", [id])?;
        Ok(())
    }

    /// The segments that have a comment, and those that have an LQA error, in a language.
    ///
    /// # Errors
    /// When the language is not of the project, or the file cannot be read.
    pub fn remarked(&self, language: &Language) -> Result<[HashSet<SegmentId>; 2]> {
        let language = self.target(language)?;
        let of = |table: &str| -> Result<HashSet<SegmentId>> {
            let sql = format!("SELECT DISTINCT segment FROM {table} WHERE language = ?");
            let mut q = self.db.prepare_cached(&sql)?;
            let rows = q.query_map([language], |r| r.get(0))?;
            Ok(rows.collect::<rusqlite::Result<_>>()?)
        };
        Ok([of("comments")?, of("lqa_errors")?])
    }

    pub(crate) fn value(&self, key: &str) -> Result<Option<String>> {
        Ok(self
            .db
            .query_row("SELECT value FROM project WHERE key = ?", [key], |r| {
                r.get(0)
            })
            .optional()?)
    }

    pub(crate) fn set_value(&mut self, key: &str, value: &str) -> Result<()> {
        self.may_set(key)?;
        let shared = self.may_manage(key);
        if shared && self.value(key)?.as_deref() == Some(value) {
            // nothing for the server
            return Ok(());
        }
        self.write_value(key, value)?;
        if shared {
            self.note_changed(key)?;
        }
        Ok(())
    }

    /// Whoever calls it knows that it may be.
    pub(super) fn write_value(&mut self, key: &str, value: &str) -> Result<()> {
        self.db.execute(
            "INSERT INTO project VALUES (?, ?) ON CONFLICT DO UPDATE SET value = excluded.value",
            [key, value],
        )?;
        Ok(())
    }

    /// What is checked in this project.
    ///
    /// # Errors
    /// When the file cannot be read or is damaged.
    pub fn profiles(&self) -> Result<Profiles> {
        self.value("qa")?.map_or_else(
            || Ok(Profiles::default()),
            |json| serde_json::from_str(&json).map_err(|_| Error::new("project.damaged", &[&"qa"])),
        )
    }

    /// # Errors
    /// When the file cannot be written.
    pub fn set_profiles(&mut self, profiles: &Profiles) -> Result<()> {
        let json = serde_json::to_string(profiles).unwrap_or_default();
        self.set_value("qa", &json)
    }

    /// How long translations may be in this project.
    ///
    /// # Errors
    /// When the file cannot be read or is damaged.
    pub fn limits(&self) -> Result<Limits> {
        self.value("limits")?.map_or_else(
            || Ok(Limits::default()),
            |json| {
                serde_json::from_str(&json).map_err(|_| Error::new("project.damaged", &[&"limits"]))
            },
        )
    }

    /// Segments that are read from now on have the new limits.
    ///
    /// # Errors
    /// When the file cannot be written.
    pub fn set_limits(&mut self, limits: &Limits) -> Result<()> {
        let json = serde_json::to_string(limits).unwrap_or_default();
        self.set_value("limits", &json)?;
        self.finder = limits.finder();
        Ok(())
    }

    /// The segments of a document as QA looks at them. Locked ones are not the translator's to correct, and a
    /// file's header is no text, so they are not there. `number` is what the findings call the document.
    ///
    /// # Errors
    /// When the language is not of the project, or the file cannot be read.
    pub fn to_check(
        &self,
        document: DocumentId,
        number: usize,
        language: &Language,
    ) -> Result<Vec<Item>> {
        let faces = self
            .documents()?
            .iter()
            .find(|d| d.id == document)
            .map(|d| Ok::<_, Error>(d.format.has_faces(&self.options(d.id)?)))
            .transpose()?
            .unwrap_or_default();
        let segments = self.segments(document, language)?.into_iter();
        Ok(segments
            .enumerate()
            .filter(|(_, s)| !s.locked && !s.header && !s.source.is_blank())
            .map(|(row, s)| Item::of(&s, number, row, faces))
            .collect())
    }

    /// # Errors
    /// When the language is not of the project, or the file cannot be read.
    pub fn ignored(&self, language: &Language) -> Result<Ignored> {
        let mut q = self.db.prepare_cached(
            "SELECT segment, what, detail, target FROM qa_ignored WHERE language = ?",
        )?;
        let rows = q.query_map([self.target(language)?], |r| {
            Ok((r.get(0)?, (r.get(1)?, r.get(2)?, r.get(3)?)))
        })?;
        let mut one: HashMap<SegmentId, Vec<_>> = HashMap::new();
        for row in rows {
            let (segment, what) = row?;
            one.entry(segment).or_default().push(what);
        }
        let kinds = self.value(&format!("qa.kinds.{language}"))?;
        Ok(Ignored {
            one,
            kinds: kinds
                .and_then(|json| serde_json::from_str(&json).ok())
                .unwrap_or_default(),
        })
    }

    /// Says of findings that they are right as they are, or that they are not after all. `targets` are the
    /// translations that they were found in.
    ///
    /// # Errors
    /// When the language is not of the project, or the file cannot be written.
    pub fn ignore(
        &mut self,
        language: &Language,
        findings: &[(&Finding, Option<&Text>)],
        ignored: bool,
    ) -> Result<()> {
        let language = self.target(language)?;
        let mut said = Vec::new();
        let tx = self.db.savepoint()?;
        let person = person_id(&tx, &self.person)?;
        for (f, target) in findings {
            let (what, mark) = (f.check.name(), mark(*target));
            let finding = (what.to_owned(), f.detail.clone(), mark);
            said.push((
                f.segment,
                Aside::Ignored {
                    finding,
                    on: ignored,
                },
            ));
            if ignored {
                tx.prepare_cached("INSERT OR IGNORE INTO qa_ignored VALUES (?, ?, ?, ?, ?, ?, ?)")?
                    .execute(params![
                        f.segment,
                        language,
                        what,
                        f.detail,
                        mark,
                        person,
                        now()
                    ])?;
            } else {
                tx.prepare_cached(
                    "DELETE FROM qa_ignored WHERE segment = ? AND language = ? AND what = ? AND detail = ? \
                     AND target = ?",
                )?
                .execute(params![f.segment, language, what, f.detail, mark])?;
            }
        }
        tx.commit()?;
        self.note_asides(said)
    }

    /// Ignores a kind of warning, [`Finding::kind`], in the whole project; or does not any more.
    ///
    /// # Errors
    /// When the language is not of the project, or the file cannot be written.
    pub fn ignore_kind(&mut self, language: &Language, kind: &str, ignored: bool) -> Result<()> {
        let mut kinds = self.ignored(language)?.kinds;
        if ignored {
            kinds.insert(kind.to_owned());
        } else {
            kinds.remove(kind);
        }
        self.set_ignored_kinds(language, kinds.into_iter().collect())
    }

    pub(super) fn set_ignored_kinds(
        &mut self,
        language: &Language,
        kinds: BTreeSet<String>,
    ) -> Result<()> {
        let json = serde_json::to_string(&kinds).unwrap_or_default();
        self.set_value(&format!("qa.kinds.{language}"), &json)
    }
}
