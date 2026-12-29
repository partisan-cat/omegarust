// SPDX-License-Identifier: GPL-3.0-or-later
//! The side of the copy: what it has that the server does not have yet, and what it takes from there. The rest is in
//! `away.rs`.

use std::collections::{BTreeSet, HashMap, HashSet};

use rusqlite::{OptionalExtension as _, params};

use super::{
    Aside, Away, DocumentId, Origin, Project, Segment, SegmentId,
    aside::ASIDE,
    away::{KEY, Mark, SETTLED, SHAPE, Sent, State, TAKEN, Worked, of, read},
    now, person_id, tags_of,
    waiting::Waiting,
};
use crate::{Error, Language, Result, Text, tracked::Tracked, workflow::Step};

/// Which version of a segment a copy has, and which one it had when both were the same. A segment that is not there was
/// never touched. Only copies have the table.
const IN_STEP: &str = "CREATE TABLE IF NOT EXISTS in_step (segment INTEGER PRIMARY KEY, \
     version INTEGER NOT NULL, here INTEGER NOT NULL);";

/// The version of a text that was written for a segment that is not there any more.
const NO_VERSION: i64 = -1;

impl Project {
    /// Makes a file that came from a server the copy of somebody. All of it is in step then.
    ///
    /// # Errors
    /// When the file cannot be written.
    pub fn belongs_to(&mut self, away: Away) -> Result<()> {
        self.db.execute_batch(IN_STEP)?;
        self.db.execute_batch(
            "DELETE FROM in_step; INSERT INTO in_step SELECT segment, version, version FROM translations;",
        )?;
        self.set_value(KEY, &serde_json::to_string(&away).unwrap_or_default())?;
        self.write_value(ASIDE, "[]")?;
        self.away = Some(away);
        Ok(())
    }

    /// Documents of a copy whose segments cannot be changed now, and why: the work was handed in, or others are not ready
    /// with it. It is known only until the project is closed.
    pub fn close_documents(&mut self, closed: HashMap<DocumentId, Error>) {
        self.closed = closed;
    }

    #[must_use]
    pub fn closed_documents(&self) -> &HashMap<DocumentId, Error> {
        &self.closed
    }

    /// What the copy looked like when it was made: see [`Self::shape_of`].
    ///
    /// # Errors
    /// When the file cannot be read.
    pub fn away_shape(&self) -> Result<i64> {
        Ok(self
            .value(SHAPE)?
            .and_then(|v| v.parse().ok())
            .unwrap_or_default())
    }

    pub(super) fn settled(&self) -> Result<Vec<(SegmentId, String, i64)>> {
        let kept = self.value(SETTLED)?;
        Ok(kept
            .and_then(|v| serde_json::from_str(&v).ok())
            .unwrap_or_default())
    }

    pub(super) fn keep_settled(&mut self, all: &[(SegmentId, String, i64)]) -> Result<()> {
        let written = serde_json::to_string(all).unwrap_or_default();
        self.set_value(SETTLED, &written)
    }

    /// Remembers which of the versions beside segments somebody has decided on, for the server.
    /// `taken`: they went into the segments.
    pub(super) fn note_settled(&mut self, these: &[Waiting], taken: bool) -> Result<()> {
        if self.away.is_none() || these.is_empty() {
            return Ok(());
        }
        let these = these.iter().map(|w| (w.segment, w.by.clone(), w.at));
        if taken {
            let mut all = self.taken()?;
            all.extend(these.clone());
            self.keep_taken(&all)?;
        }
        let mut all = self.settled()?;
        all.extend(these);
        self.keep_settled(&all)
    }

    fn taken(&self) -> Result<Vec<(SegmentId, String, i64)>> {
        let kept = self.value(TAKEN)?;
        Ok(kept
            .and_then(|v| serde_json::from_str(&v).ok())
            .unwrap_or_default())
    }

    fn keep_taken(&mut self, all: &[(SegmentId, String, i64)]) -> Result<()> {
        let written = serde_json::to_string(all).unwrap_or_default();
        self.set_value(TAKEN, &written)
    }

    /// The language of a copy: it has one.
    pub(super) fn only_language(&self) -> Result<(i64, Language)> {
        let first = self.targets.first().cloned();
        first.ok_or_else(|| Error::new("project.no_target", &[]))
    }

