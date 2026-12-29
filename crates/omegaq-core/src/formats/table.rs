// SPDX-License-Identifier: GPL-3.0-or-later
//! Tables with a column for each language: Excel, CSV and TSV. Each sheet has its own columns: the source, the
//! translations, names, comments, length limits. Only the cells of the translations are written.
//!
//! The rules come from OmegaQ's Java version (its Multilingual filter).

use std::{
    collections::{BTreeMap, HashMap, HashSet},
    ops::Range,
};

use serde::{Deserialize, Serialize};

use super::{
    Changes, Contents, Format, Note, NoteKind, Options, Unit,
    columns::{self, Guess},
    edited,
    encoding::Decoded,
    fields::limit,
    headers::matches,
    plain, sheets,
    sheets::clean,
};
use crate::{Error, Language, Result, Text, limits::Room};

/// What a column holds.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Role {
    Source,
    /// Translations into one language.
    Target,
    /// The source, and the translation takes its place.
    Replace,
    /// The name of the row's text.
    Id,
    Comment,
    MaxLength,
    /// The most pixels that the translation may be wide.
    MaxWidth,
    /// The name of the text style that it is shown in.
    Style,
    #[default]
    Ignore,
}

impl Role {
    pub const ALL: [Self; 9] = [
        Self::Source,
        Self::Target,
        Self::Replace,
        Self::Id,
        Self::Comment,
        Self::MaxLength,
        Self::MaxWidth,
        Self::Style,
        Self::Ignore,
    ];

    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Source => "source",
            Self::Target => "target",
            Self::Replace => "replace",
            Self::Id => "id",
            Self::Comment => "comment",
            Self::MaxLength => "maxlength",
            Self::MaxWidth => "maxwidth",
            Self::Style => "style",
            Self::Ignore => "ignore",
        }
    }
}

/// A column that is used.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Column {
    /// 0 is A.
    pub index: u32,
    pub role: Role,
    /// Of a translation. Empty: the project's, if it has only one.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub language: String,
}

/// How a sheet is read.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SheetColumns {
    pub name: String,
    /// It has something to translate.
    pub translate: bool,
    /// Its first row has headings.
    pub first_row: bool,
    pub columns: Vec<Column>,
}

impl Default for SheetColumns {
    fn default() -> Self {
        Self {
            name: String::new(),
            translate: true,
            first_row: true,
            columns: Vec::new(),
        }
    }
}

/// How a table is read.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Table {
    pub sheets: Vec<SheetColumns>,
    /// Between the cells of a CSV file; found from the file if it is not here.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub separator: Option<char>,
}

/// A cell, as far as anybody needs it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Cell {
    pub column: u32,
    /// Its characters, if it is a text.
    pub text: Option<String>,
    /// The same, or its number.
    pub value: Option<String>,
    /// Not a formula, not a number.
    pub writable: bool,
}

#[derive(Debug, Clone, Default)]
pub struct Row {
    /// 0 is the first.
    pub index: u32,
    pub hidden: bool,
    pub cells: Vec<Cell>,
}

impl Row {
    pub(crate) fn cell(&self, column: u32) -> Option<&Cell> {
        self.cells.iter().find(|c| c.column == column)
    }

    fn text(&self, column: u32) -> &str {
        let cell = self.cell(column);
        cell.and_then(|c| c.text.as_deref()).unwrap_or_default()
    }

    pub(crate) fn value(&self, column: u32) -> &str {
        let cell = self.cell(column);
        cell.and_then(|c| c.value.as_deref()).unwrap_or_default()
    }
}

#[derive(Debug, Clone, Default)]
pub struct Sheet {
    pub name: String,
    pub hidden: bool,
    pub rows: Vec<Row>,
}

impl Sheet {
    /// How many columns have something in them.
    #[must_use]
    pub fn width(&self) -> u32 {
        let cells = self.rows.iter().flat_map(|r| &r.cells);
        cells
            .filter(|c| c.value.as_ref().is_some_and(|v| !v.trim().is_empty()))
            .map(|c| c.column + 1)
            .max()
            .unwrap_or(0)
    }

