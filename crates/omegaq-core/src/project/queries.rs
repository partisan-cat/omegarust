// SPDX-License-Identifier: GPL-3.0-or-later
//! The query sheet of a project: which one it is, what has been seen of it, and what waits to be written in it.

use std::collections::HashMap;

use super::{Project, SegmentId};
use crate::{
    Result,
    queries::{Asked, QuerySheet, Seen},
};

const SHEET: &str = "queries";
const WAITING: &str = "queries_waiting";
const SEEN: &str = "queries_seen";
const LINKED: &str = "queries_linked";

impl Project {
    /// The query sheet, if somebody said which one it is.
    ///
    /// # Errors
    /// When the file cannot be read.
    pub fn query_sheet(&self) -> Result<Option<QuerySheet>> {
        let kept = self.value(SHEET)?;
        Ok(kept.and_then(|v| serde_json::from_str(&v).ok()))
    }

    /// # Errors
    /// When the file cannot be written.
    pub fn set_query_sheet(&mut self, sheet: Option<&QuerySheet>) -> Result<()> {
        let written = sheet.map(|s| serde_json::to_string(s).unwrap_or_default());
        self.set_value(SHEET, &written.unwrap_or_default())
    }

    /// Queries that could not be written in the sheet yet, the oldest first.
    ///
    /// # Errors
    /// When the file cannot be read.
    pub fn waiting_queries(&self) -> Result<Vec<Asked>> {
        let kept = self.value(WAITING)?;
        let read = kept.and_then(|v| serde_json::from_str(&v).ok());
        Ok(read.unwrap_or_default())
    }

    /// # Errors
    /// When the file cannot be written.
    pub fn set_waiting_queries(&mut self, all: &[Asked]) -> Result<()> {
        let written = serde_json::to_string(all).unwrap_or_default();
        self.set_value(WAITING, &written)
    }

    /// The segments of queries that a person connected, by [`crate::queries::Query::key`].
    ///
    /// # Errors
    /// When the file cannot be read.
    pub fn linked_queries(&self) -> Result<HashMap<String, SegmentId>> {
        let kept = self.value(LINKED)?;
        let read = kept.and_then(|v| serde_json::from_str(&v).ok());
        Ok(read.unwrap_or_default())
    }

    /// # Errors
    /// When the file cannot be written.
    pub fn set_linked_queries(&mut self, all: &HashMap<String, SegmentId>) -> Result<()> {
        let written = serde_json::to_string(all).unwrap_or_default();
        self.set_value(LINKED, &written)
    }

    /// What was seen of each query the last time; `None`: the sheet was never read here.
    ///
    /// # Errors
    /// When the file cannot be read.
    pub fn seen_queries(&self) -> Result<Option<Seen>> {
        let kept = self.value(SEEN)?;
        Ok(kept.and_then(|v| serde_json::from_str(&v).ok()))
    }

    /// # Errors
    /// When the file cannot be written.
    pub fn set_seen_queries(&mut self, seen: Option<&Seen>) -> Result<()> {
        let written = seen.map(|s| serde_json::to_string(s).unwrap_or_default());
        self.set_value(SEEN, &written.unwrap_or_default())
    }
}
