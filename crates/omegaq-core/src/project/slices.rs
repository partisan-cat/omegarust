// SPDX-License-Identifier: GPL-3.0-or-later
//! Documents cut into parts, for several people to work on at once. The rules for equal parts are those of the Java
//! version (`DocumentSlicer`), but a slice begins with a paragraph here: so joining and splitting segments never
//! touches a slice, and it is the same in every language.

use std::collections::{BTreeMap, HashMap};

use rusqlite::params;
use serde::{Deserialize, Serialize};

use super::{DocumentId, Project, SegmentId};
use crate::{Error, Language, Result, tm::delta::words_in};

const SLICES: &str = "slices";

/// A part of a document; it goes on until the next one begins.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Slice {
    /// "1", "2": it stays the same while the others change, since people say it to each other.
    pub name: String,
    /// The paragraph with which it begins ([`super::Segment::unit`]).
    pub first: i64,
    /// Who works on it, by the code of the language.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub people: BTreeMap<String, String>,
}

/// What equal parts are measured in.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Measure {
    Segments,
    #[default]
    Words,
    Characters,
}

/// How long a text is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Length {
    pub segments: usize,
    pub words: usize,
    /// Without white space.
    pub characters: usize,
}

impl Length {
    #[must_use]
    pub fn of(self, by: Measure) -> usize {
        match by {
            Measure::Segments => self.segments,
            Measure::Words => self.words,
            Measure::Characters => self.characters,
        }
    }

    fn add(&mut self, other: Self) {
        self.segments += other.segments;
        self.words += other.words;
        self.characters += other.characters;
    }
}

/// A paragraph, with which a slice may begin.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Paragraph {
    pub unit: i64,
    /// The number of its first segment in the document, from 1.
    pub number: usize,
    pub length: Length,
}

/// A slice while the document is being cut.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Part {
    pub name: String,
    /// The place of its first paragraph.
    pub start: usize,
    pub people: BTreeMap<String, String>,
}

/// How a document is cut, to be changed step by step.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Slicing {
    pub paragraphs: Vec<Paragraph>,
    pub parts: Vec<Part>,
}

/// Where parts begin that are as equal as cuts between paragraphs allow. Each has at least one paragraph.
fn equal(lengths: &[usize], parts: usize) -> Vec<usize> {
    let count = lengths.len();
    let parts = parts.clamp(1, count.max(1));
    let mut before = Vec::with_capacity(count + 1);
    before.push(0_usize);
    for n in lengths {
        before.push(before.last().copied().unwrap_or_default() + n);
    }
    let all = before[count];
    let mut out = vec![0];
    let mut start = 0;
    for part in 1..parts {
        // `parts` times as much, to stay with whole numbers
        let wanted = all * part;
        let lowest = start + 1;
        let highest = count - (parts - part);
        let mut best = lowest;
        let mut least = usize::MAX;
        let ends = before.iter().enumerate().take(highest + 1).skip(lowest);
        for (end, sum) in ends {
            let there = sum * parts;
            let gap = there.abs_diff(wanted);
            if gap < least {
                (best, least) = (end, gap);
            }
            if there > wanted {
                break;
            }
        }
        out.push(best);
        start = best;
    }
    out
}

impl Slicing {
    /// The whole document, as one part.
    #[must_use]
    pub fn new(paragraphs: Vec<Paragraph>) -> Self {
        Self {
            paragraphs,
            parts: vec![Part {
                name: "1".to_owned(),
                ..Part::default()
            }],
        }
    }

    /// Where a part ends: the place after its last paragraph.
    fn end(&self, part: usize) -> usize {
        let next = self.parts.get(part + 1);
        next.map_or(self.paragraphs.len(), |p| p.start)
    }

    fn inside(&self, part: usize) -> &[Paragraph] {
        let start = self.parts.get(part).map_or(0, |p| p.start);
        self.paragraphs
            .get(start..self.end(part))
            .unwrap_or_default()
    }

    fn lengths(&self, part: usize, by: Measure) -> Vec<usize> {
        let of = |by: Measure| -> Vec<usize> {
            let all = self.inside(part).iter();
            all.map(|p| p.length.of(by)).collect()
        };
        let out = of(by);
        // a text without words is measured in segments
        if out.iter().all(|n| *n == 0) {
            return of(Measure::Segments);
        }
        out
    }

    fn name_all(&mut self) {
        for (i, part) in self.parts.iter_mut().enumerate() {
            part.name = (i + 1).to_string();
        }
    }

