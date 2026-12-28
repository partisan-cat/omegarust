// SPDX-License-Identifier: GPL-3.0-or-later
//! What a project knows of its screenshots: where they are, and what a person said about them. The pictures are not in it.

use std::collections::HashMap;

use super::{DocumentId, Project, SegmentId};
use crate::{
    Result,
    formats::{
        Format, Options,
        pictures::{Pictures, in_excel},
        table::Grid,
    },
    screenshots::{ByHand, Screenshots},
};

const WHERE: &str = "screenshots";
const BY_HAND: &str = "screenshots_by_hand";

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

    /// What a person said about the screenshots of segments.
    ///
    /// # Errors
    /// When the file cannot be read.
    pub fn screenshots_by_hand(&self) -> Result<HashMap<SegmentId, ByHand>> {
        let kept = self.value(BY_HAND)?;
        let read = kept.and_then(|v| serde_json::from_str(&v).ok());
        Ok(read.unwrap_or_default())
    }

    /// # Errors
    /// When the file cannot be written.
    pub fn set_screenshots_by_hand(&mut self, all: &HashMap<SegmentId, ByHand>) -> Result<()> {
        let written = serde_json::to_string(all).unwrap_or_default();
        self.set_value(BY_HAND, &written)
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

    /// A document as it came.
    ///
    /// # Errors
    /// When there is none, or the file cannot be read.
    pub fn original(&self, document: DocumentId) -> Result<Vec<u8>> {
        let sql = "SELECT bytes FROM documents WHERE id = ?";
        Ok(self.db.query_row(sql, [document], |r| r.get(0))?)
    }
}