    /// How many segments have something that the server does not have yet.
    ///
    /// # Errors
    /// When the file cannot be read.
    pub fn count_unsent(&self) -> Result<usize> {
        Ok(self.unsent_ids()?.len())
    }

    pub(super) fn unsent_ids(&self) -> Result<BTreeSet<SegmentId>> {
        // it is asked all the time, and hardly ever is there something new
        let now = Some(self.changes_so_far());
        if self.away.is_none() || self.all_sent.get() == now {
            return Ok(BTreeSet::new());
        }
        let mut q = self.db.prepare_cached(
            "SELECT t.segment FROM translations t LEFT JOIN in_step i ON i.segment = t.segment \
             WHERE t.version != coalesce(i.here, 0) UNION SELECT segment FROM comments WHERE id < 0",
        )?;
        let rows = q.query_map([], |r| r.get(0))?;
        let mut out: BTreeSet<SegmentId> = rows.collect::<rusqlite::Result<_>>()?;
        out.extend(self.settled()?.into_iter().map(|(id, ..)| id));
        out.extend(self.left()?.into_iter().map(|(id, _)| id));
        out.extend(self.unsent_asides()?.into_iter().map(|(id, _)| id));
        if out.is_empty() {
            self.all_sent.set(now);
        }
        Ok(out)
    }

    /// What was done here that the server does not have yet, but for `except`, with the version that each segment has
    /// here. At most `most` of them.
    ///
    /// # Errors
    /// When the file cannot be read.
    pub fn unsent(&self, except: Option<SegmentId>, most: usize) -> Result<Vec<(Sent, i64)>> {
        let ids = self.unsent_ids()?;
        if ids.is_empty() {
            return Ok(Vec::new());
        }
        let (_, language) = self.only_language()?;
        let settled = self.settled()?;
        let taken = self.taken()?;
        let left = self.left()?;
        let asides = self.unsent_asides()?;
        let mut out = Vec::new();
        for id in ids.into_iter().filter(|id| Some(*id) != except).take(most) {
            let s = self.segment(id, &language)?;
            let (version, here): (i64, i64) = self
                .db
                .prepare_cached("SELECT version, here FROM in_step WHERE segment = ?")?
                .query_row([id], |r| Ok((r.get(0)?, r.get(1)?)))
                .optional()?
                .unwrap_or_default();
            let mine = |step: &Step| {
                let by = s.confirmed[*step as usize].as_ref();
                by.is_some_and(|c| c.by == self.person)
            };
            // no version that the server ever had: it goes beside the segment, whatever is in that
            for (_, work) in left.iter().filter(|(of, _)| *of == id) {
                let sent = Sent {
                    segment: id,
                    version: NO_VERSION,
                    work: Some(work.clone()),
                    ..Sent::default()
                };
                out.push((sent, s.version));
            }
            let work = (s.version != here).then(|| Worked {
                text: of(s.translation.as_ref()),
                draft: of(s.draft.as_ref()),
                origin: s.origin.unwrap_or(Origin::Typed).name().to_owned(),
                steps: Step::ALL.into_iter().filter(mine).collect(),
                tracked: s.tracked.as_ref().map(Tracked::to_json),
            });
            let mut q = self.db.prepare_cached(
                "SELECT at, text FROM comments WHERE segment = ? AND id < 0 ORDER BY id DESC",
            )?;
            let comments = q.query_map([id], |r| Ok((r.get(0)?, r.get(1)?)))?;
            let comments: Vec<(i64, String)> = comments.collect::<rusqlite::Result<_>>()?;
            let of_this: Vec<_> = settled.iter().filter(|(of, ..)| *of == id).collect();
            let asides = asides.iter().filter(|(of, _)| *of == id);
            let asides: Vec<Aside> = asides.map(|(_, a)| a.clone()).collect();
            if work.is_none() && comments.is_empty() && of_this.is_empty() && asides.is_empty() {
                continue;
            }
            out.push((
                Sent {
                    segment: id,
                    version,
                    work,
                    comments,
                    settled: of_this
                        .into_iter()
                        .map(|(_, by, at)| (by.clone(), *at))
                        .collect(),
                    asides,
                    taken: (taken.iter().filter(|(of, ..)| *of == id))
                        .map(|(_, by, at)| (by.clone(), *at))
                        .collect(),
                },
                s.version,
            ));
        }
        Ok(out)
    }

