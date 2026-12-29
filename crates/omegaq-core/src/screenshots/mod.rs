// SPDX-License-Identifier: GPL-3.0-or-later
//! The screenshots of segments. They are in a folder (of a cloud, as its program shows it on this computer), on the web,
//! or in an Excel file; the project only knows which ones belong to which segment.

pub(crate) mod connect;
mod folder;
mod here;

use std::{collections::HashSet, path::Path};

use serde::{Deserialize, Serialize};

pub use connect::{ByHand, From, Shot, Shots, Source, connect};
pub use folder::{Folder, is_inside, is_picture, name_for};
pub use here::{Moved, here, moved};

use crate::{
    Error, Result,
    formats::{
        pictures::{Pictures, Shown, links_in},
        table::{Grid, Row, Sheet},
    },
    project::DocumentId,
    queries::{
        Column, Columns, Field, Format, Place, connect::without_tags, open_with_pictures, plain,
        value,
    },
};

/// The file that a picture is in.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Inside {
    /// The list of screenshots.
    List,
    /// The query sheet.
    Queries,
    Document(DocumentId),
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Picture {
    /// Its place in the folder, with `/`.
    File(String),
    /// Its address on the web.
    Link(String),
    /// The name of its part in an Excel file.
    Part(Inside, String),
    /// What a cell says, before anybody has looked for it in the folder.
    Name(String),
}

/// Where the screenshots of a project are.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Screenshots {
    /// Beside the project if it is not a whole path. Each person may have it somewhere else.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub folder: String,
    /// A table that says which screenshot belongs to what.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub list: String,
    /// Its own rules; `None`: those of all projects, which the library has.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub own: Option<Rules>,
}

/// How screenshots find their segments.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Rules {
    /// The names of the files have the string IDs.
    pub by_name: bool,
    /// Look into the Excel documents of the project too.
    pub documents: bool,
    /// The columns of the list.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub list: Option<Format>,
}

impl Default for Rules {
    fn default() -> Self {
        Self {
            by_name: true,
            documents: true,
            list: None,
        }
    }
}

impl Rules {
    /// The rows of a list of screenshots.
    ///
    /// # Errors
    /// When nobody has said what its columns are, or it cannot be read.
    pub fn read_list(&self, file: &Path) -> Result<Vec<Listed>> {
        let format = self.list.as_ref();
        let format = format.ok_or_else(|| Error::new("screenshots.no_columns", &[]))?;
        let (grid, pictures) = open_with_pictures(file)?;
        Ok(format.read_list(&grid, &pictures))
    }
}

/// A row that has screenshots, and what it is about.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Listed {
    pub id: String,
    pub source: String,
    /// The document.
    pub file: String,
    pub pictures: Vec<Picture>,
}

impl Listed {
    pub(crate) fn of(
        inside: &Inside,
        sheet: &Sheet,
        row: &Row,
        columns: &Columns,
        placed: &Pictures,
    ) -> Option<Self> {
        let one = |field: Field| {
            let mut all = columns.iter().filter(|(_, f, _)| *f == field);
            all.find_map(|(c, ..)| Some(value(row, *c).trim()).filter(|v| !v.is_empty()))
                .unwrap_or_default()
                .to_owned()
        };
        let pictures = pictures_of(inside, sheet, row, columns, placed);
        let out = Self {
            id: one(Field::Id),
            source: one(Field::Source),
            file: one(Field::File),
            pictures,
        };
        let about = !out.id.is_empty() || !out.source.is_empty();
        (about && !out.pictures.is_empty()).then_some(out)
    }
}

/// What a picture is, by its first bytes: the ending that its name should have. `None`: nothing that this program shows.
#[must_use]
pub fn ending_of(bytes: &[u8]) -> Option<&'static str> {
    let starts = |with: &[u8]| bytes.starts_with(with);
    Some(match () {
        () if starts(b"\x89PNG\r\n") => "png",
        () if starts(b"\xFF\xD8\xFF") => "jpg",
        () if starts(b"GIF8") => "gif",
        () if starts(b"RIFF") && bytes.get(8..12) == Some(b"WEBP") => "webp",
        () if starts(b"BM") => "bmp",
        () if starts(b"II*\0") || starts(b"MM\0*") => "tiff",
        () => return None,
    })
}

