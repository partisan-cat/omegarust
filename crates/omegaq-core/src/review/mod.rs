// SPDX-License-Identifier: GPL-3.0-or-later
//! Review files: the segments of a document as a table in Word or Excel, or as XLIFF, for somebody who does not work
//! in OmegaQ; and what comes back from them.
//!
//! The rows are found again by a hidden key, whatever the reviewer did to the layout. The shape of the files is that
//! of the Java version (`DocxTable`, `XlsxTable`, `XliffReview`). Different here: Excel comes back too, the text goes
//! from right to left where the language does, and a segment that somebody changed meanwhile is not written over.

mod excel;
mod word;
mod xliff;

use std::{collections::HashMap, ops::Range};

use crate::{
    Error, Language, Result, Text,
    formats::{package::looks_like, xml},
    project::SegmentId,
    tm::{Offer, words::number},
    tracked::{Mark, Tracked},
};

/// The colours of the highlights, by their number from 1: yellow, green, blue, pink and orange.
pub const COLOURS: [u32; 5] = [0xFF_E0_66, 0x8C_E9_9A, 0x74_C0_FC, 0xF7_83_AC, 0xFF_A9_4D];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Kind {
    #[default]
    Word,
    Excel,
    Xliff12,
    Xliff20,
    Xliff22,
}

impl Kind {
    pub const ALL: [Self; 5] = [
        Self::Word,
        Self::Excel,
        Self::Xliff12,
        Self::Xliff20,
        Self::Xliff22,
    ];

    /// Its name, for the command line and among the texts.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Word => "docx",
            Self::Excel => "xlsx",
            Self::Xliff12 => "xliff-1.2",
            Self::Xliff20 => "xliff-2.0",
            Self::Xliff22 => "xliff-2.2",
        }
    }

    #[must_use]
    pub fn extension(self) -> &'static str {
        match self {
            Self::Word => "docx",
            Self::Excel => "xlsx",
            _ => "xlf",
        }
    }
}

impl Kind {
    /// The name of a document's review file: `menu.po (es-AR).docx`.
    #[must_use]
    pub fn file_name(self, document: &str, language: &Language) -> String {
        format!("{document} ({language}).{}", self.extension())
    }
}

/// Which segment a row is, how it was when the file was made, and what its source was.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Key {
    pub segment: SegmentId,
    pub version: i64,
    source: u32,
}

impl Key {
    #[must_use]
    pub fn new(segment: SegmentId, version: i64, source: &Text) -> Self {
        Self {
            segment,
            version,
            source: number(&source.spelled()),
        }
    }

    /// Whether it was made for this source. In another project the same number is another segment.
    #[must_use]
    pub fn is_for(&self, source: &Text) -> bool {
        self.source == number(&source.spelled())
    }

    fn written(self) -> String {
        format!("OQ1-{}-{}-{:08x}", self.segment, self.version, self.source)
    }

    fn read(s: &str) -> Option<Self> {
        let at = s.find("OQ1-")?;
        let mut parts = s[at + 4..].split('-');
        let segment = parts.next()?.parse().ok()?;
        let version = parts.next()?.parse().ok()?;
        let source = u32::from_str_radix(parts.next()?.get(..8)?, 16).ok()?;
        Some(Self {
            segment,
            version,
            source,
        })
    }
}

/// A segment as the files show it.
#[derive(Clone, Debug)]
pub struct Row {
    pub key: Key,
    /// In its document, from 1.
    pub number: usize,
    pub name: String,
    pub source: Text,
    /// The translation, with its tracked changes if it has any.
    pub target: Tracked,
    /// Coloured parts: whether of the translation, where, and the colour's number.
    pub highlights: Vec<(bool, Range<usize>, u8)>,
    /// Who said what.
    pub comments: Vec<(String, i64, String)>,
    /// Which steps have confirmed it.
    pub steps: [bool; 3],
    pub locked: bool,
}

/// What a file is about.
#[derive(Clone, Debug)]
pub struct About {
    pub project: String,
    pub document: String,
    pub source: Language,
    pub target: Language,
    pub person: String,
    /// Milliseconds since 1970.
    pub at: i64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Options {
    pub kind: Kind,
    /// A column with the names of the segments.
    pub names: bool,
    /// In Word and Excel, only the translation can be changed.
    pub protect: bool,
}

/// A part of a translation as it came back, spelled out with its tags.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Piece {
    text: String,
    added: Option<Mark>,
    taken: Option<Mark>,
    /// The colour behind it.
    colour: Option<u32>,
}

/// A row as it came back.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Back {
    pub key: Key,
    pieces: Vec<Piece>,
    pub comments: Vec<(String, i64, String)>,
    /// How far an XLIFF file says it is confirmed: 0 nobody, 1 to 3 the steps.
    pub level: Option<u8>,
    /// Whether the file can say how the text looks: Word, and not the others.
    pub has_marks: bool,
}

