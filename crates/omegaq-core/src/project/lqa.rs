// SPDX-License-Identifier: GPL-3.0-or-later
//! LQA: errors that somebody records about translations, what became of each one, and the score that they give. The
//! categories, the penalties and the score are as in the Java version (`LqaModel`, `LqaScore`, `LqaPolicy`). New here:
//! an error can have the corrected text, which somebody accepts or rejects; and a project can let LQA correct the texts
//! itself.

use std::collections::HashMap;

use rusqlite::{OptionalExtension as _, Row, params};
use serde::{Deserialize, Serialize};

use super::{
    DocumentId, Origin, Project, Segment, SegmentId, Severity,
    edit::{Entry, set_text, touch},
    now, person_id, tags_of, text_from,
    undo::Before,
};
use crate::{
    Error, Language, Result, Text,
    tm::delta::words_in,
    workflow::{Role, Step},
};

const KEY: &str = "lqa";

/// Who may record errors. LQA always may.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Who {
    #[default]
    Everyone,
    Reviewers,
    Lqa,
}

/// A kind of error, and how much it weighs.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Category {
    pub name: String,
    pub weight: f64,
}

/// How LQA works in a project.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Lqa {
    /// LQA changes the translations itself. Without it, it proposes a text, and the translator or a reviewer accepts it.
    pub corrects: bool,
    /// The changes that come from LQA are tracked.
    pub tracked: bool,
    pub who: Who,
    pub categories: Vec<Category>,
    /// The points of a neutral, minor, major and critical error.
    pub points: [f64; 4],
    /// The score that a translation must have, 0 to 1.
    pub pass: f64,
}

impl Default for Lqa {
    fn default() -> Self {
        let category = |(name, weight): (&str, f64)| Category {
            name: name.to_owned(),
            weight,
        };
        Self {
            corrects: false,
            tracked: true,
            who: Who::default(),
            categories: [
                ("Accuracy", 1.0),
                ("Terminology", 1.0),
                ("Fluency", 1.0),
                ("Style", 0.5),
                ("Locale convention", 0.5),
                ("Other", 1.0),
            ]
            .map(category)
            .to_vec(),
            points: [0.0, 1.0, 5.0, 10.0],
            pass: 0.98,
        }
    }
}

impl Lqa {
    /// Nobody has changed anything in it.
    #[must_use]
    pub fn is_usual(&self) -> bool {
        *self == Self::default()
    }

    /// Whether somebody with this role may record errors.
    #[must_use]
    pub fn may_record(&self, role: Role) -> bool {
        match (self.who, role) {
            (_, Role::Lqa) | (Who::Everyone, _) => true,
            (Who::Reviewers, Role::Works(step)) => step >= Step::Reviewer1,
            (Who::Lqa, Role::Works(_)) => false,
        }
    }

    /// Whether somebody with this role may say what becomes of an error.
    #[must_use]
    pub fn may_answer(&self, role: Role) -> bool {
        role != Role::Lqa || self.corrects
    }

    /// What an error costs. A category that is not in the list any more weighs 1.
    #[must_use]
    pub fn points_of(&self, error: &LqaError) -> f64 {
        if error.state == State::Rejected {
            return 0.0;
        }
        let same = |c: &&Category| c.name.eq_ignore_ascii_case(&error.category);
        let weight = self.categories.iter().find(same).map_or(1.0, |c| c.weight);
        weight * self.points[error.severity as usize]
    }

    /// The score of a translation with these errors: 1 less the points for each word, and never below 0.
    #[must_use]
    #[allow(clippy::cast_precision_loss)]
    pub fn score<'a>(&self, errors: impl IntoIterator<Item = &'a LqaError>, words: usize) -> Score {
        let mut out = Score {
            words,
            ..Score::default()
        };
        for e in errors {
            out.errors += 1;
            match e.state {
                State::Open => out.open += 1,
                State::Rejected => {
                    out.rejected += 1;
                    continue;
                }
                State::Corrected => {}
            }
            out.points += self.points_of(e);
            let at = out.kinds.iter().position(|(name, _)| *name == e.category);
            let at = at.unwrap_or_else(|| {
                out.kinds.push((e.category.clone(), [0; 4]));
                out.kinds.len() - 1
            });
            out.kinds[at].1[e.severity as usize] += 1;
        }
        let place = |name: &str| self.categories.iter().position(|c| c.name == name);
        out.kinds
            .sort_by_key(|(name, _)| place(name).unwrap_or(usize::MAX));
        out.score = if words > 0 {
            (1.0 - out.points / words as f64).max(0.0)
        } else if out.points > 0.0 {
            0.0
        } else {
            1.0
        };
        out.passed = out.score >= self.pass;
        out
    }
}

