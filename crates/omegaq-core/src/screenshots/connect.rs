// SPDX-License-Identifier: GPL-3.0-or-later
//! Which screenshots belong to which segments.

use std::collections::HashMap;

use serde::{Deserialize, Serialize};

use super::{Folder, Listed, Picture};
use crate::{
    project::SegmentId,
    queries::{self, Place, Query},
};

/// Why a screenshot belongs to a segment; the first ones count more.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum From {
    /// A person said so.
    Hand,
    List,
    Document,
    /// The name of the file.
    Name,
    Query,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Shot {
    pub picture: Picture,
    pub from: From,
}

pub type Shots = HashMap<SegmentId, Vec<Shot>>;

/// What a person has said about the screenshots of a segment.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ByHand {
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub with: Vec<Picture>,
    /// Those that are not about it, whatever their names say.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub without: Vec<Picture>,
}

/// Where screenshots are named.
#[derive(Debug)]
pub struct Source<'a> {
    pub folder: &'a Folder,
    /// The names of the files have string IDs.
    pub by_name: bool,
    pub listed: &'a [(From, Vec<Listed>)],
    pub by_hand: &'a HashMap<SegmentId, ByHand>,
    /// What a server has found in the documents: a copy does not have them.
    pub known: &'a HashMap<SegmentId, Vec<Picture>>,
}

/// The segments that each row is about, with its pictures.
pub(crate) fn belonging<'a, 'b>(
    listed: &'b [Listed],
    segments: impl IntoIterator<Item = Place<'a>>,
) -> Vec<(SegmentId, &'b [Picture])> {
    let rows: Vec<Query> = listed
        .iter()
        .map(|l| Query {
            id: l.id.clone(),
            source: l.source.clone(),
            file: l.file.clone(),
            ..Query::default()
        })
        .collect();
    let found = queries::connect(&rows, segments);
    let all = listed.iter().zip(found);
    all.flat_map(|(row, segments)| segments.into_iter().map(|s| (s, row.pictures.as_slice())))
        .collect()
}

impl Folder {
    /// The pictures that a name in a cell stands for; the others are what they are.
    #[must_use]
    pub fn resolved(&self, picture: &Picture) -> Vec<Picture> {
        match picture {
            Picture::Name(name) => {
                let all = self.named(name).into_iter();
                all.map(|f| Picture::File(f.to_owned())).collect()
            }
            other => vec![other.clone()],
        }
    }
}

/// The screenshots of each segment. `segments` are all of the project.
#[must_use]
pub fn connect<'a>(source: &Source<'_>, segments: impl IntoIterator<Item = Place<'a>>) -> Shots {
    let segments: Vec<Place<'_>> = segments.into_iter().collect();
    let mut out = Shots::new();
    let mut add = |segment: SegmentId, picture: Picture, from: From| {
        let all = out.entry(segment).or_default();
        match all.iter_mut().find(|s| s.picture == picture) {
            Some(there) => there.from = there.from.min(from),
            None => all.push(Shot { picture, from }),
        }
    };
    for (segment, said) in source.by_hand {
        for picture in &said.with {
            add(*segment, picture.clone(), From::Hand);
        }
    }
    for (from, listed) in source.listed {
        for (segment, pictures) in belonging(listed, segments.iter().copied()) {
            for picture in pictures.iter().flat_map(|p| source.folder.resolved(p)) {
                add(segment, picture, *from);
            }
        }
    }
    for (segment, pictures) in source.known {
        for picture in pictures.iter().flat_map(|p| source.folder.resolved(p)) {
            add(*segment, picture, From::Document);
        }
    }
    if source.by_name {
        let ids = segments.iter().map(|s| {
            if s.name.trim().is_empty() {
                s.context
            } else {
                s.name
            }
        });
        for (file, of) in source.folder.by_ids(ids) {
            let file = &source.folder.files()[file];
            for segment in of {
                add(
                    segments[segment].segment,
                    Picture::File(file.clone()),
                    From::Name,
                );
            }
        }
    }
    for (segment, said) in source.by_hand {
        if let Some(all) = out.get_mut(segment) {
            all.retain(|s| said.with.contains(&s.picture) || !said.without.contains(&s.picture));
        }
    }
    out.retain(|_, all| !all.is_empty());
    for all in out.values_mut() {
        all.sort_by_key(|s| s.from);
    }
    out
}
