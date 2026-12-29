// SPDX-License-Identifier: GPL-3.0-or-later
//! Tracked changes in a project: whose are tracked, and accepting or rejecting them.

use rusqlite::params;

use super::{Origin, Project, Segment, SegmentId, now, undo::Before};
use crate::{
    Language, Result, Text,
    tracked::{Change, Mark, Tracked},
    workflow::{Role, Step},
};

const KEY: &str = "track";

/// How the project file names a step.
pub(super) fn name(step: Step) -> &'static str {
    match step {
        Step::Translator => "translator",
        Step::Reviewer1 => "reviewer1",
        Step::Reviewer2 => "reviewer2",
    }
}

impl Project {
    pub(super) fn read_tracks(&self) -> Result<[bool; 3]> {
        Ok(match self.value(KEY)? {
            Some(names) => Step::ALL.map(|s| names.split(',').any(|n| n == name(s))),
            // as in the Java version: from the first reviewer on
            None => Step::ALL.map(|s| s >= Step::Reviewer1),
        })
    }

    /// Who works in it.
    #[must_use]
    pub fn person(&self) -> &str {
        &self.person
    }

    /// Everybody who has done something in the project, the first one first.
    ///
    /// # Errors
    /// When the file cannot be read.
    pub fn people(&self) -> Result<Vec<String>> {
        let mut q = self
            .db
            .prepare_cached("SELECT name FROM people ORDER BY id")?;
        let rows = q.query_map([], |r| r.get(0))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Whether the changes of a role are tracked.
    #[must_use]
    pub fn tracks(&self, role: Role) -> bool {
        match role {
            Role::Works(step) => self.tracks[step as usize],
            Role::Lqa => self.lqa.tracked,
        }
    }

    /// Tracks the changes made at a step from now on, or does not any more. Those that are there stay.
    ///
    /// # Errors
    /// When the file cannot be written.
    pub fn set_tracks(&mut self, step: Step, on: bool) -> Result<()> {
        let mut tracks = self.tracks;
        tracks[step as usize] = on;
        let names: Vec<&str> = Step::ALL
            .into_iter()
            .filter(|&s| tracks[s as usize])
            .map(name)
            .collect();
        self.set_value(KEY, &names.join(","))?;
        self.tracks = tracks;
        Ok(())
    }

    /// A segment's tracked changes when it has this text now, as whoever works here at this step changed it.
    #[must_use]
    pub fn tracked_after(
        &self,
        old: &Segment,
        text: Option<&Text>,
        role: Role,
        origin: Origin,
    ) -> Option<Tracked> {
        self.tracked_by(&self.person, old, text, role, origin)
    }

    pub(super) fn tracked_by(
        &self,
        person: &str,
        old: &Segment,
        text: Option<&Text>,
        role: Role,
        origin: Origin,
    ) -> Option<Tracked> {
        let was = old.target().cloned().unwrap_or_default();
        let now_ = text.cloned().unwrap_or_default();
        let mut tracked = old.tracked.clone().unwrap_or_else(|| Tracked::of(&was));
        // what the program puts where nothing was is nobody's change
        let filled = tracked.pieces().is_empty() && origin != Origin::Typed;
        let mark = (self.tracks(role) && !old.header && !filled).then(|| Mark {
            by: person.to_owned(),
            at: now(),
        });
        tracked.change(&now_, mark.as_ref());
        tracked.has_changes().then_some(tracked)
    }

    /// Accepts or rejects the changes that `which` says, in segments that the role may change; how many changes. The
    /// texts of rejected ones are drafts then, as if somebody had typed them. It is one change to take back.
    ///
    /// # Errors
    /// When the role may not change one of the segments now, or one is locked.
    pub fn decide(
        &mut self,
        language: &Language,
        role: Role,
        ids: &[SegmentId],
        accept: bool,
        which: impl Fn(&Change) -> bool,
    ) -> Result<usize> {
        let number = self.target(language)?;
        self.together(|p| {
            let mut count = 0;
            for &id in ids {
                let old = p.to_change(id, language, role)?;
                let Some(mut tracked) = old.tracked.clone() else {
                    continue;
                };
                let n = tracked.decide(accept, &which);
                if n == 0 {
                    continue;
                }
                count += n;
                let before = Before::of(&p.db, number, &[id])?;
                p.keep_draft(id, language, role, &tracked.text())?;
                let kept = tracked.has_changes().then(|| tracked.to_json());
                p.db.prepare_cached(
                    "UPDATE translations SET tracked = ?, version = version + 1 WHERE segment = ? AND language = ?",
                )?
                .execute(params![kept, id, number])?;
                p.keep(before);
            }
            Ok(count)
        })
    }
}
