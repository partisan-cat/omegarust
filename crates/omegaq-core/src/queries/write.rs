// SPDX-License-Identifier: GPL-3.0-or-later
//! New queries for a sheet: each gets a row after the last one, made like the others.

use std::path::Path;

use serde::{Deserialize, Serialize};

use super::{
    Field, Format, Found, dates::written_like, grid, is_language, kind_of, options, value,
};
use crate::{
    Error, Language, Result,
    files::write_whole,
    formats::{
        Format as Kind, read_file,
        table::{Grid, Write, with_cells},
    },
};

/// What a translator asks.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Asked {
    pub segment: i64,
    pub id: String,
    pub source: String,
    pub question: String,
    /// Its code.
    pub language: String,
    pub file: String,
    pub project: String,
    pub translation: String,
    /// The link or the name of the first screenshot of the segment.
    pub screenshot: String,
    pub by: String,
    /// `2026-12-27`
    pub on: String,
}

impl Format {
    fn rows(&self, grid: &Grid, new: &[Asked]) -> Result<Vec<Write>> {
        let places = self.sheets_of(grid);
        if places.is_empty() {
            return Err(Error::new("queries.no_columns", &[]));
        }
        let mut out: Vec<Write> = Vec::new();
        for asked in new {
            let language: Option<Language> = asked.language.parse().ok();
            let is = |name: &str| language.as_ref().is_some_and(|l| is_language(name, l));
            let place = if self.by_sheet {
                let of = |f: &&Found| is(&grid.sheets[f.sheet].name);
                let found = places.iter().find(of);
                found.ok_or_else(|| Error::new("queries.no_sheet", &[&asked.language]))?
            } else {
                &places[0]
            };
            self.row(grid, place, asked, &is, &mut out);
        }
        Ok(out)
    }

    /// The cells of one row, after those of `out`.
    fn row(
        &self,
        grid: &Grid,
        place: &Found,
        asked: &Asked,
        is: &dyn Fn(&str) -> bool,
        out: &mut Vec<Write>,
    ) {
        let sheet = &grid.sheets[place.sheet];
        let all = &sheet.rows[place.first.min(sheet.rows.len())..];
        let says = [Field::Question, Field::Id, Field::Source];
        let has = |r: &&crate::formats::table::Row| {
            let mut cells = place.columns.iter().filter(|(_, f, _)| says.contains(f));
            cells.any(|(c, ..)| !value(r, *c).trim().is_empty())
        };
        let last = all.iter().rfind(has);
        // the first row below the headings, if there is none yet
        let heading = place.first.checked_sub(1).and_then(|i| sheet.rows.get(i));
        let above = last.or(heading).map(|r| r.index);
        let written = out
            .iter()
            .filter(|w| w.sheet == sheet.name)
            .map(|w| w.row)
            .max();
        let row = above.max(written).map_or(0, |r| r + 1);
        let there = sheet.rows.iter().find(|r| r.index == row);
        let mut done: Vec<Field> = Vec::new();
        for (column, field, _) in &place.columns {
            // of several columns with the same, the first
            if done.contains(field) && *field != Field::Above {
                continue;
            }
            done.push(*field);
            let cell = there.and_then(|r| r.cells.iter().find(|c| c.column == *column));
            // a formula, or something that somebody put there for all rows
            if cell.is_some_and(|c| !c.writable || c.value.as_ref().is_some_and(|v| !v.is_empty()))
            {
                continue;
            }
            let before: Vec<&str> = all.iter().map(|r| value(r, *column)).collect();
            let of_last = || last.map_or("", |r| value(r, *column)).trim();
            let (text, number) = match field {
                Field::Ignore | Field::Answer | Field::AnsweredBy | Field::AnsweredOn => continue,
                Field::Id => (asked.id.clone(), false),
                Field::Source => (asked.source.clone(), false),
                Field::Question => (asked.question.clone(), false),
                Field::Status => (self.new.clone(), false),
                // as the others say it: "Spanish", "ES"
                Field::Language => {
                    let like = before.iter().map(|b| b.trim()).find(|b| is(b));
                    (like.unwrap_or(&asked.language).to_owned(), false)
                }
                Field::File => (asked.file.clone(), false),
                Field::Project => (asked.project.clone(), false),
                Field::Translation => (asked.translation.clone(), false),
                Field::Screenshot => (asked.screenshot.clone(), false),
                Field::AskedBy => (asked.by.clone(), false),
                Field::AskedOn => written_like(&asked.on, &before),
                Field::Number => {
                    let written = out
                        .iter()
                        .filter(|w| w.sheet == sheet.name && w.column == *column)
                        .map(|w| w.text.as_str());
                    let numbers = before.iter().copied().chain(written);
                    let most = numbers.filter_map(|b| b.trim().parse::<u64>().ok()).max();
                    // the names of the others may be no numbers: "Q-12"
                    if most.is_none() && last.is_some() {
                        continue;
                    }
                    ((most.unwrap_or(0) + 1).to_string(), true)
                }
                Field::Above => (of_last().to_owned(), false),
            };
            // a text that Excel would take for a formula stays a text: its cell says so
            if !text.is_empty() {
                out.push(Write {
                    sheet: sheet.name.clone(),
                    row,
                    column: *column,
                    text,
                    number,
                    like: last.map(|r| r.index),
                });
            }
        }
    }
}

/// The cells of a row for each new query, for a sheet that is no file here. A row is the first one below the last
/// query; the cells of a prefilled row that have something keep it.
///
/// # Errors
/// When no sheet has the columns of the format, or none is for the language.
pub fn cells(grid: &Grid, format: &Format, new: &[Asked]) -> Result<Vec<Write>> {
    format.rows(grid, new)
}

/// The file with a row for each new query.
///
/// # Errors
/// When it is no table, or no sheet has the columns of the format, or none is for the language.
pub fn add(file: &Path, bytes: &[u8], format: &Format, new: &[Asked]) -> Result<Vec<u8>> {
    let kind = kind_of(file, bytes)?;
    let mut rows = format.rows(&grid(file, bytes)?, new)?;
    if kind == Kind::Csv {
        // in a CSV nothing says that a cell is a text
        for w in rows.iter_mut().filter(|w| !w.number) {
            if w.text.starts_with(['=', '+', '-', '@']) {
                w.text.insert(0, '\'');
            }
        }
    }
    with_cells(kind, bytes, &options(kind, bytes)?, &rows)
}

/// Whether Excel has the file open, here or on another computer: it leaves a file beside it that says so.
#[must_use]
pub fn is_open_elsewhere(file: &Path) -> bool {
    let name = file.file_name().unwrap_or_default().to_string_lossy();
    // of a long name the first two letters are not there
    let short: String = name.chars().skip(2).collect();
    [format!("~${name}"), format!("~${short}")]
        .iter()
        .any(|n| file.with_file_name(n).exists())
}

/// Writes new queries in a sheet. Nothing is written if somebody has it open, since they would write over it.
///
/// # Errors
/// As [`add`], and when the file is open somewhere or cannot be written.
pub fn ask(file: &Path, format: &Format, new: &[Asked]) -> Result<()> {
    for _ in 0..5 {
        if is_open_elsewhere(file) {
            return Err(Error::new("queries.open", &[&file.display()]));
        }
        let bytes = read_file(file)?;
        let with = add(file, &bytes, format, new)?;
        // somebody else has written in it meanwhile: again, with theirs
        if read_file(file)? == bytes {
            return write_whole(file, &with);
        }
    }
    Err(Error::new("queries.open", &[&file.display()]))
}