/// What a returned row means for a segment.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Read {
    pub target: Tracked,
    /// Coloured parts of the translation.
    pub highlights: Vec<(Range<usize>, u8)>,
}

/// The number of the colour that is nearest.
fn nearest(colour: u32) -> u8 {
    let parts = |c: u32| [c >> 16 & 0xFF, c >> 8 & 0xFF, c & 0xFF].map(i64::from);
    let far = |c: &u32| -> i64 {
        let (a, b) = (parts(*c), parts(colour));
        a.iter().zip(b).map(|(x, y)| (x - y) * (x - y)).sum()
    };
    let best = COLOURS.iter().zip(1_u8..).min_by_key(|(c, _)| far(c));
    best.map_or(1, |(_, n)| n)
}

impl Back {
    /// The text with the tags of the segment, `known` being its source and its translation.
    #[must_use]
    pub fn read(&self, known: &Text) -> Read {
        // the whole text at once: of two `%s` it matters which one comes first
        let shown = self.pieces.iter().filter(|p| p.taken.is_none());
        let whole: String = shown.map(|p| p.text.as_str()).collect();
        let text = Text::from_spelled(&whole, known);
        let (spelled, places) = text.spelled_with_places();
        let fits = spelled == whole;
        let mut target = Tracked::default();
        let mut highlights: Vec<(Range<usize>, u8)> = Vec::new();
        let (mut at, mut place) = (0, 0);
        for piece in &self.pieces {
            let part = if piece.taken.is_some() || !fits {
                Text::from_spelled(&piece.text, known)
            } else {
                let from = places.get(at).copied().unwrap_or(place);
                at += piece.text.len();
                let to = places.get(at).copied().unwrap_or(from);
                text.slice(from..to)
            };
            let length = part.chars().len();
            if piece.taken.is_none() {
                if let Some(colour) = piece.colour.filter(|_| length > 0) {
                    let n = nearest(colour);
                    match highlights.last_mut() {
                        Some((r, c)) if r.end == place && *c == n => r.end += length,
                        _ => highlights.push((place..place + length, n)),
                    }
                }
                place += length;
            }
            target.push_piece(part, piece.added.clone(), piece.taken.clone());
        }
        Read { target, highlights }
    }
}

/// The file.
///
/// # Errors
/// When there is no row, or the file cannot be made.
pub fn write(rows: &[Row], about: &About, options: Options) -> Result<Vec<u8>> {
    if rows.is_empty() {
        return Err(Error::new("review.nothing", &[]));
    }
    match options.kind {
        Kind::Word => word::write(rows, about, options),
        Kind::Excel => excel::write(rows, about, options),
        Kind::Xliff12 | Kind::Xliff20 | Kind::Xliff22 => {
            Ok(write_xliff(rows, about, options.kind, None)?.into_bytes())
        }
    }
}

/// How a note is called that says of which translation kit a file is.
pub(crate) const KIT: &str = "omegaq-kit";

/// What the files of a translation kit have besides.
#[derive(Clone, Copy, Debug)]
pub(crate) struct More<'a> {
    /// Its ID.
    pub kit: &'a str,
    pub offers: &'a HashMap<SegmentId, Vec<Offer>>,
}

/// An XLIFF file; any other kind counts as 1.2.
pub(crate) fn write_xliff(
    rows: &[Row],
    about: &About,
    kind: Kind,
    more: Option<More<'_>>,
) -> Result<String> {
    if rows.is_empty() {
        return Err(Error::new("review.nothing", &[]));
    }
    let kind = match kind {
        Kind::Xliff20 | Kind::Xliff22 => kind,
        _ => Kind::Xliff12,
    };
    Ok(xliff::write(rows, about, kind, more))
}

/// The rows of a file that came back, whichever kind it is.
///
/// # Errors
/// When it cannot be read, or has no rows of OmegaQ.
pub fn read(bytes: &[u8]) -> Result<Vec<Back>> {
    let rows = if looks_like(bytes) {
        match word::read(bytes)? {
            Some(rows) => rows,
            None => excel::read(bytes)?,
        }
    } else {
        xliff::read(bytes)?
    };
    if rows.is_empty() {
        return Err(Error::new("review.not_one", &[]));
    }
    Ok(rows)
}

/// Text for XML.
pub(crate) fn escaped(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    xml::escape(s, |_| true, &mut out);
    out.replace('"', "&quot;")
}

/// "Translator, first reviewer, locked".
fn status(row: &Row) -> String {
    let text = |key| crate::message::text(key, &[]);
    let steps = crate::workflow::Step::ALL.into_iter().zip(row.steps);
    let mut all: Vec<String> = steps
        .filter(|(_, done)| *done)
        .map(|(s, _)| text(s.key()))
        .collect();
    if row.locked {
        all.push(text("review.locked"));
    }
    all.join(", ")
}