    /// The server has got what was sent, and this is how the segment is there now. What was typed here since then stays,
    /// and is sent the next time. Says whether the segment looks different here now.
    ///
    /// # Errors
    /// When the file cannot be written.
    pub fn was_sent(&mut self, sent: &Sent, here: i64, state: &State) -> Result<bool> {
        let id = sent.segment;
        self.db.execute(
            "DELETE FROM comments WHERE segment = ? AND id < 0 AND at IN (SELECT value FROM json_each(?))",
            params![
                id,
                serde_json::to_string(&sent.comments.iter().map(|(at, _)| at).collect::<Vec<_>>())
                    .unwrap_or_default()
            ],
        )?;
        if !sent.settled.is_empty() {
            let mut all = self.settled()?;
            all.retain(|(of, by, at)| {
                *of != id || !sent.settled.iter().any(|(b, a)| b == by && a == at)
            });
            self.keep_settled(&all)?;
        }
        if !sent.taken.is_empty() {
            let mut all = self.taken()?;
            all.retain(|(of, by, at)| {
                *of != id || !sent.taken.iter().any(|(b, a)| b == by && a == at)
            });
            self.keep_taken(&all)?;
        }
        self.asides_sent(id, &sent.asides)?;
        let (_, language) = self.only_language()?;
        if sent.version == NO_VERSION {
            let mut left = self.left()?;
            left.retain(|(of, work)| *of != id || Some(work) != sent.work.as_ref());
            self.keep_left(&left)?;
            self.take_beside(state)?;
            return Ok(false);
        }
        if self.segment(id, &language)?.version == here {
            return self.take_state(state);
        }
        self.in_step(id, state.version, here)?;
        self.take_beside(state)?;
        Ok(false)
    }

    fn in_step(&self, id: SegmentId, version: i64, here: i64) -> Result<()> {
        self.db
            .prepare_cached("INSERT OR REPLACE INTO in_step VALUES (?, ?, ?)")?
            .execute([id, version, here])?;
        Ok(())
    }

    /// The segments of these marks that are another way here, and that are in step otherwise. With `all`, a segment that
    /// is not among the marks was never touched there. `None`: the copy does not know one of them, so it has to be made
    /// again.
    ///
    /// # Errors
    /// When the file cannot be read.
    pub fn stale(&self, marks: &[(SegmentId, Mark)], all: bool) -> Result<Option<Vec<SegmentId>>> {
        if marks.is_empty() && !all {
            return Ok(Some(Vec::new()));
        }
        let (_, language) = self.only_language()?;
        let here = self.marks_of(&language)?;
        let unsent = self.unsent_ids()?;
        let mut version = self
            .db
            .prepare_cached("SELECT version FROM in_step WHERE segment = ?")?;
        let mut there = self
            .db
            .prepare_cached("SELECT 1 FROM segments WHERE id = ?")?;
        let mut marks = marks.to_vec();
        if all {
            let named: HashSet<SegmentId> = marks.iter().map(|(id, _)| *id).collect();
            let mut touched = self
                .db
                .prepare_cached("SELECT segment FROM in_step WHERE version > 0")?;
            let touched = touched.query_map([], |r| r.get(0))?;
            let mut touched: BTreeSet<SegmentId> = touched.collect::<rusqlite::Result<_>>()?;
            touched.extend(here.iter().filter(|(_, m)| m.1 != 0).map(|(id, _)| *id));
            let others = touched.into_iter().filter(|id| !named.contains(id));
            marks.extend(others.map(|id| (id, Mark::default())));
        }
        let mut out = Vec::new();
        for (id, mark) in &marks {
            let has: Option<i64> = version.query_row([id], |r| r.get(0)).optional()?;
            if has.is_none() && !there.exists([id])? {
                return Ok(None);
            }
            let beside = here.get(id).copied().unwrap_or_default().1;
            // what was changed on both sides is told apart when it is sent
            if (has.unwrap_or_default(), beside) != (mark.0, mark.1) && !unsent.contains(id) {
                out.push(*id);
            }
        }
        Ok(Some(out))
    }