    /// The document in so many parts, as equal as they can be. Whoever had a part before has none now.
    pub fn cut(&mut self, parts: usize, by: Measure) {
        *self = Self::new(std::mem::take(&mut self.paragraphs));
        self.split(0, parts, by);
    }

    /// One part in so many equal ones, for the same person.
    pub fn split(&mut self, part: usize, parts: usize, by: Measure) {
        let Some(old) = self.parts.get(part).cloned() else {
            return;
        };
        if self.inside(part).is_empty() {
            return;
        }
        let starts = equal(&self.lengths(part, by), parts);
        let new = starts.into_iter().map(|s| Part {
            start: old.start + s,
            ..old.clone()
        });
        self.parts.splice(part..=part, new);
        self.name_all();
    }

    /// A part and the next one become one, of whoever had the first.
    pub fn join(&mut self, part: usize) {
        if part + 1 < self.parts.len() {
            self.parts.remove(part + 1);
            self.name_all();
        }
    }

    /// The place of the paragraph that has a segment of the document, by its number.
    #[must_use]
    pub fn paragraph_of(&self, number: usize) -> Option<usize> {
        let after = self.paragraphs.partition_point(|p| p.number <= number);
        let place = after.checked_sub(1)?;
        let p = &self.paragraphs[place];
        (number < p.number + p.length.segments).then_some(place)
    }

    /// A part begins with another paragraph; the one before it ends there.
    ///
    /// # Errors
    /// When the part before, or this one, would have nothing left. It is the first part, which begins with the
    /// document.
    pub fn begin(&mut self, part: usize, paragraph: usize) -> Result<()> {
        if part == 0 || part >= self.parts.len() {
            return Err(Error::new("slices.first", &[]));
        }
        let (lowest, highest) = (self.parts[part - 1].start + 1, self.end(part) - 1);
        if paragraph < lowest || paragraph > highest {
            let number = |p: usize| self.paragraphs.get(p).map_or(0, |p| p.number);
            return Err(Error::new(
                "slices.nothing_left",
                &[&self.parts[part].name, &number(lowest), &number(highest)],
            ));
        }
        self.parts[part].start = paragraph;
        Ok(())
    }

    /// The same with the number of a segment of that paragraph.
    ///
    /// # Errors
    /// As [`Self::begin`], and when the document has no such segment.
    pub fn begin_at(&mut self, part: usize, number: usize) -> Result<()> {
        match self.paragraph_of(number) {
            Some(paragraph) => self.begin(part, paragraph),
            None => Err(Error::new("slices.no_segment", &[&number])),
        }
    }

    #[must_use]
    pub fn length(&self, part: usize) -> Length {
        let mut out = Length::default();
        self.inside(part).iter().for_each(|p| out.add(p.length));
        out
    }

    /// The numbers of the first and the last segment of a part.
    #[must_use]
    pub fn numbers(&self, part: usize) -> (usize, usize) {
        let all = self.inside(part);
        let first = all.first().map_or(0, |p| p.number);
        let last = all.last().map_or(0, |p| p.number + p.length.segments - 1);
        (first, last)
    }

    /// How much of the document a part is, in percent.
    #[must_use]
    pub fn share(&self, part: usize, by: Measure) -> usize {
        let all: usize = (0..self.parts.len()).map(|p| self.length(p).of(by)).sum();
        if all == 0 {
            return 0;
        }
        (self.length(part).of(by) * 100 + all / 2) / all
    }

    /// The same as the project keeps it.
    #[must_use]
    pub fn slices(&self) -> Vec<Slice> {
        let all = self.parts.iter();
        all.map(|p| Slice {
            name: p.name.clone(),
            first: self.paragraphs.get(p.start).map_or(0, |p| p.unit),
            people: p.people.clone(),
        })
        .collect()
    }
}

/// The places of the longest run that only goes up: what is still in the order it had.
fn in_order(places: &[Option<usize>]) -> Vec<usize> {
    // for each length, the place where the best run of it ends
    let mut ends: Vec<usize> = Vec::new();
    let mut before: Vec<Option<usize>> = vec![None; places.len()];
    let value = |i: usize| places[i].unwrap_or_default();
    for (i, place) in places.iter().enumerate() {
        let Some(place) = *place else {
            continue;
        };
        let at = ends.partition_point(|&e| value(e) < place);
        before[i] = at.checked_sub(1).map(|a| ends[a]);
        if at == ends.len() {
            ends.push(i);
        } else {
            ends[at] = i;
        }
    }
    let mut out = Vec::new();
    let mut at = ends.last().copied();
    while let Some(i) = at {
        out.push(i);
        at = before[i];
    }
    out.reverse();
    out
}