/// What the errors of some documents come to.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Score {
    /// All of them, also those that were rejected, which cost nothing.
    pub errors: usize,
    pub open: usize,
    pub rejected: usize,
    pub points: f64,
    /// The words of the source of all that is translated.
    pub words: usize,
    pub score: f64,
    pub passed: bool,
    /// For each category, how many neutral, minor, major and critical ones; without the rejected ones.
    pub kinds: Vec<(String, [usize; 4])>,
}

/// What became of an error.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum State {
    #[default]
    Open,
    Corrected,
    /// It is no error, or stays as it is.
    Rejected,
}

impl State {
    pub const ALL: [Self; 3] = [Self::Open, Self::Corrected, Self::Rejected];

    /// Its name among the texts.
    #[must_use]
    pub fn key(self) -> &'static str {
        match self {
            Self::Open => "lqa.state.open",
            Self::Corrected => "lqa.state.corrected",
            Self::Rejected => "lqa.state.rejected",
        }
    }

    fn name(self) -> &'static str {
        match self {
            Self::Open => "open",
            Self::Corrected => "corrected",
            Self::Rejected => "rejected",
        }
    }
}

/// An error as somebody fills it in.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Found {
    pub category: String,
    pub severity: Severity,
    pub note: String,
    /// How the translation should be; the same as it is, or nothing: no proposal.
    pub proposal: Option<Text>,
}

/// An error that was recorded.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LqaError {
    pub id: i64,
    pub segment: SegmentId,
    pub at: i64,
    pub by: String,
    pub category: String,
    pub severity: Severity,
    pub note: String,
    /// The translation as it was when the error was recorded. An old project did not keep it.
    pub before: Option<Text>,
    /// How it should be.
    pub proposal: Option<Text>,
    pub state: State,
    /// Why it was rejected, or anything else that was said.
    pub answer: String,
    pub answered_by: String,
    pub answered_at: i64,
}

/// An error and the place of its segment in its document, from 1.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Placed {
    pub document: DocumentId,
    pub number: usize,
    /// The translation as it is now.
    pub now: Option<Text>,
    pub error: LqaError,
}

/// What to do with an error.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Answer<'a> {
    /// The proposal goes into the translation.
    Accept,
    /// Somebody has corrected it in another way.
    Corrected,
    Reject(&'a str),
    /// It is open again; the translation stays as it is.
    Open,
}

const ERRORS: &str = "SELECT e.id, e.segment, e.at, coalesce(p.name, ''), e.category, e.severity, e.note, e.before, \
     e.before_tags, e.proposal, e.proposal_tags, e.state, e.answer, coalesce(a.name, ''), coalesce(e.answered_at, 0) \
     FROM lqa_errors e LEFT JOIN people p ON p.id = e.person LEFT JOIN people a ON a.id = e.answered_by";

fn error(r: &Row<'_>) -> Result<LqaError> {
    let text = |at: usize| -> Result<Option<Text>> {
        let chars: Option<String> = r.get(at)?;
        let tags: Option<String> = r.get(at + 1)?;
        chars.map(|c| text_from(c, tags.as_deref())).transpose()
    };
    let state: String = r.get(11)?;
    Ok(LqaError {
        id: r.get(0)?,
        segment: r.get(1)?,
        at: r.get(2)?,
        by: r.get(3)?,
        category: r.get(4)?,
        severity: Severity::from_name(&r.get::<_, String>(5)?)?,
        note: r.get(6)?,
        before: text(7)?,
        proposal: text(9)?,
        state: State::ALL
            .into_iter()
            .find(|s| s.name() == state)
            .ok_or_else(|| Error::new("project.damaged", &[&state]))?,
        answer: r.get(12)?,
        answered_by: r.get(13)?,
        answered_at: r.get(14)?,
    })
}

impl Project {
    /// How LQA works here.
    #[must_use]
    pub fn lqa(&self) -> &Lqa {
        &self.lqa
    }

