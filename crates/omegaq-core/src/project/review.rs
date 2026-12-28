// SPDX-License-Identifier: GPL-3.0-or-later
//! Review files of a project: what goes into them, and what is taken from one that comes back.

use std::{collections::HashMap, ops::Range};

use rusqlite::params;

use super::{
    Confirmed, DocumentId, Highlight, Origin, Project, Segment, SegmentId, now, person_id,
    undo::Before, waiting::Waiting,
};
use crate::{
    Error, Language, Result, Text,
    review::{About, Back, Key, Options, Row, write},
    tracked::{Mark, Tracked},
    workflow::{Order, Role, Step},
};

/// What was taken from a review file.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Taken {
    /// Rows in the file.
    pub rows: usize,
    /// Segments with another text or other marks than before.
    pub changed: usize,
    pub confirmed: usize,
    pub comments: usize,
    /// Changed in the file, but locked or confirmed by a later step: left as they are.
    pub left: usize,
    /// Changed in the file and here too since the file was made: what came back waits beside them, and a person
    /// chooses. Their document and number, from 1.
    pub newer: Vec<(String, usize)>,
    /// The project has no such segment.
    pub missing: usize,
    /// The first segment that changed.
    pub first: Option<SegmentId>,
    /// Those that are confirmed now and were not, or have another text.
    pub news: Vec<SegmentId>,
}

/// How far a segment is confirmed: 0 nobody, 1 to 3 the steps.
fn level(steps: &[Option<Confirmed>; 3]) -> u8 {
    let last = steps.iter().rposition(Option::is_some);
    last.and_then(|n| u8::try_from(n + 1).ok()).unwrap_or(0)
}

impl Project {
    /// A review file for the segments of documents: for all, or for those of `wanted`, in that order. `name` is what
    /// the file is said to be of: a document or a view.
    ///
    /// # Errors
    /// When there is no segment, or the file cannot be made.
    pub fn review(
        &self,
        name: &str,
        documents: &[DocumentId],
        language: &Language,
        wanted: Option<&[SegmentId]>,
        options: Options,
    ) -> Result<Vec<u8>> {
        let highlights = self.highlights(language)?;
        let order: Option<HashMap<SegmentId, usize>> =
            wanted.map(|w| w.iter().enumerate().map(|(i, id)| (*id, i)).collect());
        let mut all: Vec<(usize, Segment)> = Vec::new();
        for document in documents {
            all.extend((1..).zip(self.segments(*document, language)?));
        }
        all.retain(|(_, s)| !s.header && order.as_ref().is_none_or(|o| o.contains_key(&s.id)));
        if let Some(order) = &order {
            all.sort_by_key(|(_, s)| order.get(&s.id));
        }
        if documents.len() > 1 {
            // numbers of several documents would say nothing
            all = (1..).zip(all.into_iter().map(|(_, s)| s)).collect();
        }
        let mut rows = Vec::new();
        for (number, s) in all {
            let target = s.target().cloned().unwrap_or_default();
            let place = |h: &Highlight| -> Option<(bool, Range<usize>, u8)> {
                let text = if h.target { &target } else { &s.source };
                Some((h.target, h.range(text)?, h.colour))
            };
            let marks = highlights.get(&s.id).into_iter().flatten();
            let comments = self.comments(s.id, language)?.into_iter();
            rows.push(Row {
                key: Key::new(s.id, s.version, &s.source),
                number,
                highlights: marks.filter_map(place).collect(),
                comments: comments.map(|c| (c.by, c.at, c.text)).collect(),
                steps: s.confirmed.each_ref().map(Option::is_some),
                locked: s.locked,
                target: s.tracked.clone().unwrap_or_else(|| Tracked::of(&target)),
                name: s.name,
                source: s.source,
            });
        }
        let about = About {
            project: self.name.clone(),
            document: name.to_owned(),
            source: self.source.clone(),
            target: language.clone(),
            person: self.person.clone(),
            at: now(),
        };
        write(&rows, &about, options)
    }

    /// Takes what somebody changed in a review file, as one change that can be taken back. New texts are drafts with
    /// tracked changes; those that the file does not track are by `by`. An XLIFF file may also say that a text is
    /// confirmed: then it is, at the role's step.
    ///
    /// # Errors
    /// When the language is not of the project, or the project file cannot be written.
    pub fn take_review(
        &mut self,
        language: &Language,
        role: Role,
        back: &[Back],
        by: &str,
    ) -> Result<Taken> {
        let number = self.target(language)?;
        let highlights = self.highlights(language)?;
        let mut taken = Taken {
            rows: back.len(),
            ..Taken::default()
        };
        let mut aside = Vec::new();
        self.together(|p| {
            for row in back {
                let segment = match p.segment(row.key.segment, language) {
                    Ok(s) if row.key.is_for(&s.source) => s,
                    Ok(_) => {
                        taken.missing += 1;
                        continue;
                    }
                    Err(e) if e.key == "segment.missing" => {
                        taken.missing += 1;
                        continue;
                    }
                    Err(e) => return Err(e),
                };
                let marks = highlights.get(&segment.id).map_or(&[][..], Vec::as_slice);
                let to = (&mut taken, &mut aside);
                p.take_row(&segment, marks, number, language, role, row, by, to)?;
            }
            p.set_aside(aside)
        })?;
        Ok(taken)
    }