    /// The first rows that have something in them, as a person sees them.
    #[must_use]
    pub fn first_rows(&self, most: usize) -> Vec<Vec<&str>> {
        let width = self.width();
        self.rows
            .iter()
            .filter(|r| !r.hidden)
            .map(|r| (0..width).map(|c| r.value(c)).collect::<Vec<_>>())
            .filter(|r| r.iter().any(|c| !c.trim().is_empty()))
            .take(most)
            .collect()
    }
}

/// The cells of a file.
#[derive(Debug, Clone, Default)]
pub struct Grid {
    pub sheets: Vec<Sheet>,
}

/// A cell to write.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Write {
    pub sheet: String,
    pub row: u32,
    pub column: u32,
    pub text: String,
    /// The text is a number, and the cell is to have it as one.
    pub number: bool,
    /// The row whose cell in this column it looks like, if it has no look of its own.
    pub like: Option<u32>,
}

/// `A`, `B`... `AA`.
#[must_use]
pub fn letters(column: u32) -> String {
    let mut n = column + 1;
    let mut out = Vec::new();
    while n > 0 {
        n -= 1;
        out.push(char::from(b'A' + u8::try_from(n % 26).unwrap_or_default()));
        n /= 26;
    }
    out.iter().rev().collect()
}

/// The column of `letters`.
#[must_use]
pub fn column_of(letters: &str) -> Option<u32> {
    let n = letters.trim().bytes().try_fold(0_u32, |n, b| {
        let b = b.to_ascii_uppercase();
        b.is_ascii_uppercase()
            .then(|| n.checked_mul(26)?.checked_add(u32::from(b - b'A') + 1))?
    })?;
    n.checked_sub(1).filter(|n| *n < 1 << 14)
}

/// How many rows are looked at to know what the columns hold.
const SAMPLE: usize = 300;

/// What the columns of a sheet seem to be, and whether their headings say so: a source, and a translation or a name.
/// That is a table made for translations, and not a document.
fn guess_sheet(sheet: &Sheet, source: &Language, targets: &[Language]) -> (SheetColumns, bool) {
    let codes: Vec<String> = targets.iter().map(|t| t.code().to_owned()).collect();
    let guesses = columns::guess(&sheet.first_rows(SAMPLE), source.code(), &codes);
    let says = |role| guesses.columns.iter().any(|g| g.heading && g.role == role);
    let likely = says(Role::Source) && (says(Role::Target) || says(Role::Id));
    let columns = guesses.columns.into_iter().zip(0..);
    let mut out = SheetColumns {
        name: sheet.name.clone(),
        translate: true,
        first_row: guesses.first_row,
        columns: columns
            .filter(|(g, _)| g.role != Role::Ignore)
            .map(|(Guess { role, language, .. }, index)| Column {
                index,
                role,
                language,
            })
            .collect(),
    };
    // one source: a second one would be its comment
    let mut has_source = false;
    out.columns
        .retain(|c| c.role != Role::Source || !std::mem::replace(&mut has_source, true));
    // each language gets one column, the one that says it best
    let mut taken: Vec<(u32, String)> = Vec::new();
    for t in targets {
        let free = |c: &&Column| {
            c.role == Role::Target
                && !c.language.is_empty()
                && !taken.iter().any(|(i, _)| *i == c.index)
        };
        let is = |c: &&Column| c.language.parse::<Language>().ok().as_ref() == Some(t);
        let found = out.columns.iter().filter(free).find(is).or_else(|| {
            let mut of = out.columns.iter().filter(free);
            of.find(|c| matches(&c.language, t.code()))
        });
        if let Some(c) = found {
            taken.push((c.index, t.code().to_owned()));
        }
    }
    for c in &mut out.columns {
        if let Some((_, code)) = taken.iter().find(|(i, _)| *i == c.index) {
            c.language.clone_from(code);
        }
    }
    out.translate = !sheet.hidden && has_source;
    let likely = likely && out.translate;
    (out, likely)
}