    /// # Errors
    /// When the file cannot be written.
    pub fn set_lqa(&mut self, lqa: &Lqa) -> Result<()> {
        let written = serde_json::to_string(lqa).unwrap_or_default();
        self.set_value(KEY, &written)?;
        self.lqa = lqa.clone();
        Ok(())
    }

    pub(super) fn read_lqa(&self) -> Result<Lqa> {
        let kept = self.value(KEY)?;
        let read = kept.and_then(|v| serde_json::from_str(&v).ok());
        Ok(read.unwrap_or_default())
    }

    /// The errors of a segment, the oldest first.
    ///
    /// # Errors
    /// When the language is not of the project, or the file cannot be read.
    pub fn lqa_errors(&self, id: SegmentId, language: &Language) -> Result<Vec<LqaError>> {
        let sql = format!("{ERRORS} WHERE e.segment = ? AND e.language = ? ORDER BY e.id");
        let mut q = self.db.prepare_cached(&sql)?;
        let mut rows = q.query(params![id, self.target(language)?])?;
        let mut out = Vec::new();
        while let Some(r) = rows.next()? {
            out.push(error(r)?);
        }
        Ok(out)
    }

    /// The errors of a document in a language, by segment.
    ///
    /// # Errors
    /// When the language is not of the project, or the file cannot be read.
    pub fn lqa_errors_in(
        &self,
        document: DocumentId,
        language: &Language,
    ) -> Result<HashMap<SegmentId, Vec<LqaError>>> {
        let sql = format!(
            "{ERRORS} JOIN segments s ON s.id = e.segment JOIN units u ON u.id = s.unit \
             WHERE u.document = ? AND e.language = ? ORDER BY e.id"
        );
        let mut q = self.db.prepare_cached(&sql)?;
        let mut rows = q.query(params![document, self.target(language)?])?;
        let mut out: HashMap<SegmentId, Vec<LqaError>> = HashMap::new();
        while let Some(r) = rows.next()? {
            let one = error(r)?;
            out.entry(one.segment).or_default().push(one);
        }
        Ok(out)
    }