    /// Takes what somebody did in another program, as their work at a step. It goes into the segments, and what the
    /// file says is confirmed is confirmed by them. Rows that are as the segments are change nothing.
    pub(crate) fn take_work(
        &mut self,
        language: &Language,
        step: Step,
        back: &[Back],
        by: &str,
    ) -> Result<Taken> {
        self.target(language)?;
        let mut taken = Taken {
            rows: back.len(),
            ..Taken::default()
        };
        let me = std::mem::replace(&mut self.person, by.to_owned());
        let done = self.together(|p| {
            let mut aside = Vec::new();
            for row in back {
                match p.segment(row.key.segment, language) {
                    Ok(s) if row.key.is_for(&s.source) => {
                        let to = (&mut taken, &mut aside);
                        p.take_translation(&s, language, step, row, by, to)?;
                    }
                    Ok(_) => taken.missing += 1,
                    Err(e) if e.key == "segment.missing" => taken.missing += 1,
                    Err(e) => return Err(e),
                }
            }
            p.set_aside(aside)
        });
        self.person = me;
        done?;
        Ok(taken)
    }

    fn take_translation(
        &mut self,
        old: &Segment,
        language: &Language,
        step: Step,
        row: &Back,
        by: &str,
        (taken, aside): (&mut Taken, &mut Vec<Waiting>),
    ) -> Result<()> {
        let was = old.target().cloned().unwrap_or_default();
        let mut known = was.clone();
        known.push_text(&old.source);
        let text = row.read(&known).target.text();
        let done = old.confirmed[step as usize..].iter().any(Option::is_some);
        let confirms =
            row.level.is_some_and(|l| l > 0) && (text != was || !done) && !text.is_blank();
        if text == was && !confirms {
            return Ok(());
        }
        if old.locked {
            taken.left += 1;
            return Ok(());
        }
        let role = Role::Works(step);
        let mut newer = old.version != row.key.version && text != was && !was.is_blank();
        if newer && old.draft.is_none() {
            // the same person sends it again, with corrections: what is here is their own work
            let mut last = self.history(old.id, language)?.into_iter();
            newer = last.rfind(|e| e.text.is_some()).is_none_or(|e| e.by != by);
        }
        let later = old.confirmations().may_change(role).is_err();
        if newer || later {
            let place = self.place_of(old, language)?;
            let theirs = (text, by);
            let document = place.0.clone();
            aside.push(Self::waiting_of(
                old,
                language,
                theirs,
                (step, confirms),
                document,
            ));
            taken.newer.push(place);
            return Ok(());
        }
        if confirms {
            self.confirm(old.id, language, role, Order::SameTime, Some(&text))?;
            taken.confirmed += 1;
            taken.news.push(old.id);
        } else {
            self.register(old.id, language, role, Some(&text), Origin::Typed)?;
        }
        if text != was {
            taken.changed += 1;
        }
        taken.first = taken.first.or(Some(old.id));
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    fn take_row(
        &mut self,
        old: &Segment,
        marks: &[Highlight],
        number: i64,
        language: &Language,
        role: Role,
        row: &Back,
        by: &str,
        (taken, aside): (&mut Taken, &mut Vec<Waiting>),
    ) -> Result<()> {
        taken.comments += self.take_comments(old.id, number, language, row, by)?;
        let was = old.target().cloned().unwrap_or_default();
        // of several equal tags those that the translation has come first
        let mut known = was.clone();
        known.push_text(&old.source);
        let read = row.read(&known);
        let text = read.target.text();
        let mark = Mark {
            by: by.to_owned(),
            at: now(),
        };
        let before = old.tracked.clone().unwrap_or_else(|| Tracked::of(&was));
        let tracked = if row.has_marks {
            // changed without tracking it: what is not marked is not what was there
            let mut tracked = read.target.clone();
            if tracked.before() != before.before() && !tracked.has_changes() {
                tracked = before.clone();
                tracked.change(&text, Some(&mark));
            }
            tracked
        } else {
            let mut tracked = before.clone();
            tracked.change(&text, Some(&mark));
            tracked
        };
        let same_marks = !row.has_marks || same(&tracked, &before);
        let confirms = row
            .level
            .is_some_and(|l| l > 0 && (text != was || l > level(&old.confirmed)));
        let highlights = row.has_marks && other_highlights(marks, &text, &read);
        if text == was && same_marks && !confirms && !highlights {
            return Ok(());
        }
        if old.version != row.key.version && text != was && !was.is_blank() {
            let place = self.place_of(old, language)?;
            let step = match role {
                Role::Works(step) => step,
                Role::Lqa => Step::Translator,
            };
            let theirs = (text, by);
            let document = place.0.clone();
            aside.push(Self::waiting_of(
                old,
                language,
                theirs,
                (step, confirms),
                document,
            ));
            taken.newer.push(place);
            return Ok(());
        }
        if highlights {
            let whole = 0..text.chars().len();
            self.highlight(old.id, language, true, &text, whole, None)?;
            for (range, colour) in &read.highlights {
                let colour = Some(*colour);
                self.highlight(old.id, language, true, &text, range.clone(), colour)?;
            }
        }
        if text == was && same_marks && !confirms {
            taken.changed += 1;
            taken.first = taken.first.or(Some(old.id));
            return Ok(());
        }
        if self.to_change(old.id, language, role).is_err() {
            taken.left += 1;
            return Ok(());
        }
        let undo = Before::of(&self.db, number, &[old.id])?;
        self.keep_draft(old.id, language, role, &text)?;
        if confirms && !text.is_blank() {
            self.confirm(old.id, language, role, Order::SameTime, None)?;
            taken.confirmed += 1;
            taken.news.push(old.id);
        }
        self.db
            .prepare_cached(
                "UPDATE translations SET tracked = ?, version = version + 1 WHERE segment = ? AND language = ?",
            )?
            .execute(params![
                tracked.has_changes().then(|| tracked.to_json()),
                old.id,
                number
            ])?;
        self.keep(undo);
        if text != was || !same_marks || highlights {
            taken.changed += 1;
        }
        taken.first = taken.first.or(Some(old.id));
        Ok(())
    }

    /// The comments that are not there yet; how many.
    fn take_comments(
        &mut self,
        id: SegmentId,
        number: i64,
        language: &Language,
        row: &Back,
        by: &str,
    ) -> Result<usize> {
        if row.comments.is_empty() {
            return Ok(0);
        }
        let there = self.comments(id, language)?;
        let mut count = 0;
        for (who, at, text) in &row.comments {
            // Excel has "Ana: Too long?" in its cell
            let known = there
                .iter()
                .any(|c| c.text == *text || format!("{}: {}", c.by, c.text) == *text);
            if known
                || there
                    .iter()
                    .any(|c| c.text.lines().any(|l| l.trim() == text))
            {
                continue;
            }
            let who = if who.is_empty() { by } else { who };
            let person = person_id(&self.db, who)?;
            let at = if *at == 0 { now() } else { *at };
            self.db.execute(
                "INSERT INTO comments (segment, language, at, person, text) VALUES (?, ?, ?, ?, ?)",
                params![id, number, at, person, text],
            )?;
            count += 1;
        }
        Ok(count)
    }

    /// The document of a segment and its number there.
    fn place_of(&self, segment: &Segment, language: &Language) -> Result<(String, usize)> {
        let document: DocumentId = self.db.query_row(
            "SELECT document FROM units WHERE id = ?",
            [segment.unit],
            |r| r.get(0),
        )?;
        let name = self.documents()?.into_iter().find(|d| d.id == document);
        let name = name.ok_or_else(|| Error::new("segment.missing", &[&segment.id]))?;
        let all = self.segments(document, language)?;
        let at = all.iter().position(|s| s.id == segment.id);
        Ok((name.name, at.map_or(0, |n| n + 1)))
    }
}

/// Whether the highlights of a translation are others than those of the file.
fn other_highlights(there: &[Highlight], text: &Text, read: &crate::review::Read) -> bool {
    let mut there: Vec<(Range<usize>, u8)> = (there.iter().filter(|h| h.target))
        .filter_map(|h| Some((h.range(text)?, h.colour)))
        .collect();
    there.sort_by_key(|(r, _)| r.start);
    there != read.highlights
}

/// The same pieces by the same people. The files keep only the seconds of a time.
fn same(a: &Tracked, b: &Tracked) -> bool {
    let of = |m: &Option<Mark>| m.as_ref().map(|m| (m.by.clone(), m.at / 1000));
    let all = |t: &Tracked| -> Vec<_> {
        let pieces = t.pieces().iter();
        pieces
            .map(|p| (p.text.clone(), of(&p.added), of(&p.taken)))
            .collect()
    };
    all(a) == all(b)
}
