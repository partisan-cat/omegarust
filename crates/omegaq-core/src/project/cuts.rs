// SPDX-License-Identifier: GPL-3.0-or-later
//! Joining and splitting segments, in one language; the others keep theirs.
//!
//! The segments beside keep their ids and everything they have. A joined or split one is new, and knows which ones it
//! was made of, so that its history goes on.

use rusqlite::{Connection, params};

use super::{
    Project, Segment, SegmentId,
    edit::{Entry, Origin},
    from_place, now, place, tags_of,
    undo::Before,
    views::in_views,
};
use crate::{
    Error, Language, Result, Text,
    segmentation::{between, is_space},
    tracked::Tracked,
    workflow::{Role, Step},
};

/// Why segments are not joined when the second does not stand right after the first in the list that a person sees.
#[must_use]
pub fn next_is_hidden() -> Error {
    Error::new("cut.next_hidden", &[])
}

/// Where a segment is in its unit.
struct Range {
    first: usize,
    last: usize,
}

impl Project {
    fn range(&self, id: SegmentId) -> Result<Range> {
        Ok(self
            .db
            .query_row("SELECT first, last FROM segments WHERE id = ?", [id], |r| {
                Ok(Range {
                    first: from_place(r.get(0)?),
                    last: from_place(r.get(1)?),
                })
            })?)
    }

    /// The whole source of the segment's unit, if its segments may be joined and split.
    fn uncut(&self, unit: i64) -> Result<String> {
        let (source, cut): (String, bool) =
            self.db
                .query_row("SELECT source, cut FROM units WHERE id = ?", [unit], |r| {
                    Ok((r.get(0)?, r.get(1)?))
                })?;
        if cut {
            return Err(Error::new("cut.by_file", &[]));
        }
        Ok(source)
    }

    /// Joins a segment with the next one of its paragraph. Gives the new one.
    ///
    /// Their translations are put together. Confirmations stay only of the steps before this one that both had.
    ///
    /// # Errors
    /// When it is the last of its paragraph, one of the two may not be changed, or the file itself cut the paragraph.
    pub fn join(&mut self, id: SegmentId, language: &Language, role: Role) -> Result<SegmentId> {
        self.at_home()?;
        let a = self.to_change(id, language, role)?;
        let segments = self.of_unit(a.unit, language)?;
        let next = segments
            .iter()
            .skip_while(|s| s.id != id)
            .nth(1)
            .ok_or_else(|| Error::new("cut.last", &[]))?;
        let b = self.to_change(next.id, language, role)?;
        let source = self.uncut(a.unit)?;
        let (at_a, at_b) = (self.range(a.id)?, self.range(b.id)?);
        let space = between(&source[at_a.last..at_b.first], &self.source, language);

        let together = |x: Option<&Text>, y: Option<&Text>| match (x, y) {
            (Some(x), Some(y)) => {
                let mut out = x.clone();
                out.push_str(space);
                out.push_text(y);
                Some(out)
            }
            (x, y) => x.or(y).cloned(),
        };
        let whole = together(a.target(), b.target());
        let tracked = (a.tracked.is_some() || b.tracked.is_some()).then(|| {
            let of = |s: &Segment| {
                let text = s.target().cloned().unwrap_or_default();
                s.tracked.clone().unwrap_or_else(|| Tracked::of(&text))
            };
            let mut out = of(&a);
            if a.target().is_some() && b.target().is_some() {
                out.push(Tracked::of(&space.into()));
            }
            out.push(of(&b));
            out
        });
        // half of it not registered: neither is the whole
        let registered = a.draft.is_none()
            && b.draft.is_none()
            && a.translation.is_some()
            && b.translation.is_some();
        let kept: Vec<Step> = Step::ALL
            .into_iter()
            .filter(|&s| {
                role.step().is_none_or(|step| s < step)
                    && a.confirmations().has(s)
                    && b.confirmations().has(s)
            })
            .filter(|_| registered)
            .collect();

        let target = self.target(language)?;
        let mut before = Before::of(&self.db, target, &[a.id, b.id])?.with_cut(&self.db, a.unit)?;
        let (tx, person) = self.change()?;
        let new = new_segment(&tx, a.unit, at_a.first, at_b.last, &[a.id, b.id])?;
        put(
            &tx,
            new,
            target,
            person,
            whole.as_ref(),
            registered,
            tracked.as_ref(),
        )?;
        for s in kept {
            let n = s as usize + 1;
            tx.execute(
                &format!(
                    "UPDATE translations SET by{n} = x.by{n}, at{n} = x.at{n} FROM (SELECT by{n}, at{n} FROM \
                     translations WHERE segment = ?1 AND language = ?2) AS x WHERE segment = ?3 AND language = ?2"
                ),
                params![b.id, target, new],
            )?;
        }
        let ids = segments
            .iter()
            .filter(|s| s.id != b.id)
            .map(|s| if s.id == a.id { new } else { s.id });
        own_cut(&tx, a.unit, target, ids)?;
        for old in [a.id, b.id] {
            before.moved.extend(take_along(&tx, old, new, target)?);
        }
        in_views(&tx, target, &[a.id, b.id], &[new])?;
        before.replaced = Some((vec![a.id, b.id], vec![new]));
        record(&tx, new, target, person, "joined", role, whole.as_ref())?;
        tx.commit()?;
        self.keep(before);
        Ok(new)
    }