impl Table {
    /// What the columns of all sheets seem to be; and whether one of them is clearly a table for translations.
    pub(crate) fn guess(grid: &Grid, source: &Language, targets: &[Language]) -> (Self, bool) {
        let mut likely = false;
        let sheets = grid.sheets.iter().map(|s| {
            let (how, is) = guess_sheet(s, source, targets);
            likely |= is;
            how
        });
        let table = Self {
            sheets: sheets.collect(),
            separator: None,
        };
        (table, likely)
    }

    fn sheet(&self, name: &str) -> Option<&SheetColumns> {
        self.sheets.iter().find(|s| s.name == name && s.translate)
    }
}

impl SheetColumns {
    pub(crate) fn first(&self, role: Role) -> Option<u32> {
        self.columns
            .iter()
            .find(|c| c.role == role)
            .map(|c| c.index)
    }

    /// The column of the texts, and whether the translations go in it too.
    pub(crate) fn source(&self) -> Option<(u32, bool)> {
        let source = self.first(Role::Source).map(|c| (c, false));
        source.or_else(|| self.first(Role::Replace).map(|c| (c, true)))
    }

    /// The column of a language.
    pub(crate) fn target(&self, language: &Language) -> Option<u32> {
        let of = || self.columns.iter().filter(|c| c.role == Role::Target);
        of().find(|c| c.language.parse::<Language>().ok().as_ref() == Some(language))
            .or_else(|| of().find(|c| c.language.is_empty()))
            .map(|c| c.index)
    }

    fn joined(&self, row: &Row, role: Role, between: &str) -> String {
        let of = self.columns.iter().filter(|c| c.role == role);
        let texts: Vec<&str> = of
            .map(|c| row.value(c.index).trim())
            .filter(|t| !t.is_empty())
            .collect();
        texts.join(between)
    }
}

/// The rows with texts: its sheet, how that is read, and the row.
pub(crate) fn rows<'a>(
    grid: &'a Grid,
    table: &'a Table,
) -> impl Iterator<Item = (&'a Sheet, &'a SheetColumns, &'a Row)> {
    grid.sheets
        .iter()
        .filter_map(|s| Some((s, table.sheet(&s.name)?)))
        .flat_map(|(s, how)| {
            // empty rows above the headings are not the first one
            let first = s
                .rows
                .iter()
                .position(|r| {
                    r.cells
                        .iter()
                        .any(|c| c.value.as_ref().is_some_and(|v| !v.trim().is_empty()))
                })
                .unwrap_or(0);
            s.rows[first..]
                .iter()
                .skip(usize::from(how.first_row))
                .filter(|r| !r.hidden)
                .map(move |r| (s, how, r))
        })
}

fn key(sheet: &Sheet, column: u32, row: &Row) -> String {
    format!("{}!{}{}", sheet.name, letters(column), row.index + 1)
}

pub(super) fn read(grid: &Grid, table: &Table) -> Contents {
    let mut out = Contents::default();
    for (sheet, how, row) in rows(grid, table) {
        let Some((column, replaces)) = how.source() else {
            continue;
        };
        let text = row.text(column);
        if text.trim().is_empty() || replaces && !row.cell(column).is_some_and(|c| c.writable) {
            continue;
        }
        let targets: Vec<(Option<Language>, Text)> = how
            .columns
            .iter()
            .filter(|c| c.role == Role::Target)
            .map(|c| {
                (
                    c.language.parse().ok(),
                    Text::from(clean(row.text(c.index)).as_str()),
                )
            })
            .filter(|(_, t)| !t.is_blank())
            .collect();
        let most = |role: Role| {
            let mut all = how.columns.iter().filter(|c| c.role == role);
            all.find_map(|c| limit(row.value(c.index)))
        };
        let max_length = most(Role::MaxLength);
        let style = clean(&how.joined(row, Role::Style, " "));
        let room = Room {
            style: (!style.is_empty()).then_some(style),
            width: most(Role::MaxWidth),
        };
        let comment = how.joined(row, Role::Comment, "\n");
        out.units.push(Unit {
            key: key(sheet, column, row),
            id: how.joined(row, Role::Id, "|"),
            context: sheet.name.clone(),
            source: Text::from(clean(text).as_str()),
            notes: (!comment.is_empty())
                .then(|| Note {
                    kind: NoteKind::Developer,
                    text: clean(&comment),
                })
                .into_iter()
                .collect(),
            // a limit is for all of the cell, and so is the translation that is there
            whole: max_length.is_some() || !room.is_empty() || !targets.is_empty(),
            max_length,
            room,
            targets,
            ..Unit::default()
        });
    }
    out
}

