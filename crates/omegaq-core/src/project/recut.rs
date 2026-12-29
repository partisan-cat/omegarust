// SPDX-License-Identifier: GPL-3.0-or-later
//! Joining and splitting in a project of a server: it is done there, and the copies follow without being made again.
//! What somebody has written for a segment that is not there any more goes beside the one in its place.

use rusqlite::{OptionalExtension as _, params};
use serde::{Deserialize, Serialize};

use super::{
    Project, SegmentId,
    away::{GROUND, LEFT, SHAPE, Worked, Written, of, read},
    read::CURRENT,
    undo::Before,
    views::in_views,
};
use crate::{
    Error, Language, Result,
    formats::forms::SHOWN,
    segmentation::between,
    workflow::{Role, Step},
};

/// How a unit is cut in a language now.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Cut {
    pub unit: i64,
    /// Its segments, each with where it begins and ends.
    pub segments: Vec<(SegmentId, i64, i64)>,
}

impl Project {
    fn cut_of_unit(&self, unit: i64, target: i64) -> Result<Cut> {
        let mut q = self.db.prepare_cached(&format!(
            "SELECT s.id, s.first, s.last FROM units u JOIN segments s ON s.unit = u.id \
             JOIN document_languages d ON d.document = u.document AND d.language = ?1 \
             WHERE u.id = ?2 AND {SHOWN} AND {CURRENT} ORDER BY s.first"
        ))?;
        let rows = q.query_map([target, unit], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
        Ok(Cut {
            unit,
            segments: rows.collect::<rusqlite::Result<_>>()?,
        })
    }

    fn unit_of(&self, id: SegmentId) -> Result<Option<i64>> {
        let mut q = self
            .db
            .prepare_cached("SELECT unit FROM segments WHERE id = ?")?;
        Ok(q.query_row([id], |r| r.get(0)).optional()?)
    }

    /// How the unit of a segment is cut now; the segment itself can be one that is not there any more.
    ///
    /// # Errors
    /// When there never was such a segment, or the file cannot be read.
    pub fn cut_around(&self, id: SegmentId, language: &Language) -> Result<Cut> {
        let missing = || Error::new("segment.missing", &[&id]);
        let unit = self.unit_of(id)?.ok_or_else(missing)?;
        self.cut_of_unit(unit, self.target(language)?)
    }

    /// The units in which somebody has ever joined or split something, as they are cut in a language now.
    ///
    /// # Errors
    /// When the language is not of the project, or the file cannot be read.
    pub fn recut_units(&self, language: &Language) -> Result<Vec<Cut>> {
        let target = self.target(language)?;
        let mut q = self
            .db
            .prepare_cached("SELECT DISTINCT unit FROM segments WHERE shared = 0")?;
        let units = q.query_map([], |r| r.get(0))?;
        let units: Vec<i64> = units.collect::<rusqlite::Result<_>>()?;
        let cuts = units.into_iter().map(|u| self.cut_of_unit(u, target));
        cuts.collect()
    }

    /// Takes back a joining or splitting that this program has done, if nobody has worked on what came of it: these
    /// segments, with their versions. Whatever else happened meanwhile stays.
    ///
    /// # Errors
    /// When it is too late, or this role may not change the segments.
    pub fn undo_cut(
        &mut self,
        now: &[(SegmentId, i64)],
        language: &Language,
        role: Role,
    ) -> Result<()> {
        let late = || Error::new("cut.too_late", &[]);
        for (id, version) in now {
            if self.to_change(*id, language, role)?.version != *version {
                return Err(late());
            }
        }
        let target = self.target(language)?;
        let ids: Vec<SegmentId> = now.iter().map(|(id, _)| *id).collect();
        let made = |b: &Before| {
            let replaced = b.replaced.as_ref().is_some_and(|(_, new)| *new == ids);
            b.language == target && replaced
        };
        let mut last = self.undo.iter();
        let last = last.rposition(|all| matches!(&all[..], [one] if made(one)));
        let before = if let Some(at) = last {
            self.undo.remove(at).pop()
        } else {
            let mut cuts = self.cuts.iter();
            let at = cuts.rposition(|(by, b)| *by == self.person && made(b));
            at.map(|at| self.cuts.remove(at).1)
        };
        let before = before.ok_or_else(late)?;
        let (tx, person) = self.change()?;
        before.restore(&tx, person, |_| true)?;
        // what was said since then
        let first = before.replaced.as_ref().and_then(|(old, _)| old.first());
        for (table, id) in ["comments", "lqa_errors", "highlights"]
            .into_iter()
            .flat_map(|t| ids.iter().map(move |id| (t, id)))
        {
            tx.execute(
                &format!("UPDATE {table} SET segment = ? WHERE segment = ? AND language = ?"),
                params![first, id, target],
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    // ------------------------------------------------------------------ in the copy

    /// Cuts units as they are cut on the server. Says whether any was cut another way here.
    ///
    /// # Errors
    /// When the file cannot be written.
    pub fn take_cuts(&mut self, cuts: &[Cut]) -> Result<bool> {
        let (target, language) = self.only_language()?;
        let unsent = self.unsent_ids()?;
        let mut gone = Vec::new();
        for cut in cuts {
            let old = self.cut_of_unit(cut.unit, target)?;
            let known: Option<i64> = self
                .db
                .query_row("SELECT 1 FROM units WHERE id = ?", [cut.unit], |r| r.get(0))
                .optional()?;
            if old == *cut || known.is_none() || cut.segments.is_empty() {
                continue;
            }
            let is_new = |id: SegmentId| cut.segments.iter().any(|(new, ..)| *new == id);
            let these: Vec<SegmentId> = old.segments.iter().map(|(id, ..)| *id).collect();
            let these: Vec<SegmentId> = these.into_iter().filter(|id| !is_new(*id)).collect();
            // what was written for them and not sent yet
            let mut texts = Vec::new();
            for id in these.iter().filter(|id| unsent.contains(id)) {
                let s = self.segment(*id, &language)?;
                let left = self.left()?.into_iter().filter(|(of, _)| of == id);
                texts.extend(left.map(|(_, work)| (*id, work)));
                if self.is_ahead(*id, s.version)? {
                    let mine = |step: &Step| {
                        let by = s.confirmed[*step as usize].as_ref();
                        by.is_some_and(|c| c.by == self.person)
                    };
                    texts.push((
                        *id,
                        Worked {
                            text: of(s.translation.as_ref()),
                            draft: of(s.draft.as_ref()),
                            origin: s.origin.unwrap_or(super::Origin::Typed).name().to_owned(),
                            steps: Step::ALL.into_iter().filter(mine).collect(),
                            tracked: None,
                        },
                    ));
                }
            }
            let tx = self.db.savepoint()?;
            tx.prepare_cached("UPDATE segments SET shared = 0 WHERE unit = ?")?
                .execute([cut.unit])?;
            for (id, first, last) in &cut.segments {
                tx.prepare_cached(
                    "INSERT INTO segments (id, unit, first, last, shared) VALUES (?, ?, ?, ?, 1) \
                     ON CONFLICT (id) DO UPDATE SET shared = 1",
                )?
                .execute([*id, cut.unit, *first, *last])?;
            }
            let new = cut.segments.iter().map(|(id, ..)| *id);
            let new: Vec<SegmentId> = new
                .filter(|id| !old.segments.iter().any(|(o, ..)| o == id))
                .collect();
            in_views(&tx, target, &these, &new)?;
            tx.commit()?;
            for (id, first, _) in old.segments.iter().filter(|(id, ..)| these.contains(id)) {
                let Some(now) = covering(cut, *first) else {
                    continue;
                };
                for (_, work) in texts.iter().filter(|(of, _)| of == id) {
                    self.leave(now, work)?;
                }
                self.move_asides(*id, now)?;
                self.db.execute(
                    "UPDATE comments SET segment = ? WHERE segment = ? AND id < 0",
                    [now, *id],
                )?;
                self.db.execute(
                    "UPDATE highlights SET segment = ? WHERE segment = ?",
                    [now, *id],
                )?;
                // nothing of it is sent any more, and it is out of step if it ever comes back
                self.db
                    .execute("DELETE FROM translations WHERE segment = ?", [id])?;
                for table in ["in_step", "comments", "lqa_errors", "qa_ignored"] {
                    self.db
                        .execute(&format!("DELETE FROM {table} WHERE segment = ?"), [id])?;
                }
            }
            gone.extend(these);
        }
        if gone.is_empty() {
            return Ok(false);
        }
        self.forget_asides(&gone)?;
        let mut left = self.left()?;
        left.retain(|(id, _)| !gone.contains(id));
        self.keep_left(&left)?;
        let mut settled = self.settled()?;
        settled.retain(|(id, ..)| !gone.contains(id));
        self.keep_settled(&settled)?;
        // nobody can go back to a segment that is not there
        let of_gone = |b: &Before| b.rows.iter().any(|(id, _)| gone.contains(id));
        self.undo.retain(|all| !all.iter().any(of_gone));
        Ok(true)
    }

    /// Whether the copy has just the segments that it should have; it remembers it then.
    ///
    /// # Errors
    /// When the file cannot be read or written.
    pub fn has_shape(&mut self, ground: i64, shape: i64) -> Result<bool> {
        let kept = self.value(GROUND)?.and_then(|v| v.parse().ok());
        if kept != Some(ground) {
            return Ok(false);
        }
        if self.away_shape()? == shape {
            return Ok(true);
        }
        let (_, language) = self.only_language()?;
        let mut seen = Vec::new();
        for d in self.documents()? {
            seen.extend(self.segments(d.id, &language)?.iter().map(|s| s.id));
        }
        let same = Self::shape_of(ground, &seen) == shape;
        if same {
            self.set_value(SHAPE, &shape.to_string())?;
        }
        Ok(same)
    }

    /// Whether only the cuts can be another way than when the copy was made.
    ///
    /// # Errors
    /// When the file cannot be read.
    pub fn has_ground(&self, ground: i64) -> Result<bool> {
        let kept = self.value(GROUND)?.and_then(|v| v.parse().ok());
        Ok(kept == Some(ground))
    }

    fn is_ahead(&self, id: SegmentId, version: i64) -> Result<bool> {
        let mut q = self
            .db
            .prepare_cached("SELECT here FROM in_step WHERE segment = ?")?;
        let here: Option<i64> = q.query_row([id], |r| r.get(0)).optional()?;
        Ok(here.unwrap_or_default() != version)
    }

    /// Texts that go beside a segment, as the ones that they were written for are not there any more.
    pub(super) fn left(&self) -> Result<Vec<(SegmentId, Worked)>> {
        let kept = self.value(LEFT)?;
        Ok(kept
            .and_then(|v| serde_json::from_str(&v).ok())
            .unwrap_or_default())
    }

    pub(super) fn keep_left(&mut self, all: &[(SegmentId, Worked)]) -> Result<()> {
        if all.is_empty() && self.value(LEFT)?.is_none() {
            return Ok(());
        }
        let written = serde_json::to_string(all).unwrap_or_default();
        self.set_value(LEFT, &written)
    }

    /// Puts a text aside for the server to keep beside a segment. Those of several segments that were joined are one: only
    /// one of each person waits beside a segment.
    pub(super) fn leave(&mut self, id: SegmentId, work: &Worked) -> Result<()> {
        let (_, language) = self.only_language()?;
        let mut all = self.left()?;
        let shown = |w: &Worked| read(w.draft.as_ref().or(w.text.as_ref()));
        match all.iter_mut().find(|(of, _)| *of == id) {
            Some((_, kept)) => {
                if let (Some(mut text), Some(more)) = (shown(kept)?, shown(work)?) {
                    text.push_str(between(" ", &self.source, &language));
                    text.push_text(&more);
                    (kept.text, kept.draft) = (Some(Written::of(&text)), None);
                } else if shown(work)?.is_some() {
                    *kept = work.clone();
                }
                kept.steps.retain(|s| work.steps.contains(s));
                kept.tracked = None;
            }
            None => all.push((id, work.clone())),
        }
        self.keep_left(&all)
    }

    /// The segment that is here where an older copy has this one.
    pub(super) fn in_place_of(&self, old: &Self, id: SegmentId) -> Result<Option<SegmentId>> {
        let (target, _) = self.only_language()?;
        let place = "SELECT unit, first FROM segments WHERE id = ?";
        let place: Option<(i64, i64)> = old
            .db
            .query_row(place, [id], |r| Ok((r.get(0)?, r.get(1)?)))
            .optional()?;
        let Some((unit, first)) = place else {
            return Ok(None);
        };
        Ok(covering(&self.cut_of_unit(unit, target)?, first))
    }
}

/// The segment that has this place of the unit.
fn covering(cut: &Cut, first: i64) -> Option<SegmentId> {
    let mut before = cut.segments.iter().filter(|(_, begin, _)| *begin <= first);
    before
        .next_back()
        .or(cut.segments.first())
        .map(|(id, ..)| *id)
}
