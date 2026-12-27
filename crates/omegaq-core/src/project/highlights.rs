// SPDX-License-Identifier: GPL-3.0-or-later
//! Parts of a source or a translation that somebody coloured. They are beside the text and never go into a file or a
//! TM. The rules are those of the Java version (`HighlightStore`): when the text changes, a highlight is looked for
//! again near its place, and one whose text is gone is not shown.

use std::{collections::HashMap, ops::Range};

use rusqlite::params;

use super::{Project, SegmentId, from_place, now, place};
use crate::{Language, Result, Text};

/// So many colours there are.
pub const COLOURS: u8 = 5;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Highlight {
    /// In the translation, and not in the source.
    pub target: bool,
    /// Where it was in [`Text::chars`] when it was made.
    first: usize,
    /// 1 to 5.
    pub colour: u8,
    text: String,
    pub by: String,
    pub at: i64,
}

/// Those of a language, by segment.
pub type Highlights = HashMap<SegmentId, Vec<Highlight>>;

impl Highlight {
    /// Where it is in a text now: where it was, or else the nearest place that has the same characters.
    #[must_use]
    pub fn range(&self, text: &Text) -> Option<Range<usize>> {
        let chars = text.chars();
        let end = self.first + self.text.len();
        if chars.get(self.first..end) == Some(self.text.as_str()) {
            return Some(self.first..end);
        }
        let all = chars.match_indices(self.text.as_str());
        let near = all.min_by_key(|(at, _)| at.abs_diff(self.first))?;
        Some(near.0..near.0 + self.text.len())
    }
}

/// The highlights without a part of the text; those that it cuts have only the rest.
fn without(all: &[Highlight], text: &Text, part: &Range<usize>) -> Vec<Highlight> {
    let mut out = Vec::new();
    for h in all {
        let Some(range) = h.range(text) else { continue };
        for rest in [
            range.start..range.end.min(part.start),
            range.start.max(part.end)..range.end,
        ] {
            if rest.start < rest.end {
                out.push(Highlight {
                    first: rest.start,
                    text: text.chars()[rest].to_owned(),
                    ..h.clone()
                });
            }
        }
    }
    out
}

impl Project {
    /// # Errors
    /// When the language is not of the project, or the file cannot be read.
    pub fn highlights(&self, language: &Language) -> Result<Highlights> {
        let mut q = self.db.prepare_cached(
            "SELECT h.segment, h.side, h.first, h.colour, h.text, coalesce(p.name, ''), h.at FROM highlights h \
             LEFT JOIN people p ON p.id = h.person WHERE h.language = ? ORDER BY h.id",
        )?;
        let mut rows = q.query([self.target(language)?])?;
        let mut out = Highlights::new();
        while let Some(r) = rows.next()? {
            let one = Highlight {
                target: r.get(1)?,
                first: from_place(r.get(2)?),
                colour: r.get::<_, u8>(3)?.clamp(1, COLOURS),
                text: r.get(4)?,
                by: r.get(5)?,
                at: r.get(6)?,
            };
            if !one.text.is_empty() {
                out.entry(r.get(0)?).or_default().push(one);
            }
        }
        Ok(out)
    }

    /// Colours a part of a source or a translation, or takes the colour away there. `text` is the text as it is now.
    /// Anyone may, on locked segments too, as with comments. Gives the segment's highlights.
    ///
    /// # Errors
    /// When there is no such segment, or the file cannot be written.
    pub fn highlight(
        &mut self,
        id: SegmentId,
        language: &Language,
        target: bool,
        text: &Text,
        part: Range<usize>,
        colour: Option<u8>,
    ) -> Result<Vec<Highlight>> {
        self.segment(id, language)?;
        let all = self.highlights(language)?.remove(&id).unwrap_or_default();
        let (here, other): (Vec<_>, Vec<_>) = all.into_iter().partition(|h| h.target == target);
        let mut kept = without(&here, text, &part);
        let new = text.chars().get(part.clone()).filter(|t| !t.is_empty());
        if let (Some(colour), Some(new)) = (colour, new) {
            kept.push(Highlight {
                target,
                first: part.start,
                colour: colour.clamp(1, COLOURS),
                text: new.to_owned(),
                by: self.person.clone(),
                at: now(),
            });
        }
        kept.extend(other);
        let number = self.target(language)?;
        let tx = self.db.savepoint()?;
        tx.execute(
            "DELETE FROM highlights WHERE segment = ? AND language = ?",
            params![id, number],
        )?;
        for h in &kept {
            let known = !h.by.is_empty();
            let person = known.then(|| super::person_id(&tx, &h.by)).transpose()?;
            tx.execute(
                "INSERT INTO highlights (segment, language, side, first, colour, text, person, at) \
                 VALUES (?, ?, ?, ?, ?, ?, ?, ?)",
                params![
                    id,
                    number,
                    h.target,
                    place(h.first),
                    h.colour,
                    h.text,
                    person,
                    h.at
                ],
            )?;
        }
        tx.commit()?;
        Ok(kept)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(first: usize, text: &str, colour: u8) -> Highlight {
        Highlight {
            target: true,
            first,
            colour,
            text: text.into(),
            by: String::new(),
            at: 0,
        }
    }

    #[test]
    fn a_highlight_is_found_again_and_cut() {
        let h = at(4, "red", 1);
        assert_eq!(h.range(&"the red car".into()), Some(4..7));
        assert_eq!(h.range(&"red: the very red car".into()), Some(0..3));
        assert_eq!(h.range(&"the blue car".into()), None);
        let left = without(&[at(0, "the red car", 2)], &"the red car".into(), &(4..7));
        assert_eq!(left, [at(0, "the ", 2), at(7, " car", 2)]);
        assert!(without(&[h], &"the red car".into(), &(0..11)).is_empty());
    }
}