    /// Takes a segment as it is on the server. Says whether its text or its state is another one now.
    ///
    /// # Errors
    /// When the file cannot be written.
    pub fn take_state(&mut self, state: &State) -> Result<bool> {
        let (target, language) = self.only_language()?;
        let id = state.segment;
        let old = self.segment(id, &language)?;
        let [text, draft] = [read(state.text.as_ref())?, read(state.draft.as_ref())?];
        let tracked = state.tracked.as_deref().and_then(Tracked::from_json);
        let steps = |s: &Segment| s.confirmed.each_ref().map(Option::is_some);
        let another = old.translation != text
            || old.draft != draft
            || old.locked != state.locked
            || old.tracked != tracked
            || steps(&old) != state.confirmed.each_ref().map(Option::is_some)
            // the mark beside its number
            || self.lqa_errors(id, &language)?.is_empty() != state.errors.is_empty();
        let tx = self.db.savepoint()?;
        let mut people = [None; 3];
        for (at, by) in people.iter_mut().zip(&state.confirmed) {
            *at = by.as_ref().map(|(by, _)| person_id(&tx, by)).transpose()?;
        }
        let at = |n: usize| state.confirmed[n].as_ref().map(|(_, at)| *at);
        // the version never goes back: whoever has seen the other one here must notice
        let here = old.version + 1;
        tx.prepare_cached(
            "INSERT OR REPLACE INTO translations (segment, language, text, tags, origin, draft, draft_tags, locked, \
             by1, at1, by2, at2, by3, at3, changed_at, version, tracked) \
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
        )?
        .execute(params![
            id,
            target,
            text.as_ref().map(Text::chars),
            text.as_ref().and_then(tags_of),
            state.origin,
            draft.as_ref().map(Text::chars),
            draft.as_ref().and_then(tags_of),
            state.locked,
            people[0],
            at(0),
            people[1],
            at(1),
            people[2],
            at(2),
            state.changed_at,
            here,
            tracked.as_ref().map(Tracked::to_json)
        ])?;
        tx.commit()?;
        self.in_step(id, state.version, here)?;
        self.take_beside(state)?;
        Ok(another)
    }

    /// The comments, the history, the other versions of a segment and what was said about it, as they are on the server.
    fn take_beside(&mut self, state: &State) -> Result<()> {
        let (target, language) = self.only_language()?;
        let id = state.segment;
        let settled = self.settled()?;
        let tx = self.db.savepoint()?;
        tx.prepare_cached("DELETE FROM comments WHERE segment = ? AND id > 0")?
            .execute([id])?;
        for c in &state.comments {
            tx.prepare_cached(
                "INSERT OR REPLACE INTO comments (id, segment, language, at, person, text) VALUES (?, ?, ?, ?, ?, ?)",
            )?
            .execute(params![c.id, id, target, c.at, person_id(&tx, &c.by)?, c.text])?;
        }
        tx.prepare_cached("DELETE FROM history WHERE segment = ?")?
            .execute([id])?;
        for h in &state.history {
            let by = h.by.as_ref().map(|by| person_id(&tx, by)).transpose()?;
            let (text, tags) = h.text.as_ref().map(|t| (&t.0, &t.1)).unzip();
            tx.prepare_cached(
                "INSERT INTO history (segment, language, at, person, what, step, text, tags) \
                 VALUES (?, ?, ?, ?, ?, ?, ?, ?)",
            )?
            .execute(params![
                id,
                target,
                h.at,
                by,
                h.what,
                h.step,
                text,
                tags.and_then(Option::as_ref)
            ])?;
        }
        tx.prepare_cached("DELETE FROM lqa_errors WHERE segment = ?")?
            .execute([id])?;
        for e in &state.errors {
            let by = person_id(&tx, &e.by)?;
            let answered = e.answered_by.as_ref();
            let answered = answered.map(|by| person_id(&tx, by)).transpose()?;
            let (before, proposal) = (read(e.before.as_ref())?, read(e.proposal.as_ref())?);
            tx.prepare_cached(
                "INSERT OR REPLACE INTO lqa_errors (id, segment, language, at, person, category, severity, note, before, \
                 before_tags, proposal, proposal_tags, state, answer, answered_by, answered_at) \
                 VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
            )?
            .execute(params![
                e.id,
                id,
                target,
                e.at,
                by,
                e.category,
                e.severity,
                e.note,
                before.as_ref().map(Text::chars),
                before.as_ref().and_then(tags_of),
                proposal.as_ref().map(Text::chars),
                proposal.as_ref().and_then(tags_of),
                e.state,
                e.answer,
                answered,
                e.answered_at
            ])?;
        }
        tx.commit()?;
        let mut all = self.all_waiting()?;
        let before = all.clone();
        all.retain(|w| w.segment != id || w.language != language.code());
        let decided = |w: &&Waiting| {
            let same =
                |(of, by, at): &(SegmentId, String, i64)| *of == id && *by == w.by && *at == w.at;
            !settled.iter().any(same)
        };
        all.extend(state.waiting.iter().filter(decided).cloned());
        if all != before {
            self.keep_waiting(&all)?;
        }
        self.take_asides(id, &state.asides)
    }