/// The cells that a language's translations go in. A language without a column gets a new one, with its code above it.
pub(super) fn cells(
    grid: &Grid,
    table: &Table,
    target: &Language,
    changes: &Changes,
) -> Vec<Write> {
    let mut out = Vec::new();
    let mut last: Option<(&str, u32)> = None;
    for (sheet, how, row) in rows(grid, table) {
        let Some((column, replaces)) = how.source() else {
            continue;
        };
        let Some(change) = changes.get(&key(sheet, column, row)) else {
            continue;
        };
        let to = if replaces {
            column
        } else if let Some(to) = how.target(target) {
            to
        } else if let Some((_, to)) = last.filter(|(s, _)| *s == sheet.name) {
            to
        } else {
            let used = how.columns.iter().map(|c| c.index + 1).max();
            let to = sheet.width().max(used.unwrap_or(0));
            if how.first_row
                && let Some(first) = headings(sheet)
            {
                out.push(Write {
                    sheet: sheet.name.clone(),
                    row: first,
                    column: to,
                    text: target.code().to_owned(),
                    ..Write::default()
                });
            }
            last = Some((&sheet.name, to));
            to
        };
        let cell = row.cell(to);
        if cell.is_some_and(|c| !c.writable) {
            continue;
        }
        let old = row.text(to);
        let new = change.parts.first().and_then(Option::as_ref);
        let text = new.map(Text::written).unwrap_or_default();
        if text == clean(old) || new.is_none() && replaces {
            continue;
        }
        out.push(Write {
            sheet: sheet.name.clone(),
            row: row.index,
            column: to,
            text,
            ..Write::default()
        });
    }
    out
}

fn headings(sheet: &Sheet) -> Option<u32> {
    let full = |r: &&Row| {
        r.cells
            .iter()
            .any(|c| c.value.as_ref().is_some_and(|v| !v.trim().is_empty()))
    };
    sheet.rows.iter().find(full).map(|r| r.index)
}

/// The text of a CSV file, and where each cell is.
struct Delimited {
    file: Decoded,
    separator: char,
    /// For each row, its cells: where, with the quotation marks, and the value.
    rows: Vec<Vec<(Range<usize>, String)>>,
    /// Cells that start with a quotation mark that nothing closes.
    halves: Vec<Range<usize>>,
}

pub(super) fn decode(bytes: &[u8], options: &Options) -> Result<Decoded> {
    plain::decode(bytes, options)
}

/// `,`, `;` or a tab: the one that the first line has most.
fn separator(text: &str) -> char {
    let mut counts = [(',', 0), (';', 0), ('\t', 0)];
    let mut quoted = false;
    for c in text.chars() {
        match c {
            '"' => quoted = !quoted,
            '\n' | '\r' if !quoted && counts.iter().any(|(_, n)| *n > 0) => break,
            _ if quoted => {}
            c => {
                if let Some((_, n)) = counts.iter_mut().find(|(s, _)| *s == c) {
                    *n += 1;
                }
            }
        }
    }
    counts
        .into_iter()
        .rev()
        .max_by_key(|(_, n)| *n)
        .filter(|(_, n)| *n > 0)
        .map_or(',', |(c, _)| c)
}

