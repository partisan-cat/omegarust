// SPDX-License-Identifier: GPL-3.0-or-later
//! What people say about single segments without changing them: that a finding of QA is right as it is, which query is
//! about it, and which screenshots. Everybody who has the segment in a copy of a project of a server gets it.

use std::collections::{BTreeMap, HashMap};

use rusqlite::params;
use serde::{Deserialize, Serialize};

use super::{Project, SegmentId, away::Sum, now, person_id, screenshots::BY_HAND};
use crate::{
    Language, Result,
    qa::Check,
    screenshots::{ByHand, Picture, is_inside},
};

/// What somebody has said in a copy that the server does not know yet.
pub(super) const ASIDE: &str = "away_aside";
pub(super) const LINKED: &str = "queries_linked";

/// The longest name of a query or a picture, and the most pictures of a segment that somebody can choose.
const LONGEST: usize = 4000;
const PICTURES: usize = 200;
/// The most of these in a project.
const MOST: usize = 100_000;

/// A finding: which check, what it is about, and the translation it was found in.
pub type Passed = (String, String, i64);

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Aside {
    /// A finding of QA is ignored, or is not any more.
    Ignored { finding: Passed, on: bool },
    /// The screenshots that somebody has chosen or taken away: all of them.
    Shots(ByHand),
    /// A query is about this segment, or is not after all.
    Query { key: String, on: bool },
}

impl Aside {
    /// The later one takes the place of the earlier one.
    fn replaces(&self, id: SegmentId, (other_id, other): &(SegmentId, Self)) -> bool {
        match (self, other) {
            (Self::Ignored { finding: a, .. }, Self::Ignored { finding: b, .. }) => {
                id == *other_id && a == b
            }
            (Self::Shots(_), Self::Shots(_)) => id == *other_id,
            // a query is about one segment
            (Self::Query { key: a, .. }, Self::Query { key: b, .. }) => a == b,
            _ => false,
        }
    }

    /// As others may have it: what cannot be right is left out. `None`: all of it.
    fn cleaned(&self) -> Option<Self> {
        let short = |s: &String| !s.is_empty() && s.chars().count() <= LONGEST;
        match self {
            Self::Ignored { finding, .. } => {
                let (check, detail, _) = finding;
                let known = Check::ALL.iter().any(|c| c.name() == check);
                (known && detail.chars().count() <= LONGEST).then(|| self.clone())
            }
            Self::Query { key, .. } => short(key).then(|| self.clone()),
            Self::Shots(said) => {
                let fits = |p: &&Picture| match p {
                    // other people's programs open these
                    Picture::File(name) => short(name) && is_inside(name),
                    Picture::Link(link) => {
                        let link = link.to_lowercase();
                        short(&link)
                            && (link.starts_with("https://") || link.starts_with("http://"))
                    }
                    Picture::Part(_, name) | Picture::Name(name) => short(name),
                };
                let some = |all: &[Picture]| {
                    let all = all.iter().filter(fits).take(PICTURES);
                    all.cloned().collect::<Vec<_>>()
                };
                Some(Self::Shots(ByHand {
                    with: some(&said.with),
                    without: some(&said.without),
                }))
            }
        }
    }
}

/// All of these of a segment.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Asides {
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub ignored: Vec<Passed>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub shots: Option<ByHand>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub queries: Vec<String>,
}

type Links = HashMap<String, SegmentId>;
type Shown = HashMap<SegmentId, ByHand>;