    /// Puts what an older copy has, and the server does not, into this newer one, where it goes on waiting to be sent.
    /// How many segments with something are not there any more: those are only in the older copy.
    ///
    /// # Errors
    /// When one of the files cannot be read or written.
    pub fn carry_over(&mut self, old: &Self) -> Result<usize> {
        let (target, language) = self.only_language()?;
        let mut left = 0;
        for (sent, _) in old.unsent(None, usize::MAX)? {
            let id = sent.segment;
            let now = match self.segment(id, &language) {
                Ok(now) => now,
                Err(e) if e.key == "segment.missing" => {
                    // it can be joined or split now
                    match (self.in_place_of(old, id)?, &sent.work) {
                        (Some(now), Some(work)) => self.leave(now, work)?,
                        // what was said about it goes with it
                        (_, None) if sent.comments.is_empty() => {}
                        _ => left += 1,
                    }
                    continue;
                }
                Err(e) => return Err(e),
            };
            if sent.version == NO_VERSION {
                if let Some(work) = &sent.work {
                    self.leave(id, work)?;
                }
                continue;
            }
            if let Some(work) = &sent.work {
                let tx = self.db.savepoint()?;
                let me = person_id(&tx, &old.person)?;
                let at = now_or(&old.segment(id, &language)?);
                let by = |step: Step| work.steps.contains(&step).then_some(me);
                // a confirmation that somebody else gave stays, if it was for this text
                let same = of(now.translation.as_ref()) == work.text;
                let mut row = Vec::new();
                for step in Step::ALL {
                    let kept = now.confirmed[step as usize].as_ref().filter(|_| same);
                    let kept = kept
                        .map(|c| Ok::<_, Error>((person_id(&tx, &c.by)?, c.at)))
                        .transpose()?;
                    row.push(by(step).map(|p| (p, at)).or(kept));
                }
                let one = |n: usize| (row[n].map(|r| r.0), row[n].map(|r| r.1));
                let (text, draft) = (read(work.text.as_ref())?, read(work.draft.as_ref())?);
                tx.execute(
                    "INSERT OR REPLACE INTO translations (segment, language, text, tags, origin, draft, draft_tags, \
                     locked, by1, at1, by2, at2, by3, at3, changed_by, changed_at, version, tracked) \
                     VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
                    params![
                        id,
                        target,
                        text.as_ref().map(Text::chars),
                        text.as_ref().and_then(tags_of),
                        work.origin,
                        draft.as_ref().map(Text::chars),
                        draft.as_ref().and_then(tags_of),
                        now.locked,
                        one(0).0,
                        one(0).1,
                        one(1).0,
                        one(1).1,
                        one(2).0,
                        one(2).1,
                        me,
                        at,
                        now.version + 1,
                        work.tracked
                    ],
                )?;
                tx.commit()?;
                // the version that it was made from: if the server has another one now, both are kept there
                self.in_step(id, sent.version, now.version)?;
            }
            for (at, text) in &sent.comments {
                self.add_comment(id, target, &old.person, *at, text)?;
            }
            let mut settled = self.settled()?;
            settled.extend(sent.settled.iter().map(|(by, at)| (id, by.clone(), *at)));
            self.keep_settled(&settled)?;
            let mut taken = self.taken()?;
            taken.extend(sent.taken.iter().map(|(by, at)| (id, by.clone(), *at)));
            self.keep_taken(&taken)?;
            self.carry_asides(id, &sent.asides)?;
        }
        self.carry_settings(old)?;
        self.carry_personal(old)?;
        Ok(left)
    }

