// SPDX-License-Identifier: GPL-3.0-or-later
//! Two versions of a segment: work that came back for a segment that somebody has changed here meanwhile. It is kept
//! beside the segment, and a person chooses. The rule, that newer work is never written over, is that of the Java
//! version (`SegmentTable.edit`, `resolveConflict`).

use std::collections::HashMap;

use serde::{Deserialize, Serialize};

use super::{Origin, Project, Segment, SegmentId, now};
use crate::{
    Language, Result, Text,
    tracked::Tracked,
    workflow::{Order, Role, Step},
};

pub(super) const WAITING: &str = "waiting";

/// A translation that waits beside its segment.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Waiting {
    pub segment: SegmentId,
    /// The code of its language.
    pub language: String,
    pub document: String,
    /// The source that it was made for, with its tags spelled out.
    pub source: String,
    #[serde(with = "as_json")]
    pub text: Text,
    pub by: String,
    /// When it came back.
    pub at: i64,
    /// The step of whoever made it.
    pub step: Step,
    /// They had confirmed it.
    pub confirmed: bool,
}

/// A text with its tags.
mod as_json {
    use serde::{Deserialize as _, Deserializer, Serializer, de::Error as _};

    use super::{Text, Tracked};

    pub fn serialize<S: Serializer>(text: &Text, to: S) -> Result<S::Ok, S::Error> {
        to.serialize_str(&Tracked::of(text).to_json())
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(from: D) -> Result<Text, D::Error> {
        let json = String::deserialize(from)?;
        let text = Tracked::from_json(&json).map(|t| t.text());
        text.ok_or_else(|| D::Error::custom("text"))
    }
}

/// A segment with two versions.
#[derive(Clone, Debug)]
pub struct Two {
    pub waiting: Waiting,
    /// The segment as it is here, and its number in its document. `None`: it is not there any more, because it was
    /// joined or split, or a new version of the document does not have it.
    pub here: Option<(Segment, usize)>,
}

impl Project {
    pub(super) fn all_waiting(&self) -> Result<Vec<Waiting>> {
        let kept = self.value(WAITING)?;
        let read = kept.and_then(|v| serde_json::from_str(&v).ok());
        Ok(read.unwrap_or_default())
    }

    pub(super) fn keep_waiting(&mut self, all: &[Waiting]) -> Result<()> {
        let written = serde_json::to_string(all).unwrap_or_default();
        self.set_value(WAITING, &written)
    }

    /// Keeps versions beside their segments. One of the same person for the same segment is replaced.
    pub(super) fn set_aside(&mut self, new: Vec<Waiting>) -> Result<()> {
        if new.is_empty() {
            return Ok(());
        }
        let mut all = self.all_waiting()?;
        let key = |w: &Waiting| (w.segment, w.language.clone(), w.by.clone());
        let mut places: HashMap<_, usize> =
            all.iter().enumerate().map(|(i, w)| (key(w), i)).collect();
        for w in new {
            if let Some(&i) = places.get(&key(&w)) {
                // the same file taken twice is no news
                if all[i].text != w.text {
                    all[i] = w;
                }
            } else {
                places.insert(key(&w), all.len());
                all.push(w);
            }
        }
        self.keep_waiting(&all)
    }

    /// The version of a segment that came back, to wait beside it.
    pub(super) fn waiting_of(
        old: &Segment,
        language: &Language,
        (text, by): (Text, &str),
        (step, confirmed): (Step, bool),
        document: String,
    ) -> Waiting {
        Waiting {
            segment: old.id,
            language: language.code().to_owned(),
            document,
            source: old.source.spelled(),
            text,
            by: by.to_owned(),
            at: now(),
            step,
            confirmed,
        }
    }

