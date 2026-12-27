// SPDX-License-Identifier: GPL-3.0-or-later
//! Which segments are in a view: segments of several documents as one list. Derived from the Java version of OmegaQ
//! (`workspace.views.View` and `ViewMaker`).

use std::collections::{HashMap, HashSet};

use serde::{Deserialize, Serialize};

use crate::{
    Result, Text,
    filter::{Filter, Known, Order},
    project::{DocumentId, Segment, SegmentId},
};

/// What decides on the segments of a view. It is kept, to make the view again. Without any, all segments of the
/// documents, one document after the other.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Conditions {
    /// `None`: all documents, also those that are added later.
    pub documents: Option<Vec<DocumentId>>,
    pub filter: Filter,
    /// Only sources that are there at least so many times in the documents.
    pub at_least: usize,
    /// Of equal sources only the first.
    pub one_of_each: bool,
    /// Only from this segment on, and up to that one, counted from 1. 0: from the first, to the last. For one document.
    pub from: usize,
    pub to: usize,
    /// Somebody chose the segments one by one, so they stay these when it is made again.
    pub listed: bool,
}

impl Conditions {
    /// The segments, in the view's order. `segments` are those of the documents, one document after the other;
    /// `listed` are the chosen ones, if they were chosen one by one.
    ///
    /// # Errors
    /// When one of the filter's regular expressions is not valid.
    pub fn choose(
        &self,
        segments: &[Segment],
        listed: &[SegmentId],
        known: &Known<'_>,
    ) -> Result<Vec<SegmentId>> {
        let rows = self.filter.apply(segments, None, known)?;
        let mut times: HashMap<&Text, usize> = HashMap::new();
        for s in segments.iter().filter(|s| !s.header) {
            *times.entry(&s.source).or_default() += 1;
        }
        let place: HashMap<SegmentId, usize> =
            listed.iter().enumerate().map(|(i, id)| (*id, i)).collect();
        let to = if self.to == 0 { usize::MAX } else { self.to };
        let wanted = |i: usize| {
            let s = &segments[i];
            let often = if s.header { 0 } else { times[&s.source] };
            (self.from..=to).contains(&(i + 1))
                && (self.at_least < 2 || often >= self.at_least)
                && (!self.listed || place.contains_key(&s.id))
        };
        let mut rows: Vec<usize> = rows.into_iter().filter(|&i| wanted(i)).collect();
        if self.one_of_each {
            // the first in the documents, whatever the order
            let mut places = rows.clone();
            places.sort_unstable();
            let mut seen = HashSet::new();
            places.retain(|&i| segments[i].header || seen.insert(&segments[i].source));
            let first: HashSet<usize> = places.into_iter().collect();
            rows.retain(|i| first.contains(i));
        }
        if self.listed && self.filter.order == Order::Document {
            rows.sort_by_key(|&i| place.get(&segments[i].id));
        }
        Ok(rows.into_iter().map(|i| segments[i].id).collect())
    }

    /// Whether a document's segments can be in the view.
    #[must_use]
    pub fn takes(&self, document: DocumentId) -> bool {
        self.documents
            .as_ref()
            .is_none_or(|all| all.contains(&document))
    }
}