    /// What is only in copies: colours, and lists of segments.
    fn carry_personal(&mut self, old: &Self) -> Result<()> {
        let (target, language) = self.only_language()?;
        let me = person_id(&self.db, &old.person)?;
        let mut q = old
            .db
            .prepare("SELECT segment, side, first, colour, text, at FROM highlights ORDER BY id")?;
        let mut rows = q.query([])?;
        while let Some(r) = rows.next()? {
            self.db.execute(
                "INSERT INTO highlights (segment, language, side, first, colour, text, person, at) \
                 SELECT ?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8 WHERE EXISTS (SELECT 1 FROM segments WHERE id = ?1)",
                params![
                    r.get::<_, i64>(0)?,
                    target,
                    r.get::<_, i64>(1)?,
                    r.get::<_, i64>(2)?,
                    r.get::<_, i64>(3)?,
                    r.get::<_, String>(4)?,
                    me,
                    r.get::<_, i64>(5)?
                ],
            )?;
        }
        let mut q = old
            .db
            .prepare("SELECT name, conditions, segments, words, made_at FROM views ORDER BY id")?;
        let mut rows = q.query([])?;
        while let Some(r) = rows.next()? {
            self.db.execute(
                "INSERT OR IGNORE INTO views (language, person, name, conditions, segments, words, made_at) \
                 VALUES (?, ?, ?, ?, ?, ?, ?)",
                params![
                    target,
                    me,
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, i64>(3)?,
                    r.get::<_, i64>(4)?
                ],
            )?;
        }
        for (id, aside) in old.older_asides()? {
            if self.segment(id, &language).is_ok() {
                self.carry_asides(id, &[aside])?;
            }
        }
        // new queries that could not be written in the sheet yet, and what was seen of the others
        for key in ["queries_waiting", "queries_seen"] {
            if let Some(kept) = old.value(key)? {
                self.write_value(key, &kept)?;
            }
        }
        for table in ["memories", "term_bases"] {
            let mut q = old
                .db
                .prepare(&format!("SELECT path, writes FROM {table} ORDER BY id"))?;
            let mut rows = q.query([])?;
            while let Some(r) = rows.next()? {
                self.db.execute(
                    &format!(
                        "INSERT OR IGNORE INTO {table} (language, path, writes) VALUES (?, ?, ?)"
                    ),
                    params![target, r.get::<_, String>(0)?, r.get::<_, i64>(1)?],
                )?;
            }
        }
        Ok(())
    }

    /// Writes down a comment. In a copy it gets a number below 0, until the server gives it one.
    pub(super) fn add_comment(
        &self,
        id: SegmentId,
        language: i64,
        person: &str,
        at: i64,
        text: &str,
    ) -> Result<()> {
        let person = person_id(&self.db, person)?;
        let below = "SELECT min(0, coalesce(min(id), 0)) - 1 FROM comments";
        let number: Option<i64> = if self.away.is_some() {
            Some(self.db.query_row(below, [], |r| r.get(0))?)
        } else {
            None
        };
        self.db.execute(
            "INSERT INTO comments (id, segment, language, at, person, text) VALUES (?, ?, ?, ?, ?, ?)",
            params![number, id, language, at, person, text],
        )?;
        Ok(())
    }

    /// Adds a comment that somebody wrote in a copy.
    ///
    /// # Errors
    /// When there is no such segment, or the file cannot be written.
    pub fn comment_from(
        &mut self,
        id: SegmentId,
        language: &Language,
        at: i64,
        text: &str,
    ) -> Result<()> {
        self.segment(id, language)?;
        let text: String = text.chars().take(10_000).collect();
        if text.trim().is_empty() {
            return Ok(());
        }
        let person = self.person.clone();
        // it can come twice, if the answer was lost on the way
        let at = at.clamp(0, now());
        let there = self.comments(id, language)?;
        if there
            .iter()
            .any(|c| c.by == person && c.at == at && c.text == text)
        {
            return Ok(());
        }
        self.add_comment(id, self.target(language)?, &person, at, &text)
    }
}

/// When a segment was changed last.
fn now_or(s: &Segment) -> i64 {
    if s.changed_at == 0 {
        now()
    } else {
        s.changed_at
    }
}
