// SPDX-License-Identifier: GPL-3.0-or-later
//! Which segments a query is about: those with its string ID, or else those with its source text.

use std::collections::{HashMap, HashSet};

use super::{Query, plain};
use crate::{Text, project::SegmentId, text::Piece};

/// A segment, as far as this needs it.
#[derive(Clone, Copy, Debug)]
pub struct Place<'a> {
    pub segment: SegmentId,
    pub document: &'a str,
    pub name: &'a str,
    pub context: &'a str,
    pub source: &'a Text,
}

/// The characters of a text without its tags, but with those that are read as text: `%s`.
pub(crate) fn without_tags(text: &Text) -> String {
    let pieces = text.pieces().map(|p| match p {
        Piece::Chars(s) => s,
        Piece::Tag(t) if t.kind.is_text() => &t.code,
        Piece::Tag(_) => "",
    });
    plain(&pieces.collect::<String>())
}

/// A name without the folders and the ending.
fn stem(name: &str) -> String {
    let name = name.rsplit(['/', '\\']).next().unwrap_or_default();
    let name = name.rsplit_once('.').map_or(name, |(stem, _)| stem);
    plain(name)
}

/// The segments of each query, in the order of the queries. `segments` are all of the project.
#[must_use]
pub fn connect<'a>(
    queries: &[Query],
    segments: impl IntoIterator<Item = Place<'a>>,
) -> Vec<Vec<SegmentId>> {
    // what is looked for, with the queries that look for it
    let mut ids: HashMap<String, Vec<usize>> = HashMap::new();
    let mut sources: HashMap<String, Vec<usize>> = HashMap::new();
    for (i, q) in queries.iter().enumerate() {
        let whole = q.id.trim();
        if !whole.is_empty() {
            let odd = |c: char| matches!(c, '\n' | '\r' | ',' | ';' | '|');
            let parts = whole.split(odd).map(str::trim).filter(|p| !p.is_empty());
            let all: HashSet<String> = parts.chain([whole]).map(str::to_lowercase).collect();
            for id in all {
                ids.entry(id).or_default().push(i);
            }
        }
        if !q.source.trim().is_empty() {
            let lines = q.source.lines().filter(|l| !l.trim().is_empty());
            // several texts in one cell, or a text of several lines
            let all: HashSet<String> = lines.chain([q.source.as_str()]).map(plain).collect();
            for text in all {
                sources.entry(text).or_default().push(i);
            }
        }
    }
    #[derive(Default)]
    struct Hits {
        /// Segments, with whether the document and the source are the query's too.
        name: Vec<(SegmentId, bool, bool)>,
        context: Vec<(SegmentId, bool, bool)>,
        source: Vec<(SegmentId, bool, bool)>,
    }
    let mut hits: Vec<Hits> = queries.iter().map(|_| Hits::default()).collect();
    let files: Vec<String> = queries.iter().map(|q| stem(&q.file)).collect();
    let mut stems: HashMap<&str, String> = HashMap::new();
    for s in segments {
        let by_name = ids.get(&s.name.trim().to_lowercase());
        let by_context = ids.get(&s.context.trim().to_lowercase());
        let source =
            (!sources.is_empty()).then(|| [without_tags(s.source), plain(&s.source.spelled())]);
        let of = |text: &str| sources.get(text).into_iter().flatten().copied();
        let mut same: Vec<usize> = source.iter().flatten().flat_map(|t| of(t)).collect();
        same.sort_unstable();
        same.dedup();
        if by_name.is_none() && by_context.is_none() && same.is_empty() {
            continue;
        }
        let document = stems.entry(s.document).or_insert_with(|| stem(s.document));
        let here = |i: usize| !files[i].is_empty() && files[i] == *document;
        let hit = |i: usize| (s.segment, here(i), same.contains(&i));
        for &i in by_name.into_iter().flatten().filter(|_| !s.name.is_empty()) {
            hits[i].name.push(hit(i));
        }
        for &i in by_context
            .into_iter()
            .flatten()
            .filter(|_| !s.context.is_empty())
        {
            hits[i].context.push(hit(i));
        }
        for &i in &same {
            hits[i].source.push(hit(i));
        }
    }
    let of = hits.into_iter().map(|h| {
        let mut found = [h.name, h.context, h.source]
            .into_iter()
            .find(|all| !all.is_empty())
            .unwrap_or_default();
        // the file and the source say which of several it is
        for says in [
            |h: &(SegmentId, bool, bool)| h.1,
            |h: &(SegmentId, bool, bool)| h.2,
        ] {
            if found.iter().any(says) {
                found.retain(says);
            }
        }
        found.into_iter().map(|(s, ..)| s).collect()
    });
    of.collect()
}