/// The width and height of a picture, as its first bytes say. `None`: they do not say it in a way that is known here.
#[must_use]
pub fn size_of(bytes: &[u8]) -> Option<(u32, u32)> {
    let at = |i: usize, n: usize| bytes.get(i..i + n);
    let small = |i| Some(u32::from(u16::from_le_bytes(at(i, 2)?.try_into().ok()?)));
    let large = |i| Some(u32::from_be_bytes(at(i, 4)?.try_into().ok()?));
    let size = match ending_of(bytes)? {
        "png" => (large(16)?, large(20)?),
        "gif" => (small(6)?, small(8)?),
        "bmp" => {
            let of = |i| Some(i32::from_le_bytes(at(i, 4)?.try_into().ok()?).unsigned_abs());
            (of(18)?, of(22)?)
        }
        "webp" => match at(12, 4)? {
            b"VP8X" => {
                let of = |i| Some(small(i)? + (u32::from(*bytes.get(i + 2)?) << 16) + 1);
                (of(24)?, of(27)?)
            }
            b"VP8L" => {
                let bits = u32::from_le_bytes(at(21, 4)?.try_into().ok()?);
                ((bits & 0x3FFF) + 1, ((bits >> 14) & 0x3FFF) + 1)
            }
            _ => (small(26)? & 0x3FFF, small(28)? & 0x3FFF),
        },
        "jpg" => {
            // the parts of the file, until the one with the size
            let mut i = 2;
            loop {
                let [0xFF, kind] = *at(i, 2)? else {
                    return None;
                };
                let be = |i| Some(u32::from(u16::from_be_bytes(at(i, 2)?.try_into().ok()?)));
                if matches!(kind, 0xC0..=0xCF) && !matches!(kind, 0xC4 | 0xC8 | 0xCC) {
                    break (be(i + 7)?, be(i + 5)?);
                }
                i += match kind {
                    0xFF => 1,
                    0x01 | 0xD0..=0xD8 => 2,
                    _ => 2 + usize::try_from(be(i + 2)?).ok()?,
                };
            }
        }
        _ => return None,
    };
    (size.0 > 0 && size.1 > 0).then_some(size)
}

/// Whether an address seems to be that of a picture, and not of any other page.
#[must_use]
pub fn is_picture_link(link: &str) -> bool {
    let link = link.to_lowercase();
    let address = link.split(['?', '#']).next().unwrap_or_default();
    let host = address.split('/').nth(2).unwrap_or_default();
    let of = |name: &str| host == name || host.ends_with(&format!(".{name}"));
    is_picture(address)
        || (of("drive.google.com") && (address.contains("/file/") || link.contains("id=")))
        // its links say what they are to: `:i:` is a picture
        || (of("sharepoint.com") && address.contains("/:i:/"))
        || of("lh3.googleusercontent.com")
        || link
            .split(['?', '&'])
            .any(|p| p.strip_prefix("format=").is_some_and(|f| is_picture(&format!(".{f}"))))
}

/// The pictures of a row: those that are in it, and those that its cells name.
pub(crate) fn pictures_of(
    inside: &Inside,
    sheet: &Sheet,
    row: &Row,
    columns: &Columns,
    placed: &Pictures,
) -> Vec<Picture> {
    let is_for_them = |column: u32| {
        let mut all = columns.iter();
        all.any(|(c, f, _)| *c == column && *f == Field::Screenshot)
    };
    let mut out: Vec<Picture> = Vec::new();
    let mut linked: HashSet<u32> = HashSet::new();
    for p in placed.of(&sheet.name, row.index) {
        let new = match &p.what {
            Shown::Part(name) => Picture::Part(inside.clone(), name.clone()),
            Shown::Link(link) if is_for_them(p.column) || is_picture_link(link) => {
                linked.insert(p.column);
                Picture::Link(link.clone())
            }
            Shown::Link(_) => continue,
        };
        if !out.contains(&new) {
            out.push(new);
        }
    }
    for cell in &row.cells {
        let Some(text) = cell.value.as_deref().filter(|v| !v.trim().is_empty()) else {
            continue;
        };
        let links = links_in(text);
        if is_for_them(cell.column) && links.is_empty() && !linked.contains(&cell.column) {
            out.push(Picture::Name(text.trim().to_owned()));
        }
        for link in links {
            let new = Picture::Link(link);
            let Picture::Link(link) = &new else { continue };
            if (is_for_them(cell.column) || is_picture_link(link)) && !out.contains(&new) {
                out.push(new);
            }
        }
    }
    out
}