impl Project {
    fn all_slices(&self) -> Result<HashMap<DocumentId, Vec<Slice>>> {
        let kept = self.value(SLICES)?;
        let read = kept.and_then(|v| serde_json::from_str(&v).ok());
        Ok(read.unwrap_or_default())
    }

    /// The slices of the documents that have some.
    ///
    /// # Errors
    /// When the file cannot be read.
    pub fn slices(&self) -> Result<HashMap<DocumentId, Vec<Slice>>> {
        let mut out = self.all_slices()?;
        out.retain(|_, all| all.len() > 1);
        Ok(out)
    }

    /// The paragraphs of a document, with the numbers that their segments have in a language.
    ///
    /// # Errors
    /// When the language is not of the project, or the file cannot be read.
    pub fn paragraphs(&self, document: DocumentId, language: &Language) -> Result<Vec<Paragraph>> {
        let mut out: Vec<Paragraph> = Vec::new();
        for (i, s) in self.segments(document, language)?.iter().enumerate() {
            let source = s.source.chars();
            let header = s.header;
            let length = Length {
                segments: 1,
                words: if header { 0 } else { words_in(source) },
                characters: if header {
                    0
                } else {
                    source.chars().filter(|c| !c.is_whitespace()).count()
                },
            };
            match out.last_mut() {
                Some(last) if last.unit == s.unit => last.length.add(length),
                _ => out.push(Paragraph {
                    unit: s.unit,
                    number: i + 1,
                    length,
                }),
            }
        }
        Ok(out)
    }

    /// How a document is cut now.
    ///
    /// # Errors
    /// As [`Self::paragraphs`].
    pub fn slicing(&self, document: DocumentId, language: &Language) -> Result<Slicing> {
        let slices = self.slices()?.remove(&document).unwrap_or_default();
        self.slicing_by(document, language, slices)
    }

    /// How a document is cut by these slices, which a copy gets from the server.
    ///
    /// # Errors
    /// As [`Self::paragraphs`].
    pub fn slicing_by(
        &self,
        document: DocumentId,
        language: &Language,
        slices: Vec<Slice>,
    ) -> Result<Slicing> {
        let mut out = Slicing::new(self.paragraphs(document, language)?);
        let places: HashMap<i64, usize> = (out.paragraphs.iter().enumerate())
            .map(|(i, p)| (p.unit, i))
            .collect();
        let mut parts: Vec<Part> = Vec::new();
        for (i, s) in slices.into_iter().enumerate() {
            // the first one begins with the document, whatever is there now
            let start = if i == 0 {
                Some(0)
            } else {
                places.get(&s.first).copied()
            };
            if let Some(start) = start.filter(|s| parts.last().is_none_or(|p| p.start < *s)) {
                parts.push(Part {
                    name: s.name,
                    start,
                    people: s.people,
                });
            }
        }
        if parts.len() > 1 {
            out.parts = parts;
        }
        Ok(out)
    }

    /// Cuts a document as it is said; with one part it is whole again.
    ///
    /// # Errors
    /// When the file cannot be written.
    pub fn set_slicing(&mut self, document: DocumentId, slicing: &Slicing) -> Result<()> {
        self.at_home()?;
        let slices = slicing.slices();
        self.keep_slices(document, slices)
    }

    fn keep_slices(&mut self, document: DocumentId, slices: Vec<Slice>) -> Result<()> {
        let mut all = self.all_slices()?;
        if slices.len() > 1 {
            all.insert(document, slices);
        } else if all.remove(&document).is_none() {
            return Ok(());
        }
        let written = serde_json::to_string(&all).unwrap_or_default();
        self.set_value(SLICES, &written)
    }