fn delimited(bytes: &[u8], options: &Options) -> Result<Delimited> {
    let file = decode(bytes, options)?;
    let text = file.text.as_str();
    let separator = options
        .table
        .as_ref()
        .and_then(|t| t.separator)
        .unwrap_or_else(|| separator(text));
    let ends = |c: char| c == separator || c == '\n' || c == '\r';
    let mut rows = Vec::new();
    let mut row = Vec::new();
    let mut halves = Vec::new();
    let mut at = 0;
    while at < text.len() {
        let start = at;
        let mut value = String::new();
        if text[at..].starts_with('"') {
            at += 1;
            loop {
                let Some(q) = text[at..].find('"').map(|q| at + q) else {
                    // it has no other half: a character like the others
                    value.clear();
                    at = start;
                    halves.push(
                        text[start..]
                            .find(ends)
                            .map_or(start..text.len(), |e| start..start + e),
                    );
                    break;
                };
                value.push_str(&text[at..q]);
                at = q + 1;
                if text[at..].starts_with('"') {
                    value.push('"');
                    at += 1;
                } else {
                    break;
                }
            }
        }
        let end = text[at..].find(ends).map_or(text.len(), |e| at + e);
        value.push_str(&text[at..end]);
        row.push((start..end, value));
        at = end;
        let rest = &text[at..];
        if rest.starts_with(separator) {
            at += separator.len_utf8();
            if at == text.len() {
                row.push((at..at, String::new()));
            }
            continue;
        }
        at += if rest.starts_with("\r\n") { 2 } else { 1 };
        rows.push(std::mem::take(&mut row));
    }
    if !row.is_empty() {
        rows.push(row);
    }
    Ok(Delimited {
        file,
        separator,
        rows,
        halves,
    })
}

fn delimited_grid(d: &Delimited) -> Grid {
    let rows = d.rows.iter().zip(0..).map(|(cells, index)| Row {
        index,
        hidden: false,
        cells: cells
            .iter()
            .zip(0..)
            .map(|((_, value), column)| {
                let text = (!value.is_empty()).then(|| value.clone());
                Cell {
                    column,
                    value: text.clone(),
                    text,
                    writable: true,
                }
            })
            .collect(),
    });
    Grid {
        sheets: vec![Sheet {
            rows: rows.collect(),
            ..Sheet::default()
        }],
    }
}

fn delimited_with(d: &Delimited, new: &[Write]) -> Result<Vec<u8>> {
    let text = d.file.text.as_str();
    let crlf = text.contains("\r\n");
    let mut edits: Vec<(Range<usize>, String)> = Vec::new();
    // the first edit that ends at a place
    let mut ends: HashMap<usize, usize> = HashMap::new();
    for w in new {
        let Some(row) = usize::try_from(w.row).ok().and_then(|r| d.rows.get(r)) else {
            continue;
        };
        let column = usize::try_from(w.column).unwrap_or_default();
        let old = row.get(column).map(|(r, _)| r.clone());
        let quoted = old.clone().is_some_and(|r| text[r].starts_with('"'))
            || w.text.contains([d.separator, '"', '\n', '\r']);
        let value = if crlf && old.clone().is_some_and(|r| text[r].contains("\r\n")) {
            w.text.replace('\n', "\r\n")
        } else {
            w.text.clone()
        };
        let value = if quoted {
            format!("\"{}\"", value.replace('"', "\"\""))
        } else {
            value
        };
        match old {
            Some(r) => {
                ends.entry(r.end).or_insert(edits.len());
                edits.push((r, value));
            }
            None => {
                let end = row.last().map_or(0, |(r, _)| r.end);
                let more = column + 1 - row.len();
                let before = d.separator.to_string().repeat(more);
                // two new ones, or one after a cell that is written too
                match ends.get(&end).and_then(|i| edits.get_mut(*i)) {
                    Some((_, s)) => s.push_str(&(before + &value)),
                    None => {
                        ends.insert(end, edits.len());
                        edits.push((end..end, before + &value));
                    }
                }
            }
        }
    }
    // what is written now could be taken for its other half
    let written: HashSet<Range<usize>> = edits.iter().map(|(r, _)| r.clone()).collect();
    for half in d.halves.iter().filter(|_| !new.is_empty()) {
        if !written.contains(half) {
            let value = text[half.clone()].replace('"', "\"\"");
            edits.push((half.clone(), format!("\"{value}\"")));
        }
    }
    d.file.encode(&edited(text, edits))
}