impl Project {
    pub(super) fn asides_of(&self, id: SegmentId, target: i64) -> Result<Asides> {
        let mut q = self.db.prepare_cached(
            "SELECT what, detail, target FROM qa_ignored WHERE segment = ? AND language = ? \
             ORDER BY what, detail, target",
        )?;
        let ignored = q.query_map([id, target], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
        let linked = self.linked_queries()?.into_iter();
        let mut queries: Vec<String> = linked.filter(|(_, s)| *s == id).map(|(k, _)| k).collect();
        queries.sort_unstable();
        Ok(Asides {
            ignored: ignored.collect::<rusqlite::Result<_>>()?,
            shots: self.screenshots_by_hand()?.remove(&id),
            queries,
        })
    }

    /// Adds all of them to the numbers of their segments: see [`Self::marks_of`].
    pub(super) fn sum_asides(
        &self,
        target: i64,
        these: Option<&str>,
        beside: &mut HashMap<SegmentId, Sum>,
    ) -> Result<()> {
        let among = if these.is_some() {
            "segment IN (SELECT value FROM json_each(?2))"
        } else {
            "?2 IS NULL"
        };
        let mut q = self.db.prepare_cached(&format!(
            "SELECT segment, what, detail, target FROM qa_ignored WHERE language = ?1 AND {among} \
             ORDER BY segment, what, detail, target"
        ))?;
        let mut rows = q.query(rusqlite::params![target, these])?;
        while let Some(r) = rows.next()? {
            let sum = beside.entry(r.get(0)?).or_insert_with(Sum::new);
            sum.text(Some(&r.get::<_, String>(1)?));
            sum.text(Some(&r.get::<_, String>(2)?));
            sum.number(r.get(3)?);
        }
        for (id, said) in self.screenshots_by_hand()? {
            let sum = beside.entry(id).or_insert_with(Sum::new);
            sum.text(serde_json::to_string(&said).ok().as_deref());
        }
        let linked: BTreeMap<String, SegmentId> = self.linked_queries()?.into_iter().collect();
        for (key, id) in linked {
            let sum = beside.entry(id).or_insert_with(Sum::new);
            sum.text(Some(&key));
        }
        Ok(())
    }

    fn keep_linked(&mut self, all: &Links) -> Result<()> {
        let all: BTreeMap<&String, &SegmentId> = all.iter().collect();
        let written = serde_json::to_string(&all).unwrap_or_default();
        self.write_value(LINKED, &written)
    }

    fn keep_shown(&mut self, all: &Shown) -> Result<()> {
        let all: BTreeMap<&SegmentId, &ByHand> = all.iter().collect();
        let written = serde_json::to_string(&all).unwrap_or_default();
        self.write_value(BY_HAND, &written)
    }

    /// Does what somebody has said about a segment. What cannot be right is passed over.
    ///
    /// # Errors
    /// When there is no such segment, or the file cannot be written.
    pub fn take_aside(&mut self, id: SegmentId, language: &Language, aside: &Aside) -> Result<()> {
        self.segment(id, language)?;
        let target = self.target(language)?;
        let Some(aside) = aside.cleaned() else {
            return Ok(());
        };
        match aside {
            Aside::Ignored { finding, on } => {
                let (what, detail, was) = finding;
                if on {
                    let person = person_id(&self.db, &self.person)?;
                    self.db.execute(
                        "INSERT OR IGNORE INTO qa_ignored VALUES (?, ?, ?, ?, ?, ?, ?)",
                        params![id, target, what, detail, was, person, now()],
                    )?;
                } else {
                    self.db.execute(
                        "DELETE FROM qa_ignored WHERE segment = ? AND language = ? AND what = ? AND detail = ? \
                         AND target = ?",
                        params![id, target, what, detail, was],
                    )?;
                }
            }
            Aside::Shots(said) => {
                let mut all = self.screenshots_by_hand()?;
                let before = all.get(&id).cloned().unwrap_or_default();
                if said == before || all.len() >= MOST && !all.contains_key(&id) {
                    return Ok(());
                }
                if said == ByHand::default() {
                    all.remove(&id);
                } else {
                    all.insert(id, said);
                }
                self.keep_shown(&all)?;
            }
            Aside::Query { key, on } => {
                let mut all = self.linked_queries()?;
                if on && (all.len() < MOST || all.contains_key(&key)) {
                    if all.insert(key, id) == Some(id) {
                        return Ok(());
                    }
                } else if !on && all.get(&key) == Some(&id) {
                    all.remove(&key);
                } else {
                    return Ok(());
                }
                self.keep_linked(&all)?;
            }
        }
        Ok(())
    }

    // ------------------------------------------------------------------ in any project

    /// The segments of queries that a person connected, by [`crate::queries::Query::key`].
    ///
    /// # Errors
    /// When the file cannot be read.
    pub fn linked_queries(&self) -> Result<Links> {
        let kept = self.value(LINKED)?;
        let read = kept.and_then(|v| serde_json::from_str(&v).ok());
        Ok(read.unwrap_or_default())
    }

    /// # Errors
    /// When the file cannot be written.
    pub fn set_linked_queries(&mut self, all: &Links) -> Result<()> {
        if self.away.is_some() {
            let before = self.linked_queries()?;
            let query = |key: &String, on| Aside::Query {
                key: key.clone(),
                on,
            };
            let gone = before.iter().filter(|(k, _)| !all.contains_key(*k));
            let mut said: Vec<_> = gone.map(|(k, id)| (*id, query(k, false))).collect();
            let new = all.iter().filter(|(k, id)| before.get(*k) != Some(id));
            said.extend(new.map(|(k, id)| (*id, query(k, true))));
            self.note_asides(said)?;
        }
        self.keep_linked(all)
    }

    /// What a person said about the screenshots of segments.
    ///
    /// # Errors
    /// When the file cannot be read.
    pub fn screenshots_by_hand(&self) -> Result<Shown> {
        let kept = self.value(BY_HAND)?;
        let read = kept.and_then(|v| serde_json::from_str(&v).ok());
        Ok(read.unwrap_or_default())
    }

    /// # Errors
    /// When the file cannot be written.
    pub fn set_screenshots_by_hand(&mut self, all: &Shown) -> Result<()> {
        if self.away.is_some() {
            let before = self.screenshots_by_hand()?;
            let gone = before.keys().filter(|id| !all.contains_key(*id));
            let mut said: Vec<_> = gone
                .map(|id| (*id, Aside::Shots(ByHand::default())))
                .collect();
            let new = all.iter().filter(|(id, s)| before.get(*id) != Some(s));
            said.extend(new.map(|(id, s)| (*id, Aside::Shots(s.clone()))));
            self.note_asides(said)?;
        }
        self.keep_shown(all)
    }

    // ------------------------------------------------------------------ in the copy

    pub(super) fn unsent_asides(&self) -> Result<Vec<(SegmentId, Aside)>> {
        let kept = self.value(ASIDE)?;
        let read = kept.and_then(|v| serde_json::from_str(&v).ok());
        Ok(read.unwrap_or_default())
    }

    fn keep_asides(&mut self, all: &[(SegmentId, Aside)]) -> Result<()> {
        let written = serde_json::to_string(all).unwrap_or_default();
        self.write_value(ASIDE, &written)
    }

    /// Remembers what somebody has said here, for the server.
    pub(super) fn note_asides(&mut self, new: Vec<(SegmentId, Aside)>) -> Result<()> {
        if self.away.is_none() || new.is_empty() {
            return Ok(());
        }
        let mut all = self.unsent_asides()?;
        for (id, aside) in new {
            all.retain(|old| !aside.replaces(id, old));
            all.push((id, aside));
        }
        self.keep_asides(&all)
    }

    /// A segment is another one now: what was said about it and not sent yet is about that one. What QA had found in its
    /// translation is not.
    pub(super) fn move_asides(&mut self, from: SegmentId, to: SegmentId) -> Result<()> {
        let mut all = self.unsent_asides()?;
        let of_it =
            |(id, a): &(SegmentId, Aside)| *id == from && !matches!(a, Aside::Ignored { .. });
        if !all.iter().any(of_it) {
            return Ok(());
        }
        let moved: Vec<_> = all.iter().filter(|a| of_it(a)).cloned().collect();
        all.retain(|(id, _)| *id != from);
        self.keep_asides(&all)?;
        for (_, aside) in moved {
            self.carry_asides(to, &[aside])?;
        }
        Ok(())
    }

    /// These segments are not there any more.
    pub(super) fn forget_asides(&mut self, gone: &[SegmentId]) -> Result<()> {
        let mut all = self.unsent_asides()?;
        let before = all.len();
        all.retain(|(id, _)| !gone.contains(id));
        if all.len() < before {
            self.keep_asides(&all)?;
        }
        let mut linked = self.linked_queries()?;
        let before = linked.len();
        linked.retain(|_, id| !gone.contains(id));
        if linked.len() < before {
            self.keep_linked(&linked)?;
        }
        let mut shown = self.screenshots_by_hand()?;
        let before = shown.len();
        shown.retain(|id, _| !gone.contains(id));
        if shown.len() < before {
            self.keep_shown(&shown)?;
        }
        Ok(())
    }

    /// The server has got these.
    pub(super) fn asides_sent(&mut self, id: SegmentId, sent: &[Aside]) -> Result<()> {
        if sent.is_empty() {
            return Ok(());
        }
        let mut all = self.unsent_asides()?;
        all.retain(|(of, aside)| *of != id || !sent.contains(aside));
        self.keep_asides(&all)
    }

    /// Takes them as they are on the server; what was said here since then stays.
    pub(super) fn take_asides(&mut self, id: SegmentId, there: &Asides) -> Result<()> {
        let (target, language) = self.only_language()?;
        if self.asides_of(id, target)? != *there {
            let tx = self.db.savepoint()?;
            let person = person_id(&tx, &self.person)?;
            tx.prepare_cached("DELETE FROM qa_ignored WHERE segment = ?")?
                .execute([id])?;
            for (what, detail, was) in &there.ignored {
                tx.prepare_cached("INSERT OR IGNORE INTO qa_ignored VALUES (?, ?, ?, ?, ?, ?, ?)")?
                    .execute(params![id, target, what, detail, was, person, now()])?;
            }
            tx.commit()?;
            let mut shown = self.screenshots_by_hand()?;
            if shown.get(&id) != there.shots.as_ref() {
                match &there.shots {
                    Some(said) => shown.insert(id, said.clone()),
                    None => shown.remove(&id),
                };
                self.keep_shown(&shown)?;
            }
            let before = self.linked_queries()?;
            let mut linked = before.clone();
            linked.retain(|_, of| *of != id);
            linked.extend(there.queries.iter().map(|k| (k.clone(), id)));
            if linked != before {
                self.keep_linked(&linked)?;
            }
        }
        for (of, aside) in self.unsent_asides()? {
            if of == id {
                self.take_aside(id, &language, &aside)?;
            }
        }
        Ok(())
    }

    /// Takes what somebody has said in an older copy, and the server does not know yet.
    pub(super) fn carry_asides(&mut self, id: SegmentId, asides: &[Aside]) -> Result<()> {
        let (_, language) = self.only_language()?;
        for aside in asides {
            self.take_aside(id, &language, aside)?;
        }
        self.note_asides(asides.iter().map(|a| (id, a.clone())).collect())
    }

    /// What somebody has ignored in a copy that was made when that stayed there.
    pub(super) fn older_asides(&self) -> Result<Vec<(SegmentId, Aside)>> {
        if self.value(ASIDE)?.is_some() {
            return Ok(Vec::new());
        }
        let mut q = self.db.prepare(
            "SELECT i.segment, i.what, i.detail, i.target FROM qa_ignored i JOIN people p ON p.id = i.person \
             WHERE p.name = ?",
        )?;
        let rows = q.query_map([&self.person], |r| {
            let finding = (r.get(1)?, r.get(2)?, r.get(3)?);
            Ok((r.get(0)?, Aside::Ignored { finding, on: true }))
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }
}
