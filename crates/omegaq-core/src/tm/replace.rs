// SPDX-License-Identifier: GPL-3.0-or-later
//! Words looked for in the entries of a TM, and others put in their place. With several TMs, each is asked in turn.

use std::sync::atomic::{AtomicBool, Ordering};

use super::memory::{EntryId, Memory};
use crate::{
    Result, Text,
    project::text_from,
    search::{Hit, Search, replaced},
};

/// In which entries, and in which of their texts.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Within {
    /// In the source, and not in the translation.
    pub source: bool,
    /// Only those whose string ID or context has this; capitals do not matter. Empty: all.
    pub name: String,
}

/// An entry that has the words.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Place {
    pub id: EntryId,
    /// Its string ID or context.
    pub name: String,
    /// The text with the words.
    pub text: Text,
    pub hits: Vec<Hit>,
}

impl Memory {
    /// The first entries that have the words, in the order they came, and whether there are more than `most`.
    ///
    /// # Errors
    /// When the file cannot be read. When `stop` says so, what was found until then is given.
    pub fn places(
        &self,
        search: &Search,
        within: &Within,
        most: usize,
        stop: &AtomicBool,
    ) -> Result<(Vec<Place>, bool)> {
        let wanted = within.name.trim().to_lowercase();
        let mut out = Vec::new();
        let sql = if within.source {
            "SELECT e.id, e.name, s.text, s.tags FROM entries e JOIN sources s ON s.id = e.source ORDER BY e.id"
        } else {
            "SELECT id, name, text, tags FROM entries ORDER BY id"
        };
        let mut q = self.db.prepare(sql)?;
        let mut rows = q.query([])?;
        while let Some(r) = rows.next()? {
            if stop.load(Ordering::Relaxed) {
                break;
            }
            let name = r.get_ref(1)?.as_str().unwrap_or_default();
            if !wanted.is_empty() && !name.to_lowercase().contains(&wanted) {
                continue;
            }
            // most have none: the text is only made for the others
            if !search.is_in(r.get_ref(2)?.as_str().unwrap_or_default()) {
                continue;
            }
            let tags: Option<String> = r.get(3)?;
            let text = text_from(r.get(2)?, tags.as_deref())?;
            let hits = search.hits(&text);
            if hits.is_empty() {
                continue;
            }
            if out.len() == most {
                return Ok((out, true));
            }
            out.push(Place {
                id: r.get(0)?,
                name: name.to_owned(),
                text,
                hits,
            });
        }
        Ok((out, false))
    }

    /// Puts the new words in these entries, wherever they have the old ones now, as one change. An entry that would be
    /// left without a text stays as it is. Gives how many were changed.
    ///
    /// # Errors
    /// When the file cannot be written; then nothing was changed.
    pub fn replace_words(
        &mut self,
        ids: &[EntryId],
        search: &Search,
        source: bool,
        by: &str,
        at: i64,
    ) -> Result<usize> {
        self.together(|m| {
            let mut n = 0;
            for &id in ids {
                let Some(e) = m.get(id)?.map(|m| m.entry) else {
                    continue;
                };
                let old = if source { &e.source } else { &e.target };
                let new = replaced(old, &search.hits(old));
                if new.is_blank() || new == *old {
                    continue;
                }
                if source {
                    m.change(id, &new, &e.target, by, at)?;
                } else {
                    m.change(id, &e.source, &new, by, at)?;
                }
                n += 1;
            }
            Ok(n)
        })
    }
}
