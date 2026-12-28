// SPDX-License-Identifier: GPL-3.0-or-later
//! How far a project is, in words and for all of its languages, and how much text it has got or lost since it was made.
//! It can be asked of a project that nobody has open, without changing anything in its file.

use std::{collections::HashMap, path::Path};

use rusqlite::{OptionalExtension as _, params};
use serde::{Deserialize, Serialize};

use super::{DocumentId, Project, SCHEMA, for_reading, now, read::CURRENT};
use crate::{
    Error, Language, Result,
    formats::{forms::SHOWN, is_header},
    tm::delta::words_in,
};

/// What is done after so long is a change of the project, and not its beginning.
const BEGINNING: i64 = 24 * 60 * 60 * 1000;

/// How far a language is, in words of the source.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Progress {
    pub language: String,
    pub segments: usize,
    pub words: usize,
    /// They have a translation, confirmed or not.
    pub translated: usize,
    /// By the translator, reviewer 1 and reviewer 2.
    pub confirmed: [usize; 3],
}

/// A document that came or went.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Change {
    /// Milliseconds since 1970.
    pub at: i64,
    pub document: String,
    pub words: usize,
    /// It was taken out.
    pub gone: bool,
    pub by: String,
}

/// How the number of words has changed.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Growth {
    /// When it began: a day later, what comes and goes is a change.
    pub since: i64,
    /// The words that the project had then.
    pub start: usize,
    pub now: usize,
    /// The oldest first.
    pub changes: Vec<Change>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Overview {
    pub name: String,
    pub client: String,
    pub subject: String,
    pub domain: String,
    pub source: String,
    pub created: i64,
    pub deadline: Option<i64>,
    pub documents: usize,
    pub languages: Vec<Progress>,
    /// When a translation or its state changed last; 0: never.
    pub worked_at: i64,
    pub growth: Growth,
}

impl Overview {
    /// The words of all languages together, and of them those that are translated and those that the translator, and the
    /// reviewers, confirmed.
    #[must_use]
    pub fn sum(&self) -> Progress {
        let mut out = Progress::default();
        for p in &self.languages {
            out.segments += p.segments;
            out.words += p.words;
            out.translated += p.translated;
            for (all, one) in out.confirmed.iter_mut().zip(p.confirmed) {
                *all += one;
            }
        }
        out
    }

    /// Reads it from a project that is not open. Nothing in the file is changed.
    ///
    /// # Errors
    /// When the file is no project, is open somewhere, or was made by another version of the program.
    pub fn read(path: &Path) -> Result<Self> {
        let db = for_reading(path)?;
        let version: i32 = db.pragma_query_value(None, "user_version", |r| r.get(0))?;
        if version != SCHEMA {
            return Err(Error::new("project.old", &[&path.display()]));
        }
        Project::with(db, "")?.overview()
    }
}

/// A document that was deleted for good, for the count of words.
#[derive(Clone, Debug, Serialize, Deserialize)]
struct Gone {
    document: String,
    words: usize,
    added_at: i64,
    removed_at: i64,
}

const GONE: &str = "gone_documents";
const SINCE: &str = "words_since";
const DEADLINE: &str = "deadline";

/// A document, with when it came and went.
struct Life {
    document: String,
    words: usize,
    added: (i64, String),
    removed: Option<(i64, String)>,
    /// The words of its earlier versions, and when the next one came.
    versions: Vec<(i64, String, usize)>,
}

impl Life {
    fn words_at(&self, at: i64) -> usize {
        let then = self.versions.iter().find(|(until, ..)| *until > at);
        then.map_or(self.words, |(.., words)| *words)
    }
}

impl Project {
    /// When it has to be done, in milliseconds since 1970.
    ///
    /// # Errors
    /// When the file cannot be read.
    pub fn deadline(&self) -> Result<Option<i64>> {
        Ok(self.value(DEADLINE)?.and_then(|v| v.parse().ok()))
    }

    /// # Errors
    /// When the file cannot be written.
    pub fn set_deadline(&mut self, at: Option<i64>) -> Result<()> {
        self.set_value(DEADLINE, &at.map(|a| a.to_string()).unwrap_or_default())
    }

    /// Counts how the number of words changes from now on, and not from when the project was made.
    ///
    /// # Errors
    /// When the file cannot be written.
    pub fn count_from_now(&mut self) -> Result<()> {
        self.set_value(SINCE, &now().to_string())
    }