    /// After a new version of a document: each slice begins with the first segment that it still has. Only segments that
    /// are in the order they had say where: one that went far away cannot take the end of a slice along. `old` are the
    /// paragraphs of the segments before; `new` are the segments now, with the place that each had among them. A new
    /// text at a border goes to the slice before it.
    pub(super) fn slices_follow(
        &mut self,
        document: DocumentId,
        old: &[i64],
        new: &[(SegmentId, Option<usize>)],
    ) -> Result<()> {
        let Some(slices) = self.slices()?.remove(&document) else {
            return Ok(());
        };
        let origins: Vec<Option<usize>> = new.iter().map(|(_, o)| *o).collect();
        let sure = in_order(&origins);
        let mut out: Vec<Slice> = Vec::new();
        for (i, slice) in slices.into_iter().enumerate() {
            let place = if i == 0 {
                Some(0)
            } else {
                let was = old.iter().position(|u| *u == slice.first);
                was.and_then(|was| {
                    let mut sure = sure.iter().copied();
                    sure.find(|&n| origins[n].is_some_and(|o| o >= was))
                })
            };
            let Some((segment, _)) = place.and_then(|p| new.get(p)) else {
                continue;
            };
            let first: i64 = self.db.query_row(
                "SELECT unit FROM segments WHERE id = ?",
                params![segment],
                |r| r.get(0),
            )?;
            // nothing is left of the one before
            if out.last().is_some_and(|l| l.first == first) {
                out.pop();
            }
            out.push(Slice { first, ..slice });
        }
        self.keep_slices(document, out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn of(words: &[usize]) -> Slicing {
        let mut number = 1;
        let paragraphs = words.iter().enumerate().map(|(i, w)| {
            let p = Paragraph {
                unit: i64::try_from(i).unwrap_or(0) + 10,
                number,
                length: Length {
                    segments: 1 + i % 2,
                    words: *w,
                    characters: w * 5,
                },
            };
            number += p.length.segments;
            p
        });
        Slicing::new(paragraphs.collect())
    }

    fn starts(s: &Slicing) -> Vec<usize> {
        s.parts.iter().map(|p| p.start).collect()
    }

    #[test]
    fn equal_parts() {
        assert_eq!(equal(&[1; 10], 3), [0, 3, 7]);
        assert_eq!(equal(&[1; 9], 3), [0, 3, 6]);
        // one long text is a part of its own
        assert_eq!(equal(&[1, 1, 50, 1, 1], 2), [0, 2]);
        assert_eq!(equal(&[1, 1, 50, 1, 1], 3), [0, 2, 3]);
        // more parts than there are paragraphs
        assert_eq!(equal(&[5, 5], 9), [0, 1]);
        assert_eq!(equal(&[], 3), [0]);
        assert_eq!(equal(&[0, 0, 9], 2), [0, 1]);
    }

    #[test]
    fn changed_step_by_step() {
        let mut s = of(&[10, 10, 10, 10, 20, 20]);
        s.cut(2, Measure::Words);
        assert_eq!(starts(&s), [0, 4]);
        assert_eq!(s.length(0).words, 40);
        assert_eq!(
            (s.share(0, Measure::Words), s.share(1, Measure::Words)),
            (50, 50)
        );
        assert_eq!(s.numbers(0), (1, 6));
        assert_eq!(s.numbers(1), (7, 9));
        s.parts[1].people.insert("es".into(), "Ana".into());
        s.split(1, 2, Measure::Words);
        assert_eq!(starts(&s), [0, 4, 5]);
        assert_eq!(s.parts[2].people["es"], "Ana");
        assert_eq!(s.parts[2].name, "3");
        // segment 5 is the first of paragraph 3
        assert_eq!(s.paragraph_of(5), Some(3));
        assert_eq!(s.paragraph_of(6), Some(3));
        assert_eq!(s.paragraph_of(10), None);
        s.begin(1, 3).unwrap_or_default();
        assert_eq!(starts(&s), [0, 3, 5]);
        assert!(s.begin(1, 0).is_err() && s.begin(1, 5).is_err() && s.begin(0, 1).is_err());
        s.join(0);
        assert_eq!(starts(&s), [0, 5]);
        assert_eq!(s.parts[1].name, "2");
        s.join(1);
        assert_eq!(starts(&s), [0, 5]);
        // no words at all
        let mut s = of(&[0, 0, 0, 0]);
        s.cut(2, Measure::Words);
        assert_eq!(starts(&s), [0, 2]);
    }

    #[test]
    fn what_stayed_in_order() {
        let of = |places: &[i64]| {
            let places: Vec<_> = places.iter().map(|p| usize::try_from(*p).ok()).collect();
            in_order(&places)
        };
        assert_eq!(of(&[0, 1, 2]), [0, 1, 2]);
        // 9 came to the front, and says nothing
        assert_eq!(of(&[9, 0, 1, -1, 2]), [1, 2, 4]);
        assert!(of(&[-1, -1]).is_empty());
    }
}
