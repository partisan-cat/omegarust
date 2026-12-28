// SPDX-License-Identifier: GPL-3.0-or-later
//! Corrections back into the client's own table: what LQA corrected, or everything that changed since a moment, is put
//! in the cells of the same strings, and nothing else of the file changes.

use std::collections::HashMap;

use rusqlite::params;
use serde::{Deserialize, Serialize};

use super::{DocumentId, Project, Segment, SegmentId, lqa::State};
use crate::{
    Error, Language, Result, Text,
    formats::{
        Format, Options,
        table::{self, Grid, SheetColumns, Table, Write},
    },
};

const KEY: &str = "corrections";

/// Which corrections.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum What {
    /// What LQA changed, or somebody after an LQA error.
    Lqa,
    /// Everything that is another text than at this moment, in milliseconds since 1970.
    Since(i64),
}

/// Whether a correction can go into the table.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Fit {
    /// The cell has the text that was delivered.
    Ready,
    /// The cell has something else: somebody has changed it there.
    CellChanged,
    /// The string has another source there.
    OtherSource,
    /// The table has the string more than once.
    Twice,
    /// The cell has a formula or a number.
    NotText,
    /// The table does not have the string.
    Missing,
    /// The cell has the correction already.
    There,
}

impl Fit {
    pub const ALL: [Self; 7] = [
        Self::Ready,
        Self::CellChanged,
        Self::OtherSource,
        Self::Twice,
        Self::NotText,
        Self::Missing,
        Self::There,
    ];

    /// Its name among the texts.
    #[must_use]
    pub fn key(self) -> &'static str {
        match self {
            Self::Ready => "corrections.ready",
            Self::CellChanged => "corrections.cell_changed",
            Self::OtherSource => "corrections.other_source",
            Self::Twice => "corrections.twice",
            Self::NotText => "corrections.not_text",
            Self::Missing => "corrections.missing",
            Self::There => "corrections.there",
        }
    }

    /// Whether it can be written, if a person says so.
    #[must_use]
    pub fn can_go(self) -> bool {
        matches!(self, Self::Ready | Self::CellChanged | Self::OtherSource)
    }
}

/// The cell of a string.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Place {
    pub sheet: String,
    /// 0 is the first.
    pub row: u32,
    pub column: u32,
}

/// A string whose translation was corrected.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Correction {
    pub document: DocumentId,
    /// Its first segment.
    pub segment: SegmentId,
    pub name: String,
    pub source: String,
    /// The translation as it was delivered, and as it is now: whole, also if it is of several segments.
    pub before: String,
    pub after: String,
    pub fit: Fit,
    /// What the cell has now.
    pub cell: String,
    pub place: Option<Place>,
}

/// The client's table.
#[derive(Clone, Debug)]
pub struct Client {
    format: Format,
    bytes: Vec<u8>,
    options: Options,
    pub grid: Grid,
    /// What each column is.
    pub table: Table,
}

/// How the last table was read, to read the next one with the same headings in the same way.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
struct Known {
    headings: Vec<(String, Vec<String>)>,
    table: Table,
}

fn headings(grid: &Grid) -> Vec<(String, Vec<String>)> {
    let first = |s: &table::Sheet| {
        let row = s.first_rows(1).into_iter().next().unwrap_or_default();
        row.into_iter().map(str::to_owned).collect()
    };
    let sheets = grid.sheets.iter();
    sheets.map(|s| (s.name.clone(), first(s))).collect()
}

/// As texts are compared: line ends and white space around them say nothing.
fn plain(text: &str) -> String {
    text.replace("\r\n", "\n").trim().to_owned()
}

impl Client {
    /// Reads a table: Excel, CSV or TSV.
    ///
    /// # Errors
    /// When the file is none, or cannot be read.
    pub fn read(
        name: &std::path::Path,
        bytes: Vec<u8>,
        source: &Language,
        targets: &[Language],
    ) -> Result<Self> {
        let format = Format::of(name, &bytes).filter(|f| matches!(f, Format::Excel | Format::Csv));
        let shown = name.file_name().unwrap_or_default().to_string_lossy();
        let format = format.ok_or_else(|| Error::new("corrections.no_table", &[&shown]))?;
        let options = format.settled(&bytes, &Options::default(), source, targets)?;
        let grid = format.grid(&bytes, &options)?;
        let mut table = match &options.table {
            Some(table) => table.clone(),
            None => Table::guess(&grid, source, targets).0,
        };
        // beside a sheet with string IDs, one without them has something else: dates, notes
        let named = |s: &SheetColumns| s.translate && s.first(table::Role::Id).is_some();
        if table.sheets.iter().any(named) {
            for s in &mut table.sheets {
                s.translate = named(s);
            }
        }
        Ok(Self {
            format,
            bytes,
            options,
            grid,
            table,
        })
    }