/// What is known of a project, to find out what the columns of a table are.
#[derive(Debug, Default)]
pub struct KnownTexts {
    /// All in small letters.
    pub ids: HashSet<String>,
    pub sources: HashSet<String>,
}

impl KnownTexts {
    /// Takes in a segment.
    pub fn add(&mut self, segment: &Place<'_>) {
        for id in [segment.name, segment.context] {
            if !id.trim().is_empty() {
                self.ids.insert(id.trim().to_lowercase());
            }
        }
        self.sources.insert(plain(&segment.source.spelled()));
        self.sources.insert(without_tags(segment.source));
    }
}

/// What the columns of a sheet are, by its headings and by what is in them.
#[must_use]
pub fn guess(sheet: &Sheet, heading: Option<usize>, known: &KnownTexts, folder: &Folder) -> Format {
    let mut out = Format::guess(sheet, heading);
    let wanted = [Field::Id, Field::Source, Field::File, Field::Screenshot];
    for c in out
        .columns
        .iter_mut()
        .filter(|c| !wanted.contains(&c.field))
    {
        c.field = Field::Ignore;
    }
    let first = heading.map_or(0, |h| h + 1);
    // enough rows to know it
    let rows: Vec<&Row> = sheet.rows.iter().skip(first).take(2000).collect();
    let count = |c: &Column, is: &dyn Fn(&str) -> bool| {
        rows.iter().filter(|r| is(value(r, c.index).trim())).count()
    };
    let most = |columns: &[Column], is: &dyn Fn(&str) -> bool| {
        let all = columns.iter().enumerate().map(|(i, c)| (count(c, is), i));
        all.filter(|(n, _)| *n > 0)
            .max_by_key(|(n, i)| (*n, std::cmp::Reverse(*i)))
            .map(|(_, i)| i)
    };
    let is_id = |v: &str| known.ids.contains(&v.to_lowercase());
    let is_source = |v: &str| known.sources.contains(&plain(v));
    let is_shot = |v: &str| {
        !v.is_empty()
            && (links_in(v).iter().any(|l| is_picture_link(l)) || !folder.named(v).is_empty())
    };
    for (field, is) in [
        (Field::Id, &is_id as &dyn Fn(&str) -> bool),
        (Field::Source, &is_source),
    ] {
        if let Some(best) = most(&out.columns, is) {
            for c in out.columns.iter_mut().filter(|c| c.field == field) {
                c.field = Field::Ignore;
            }
            out.columns[best].field = field;
        }
    }
    for i in 0..out.columns.len() {
        // a link among other texts is found without this
        let shots = count(&out.columns[i], &is_shot);
        let texts = count(&out.columns[i], &|v| !v.is_empty());
        if out.columns[i].field == Field::Ignore && shots * 2 > texts {
            out.columns[i].field = Field::Screenshot;
        }
    }
    out
}

/// The rows with screenshots of an Excel document, whose columns nobody has to say.
#[must_use]
pub fn in_document(
    id: DocumentId,
    grid: &Grid,
    placed: &Pictures,
    known: &KnownTexts,
    folder: &Folder,
) -> Vec<Listed> {
    let mut out = Vec::new();
    for sheet in &grid.sheets {
        let heading = Format::heading_row(sheet);
        let format = guess(sheet, heading, known, folder);
        let columns: Vec<(u32, Field, String)> = (format.columns.iter())
            .filter(|c| c.field != Field::Ignore)
            .map(|c| (c.index, c.field, c.heading.clone()))
            .collect();
        let rows = sheet.rows.iter().skip(heading.map_or(0, |h| h + 1));
        let inside = Inside::Document(id);
        out.extend(rows.filter_map(|r| Listed::of(&inside, sheet, r, &columns, placed)));
    }
    out
}