    /// Splits a segment at a place of its source (a place in [`Text::chars`]). Gives the two new ones.
    ///
    /// The translation stays with the first, not confirmed.
    ///
    /// # Errors
    /// When one of the two would be empty, the segment may not be changed, or the file itself cut the paragraph.
    pub fn split(
        &mut self,
        id: SegmentId,
        language: &Language,
        role: Role,
        at: usize,
    ) -> Result<[SegmentId; 2]> {
        self.at_home()?;
        let old = self.to_change(id, language, role)?;
        let segments = self.of_unit(old.unit, language)?;
        self.uncut(old.unit)?;
        let chars = old.source.chars();
        let at = chars.floor_char_boundary(at);
        let end = chars[..at].trim_end_matches(is_space).len();
        let start = at + chars[at..].len() - chars[at..].trim_start_matches(is_space).len();
        if end == 0 || start == chars.len() {
            return Err(Error::new("cut.empty", &[]));
        }
        let range = self.range(id)?;
        let target = self.target(language)?;
        let mut before = Before::of(&self.db, target, &[id])?.with_cut(&self.db, old.unit)?;
        let (tx, person) = self.change()?;
        let first = new_segment(&tx, old.unit, range.first, range.first + end, &[id])?;
        let second = new_segment(&tx, old.unit, range.first + start, range.last, &[id])?;
        let registered = old.draft.is_none();
        let tracked = old.tracked.as_ref();
        put(
            &tx,
            first,
            target,
            person,
            old.target(),
            registered,
            tracked,
        )?;
        let ids = segments.iter().flat_map(|s: &Segment| {
            if s.id == id {
                vec![first, second]
            } else {
                vec![s.id]
            }
        });
        own_cut(&tx, old.unit, target, ids)?;
        before.moved = take_along(&tx, id, first, target)?;
        in_views(&tx, target, &[id], &[first, second])?;
        before.replaced = Some((vec![id], vec![first, second]));
        record(&tx, first, target, person, "split", role, old.target())?;
        tx.commit()?;
        self.keep(before);
        Ok([first, second])
    }
}

fn new_segment(
    tx: &Connection,
    unit: i64,
    first: usize,
    last: usize,
    made_of: &[SegmentId],
) -> Result<SegmentId> {
    tx.execute(
        "INSERT INTO segments (unit, first, last, shared) VALUES (?, ?, ?, 0)",
        params![unit, place(first), place(last)],
    )?;
    let id = tx.last_insert_rowid();
    for origin in made_of {
        tx.execute(
            "INSERT INTO segment_origins VALUES (?, ?)",
            params![id, origin],
        )?;
    }
    Ok(id)
}

fn put(
    tx: &Connection,
    segment: SegmentId,
    language: i64,
    person: i64,
    text: Option<&Text>,
    registered: bool,
    tracked: Option<&Tracked>,
) -> Result<()> {
    let columns = if registered {
        "text, tags"
    } else {
        "draft, draft_tags"
    };
    tx.execute(
        &format!(
            "INSERT INTO translations (segment, language, changed_by, changed_at, origin, {columns}, tracked) \
             VALUES (?, ?, ?, ?, ?, ?, ?, ?)"
        ),
        params![
            segment,
            language,
            person,
            now(),
            text.map(|_| Origin::Typed.name()),
            text.map(Text::chars),
            text.and_then(tags_of),
            tracked.map(Tracked::to_json)
        ],
    )?;
    Ok(())
}

/// The segments that a unit has now in a language.
pub(super) fn own_cut(
    tx: &Connection,
    unit: i64,
    language: i64,
    ids: impl Iterator<Item = SegmentId>,
) -> Result<()> {
    tx.execute(
        "DELETE FROM own_cuts WHERE language = ? AND unit = ?",
        params![language, unit],
    )?;
    for id in ids {
        tx.execute(
            "INSERT INTO own_cuts VALUES (?, ?, ?)",
            params![language, unit, id],
        )?;
    }
    Ok(())
}

/// Comments, LQA errors and highlights go with the text. Which ones went, for [`Before::moved`].
fn take_along(
    tx: &Connection,
    old: SegmentId,
    new: SegmentId,
    language: i64,
) -> Result<Vec<(&'static str, i64, SegmentId)>> {
    let mut out = Vec::new();
    for table in ["comments", "lqa_errors", "highlights"] {
        let mut q = tx.prepare(&format!(
            "UPDATE {table} SET segment = ? WHERE segment = ? AND language = ? RETURNING id"
        ))?;
        let rows = q.query_map(params![new, old, language], |r| r.get(0))?;
        for row in rows {
            out.push((table, row?, old));
        }
    }
    Ok(out)
}

fn record(
    tx: &Connection,
    segment: SegmentId,
    language: i64,
    person: i64,
    what: &str,
    role: Role,
    text: Option<&Text>,
) -> Result<()> {
    Entry {
        segment,
        language,
        person,
        what,
        role: Some(role),
        text,
    }
    .write(tx)
}