    /// Whether the columns are known by which the corrections of a language find their cells.
    #[must_use]
    pub fn is_ready(&self, language: &Language) -> bool {
        let of = |s: &&SheetColumns| s.translate && s.target(language).is_some();
        let known = |s: &SheetColumns| {
            s.first(table::Role::Id).is_some() || s.source().is_some_and(|(_, same)| !same)
        };
        self.table.sheets.iter().filter(of).any(known)
    }

    /// Finds the cell of each correction, and says whether it can go there.
    fn place(&self, corrections: &mut [Correction], language: &Language) {
        struct Found<'a> {
            place: Place,
            source: Option<String>,
            cell: &'a str,
            writable: bool,
        }
        let mut by_name: HashMap<String, Vec<Found<'_>>> = HashMap::new();
        let mut by_source: HashMap<String, Vec<Found<'_>>> = HashMap::new();
        for (sheet, how, row) in table::rows(&self.grid, &self.table) {
            let Some(column) = how.target(language) else {
                continue;
            };
            let found = || Found {
                place: Place {
                    sheet: sheet.name.clone(),
                    row: row.index,
                    column,
                },
                source: how
                    .source()
                    .filter(|(_, same)| !same)
                    .map(|(c, _)| plain(row.value(c))),
                cell: row.value(column),
                writable: row
                    .cell(column)
                    .is_none_or(|c| c.writable || c.value.is_none()),
            };
            let name = how.first(table::Role::Id).map(|c| row.value(c).trim());
            if let Some(name) = name.filter(|n| !n.is_empty()) {
                by_name.entry(name.to_owned()).or_default().push(found());
            } else if let Some(source) = found().source.filter(|s| !s.is_empty()) {
                by_source.entry(source).or_default().push(found());
            }
        }
        for c in corrections {
            let source = plain(&c.source);
            let named = by_name.get(c.name.trim()).filter(|_| !c.name.is_empty());
            let all = named.or_else(|| by_source.get(&source));
            let Some(all) = all else {
                c.fit = Fit::Missing;
                continue;
            };
            let same = |f: &&Found<'_>| f.source.as_ref().is_none_or(|s| *s == source);
            let mut fitting = all.iter().filter(same);
            let (first, more) = (fitting.next(), fitting.next().is_some());
            let (found, fit) = match first {
                Some(_) if more => (first, Fit::Twice),
                Some(f) => (Some(f), Fit::Ready),
                None if all.len() > 1 => (all.first(), Fit::Twice),
                None => (all.first(), Fit::OtherSource),
            };
            let Some(found) = found else { continue };
            c.cell = found.cell.to_owned();
            c.place = Some(found.place.clone());
            let cell = plain(found.cell);
            c.fit = if fit == Fit::Twice {
                fit
            } else if !found.writable {
                Fit::NotText
            } else if cell == plain(&c.after) {
                Fit::There
            } else if fit == Fit::Ready && cell != plain(&c.before) {
                Fit::CellChanged
            } else {
                fit
            };
        }
    }

    /// The table with these corrections in it. Everything else is as it was.
    ///
    /// # Errors
    /// When the file cannot be made: an encoding may have no room for a character.
    pub fn with<'a>(
        &self,
        corrections: impl IntoIterator<Item = &'a Correction>,
    ) -> Result<Vec<u8>> {
        let new = corrections.into_iter().filter(|c| c.fit.can_go());
        let new: Vec<Write> = new
            .filter_map(|c| {
                let place = c.place.as_ref()?;
                Some(Write {
                    sheet: place.sheet.clone(),
                    row: place.row,
                    column: place.column,
                    text: c.after.clone(),
                    ..Write::default()
                })
            })
            .collect();
        if new.is_empty() {
            return Ok(self.bytes.clone());
        }
        table::with_texts(self.format, &self.bytes, &self.options, &new)
    }
}

impl Project {
    /// Reads the client's table, in the same way as the last one if it has the same headings.
    ///
    /// # Errors
    /// As [`Client::read`].
    pub fn client_table(&self, name: &std::path::Path, bytes: Vec<u8>) -> Result<Client> {
        let targets: Vec<Language> = self.targets().cloned().collect();
        let mut out = Client::read(name, bytes, self.source(), &targets)?;
        let known = self.value(KEY)?;
        let known: Option<Known> = known.and_then(|v| serde_json::from_str(&v).ok());
        if let Some(known) = known.filter(|k| k.headings == headings(&out.grid)) {
            out.table = Table {
                separator: out.table.separator,
                ..known.table
            };
        }
        Ok(out)
    }