    /// The words of each segment, but for headers; of all documents or of one.
    fn words(&self, document: Option<i64>) -> Result<HashMap<i64, (i64, usize)>> {
        let mut q = self.db.prepare_cached(
            "SELECT s.id, u.document, u.id, s.first, s.last, u.source, u.key FROM units u \
             JOIN segments s ON s.unit = u.id JOIN documents d ON d.id = u.document \
             WHERE d.version_of IS NULL AND (?1 IS NULL OR u.document = ?1) ORDER BY u.id",
        )?;
        let mut rows = q.query([document])?;
        let mut out = HashMap::new();
        while let Some(r) = rows.next()? {
            if r.get_ref(6)?.as_str().is_ok_and(is_header) {
                continue;
            }
            let source = r.get_ref(5)?.as_str().unwrap_or_default();
            let place = |at| Ok::<_, Error>(usize::try_from(r.get::<_, i64>(at)?).unwrap_or(0));
            let text = source.get(place(3)?..place(4)?).unwrap_or_default();
            out.insert(r.get(0)?, (r.get(1)?, words_in(text)));
        }
        Ok(out)
    }

    /// How many words the source of each document has, in the segments that a language has: some have more plural forms.
    ///
    /// # Errors
    /// When the language is not of the project, or the file cannot be read.
    pub fn words_in(&self, language: &Language) -> Result<HashMap<DocumentId, usize>> {
        self.words_of_documents(&self.words(None)?, self.target(language)?)
    }

    fn words_of_documents(
        &self,
        words: &HashMap<i64, (i64, usize)>,
        language: i64,
    ) -> Result<HashMap<DocumentId, usize>> {
        let mut out: HashMap<i64, usize> = HashMap::new();
        let mut q = self.db.prepare_cached(&format!(
            "SELECT s.id FROM units u JOIN segments s ON s.unit = u.id \
             JOIN document_languages d ON d.document = u.document AND d.language = ?1 \
             WHERE {SHOWN} AND {CURRENT}"
        ))?;
        let mut rows = q.query([language])?;
        while let Some(r) = rows.next()? {
            if let Some((document, n)) = words.get(&r.get::<_, i64>(0)?) {
                *out.entry(*document).or_default() += n;
            }
        }
        Ok(out)
    }

    fn first_target(&self) -> i64 {
        self.targets.first().map_or(0, |(id, _)| *id)
    }

    /// How far the project is.
    ///
    /// # Errors
    /// When the file cannot be read.
    pub fn overview(&self) -> Result<Overview> {
        let details = self.details()?;
        let words = self.words(None)?;
        let mut languages = Vec::new();
        let mut worked_at = 0;
        for (id, language) in &self.targets {
            let mut p = Progress {
                language: language.code().to_owned(),
                ..Progress::default()
            };
            let mut q = self.db.prepare_cached(&format!(
                "SELECT s.id, t.text IS NOT NULL, t.by1 IS NOT NULL, t.by2 IS NOT NULL, t.by3 IS NOT NULL, \
                 coalesce(t.changed_at, 0) FROM documents f JOIN units u ON u.document = f.id \
                 JOIN segments s ON s.unit = u.id \
                 JOIN document_languages d ON d.document = u.document AND d.language = ?1 \
                 LEFT JOIN translations t ON t.segment = s.id AND t.language = ?1 \
                 WHERE f.removed IS NULL AND {SHOWN} AND {CURRENT}"
            ))?;
            let mut rows = q.query([id])?;
            while let Some(r) = rows.next()? {
                let Some((_, n)) = words.get(&r.get::<_, i64>(0)?) else {
                    continue;
                };
                p.segments += 1;
                p.words += n;
                if r.get(1)? {
                    p.translated += n;
                }
                for (i, sum) in p.confirmed.iter_mut().enumerate() {
                    if r.get(i + 2)? {
                        *sum += n;
                    }
                }
                worked_at = worked_at.max(r.get(5)?);
            }
            languages.push(p);
        }
        let created = self.value("created")?;
        Ok(Overview {
            name: self.name.clone(),
            client: details.client,
            subject: details.subject,
            domain: details.domain,
            source: self.source.code().to_owned(),
            created: created.and_then(|c| c.parse().ok()).unwrap_or_default(),
            deadline: self.deadline()?,
            documents: self.documents()?.len(),
            languages,
            worked_at,
            growth: self.growth(&words)?,
        })
    }