    /// The segments with errors that are open, and how many in all.
    ///
    /// # Errors
    /// When the language is not of the project, or the file cannot be read.
    pub fn lqa_open(&self, language: &Language) -> Result<HashMap<SegmentId, usize>> {
        let mut q = self.db.prepare_cached(
            "SELECT segment, count(*) FROM lqa_errors WHERE language = ? AND state = 'open' GROUP BY segment",
        )?;
        let rows = q.query_map([self.target(language)?], |r| {
            Ok((r.get(0)?, usize::try_from(r.get::<_, i64>(1)?).unwrap_or(0)))
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    fn may_record(&self, role: Role) -> Result<()> {
        if self.lqa.may_record(role) {
            Ok(())
        } else {
            Err(Error::new("lqa.not_you", &[]))
        }
    }

    /// Records an error. Where LQA corrects the texts itself and has written the corrected one, that goes into the
    /// translation at once.
    ///
    /// # Errors
    /// When this role may not record errors, there is no such segment, or the correction cannot go in.
    pub fn record_lqa(
        &mut self,
        id: SegmentId,
        language: &Language,
        role: Role,
        found: &Found,
    ) -> Result<i64> {
        self.at_home()?;
        self.may_record(role)?;
        let segment = self.segment(id, language)?;
        let number = self.target(language)?;
        let before = segment.target().cloned();
        let proposal = proposal_of(found, &segment);
        self.together(|p| {
            let (tx, person) = p.change()?;
            tx.execute(
                "INSERT INTO lqa_errors (segment, language, at, person, category, severity, note, before, before_tags, \
                 proposal, proposal_tags) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
                params![
                    id,
                    number,
                    now(),
                    person,
                    found.category,
                    found.severity.name(),
                    found.note.trim(),
                    before.as_ref().map(Text::chars),
                    before.as_ref().and_then(tags_of),
                    proposal.map(Text::chars),
                    proposal.and_then(tags_of)
                ],
            )?;
            let error = tx.last_insert_rowid();
            tx.commit()?;
            if proposal.is_some() && role == Role::Lqa && p.lqa.corrects {
                p.answer_lqa(error, language, role, Answer::Accept)?;
            }
            Ok(error)
        })
    }

    fn lqa_error(&self, error_id: i64, language: &Language) -> Result<LqaError> {
        let sql = format!("{ERRORS} WHERE e.id = ? AND e.language = ?");
        let mut q = self.db.prepare_cached(&sql)?;
        let mut rows = q.query(params![error_id, self.target(language)?])?;
        match rows.next()? {
            Some(r) => error(r),
            None => Err(Error::new("lqa.gone", &[])),
        }
    }

    /// Changes what an open error says.
    ///
    /// # Errors
    /// When this role may not record errors, or the error is not there or not open any more.
    pub fn change_lqa(
        &mut self,
        error: i64,
        language: &Language,
        role: Role,
        found: &Found,
    ) -> Result<()> {
        self.at_home()?;
        self.may_record(role)?;
        let old = self.lqa_error(error, language)?;
        if old.state != State::Open {
            return Err(Error::new("lqa.not_open", &[]));
        }
        let segment = self.segment(old.segment, language)?;
        let proposal = proposal_of(found, &segment);
        self.together(|p| {
            p.db.execute(
                "UPDATE lqa_errors SET category = ?, severity = ?, note = ?, proposal = ?, proposal_tags = ? WHERE id = ?",
                params![
                    found.category,
                    found.severity.name(),
                    found.note.trim(),
                    proposal.map(Text::chars),
                    proposal.and_then(tags_of),
                    error
                ],
            )?;
            if proposal.is_some() && role == Role::Lqa && p.lqa.corrects {
                p.answer_lqa(error, language, role, Answer::Accept)?;
            }
            Ok(())
        })
    }

    /// Takes an error away, as if nobody had recorded it. The translation stays as it is.
    ///
    /// # Errors
    /// When this role may not record errors, or the error is not there any more.
    pub fn remove_lqa(&mut self, error: i64, language: &Language, role: Role) -> Result<()> {
        self.at_home()?;
        self.may_record(role)?;
        self.lqa_error(error, language)?;
        let before = self.before_error(error, language)?;
        self.db
            .execute("DELETE FROM lqa_errors WHERE id = ?", [error])?;
        self.keep(before);
        Ok(())
    }

    /// An error as it is, to go back to it.
    fn before_error(&self, error: i64, language: &Language) -> Result<Before> {
        let row = self
            .db
            .prepare_cached("SELECT * FROM lqa_errors WHERE id = ?")?
            .query_row([error], |r| {
                (0..r.as_ref().column_count()).map(|i| r.get(i)).collect()
            })
            .optional()?;
        Ok(Before {
            language: self.target(language)?,
            draft: true,
            errors: row.into_iter().collect(),
            ..Before::default()
        })
    }

    /// Says what becomes of an error. A proposal that is accepted is the work of whoever proposed it: it goes into the
    /// translation as a tracked change of theirs, and no confirmation is taken back, as LQA comes after all steps.
    ///
    /// # Errors
    /// When this role may not say it, the error is not there any more, or the segment is locked.
    pub fn answer_lqa(
        &mut self,
        error: i64,
        language: &Language,
        role: Role,
        answer: Answer<'_>,
    ) -> Result<()> {
        self.at_home()?;
        let old = self.lqa_error(error, language)?;
        // whoever records errors can open one again
        let may = self.lqa.may_answer(role) || answer == Answer::Open && self.lqa.may_record(role);
        if !may {
            return Err(Error::new("lqa.not_answered_by_you", &[]));
        }
        let (state, said) = match answer {
            Answer::Accept | Answer::Corrected => (State::Corrected, ""),
            Answer::Reject(why) => (State::Rejected, why.trim()),
            Answer::Open => (State::Open, ""),
        };
        self.together(|p| {
            let mut before = p.before_error(error, language)?;
            if let (Answer::Accept, Some(proposal)) = (answer, &old.proposal) {
                let texts = p.put_correction(&old, language, proposal)?;
                before.rows = texts.rows;
                before.draft = false;
            }
            let (tx, person) = p.change()?;
            let open = state == State::Open;
            tx.execute(
                "UPDATE lqa_errors SET state = ?, answer = ?, answered_by = ?, answered_at = ? WHERE id = ?",
                params![
                    state.name(),
                    said,
                    (!open).then_some(person),
                    (!open).then(now),
                    error
                ],
            )?;
            tx.commit()?;
            p.keep(before);
            Ok(())
        })
    }

    /// Puts a proposal in its segment, as the work of whoever proposed it. Gives what was there before.
    fn put_correction(
        &mut self,
        error: &LqaError,
        language: &Language,
        proposal: &Text,
    ) -> Result<Before> {
        let id = error.segment;
        let old = self.segment(id, language)?;
        if old.locked {
            return Err(Error::new("segment.locked", &[]));
        }
        let number = self.target(language)?;
        let before = Before::of(&self.db, number, &[id])?;
        if old.draft.is_none() && old.translation.as_ref() == Some(proposal) {
            return Ok(before);
        }
        let (text, origin) = (Some(proposal), Origin::Typed);
        let tracked = self.tracked_by(&error.by, &old, text, Role::Lqa, origin);
        let tx = self.db.savepoint()?;
        let person = person_id(&tx, &error.by)?;
        touch(&tx, id, number, person)?;
        set_text(&tx, id, number, text, origin, tracked.as_ref())?;
        Entry {
            segment: id,
            language: number,
            person,
            what: "text",
            role: Some(Role::Lqa),
            text,
        }
        .write(&tx)?;
        tx.commit()?;
        self.header_changed(id, number)?;
        Ok(before)
    }

    /// The score of some documents in a language, and all their errors with the place of their segments, from 1.
    ///
    /// # Errors
    /// When the language is not of the project, or the file cannot be read.
    pub fn lqa_score(
        &self,
        documents: &[DocumentId],
        language: &Language,
    ) -> Result<(Score, Vec<Placed>)> {
        let (mut words, mut all) = (0, Vec::new());
        for &d in documents {
            let mut errors = self.lqa_errors_in(d, language)?;
            for (i, s) in self.segments(d, language)?.iter().enumerate() {
                if !s.header && s.target().is_some_and(|t| !t.is_blank()) {
                    words += words_in(s.source.chars());
                }
                let own = errors.remove(&s.id).unwrap_or_default();
                all.extend(own.into_iter().map(|error| Placed {
                    document: d,
                    number: i + 1,
                    now: s.target().cloned(),
                    error,
                }));
            }
        }
        let score = self.lqa.score(all.iter().map(|p| &p.error), words);
        Ok((score, all))
    }
}

/// The corrected text of an error, if it is another one than the segment has.
fn proposal_of<'a>(found: &'a Found, segment: &Segment) -> Option<&'a Text> {
    let proposal = found.proposal.as_ref().filter(|t| !t.is_blank());
    proposal.filter(|t| segment.target() != Some(t))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn found(category: &str, severity: Severity, state: State) -> LqaError {
        LqaError {
            id: 0,
            segment: 0,
            at: 0,
            by: String::new(),
            category: category.to_owned(),
            severity,
            note: String::new(),
            before: None,
            proposal: None,
            state,
            answer: String::new(),
            answered_by: String::new(),
            answered_at: 0,
        }
    }

    #[test]
    fn the_score() {
        let lqa = Lqa::default();
        let errors = [
            found("Accuracy", Severity::Major, State::Corrected),
            found("Style", Severity::Minor, State::Open),
            found("Accuracy", Severity::Critical, State::Rejected),
            found("Gone", Severity::Neutral, State::Open),
        ];
        let s = lqa.score(&errors, 100);
        assert!((s.points - 5.5).abs() < 1e-9 && (s.score - 0.945).abs() < 1e-9);
        assert_eq!((s.errors, s.open, s.rejected, s.passed), (4, 2, 1, false));
        let kinds: Vec<&str> = s.kinds.iter().map(|(n, _)| n.as_str()).collect();
        assert_eq!(kinds, ["Accuracy", "Style", "Gone"]);
        assert!(lqa.score(&errors, 1000).passed);
        assert!(lqa.score(&errors, 2).score.abs() < 1e-9);
        assert!(lqa.score([], 0).passed && !lqa.score(&errors, 0).passed);
    }

    #[test]
    fn who_may_record() {
        let mut lqa = Lqa::default();
        let roles = [
            Role::Works(Step::Translator),
            Role::Works(Step::Reviewer1),
            Role::Lqa,
        ];
        let may = |lqa: &Lqa| roles.map(|r| lqa.may_record(r));
        assert_eq!(may(&lqa), [true; 3]);
        lqa.who = Who::Reviewers;
        assert_eq!(may(&lqa), [false, true, true]);
        lqa.who = Who::Lqa;
        assert_eq!(may(&lqa), [false, false, true]);
        assert!(!lqa.may_answer(Role::Lqa));
    }
}
