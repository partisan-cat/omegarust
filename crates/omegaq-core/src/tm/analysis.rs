// SPDX-License-Identifier: GPL-3.0-or-later
//! How much of a job is new: its segments in memoQ's bands, and what changes in the fuzzy ones.

use std::collections::HashSet;

use serde::{Deserialize, Serialize};
use unicode_normalization::UnicodeNormalization as _;

use super::{
    Match,
    delta::{Counts, Size, counts, size},
};
use crate::Text;
use crate::files::csv_cell;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Band {
    /// The same text in the same place: 101% and 102%.
    Context,
    /// The same text as an earlier segment of the job.
    Repetition,
    Exact,
    Fuzzy95,
    Fuzzy85,
    Fuzzy75,
    Fuzzy50,
    NoMatch,
}

impl Band {
    pub const ALL: [Self; 8] = [
        Self::Context,
        Self::Repetition,
        Self::Exact,
        Self::Fuzzy95,
        Self::Fuzzy85,
        Self::Fuzzy75,
        Self::Fuzzy50,
        Self::NoMatch,
    ];

    fn of(rate: u8) -> Self {
        match rate {
            101.. => Self::Context,
            100 => Self::Exact,
            95.. => Self::Fuzzy95,
            85.. => Self::Fuzzy85,
            75.. => Self::Fuzzy75,
            50.. => Self::Fuzzy50,
            _ => Self::NoMatch,
        }
    }

    #[must_use]
    pub fn is_fuzzy(self) -> bool {
        matches!(
            self,
            Self::Fuzzy95 | Self::Fuzzy85 | Self::Fuzzy75 | Self::Fuzzy50
        )
    }

    /// "95-99%"; empty for the two that have a name instead.
    #[must_use]
    pub fn range(self) -> &'static str {
        match self {
            Self::Context => "101%",
            Self::Exact => "100%",
            Self::Fuzzy95 => "95-99%",
            Self::Fuzzy85 => "85-94%",
            Self::Fuzzy75 => "75-84%",
            Self::Fuzzy50 => "50-74%",
            Self::Repetition | Self::NoMatch => "",
        }
    }
}

/// What is in a band, or in several.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Line {
    pub segments: usize,
    pub size: Size,
    /// How the words of the fuzzy ones differ from those of their matches.
    pub words: Counts,
    pub tags: Counts,
}

impl Line {
    fn add(&mut self, other: &Self) {
        self.segments += other.segments;
        self.size.words += other.size.words;
        self.size.characters += other.size.characters;
        self.size.tags += other.size.tags;
        for (sum, new) in [(&mut self.words, other.words), (&mut self.tags, other.tags)] {
            sum.added += new.added;
            sum.replaced += new.replaced;
            sum.deleted += new.deleted;
        }
    }
}

/// The bands of a document, or of a whole job.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Bands([Line; 8]);

impl Bands {
    #[must_use]
    pub fn get(&self, band: Band) -> &Line {
        &self.0[band as usize]
    }

    #[must_use]
    pub fn total(&self) -> Line {
        let mut out = Line::default();
        self.0.iter().for_each(|l| out.add(l));
        out
    }

    pub fn add(&mut self, other: &Self) {
        for (sum, new) in self.0.iter_mut().zip(&other.0) {
            sum.add(new);
        }
    }
}

/// How much the words of each band count, for what a job costs. The first ones are memoQ's, as in OmegaQ's Java version.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Weights {
    /// In percent, in the order of [`Band::ALL`].
    pub percent: [u32; 8],
    /// How many words a tag counts as, among the added, edited and deleted words of the fuzzy bands.
    pub tag: f64,
}

impl Default for Weights {
    fn default() -> Self {
        Self {
            percent: [0, 0, 0, 60, 60, 60, 100, 100],
            tag: 0.0,
        }
    }
}

impl Weights {
    pub const MOST_PERCENT: u32 = 200;
    pub const MOST_TAG: f64 = 5.0;

    #[must_use]
    pub fn of(&self, band: Band) -> u32 {
        self.percent[band as usize]
    }

    /// The words of a band as they count.
    #[must_use]
    pub fn in_band(&self, bands: &Bands, band: Band) -> f64 {
        real(
            bands
                .get(band)
                .size
                .words
                .saturating_mul(whole(self.of(band))),
        ) / 100.0
    }

    /// The words of all bands as they count, to one decimal.
    #[must_use]
    pub fn words(&self, bands: &Bands) -> f64 {
        let all = Band::ALL.map(|b| bands.get(b).size.words.saturating_mul(whole(self.of(b))));
        (real(all.iter().sum()) / 10.0).round() / 10.0
    }

    /// Words that differ, with the tags that do.
    #[must_use]
    pub fn differing(&self, words: usize, tags: usize) -> f64 {
        real(words) + real(tags) * self.tag
    }
}

fn whole(n: u32) -> usize {
    usize::try_from(n).unwrap_or(usize::MAX)
}

#[expect(clippy::cast_precision_loss, reason = "no job has so many words")]
fn real(n: usize) -> f64 {
    n as f64
}