    fn growth(&self, words: &HashMap<i64, (i64, usize)>) -> Result<Growth> {
        let of = self.words_of_documents(words, self.first_target())?;
        let mut q = self.db.prepare_cached(
            "SELECT d.id, coalesce(d.removed, d.name), d.added_at, coalesce(a.name, ''), d.removed_at, \
             coalesce(r.name, '') FROM documents d LEFT JOIN people a ON a.id = d.added_by \
             LEFT JOIN people r ON r.id = d.removed_by WHERE d.version_of IS NULL ORDER BY d.added_at, d.id",
        )?;
        let mut all = Vec::new();
        let mut rows = q.query([])?;
        while let Some(r) = rows.next()? {
            let removed: Option<i64> = r.get(4)?;
            let versions = self.versions(r.get(0)?)?.into_iter().rev();
            all.push(Life {
                versions: versions.map(|v| (v.until, v.by, v.words)).collect(),
                words: of.get(&r.get(0)?).copied().unwrap_or_default(),
                document: r.get(1)?,
                added: (r.get(2)?, r.get(3)?),
                removed: removed
                    .map(|at| Ok::<_, Error>((at, r.get(5)?)))
                    .transpose()?,
            });
        }
        all.extend(self.gone()?.into_iter().map(|g| Life {
            document: g.document,
            words: g.words,
            added: (g.added_at, String::new()),
            removed: Some((g.removed_at, String::new())),
            versions: Vec::new(),
        }));
        let number = |v: Option<String>| v.and_then(|v| v.parse::<i64>().ok());
        let (since, from) = match number(self.value(SINCE)?) {
            Some(at) => (at, at),
            // it may have been made long before it got its texts
            None => {
                let first = all.iter().map(|d| d.added.0).min();
                let made = number(self.value("created")?).unwrap_or_default();
                let first = first.unwrap_or(made).max(made);
                (first, first + BEGINNING)
            }
        };
        Ok(Growth {
            since,
            ..grown(&all, from)
        })
    }

    fn gone(&self) -> Result<Vec<Gone>> {
        let kept = self.value(GONE)?;
        let read = kept.and_then(|v| serde_json::from_str(&v).ok());
        Ok(read.unwrap_or_default())
    }

    /// Keeps what the count of words needs of a document that will be deleted for good.
    pub(super) fn remember_document(&mut self, id: i64) -> Result<()> {
        let words = self.words(Some(id))?;
        let words = self.words_of_documents(&words, self.first_target())?;
        let row = self
            .db
            .query_row(
                "SELECT removed, added_at, removed_at FROM documents WHERE id = ? AND removed IS NOT NULL",
                params![id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional()?;
        let Some((document, added_at, removed_at)) = row else {
            return Ok(());
        };
        let mut all = self.gone()?;
        all.push(Gone {
            document,
            words: words.get(&id).copied().unwrap_or_default(),
            added_at,
            removed_at,
        });
        let written = serde_json::to_string(&all).unwrap_or_default();
        self.set_value(GONE, &written)
    }
}

/// What came and went after a moment, and how many words there were then.
fn grown(all: &[Life], since: i64) -> Growth {
    let mut out = Growth {
        since,
        ..Growth::default()
    };
    for d in all {
        let removed = d.removed.as_ref();
        if d.added.0 <= since && removed.is_none_or(|(at, _)| *at > since) {
            out.start += d.words_at(since);
        }
        if removed.is_none() {
            out.now += d.words;
        }
        let mut change = |at: i64, by: &str, words, gone| {
            if at > since {
                out.changes.push(Change {
                    at,
                    document: d.document.clone(),
                    words,
                    gone,
                    by: by.to_owned(),
                });
            }
        };
        change(d.added.0, &d.added.1, d.words_at(d.added.0), false);
        for (at, by, before) in &d.versions {
            let after = d.words_at(*at);
            if after != *before {
                change(*at, by, after.abs_diff(*before), after < *before);
            }
        }
        if let Some((at, by)) = removed {
            change(*at, by, d.words, true);
        }
    }
    out.changes.sort_by_key(|c| c.at);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_come_and_go() {
        let life = |document: &str, words, added, removed: Option<i64>| Life {
            document: document.to_owned(),
            words,
            added: (added, "Ana".to_owned()),
            removed: removed.map(|at| (at, "Ben".to_owned())),
            versions: Vec::new(),
        };
        let all = [
            life("a", 100, 1, None),
            life("b", 50, 2, Some(20)),
            // before the count began
            life("c", 7, 2, Some(5)),
            life("d", 30, 15, None),
            life("e", 9, 16, Some(17)),
        ];
        let mut all = all;
        // 80 words, then 70, then 100
        all[0].versions = vec![(5, String::new(), 80), (12, "Eva".to_owned(), 70)];
        let g = grown(&all, 10);
        assert_eq!((g.start, g.now), (120, 130));
        let told: Vec<(i64, &str, bool)> = g
            .changes
            .iter()
            .map(|c| (c.at, c.document.as_str(), c.gone))
            .collect();
        assert_eq!(
            told,
            [
                (12, "a", false),
                (15, "d", false),
                (16, "e", false),
                (17, "e", true),
                (20, "b", true)
            ]
        );
        assert_eq!(g.changes[4].by, "Ben");
    }
}