    /// The segments of a language with two versions, in the order of the documents.
    ///
    /// # Errors
    /// When the language is not of the project, or the file cannot be read.
    pub fn two_versions(&self, language: &Language) -> Result<Vec<Two>> {
        let mut waiting = self.all_waiting()?;
        waiting.retain(|w| w.language == language.code());
        if waiting.is_empty() {
            return Ok(Vec::new());
        }
        let ids: Vec<SegmentId> = waiting.iter().map(|w| w.segment).collect();
        let these = self.documents_of(&ids)?;
        let mut there: HashMap<SegmentId, (usize, usize, Segment)> = HashMap::new();
        for (d, document) in self.documents()?.iter().enumerate() {
            let named = waiting.iter().any(|w| w.document == document.name);
            if !these.contains(&document.id) && !named {
                continue;
            }
            for (n, s) in self
                .segments(document.id, language)?
                .into_iter()
                .enumerate()
            {
                // a new version of the document may have given it another number
                for w in &mut waiting {
                    let same = w.document == document.name && w.source == s.source.spelled();
                    if same && !ids.contains(&s.id) && !there.contains_key(&w.segment) {
                        w.segment = s.id;
                    }
                }
                if waiting.iter().any(|w| w.segment == s.id) {
                    there.insert(s.id, (d, n + 1, s));
                }
            }
        }
        waiting.sort_by_key(|w| {
            let place = there.get(&w.segment);
            place.map_or((usize::MAX, 0), |(d, n, _)| (*d, *n))
        });
        let two = waiting.into_iter().map(|waiting| Two {
            here: (there.get(&waiting.segment)).map(|(_, n, s)| (s.clone(), *n)),
            waiting,
        });
        Ok(two.collect())
    }

    /// The segments of a language that have two versions.
    ///
    /// # Errors
    /// When the file cannot be read.
    pub fn with_two_versions(&self, language: &Language) -> Result<Vec<SegmentId>> {
        let mut all = self.all_waiting()?;
        all.retain(|w| w.language == language.code());
        Ok(all.into_iter().map(|w| w.segment).collect())
    }

    /// Chooses between the two versions of segments, as one change that can be taken back. With `theirs`, what waits
    /// goes into the segment, as the work of whoever made it; the confirmations of their step and of later ones go,
    /// but for the one they had given. Otherwise the segment stays as it is. Those that cannot be changed, as they are
    /// locked or not there, go on waiting: how many, and why the last one.
    ///
    /// # Errors
    /// When the file cannot be written.
    pub fn choose(
        &mut self,
        chosen: &[Waiting],
        theirs: bool,
    ) -> Result<(usize, Option<crate::Error>)> {
        let mut left = Vec::new();
        let mut why = None;
        if theirs {
            let me = self.person.clone();
            let done = self.together(|p| {
                for w in chosen {
                    p.person.clone_from(&w.by);
                    // all of it or nothing for each: what cannot be done is known before anything is
                    let language: Language = w.language.parse()?;
                    match p.segment(w.segment, &language) {
                        Ok(s) if s.locked => why = Some(crate::Error::new("segment.locked", &[])),
                        Ok(s) => {
                            p.take_theirs(w, &s, &language)?;
                            continue;
                        }
                        Err(e) if e.key == "segment.missing" => why = Some(e),
                        Err(e) => return Err(e),
                    }
                    left.push(w.clone());
                }
                Ok(())
            });
            self.person = me;
            done?;
        }
        let mut all = self.all_waiting()?;
        let is = |a: &Waiting, b: &Waiting| {
            a.by == b.by && a.at == b.at && a.source == b.source && a.text == b.text
        };
        all.retain(|w| {
            let one = chosen.iter().any(|c| is(c, w));
            !one || left.iter().any(|l| is(l, w))
        });
        self.keep_waiting(&all)?;
        let decided = chosen.iter().filter(|c| !left.iter().any(|l| is(l, c)));
        let decided: Vec<Waiting> = decided.cloned().collect();
        self.note_settled(&decided, theirs)?;
        Ok((left.len(), why))
    }

    fn take_theirs(&mut self, w: &Waiting, s: &Segment, language: &Language) -> Result<()> {
        let later = Step::ALL.into_iter().rev().filter(|&step| step > w.step);
        for step in later.filter(|&step| s.confirmations().has(step)) {
            self.take_back(s.id, language, Role::Works(step))?;
        }
        let role = Role::Works(w.step);
        if w.confirmed {
            self.confirm(s.id, language, role, Order::SameTime, Some(&w.text))
        } else {
            self.register(s.id, language, role, Some(&w.text), Origin::Typed)
        }
    }
}