/// A number as people write it: without decimals that say nothing.
#[must_use]
pub fn number(n: f64) -> String {
    let text = format!("{n:.2}");
    text.trim_end_matches('0').trim_end_matches('.').to_owned()
}

/// Counts the segments of a job, one after the other: a text that comes again is a repetition.
#[derive(Debug, Default)]
pub struct Analysis {
    seen: HashSet<String>,
}

impl Analysis {
    /// Counts a segment with its best match, if it has one of 50% or more.
    pub fn count(&mut self, bands: &mut Bands, source: &Text, best: Option<&Match>) -> Band {
        let again = !self.seen.insert(source.spelled().nfc().collect());
        let band = match Band::of(best.map_or(0, |m| m.rate)) {
            Band::Context => Band::Context,
            _ if again => Band::Repetition,
            band => band,
        };
        let mut line = Line {
            segments: 1,
            size: size(source),
            ..Line::default()
        };
        if let Some(best) = best.filter(|_| band.is_fuzzy()) {
            (line.words, line.tags) = counts(source, &best.entry.source);
        }
        bands.0[band as usize].add(&line);
        band
    }
}

/// The bands of each document as a table for Excel: a line for each, and the total. The words that heads need come
/// from the caller, since they are for people: what [`Band::range`] does not name, and "segments", "words",
/// "characters", "tags", "added words", "edited words", "deleted words", "weighted", "Document", "Total".
#[must_use]
pub fn csv(
    documents: &[(String, Bands)],
    weights: &Weights,
    word: &dyn Fn(&str) -> String,
) -> String {
    let cell = csv_cell;
    let name = |b: Band| match b {
        Band::Repetition => word("repetitions"),
        Band::NoMatch => word("no_match"),
        b => b.range().to_owned(),
    };
    let mut head = vec![word("document")];
    for band in Band::ALL.map(name).into_iter().chain([word("total")]) {
        for what in ["segments", "words", "characters", "tags"] {
            head.push(format!("{band} {}", word(what)));
        }
    }
    let fuzzy = || Band::ALL.into_iter().filter(|b| b.is_fuzzy());
    for what in ["added", "edited", "deleted"] {
        for band in fuzzy() {
            head.push(format!("{} {}", name(band), word(what)));
        }
    }
    head.push(word("weighted"));
    let mut total = Bands::default();
    documents.iter().for_each(|(_, b)| total.add(b));
    let line = |name: &str, bands: &Bands| {
        let mut out = vec![name.to_owned()];
        let all = Band::ALL.map(|b| *bands.get(b));
        for l in all.into_iter().chain([bands.total()]) {
            let s = l.size;
            out.extend([l.segments, s.words, s.characters, s.tags].map(|n| n.to_string()));
        }
        for of in [
            |c: Counts| c.added,
            |c: Counts| c.replaced,
            |c: Counts| c.deleted,
        ] {
            out.extend(fuzzy().map(|b| {
                let l = bands.get(b);
                number(weights.differing(of(l.words), of(l.tags)))
            }));
        }
        out.push(number(weights.words(bands)));
        out
    };
    let mut rows = vec![head];
    rows.extend(documents.iter().map(|(name, b)| line(name, b)));
    rows.push(line(&word("total"), &total));
    // the mark tells Excel that it is UTF-8
    let mut out = String::from("\u{FEFF}");
    for row in rows {
        let cells: Vec<String> = row.iter().map(|c| cell(c)).collect();
        out.push_str(&cells.join(","));
        out.push_str("\r\n");
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_table_for_excel() {
        let mut analysis = Analysis::default();
        let mut bands = Bands::default();
        for text in ["One two", "One two", "Three"] {
            analysis.count(&mut bands, &text.into(), None);
        }
        let out = csv(
            &[("=a, b.po".to_owned(), bands)],
            &Weights::default(),
            &str::to_owned,
        );
        let lines: Vec<&str> = out.lines().collect();
        assert_eq!(lines.len(), 3);
        assert!(lines[0].starts_with("\u{FEFF}document,101% segments,101% words"));
        assert!(lines[1].starts_with("\"'=a, b.po\",0,0,0,0,1,2,6,0,"));
        let count = |l: &str| l.split(',').count();
        assert_eq!(count(lines[0]), count(lines[2]));
        assert_eq!(count(lines[0]), 1 + 9 * 4 + 3 * 4 + 1);
        // the repetition counts for nothing
        assert!(lines[2].ends_with(",3"));
    }

    #[test]
    fn words_as_they_count() {
        let mut bands = Bands::default();
        for (band, words) in [(0, 10), (3, 7), (6, 5), (7, 3)] {
            bands.0[band].size.words = words;
        }
        let w = Weights::default();
        assert_eq!(number(w.words(&bands)), "12.2");
        assert_eq!(number(w.in_band(&bands, Band::Fuzzy95)), "4.2");
        let own = Weights {
            percent: [30, 0, 0, 33, 0, 0, 0, 100],
            tag: 0.5,
        };
        // 3 + 2.31 + 3
        assert_eq!(number(own.words(&bands)), "8.3");
        assert_eq!(number(own.differing(3, 1)), "3.5");
    }
}