/// The file with these cells. A row that is not there comes after the last one; a table of Excel that ends above it
/// gets it too.
pub(crate) fn with_cells(
    format: Format,
    bytes: &[u8],
    options: &Options,
    new: &[Write],
) -> Result<Vec<u8>> {
    if format == Format::Excel {
        return sheets::with_rows(bytes, new);
    }
    let d = delimited(bytes, options)?;
    let there = u32::try_from(d.rows.len()).unwrap_or(u32::MAX);
    let (old, more): (Vec<Write>, Vec<Write>) = new.iter().cloned().partition(|w| w.row < there);
    let bytes = if old.is_empty() {
        bytes.to_vec()
    } else {
        delimited_with(&d, &old)?
    };
    if more.is_empty() {
        return Ok(bytes);
    }
    let d = delimited(&bytes, options)?;
    let mut text = d.file.text.clone();
    let end = if text.contains("\r\n") { "\r\n" } else { "\n" };
    if !text.is_empty() && !text.ends_with('\n') {
        text.push_str(end);
    }
    let width = d.rows.iter().map(Vec::len).max().unwrap_or(0);
    let mut rows: BTreeMap<u32, BTreeMap<u32, &str>> = BTreeMap::new();
    for w in &more {
        rows.entry(w.row).or_default().insert(w.column, &w.text);
    }
    for cells in rows.values() {
        let last = cells.keys().next_back().map_or(0, |c| *c + 1);
        let width = u32::try_from(width).unwrap_or(0).max(last);
        let line: Vec<String> = (0..width)
            .map(|c| {
                let value = cells.get(&c).copied().unwrap_or_default();
                if value.contains([d.separator, '"', '\n', '\r']) {
                    format!("\"{}\"", value.replace('"', "\"\""))
                } else {
                    value.to_owned()
                }
            })
            .collect();
        text.push_str(&line.join(&d.separator.to_string()));
        text.push_str(end);
    }
    d.file.encode(&text)
}

/// The file with other texts in cells of rows that it has.
pub(crate) fn with_texts(
    format: Format,
    bytes: &[u8],
    options: &Options,
    new: &[Write],
) -> Result<Vec<u8>> {
    if format == Format::Excel {
        return sheets::with_cells(bytes, new);
    }
    delimited_with(&delimited(bytes, options)?, new)
}

/// The cells of a file.
pub(super) fn grid(format: Format, bytes: &[u8], options: &Options) -> Result<Grid> {
    if format == Format::Excel {
        sheets::grid(bytes)
    } else {
        Ok(delimited_grid(&delimited(bytes, options)?))
    }
}

pub(super) fn write(
    format: Format,
    bytes: &[u8],
    options: &Options,
    target: &Language,
    changes: &Changes,
) -> Result<Vec<u8>> {
    let table = options
        .table
        .as_ref()
        .ok_or_else(|| Error::new("table.none", &[]))?;
    if format == Format::Excel {
        let new = cells(&sheets::grid(bytes)?, table, target, changes);
        if new.is_empty() {
            return Ok(bytes.to_vec());
        }
        return sheets::with_cells(bytes, &new);
    }
    let d = delimited(bytes, options)?;
    let new = cells(&delimited_grid(&d), table, target, changes);
    delimited_with(&d, &new)
}

#[cfg(test)]
mod tests {
    use super::{super::Change, *};

    fn settled(bytes: &[u8], targets: &[&str]) -> Options {
        let targets: Vec<Language> = targets.iter().map(|t| t.parse().unwrap()).collect();
        Format::Csv
            .settled(bytes, &Options::default(), &"en".parse().unwrap(), &targets)
            .unwrap()
    }

