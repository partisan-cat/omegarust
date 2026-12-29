// SPDX-License-Identifier: GPL-3.0-or-later
//! What a project knows of its screenshots: where they are, and what a person said about them. The pictures are not in it.

use std::collections::HashMap;

use super::{DocumentId, Project, SegmentId};
use crate::{
    Language, Result,
    formats::{
        Format, Options,
        pictures::{self, Pictures, in_excel},
        table::Grid,
    },
    queries::Place,
    screenshots::{
        Folder, KnownTexts, Listed, Picture, Screenshots, connect::belonging, in_document,
    },
};

const WHERE: &str = "screenshots";
pub(super) const BY_HAND: &str = "screenshots_by_hand";

/// An Excel document of the project, to be looked through for pictures.
#[derive(Debug)]
pub struct Book {
    pub document: DocumentId,
    pub bytes: Vec<u8>,
    options: Options,
}

impl Book {
    /// Its cells and its pictures.
    ///
    /// # Errors
    /// When it cannot be read.
    pub fn read(&self) -> Result<(Grid, Pictures)> {
        let pictures = in_excel(&self.bytes)?;
        let grid = Format::Excel.grid(&self.bytes, &self.options)?;
        Ok((grid, pictures))
    }
}

impl Project {
    /// Where the screenshots are, if somebody has said it.
    ///
    /// # Errors
    /// When the file cannot be read.
    pub fn screenshots(&self) -> Result<Option<Screenshots>> {
        let kept = self.value(WHERE)?;
        Ok(kept.and_then(|v| serde_json::from_str(&v).ok()))
    }

    /// # Errors
    /// When the file cannot be written.
    pub fn set_screenshots(&mut self, all: Option<&Screenshots>) -> Result<()> {
        let written = all.map(|s| serde_json::to_string(s).unwrap_or_default());
        self.set_value(WHERE, &written.unwrap_or_default())
    }

    /// The Excel documents of the project.
    ///
    /// # Errors
    /// When the file cannot be read.
    pub fn books(&self) -> Result<Vec<Book>> {
        let mut out = Vec::new();
        for d in self.documents()? {
            if d.format != Format::Excel {
                continue;
            }
            out.push(Book {
                document: d.id,
                bytes: self.original(d.id)?,
                options: self.options(d.id)?,
            });
        }
        Ok(out)
    }

    /// The pictures in the Excel documents, and those that their cells name, by the segments of a language that they are
    /// about. A name is not looked for anywhere: only the person's computer knows the folder.
    ///
    /// # Errors
    /// When the file cannot be read. A document that cannot be read has no pictures.
    pub fn pictured(&self, language: &Language) -> Result<HashMap<SegmentId, Vec<Picture>>> {
        let books = self.books()?;
        let mut out = HashMap::new();
        if books.is_empty() {
            return Ok(out);
        }
        let mut segments = Vec::new();
        for d in self.documents()? {
            let all = self.segments(d.id, language)?.into_iter();
            segments.push((d.name, all.filter(|s| !s.header).collect::<Vec<_>>()));
        }
        let places = || {
            segments.iter().flat_map(|(document, all)| {
                all.iter().map(move |s| Place {
                    segment: s.id,
                    document,
                    name: &s.name,
                    context: &s.context,
                    source: &s.source,
                })
            })
        };
        let mut known = KnownTexts::default();
        places().for_each(|p| known.add(&p));
        let folder = Folder::default();
        let mut rows: Vec<Listed> = Vec::new();
        for book in &books {
            if let Ok((grid, pictures)) = book.read() {
                rows.extend(in_document(
                    book.document,
                    &grid,
                    &pictures,
                    &known,
                    &folder,
                ));
            }
        }
        for (segment, pictures) in belonging(&rows, places()) {
            let all: &mut Vec<Picture> = out.entry(segment).or_default();
            for picture in pictures {
                if !all.contains(picture) {
                    all.push(picture.clone());
                }
            }
        }
        Ok(out)
    }

    /// A picture that is in a document.
    ///
    /// # Errors
    /// When it is not there, or the file cannot be read.
    pub fn picture(&self, document: DocumentId, part: &str) -> Result<Vec<u8>> {
        pictures::part(&self.original(document)?, part)
    }

    /// A document as it came.
    ///
    /// # Errors
    /// When there is none, or the file cannot be read.
    pub fn original(&self, document: DocumentId) -> Result<Vec<u8>> {
        self.at_home()?;
        let sql = "SELECT bytes FROM documents WHERE id = ?";
        Ok(self.db.query_row(sql, [document], |r| r.get(0))?)
    }
}