    /// Keeps how a table is read, for the next one like it.
    ///
    /// # Errors
    /// When the file cannot be written.
    pub fn keep_client_table(&mut self, client: &Client) -> Result<()> {
        let known = Known {
            headings: headings(&client.grid),
            table: client.table.clone(),
        };
        let written = serde_json::to_string(&known).unwrap_or_default();
        self.set_value(KEY, &written)
    }

    /// The translations that each segment had: before LQA, or at a moment. Only of those that have another one now.
    fn earlier_texts(
        &self,
        document: DocumentId,
        language: &Language,
        segments: &[Segment],
        what: What,
    ) -> Result<HashMap<SegmentId, Option<Text>>> {
        let mut out: HashMap<SegmentId, Option<Text>> = HashMap::new();
        match what {
            What::Lqa => {
                let mut first = self.before_lqa(document, language, segments)?;
                for (id, errors) in self.lqa_errors_in(document, language)? {
                    let mut done = errors.into_iter().filter(|e| e.state == State::Corrected);
                    let Some(e) = done.next() else { continue };
                    let Some(before) = e.before else { continue };
                    if first.get(&id).is_none_or(|(at, _)| e.at < *at) {
                        first.insert(id, (e.at, before));
                    }
                }
                for (id, (_, text)) in first {
                    out.insert(id, Some(text));
                }
            }
            What::Since(at) => {
                let of = self.target(language)?;
                let had = self.texts_of(document, of)?;
                let came = self.came_with(document, of)?;
                let mut q =
                    (self.db).prepare_cached("SELECT added_at FROM documents WHERE id = ?")?;
                let added: i64 = q.query_row(params![document], |r| r.get(0))?;
                let mut in_unit: HashMap<i64, usize> = HashMap::new();
                for s in segments {
                    *in_unit.entry(s.unit).or_default() += 1;
                }
                for s in segments {
                    let Some(texts) = had.get(&s.id) else {
                        continue;
                    };
                    let then = texts.iter().rev().find(|h| h.at <= at);
                    let file = came
                        .get(&s.unit)
                        .filter(|_| added <= at && in_unit.get(&s.unit) == Some(&1));
                    out.insert(s.id, then.map(|h| &h.text).or(file).cloned());
                }
            }
        }
        for s in segments {
            let same = |t: &Option<Text>| *t == s.translation;
            if out.get(&s.id).is_some_and(same) {
                out.remove(&s.id);
            }
        }
        Ok(out)
    }

    /// The corrections in some documents, and where each one goes in the client's table.
    ///
    /// # Errors
    /// When the language is not of the project, or the file cannot be read.
    pub fn corrections(
        &self,
        documents: &[DocumentId],
        language: &Language,
        what: What,
        client: &Client,
    ) -> Result<Vec<Correction>> {
        let mut out = Vec::new();
        for &document in documents {
            let mut segments = self.segments(document, language)?;
            segments.retain(|s| !s.header);
            let earlier = self.earlier_texts(document, language, &segments, what)?;
            if earlier.is_empty() {
                continue;
            }
            let units: Vec<i64> = (segments.iter())
                .filter(|s| earlier.contains_key(&s.id))
                .map(|s| s.unit)
                .collect();
            segments.retain(|s| units.contains(&s.unit));
            let mut then = segments.clone();
            for s in &mut then {
                if let Some(text) = earlier.get(&s.id) {
                    s.translation.clone_from(text);
                    s.origin = Some(super::Origin::Typed);
                }
            }
            let after = self.whole_texts(document, language, &segments)?;
            let before = self.whole_texts(document, language, &then)?;
            for of_unit in segments.chunk_by(|a, b| a.unit == b.unit) {
                let Some(first) = of_unit.first() else {
                    continue;
                };
                let text = |all: &HashMap<i64, (String, String)>| {
                    all.get(&first.unit).cloned().unwrap_or_default()
                };
                let ((source, after), (_, before)) = (text(&after), text(&before));
                if after == before || after.trim().is_empty() {
                    continue;
                }
                out.push(Correction {
                    document,
                    segment: first.id,
                    name: if first.name.is_empty() {
                        first.context.clone()
                    } else {
                        first.name.clone()
                    },
                    source,
                    before,
                    after,
                    fit: Fit::Missing,
                    cell: String::new(),
                    place: None,
                });
            }
        }
        client.place(&mut out, language);
        Ok(out)
    }
}