    #[test]
    fn letters_of_columns() {
        for (i, l) in [(0, "A"), (25, "Z"), (26, "AA"), (701, "ZZ"), (702, "AAA")] {
            assert_eq!(letters(i), l);
            assert_eq!(column_of(l), Some(i));
        }
        assert_eq!(
            (column_of(""), column_of("1"), column_of("ZZZZZ")),
            (None, None, None)
        );
    }

    const FILE: &str = "Key;English;Max;Español;Notes\r\na.1;Hello;20;Hola;\"A; note\"\r\na.2;\"He said \"\"hi\"\"\r\nand left\";;;\r\n;;;;\r\na.3;Bye\r\n";

    #[test]
    fn a_column_for_each_language() {
        let options = settled(FILE.as_bytes(), &["es-AR", "fr"]);
        let columns = &options.table.as_ref().unwrap().sheets[0].columns;
        let seen: Vec<_> = columns
            .iter()
            .map(|c| (c.index, c.role, c.language.as_str()))
            .collect();
        assert_eq!(
            seen,
            [
                (0, Role::Id, ""),
                (1, Role::Source, ""),
                (2, Role::MaxLength, ""),
                (3, Role::Target, "es-AR"),
                (4, Role::Comment, "")
            ]
        );
        let units = Format::Csv.read(FILE.as_bytes(), &options).unwrap().units;
        assert_eq!(units.len(), 3);
        assert_eq!(
            (units[0].id.as_str(), units[0].max_length),
            ("a.1", Some(20))
        );
        assert_eq!(units[0].notes[0].text, "A; note");
        assert_eq!(units[0].targets[0].1.chars(), "Hola");
        assert_eq!(units[1].source.chars(), "He said \"hi\"\nand left");

        // one file with every language: the second is written into the first's
        let change = |to: &[&str]| -> Changes {
            units
                .iter()
                .zip(to)
                .map(|(u, t)| (u.key.clone(), Change::of(Text::from(*t))))
                .collect()
        };
        let write = |bytes: &[u8], code: &str, to: &[&str]| {
            Format::Csv
                .write(bytes, &options, &code.parse().unwrap(), &change(to))
                .unwrap()
        };
        assert_eq!(write(FILE.as_bytes(), "es-AR", &["Hola"]), FILE.as_bytes());
        let one = write(
            FILE.as_bytes(),
            "es-AR",
            &["Hola;", "Dijo \"hola\"", "Chau"],
        );
        let two = String::from_utf8(write(&one, "fr", &["Salut", "x\ny", "z"])).unwrap();
        assert_eq!(
            two,
            "Key;English;Max;Español;Notes;fr\r\na.1;Hello;20;\"Hola;\";\"A; note\";Salut\r\n\
             a.2;\"He said \"\"hi\"\"\r\nand left\";;\"Dijo \"\"hola\"\"\";;\"x\ny\"\r\n;;;;\r\na.3;Bye;;Chau;;z\r\n"
        );
    }

    #[test]
    fn a_quotation_mark_alone() {
        let s = "Key,EN,ES\na,\"Hi,\nb,Bye,\n";
        let options = settled(s.as_bytes(), &["es"]);
        let units = Format::Csv.read(s.as_bytes(), &options).unwrap().units;
        assert_eq!(units[0].source.chars(), "\"Hi");
        let changes = [(units[1].key.clone(), Change::of("\"Chau\"".into()))].into();
        let out = Format::Csv.write(s.as_bytes(), &options, &"es".parse().unwrap(), &changes);
        assert_eq!(
            String::from_utf8(out.unwrap()).unwrap(),
            "Key,EN,ES\na,\"\"\"Hi\",\nb,Bye,\"\"\"Chau\"\"\"\n"
        );
    }

    #[test]
    fn separators() {
        for (text, is) in [
            ("a,b;c,d", ','),
            ("\"a,b\";c", ';'),
            ("a\tb", '\t'),
            ("a", ','),
            ("\na;b", ';'),
        ] {
            assert_eq!(separator(text), is, "{text}");
        }
    }
}