/// The comments of a row as lines: "Ana: Too long?".
fn comment_lines(row: &Row) -> String {
    let all = row.comments.iter();
    let all: Vec<String> = all.map(|(by, _, text)| format!("{by}: {text}")).collect();
    all.join("\n")
}

/// `2026-12-26T09:30:00Z`.
fn moment(ms: i64) -> String {
    let (y, m, d, s) = crate::tm::tmx::date(ms);
    let (hours, minutes, seconds) = (s / 3600, s / 60 % 60, s % 60);
    format!("{y:04}-{m:02}-{d:02}T{hours:02}:{minutes:02}:{seconds:02}Z")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::TagKind;

    pub fn sample() -> (Vec<Row>, About) {
        let mut source = Text::from("The ");
        source.push_tag(TagKind::Open, "<b>");
        source.push_str("red");
        source.push_numbered(TagKind::Close, "</b>", 1);
        source.push_str(" car & ");
        source.push_tag(TagKind::Marked, "%s");
        source.push_tag(TagKind::Marked, "%s");
        let mut target = Text::from("El auto ");
        target.push_numbered(TagKind::Open, "<b>", 1);
        target.push_str("rojo");
        target.push_numbered(TagKind::Close, "</b>", 1);
        target.push_str(" & ");
        target.push_numbered(TagKind::Marked, "%s", 2);
        target.push_numbered(TagKind::Marked, "%s", 3);
        let mut tracked = Tracked::of(&target);
        let mut new = Text::from("El coche ");
        new.push_text(&target.slice("El auto ".len()..target.chars().len()));
        let ana = Mark {
            by: "Ana & Co".into(),
            at: 1_798_279_200_000,
        };
        tracked.change(&new, Some(&ana));
        let row = |n: usize, source: Text, target: Tracked| Row {
            key: Key::new(n as i64 * 7, 3, &source),
            number: n,
            name: format!("menu.{n}"),
            source,
            target,
            highlights: vec![],
            comments: vec![],
            steps: [true, false, false],
            locked: false,
        };
        let mut rows = vec![
            row(1, source, tracked),
            row(2, "Two\nlines ".into(), Tracked::of(&"Dos\nlíneas ".into())),
            row(3, "Empty".into(), Tracked::default()),
        ];
        rows[0].highlights = vec![(true, 3..8, 2), (false, 0..3, 1)];
        rows[0].comments = vec![("Ana".into(), 1_798_279_200_000, "¿Coche o auto?".into())];
        rows[1].locked = true;
        let about = About {
            project: "Test".into(),
            document: "a <b>.docx".into(),
            source: "en".parse().unwrap(),
            target: "es-AR".parse().unwrap(),
            person: "Guido".into(),
            at: 1_798_279_200_000,
        };
        (rows, about)
    }

    fn known(row: &Row) -> Text {
        let mut out = row.source.clone();
        out.push_text(&row.target.text());
        out
    }

    #[test]
    fn what_goes_out_comes_back() {
        let (rows, about) = sample();
        for kind in Kind::ALL {
            let options = Options {
                kind,
                names: true,
                protect: true,
            };
            let bytes = write(&rows, &about, options).unwrap();
            let back = read(&bytes).unwrap();
            for row in &rows {
                let Some(b) = back.iter().find(|b| b.key == row.key) else {
                    assert!(
                        row.locked || row.target.text().is_empty(),
                        "{kind:?} {}",
                        row.number
                    );
                    continue;
                };
                assert!(b.key.is_for(&row.source) && !b.key.is_for(&"x".into()));
                let read = b.read(&known(row));
                assert_eq!(read.target.text(), row.target.text(), "{kind:?}");
                if kind == Kind::Word {
                    assert_eq!(read.target, row.target);
                    let highlights = row.highlights.iter().filter(|h| h.0);
                    let highlights: Vec<_> = highlights.map(|h| (h.1.clone(), h.2)).collect();
                    assert_eq!(read.highlights, highlights);
                }
                assert_eq!(b.has_marks, kind == Kind::Word);
                let level = b.level.unwrap_or(1);
                assert_eq!(level, 1);
            }
        }
        assert_eq!(
            read(b"<xliff version='1.2'/>").unwrap_err().key,
            "review.not_one"
        );
    }

    #[test]
    fn colours_are_found_again() {
        assert_eq!(nearest(0xFF_FF_00), 1);
        assert_eq!(nearest(0x00_FF_00), 2);
        assert_eq!(nearest(0x74_C0_FC), 3);
        assert_eq!(Key::read("OQ1-12-3-0000000a rest").unwrap().segment, 12);
        assert!(Key::read("OQ1-12").is_none());
    }
}
