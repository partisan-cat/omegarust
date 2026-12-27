// SPDX-License-Identifier: GPL-3.0-or-later
//! The entries of a TM as a list that a person looks through and corrects: a search, only some of them, changes.
//!
//! What can be asked for follows OmegaQ's Java version (its `EntryFilter`, `Duplicates` and `ResourceCheck`).

use std::{
    borrow::Cow,
    collections::{HashMap, HashSet},
    path::Path,
    sync::atomic::{AtomicBool, Ordering},
};

use rusqlite::{Connection, OpenFlags, OptionalExtension as _, Row, params};

use super::memory::{EntryId, Match, Memory, hash};
use crate::{
    Error, Result, Text,
    project::{tags_of, text_from},
};

/// Which entries are wanted, besides those with the words.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Show {
    #[default]
    All,
    /// The same source and the same translation more than once, whatever their contexts are.
    Duplicates,
    /// The same source with different translations.
    Different,
    /// No source, or no translation.
    Empty,
    /// The tags of the translation are not those of the source.
    Tags,
    /// The translation is the source.
    Same,
}

impl Show {
    pub const ALL: [Self; 6] = [
        Self::All,
        Self::Duplicates,
        Self::Different,
        Self::Empty,
        Self::Tags,
        Self::Same,
    ];

    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::All => "all",
            Self::Duplicates => "duplicates",
            Self::Different => "different",
            Self::Empty => "empty",
            Self::Tags => "tags",
            Self::Same => "same",
        }
    }

    /// Whether the entries come in groups, of which all belong together.
    #[must_use]
    pub fn in_groups(self) -> bool {
        matches!(self, Self::Duplicates | Self::Different)
    }
}

/// Where the words are looked for.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Place {
    #[default]
    Both,
    Source,
    Target,
    /// The string's own name, or its context.
    Name,
}

impl Place {
    pub const ALL: [Self; 4] = [Self::Both, Self::Source, Self::Target, Self::Name];

    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Both => "both",
            Self::Source => "source",
            Self::Target => "target",
            Self::Name => "name",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Order {
    /// As they came into the TM.
    #[default]
    Came,
    Newest,
    Source,
}

impl Order {
    pub const ALL: [Self; 3] = [Self::Came, Self::Newest, Self::Source];

    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Came => "came",
            Self::Newest => "newest",
            Self::Source => "source",
        }
    }
}

/// What is asked for. Empty parts take everything.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Filter {
    /// Capitals do not matter.
    pub words: String,
    pub place: Place,
    /// Who made it or changed it last.
    pub person: Option<String>,
    pub document: Option<String>,
    /// Changed (or made, if nobody changed it) from here on, in milliseconds since 1970.
    pub from: Option<i64>,
    /// And before this.
    pub before: Option<i64>,
    pub show: Show,
    pub order: Order,
}

/// An entry of the list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Listed {
    pub id: EntryId,
    /// It belongs to the same group as the one above; the first one of a group is the newest.
    pub with_above: bool,
}

/// One row of the file, without making a [`Text`] of what has no tags.
struct Seen<'a> {
    id: EntryId,
    source: Cow<'a, str>,
    target: Cow<'a, str>,
    tagged: bool,
    changed: i64,
}

fn readable<'a>(r: &'a Row<'_>, at: usize) -> Result<(Cow<'a, str>, bool)> {
    let chars = r
        .get_ref(at)?
        .as_str()
        .map_err(rusqlite::Error::from)
        .map_err(Error::from)?;
    let tags: Option<String> = r.get(at + 1)?;
    Ok(match tags {
        Some(tags) => (
            Cow::Owned(text_from(chars.to_owned(), Some(&tags))?.spelled()),
            true,
        ),
        None => (Cow::Borrowed(chars), false),
    })
}

/// Texts are compared with their spaces made one.
fn squeezed(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

const SCAN: &str = "SELECT e.id, s.text, s.tags, e.text, e.tags, e.name, e.document, e.created_by, e.changed_by, \
     CASE e.changed_at WHEN 0 THEN e.created_at ELSE e.changed_at END \
     FROM entries e JOIN sources s ON s.id = e.source ORDER BY e.id";

impl Memory {
    /// The entries that a filter takes. Of a group with one that it takes, all are given.
    ///
    /// # Errors
    /// When the file cannot be read. When `stop` says so, what was found until then is given.
    pub fn list(&self, filter: &Filter, stop: &AtomicBool) -> Result<Vec<Listed>> {
        let words = filter.words.trim().to_lowercase();
        let has = |s: &str| s.to_lowercase().contains(&words);
        let person: Option<Option<i64>> = match &filter.person {
            None => None,
            Some(name) => Some(
                self.db
                    .query_row("SELECT id FROM people WHERE name = ?", [name], |r| r.get(0))
                    .optional()?,
            ),
        };
        let takes = |r: &Row<'_>, e: &Seen<'_>| -> Result<bool> {
            if let Some(person) = person {
                let by: [Option<i64>; 2] = [r.get(7)?, r.get(8)?];
                if person.is_none() || !by.contains(&person) {
                    return Ok(false);
                }
            }
            if let Some(document) = &filter.document
                && r.get::<_, String>(6)? != *document
            {
                return Ok(false);
            }
            if filter.from.is_some_and(|from| e.changed < from)
                || filter.before.is_some_and(|before| e.changed >= before)
            {
                return Ok(false);
            }
            Ok(words.is_empty()
                || match filter.place {
                    Place::Both => has(&e.source) || has(&e.target),
                    Place::Source => has(&e.source),
                    Place::Target => has(&e.target),
                    Place::Name => has(&r.get::<_, String>(5)?),
                })
        };
        if filter.show.in_groups() {
            return self.groups(filter.show, takes, stop);
        }
        let mut found: Vec<(EntryId, i64, String)> = Vec::new();
        self.scan(stop, |r, e| {
            let shown = match filter.show {
                Show::Empty => e.source.trim().is_empty() || e.target.trim().is_empty(),
                Show::Tags => {
                    e.tagged && {
                        let text = |at: usize| {
                            let tags: Option<String> = r.get(at + 1)?;
                            text_from(r.get(at)?, tags.as_deref())
                        };
                        !text(3)?.check_tags(&text(1)?).is_fine()
                    }
                }
                Show::Same => {
                    e.source.contains(char::is_alphabetic)
                        && squeezed(&e.source) == squeezed(&e.target)
                }
                _ => true,
            };
            if shown && takes(r, &e)? {
                let key = if filter.order == Order::Source {
                    e.source.to_lowercase()
                } else {
                    String::new()
                };
                found.push((e.id, e.changed, key));
            }
            Ok(())
        })?;
        match filter.order {
            Order::Came => {}
            Order::Newest => found.sort_by_key(|(_, changed, _)| std::cmp::Reverse(*changed)),
            Order::Source => found.sort_by(|a, b| a.2.cmp(&b.2)),
        }
        Ok(found
            .into_iter()
            .map(|(id, ..)| Listed {
                id,
                with_above: false,
            })
            .collect())
    }

    fn scan(
        &self,
        stop: &AtomicBool,
        mut each: impl FnMut(&Row<'_>, Seen<'_>) -> Result<()>,
    ) -> Result<()> {
        let mut q = self.db.prepare(SCAN)?;
        let mut rows = q.query([])?;
        while let Some(r) = rows.next()? {
            if stop.load(Ordering::Relaxed) {
                break;
            }
            let ((source, a), (target, b)) = (readable(r, 1)?, readable(r, 3)?);
            let seen = Seen {
                id: r.get(0)?,
                source,
                target,
                tagged: a || b,
                changed: r.get(9)?,
            };
            each(r, seen)?;
        }
        Ok(())
    }

    /// The groups, in the order of their first entries, each from the newest to the oldest.
    fn groups(
        &self,
        show: Show,
        takes: impl Fn(&Row<'_>, &Seen<'_>) -> Result<bool>,
        stop: &AtomicBool,
    ) -> Result<Vec<Listed>> {
        let key = |e: &Seen<'_>| {
            let source = squeezed(&e.source);
            match show {
                Show::Duplicates => source + "\0" + &squeezed(&e.target),
                _ => source,
            }
        };
        // first only numbers, so that the texts of a big TM are not all in memory at once
        let mut count: HashMap<i64, u32> = HashMap::new();
        self.scan(stop, |_, e| {
            *count.entry(hash(&key(&e))).or_default() += 1;
            Ok(())
        })?;
        count.retain(|_, n| *n > 1);
        struct Group {
            entries: Vec<(i64, EntryId)>,
            targets: HashSet<String>,
            wanted: bool,
        }
        let mut at: HashMap<String, usize> = HashMap::new();
        let mut groups: Vec<Group> = Vec::new();
        self.scan(stop, |r, e| {
            let key = key(&e);
            if !count.contains_key(&hash(&key)) {
                return Ok(());
            }
            let at = *at.entry(key).or_insert_with(|| {
                groups.push(Group {
                    entries: Vec::new(),
                    targets: HashSet::new(),
                    wanted: false,
                });
                groups.len() - 1
            });
            let group = &mut groups[at];
            group.entries.push((e.changed, e.id));
            if show == Show::Different {
                group.targets.insert(squeezed(&e.target));
            }
            group.wanted = group.wanted || takes(r, &e)?;
            Ok(())
        })?;
        let mut out = Vec::new();
        for mut g in groups {
            let enough = match show {
                Show::Different => g.targets.len() > 1,
                _ => g.entries.len() > 1,
            };
            if !g.wanted || !enough {
                continue;
            }
            g.entries.sort_by_key(|&e| std::cmp::Reverse(e));
            let of = g.entries.into_iter().enumerate();
            out.extend(of.map(|(i, (_, id))| Listed {
                id,
                with_above: i > 0,
            }));
        }
        Ok(out)
    }

    /// One entry; `None` when somebody took it out.
    ///
    /// # Errors
    /// When the file cannot be read.
    pub fn get(&self, id: EntryId) -> Result<Option<Match>> {
        Ok(self.select("e.id = ?", id)?.pop())
    }

    /// Everybody who made or changed an entry, and all documents, by name.
    ///
    /// # Errors
    /// When the file cannot be read.
    pub fn people_and_documents(&self) -> Result<[Vec<String>; 2]> {
        let all = |sql: &str| -> Result<Vec<String>> {
            let mut q = self.db.prepare(sql)?;
            let rows = q.query_map([], |r| r.get(0))?;
            let mut out: Vec<String> = rows.collect::<rusqlite::Result<_>>()?;
            out.sort_by_cached_key(|s| s.to_lowercase());
            Ok(out)
        };
        Ok([
            all("SELECT name FROM people WHERE EXISTS \
                 (SELECT 1 FROM entries WHERE people.id IN (created_by, changed_by))")?,
            all("SELECT DISTINCT document FROM entries WHERE document <> ''")?,
        ])
    }

    /// Corrects an entry; its context and who made it stay.
    ///
    /// # Errors
    /// When it is not there any more, a text is empty, or the file cannot be written.
    pub fn change(
        &mut self,
        id: EntryId,
        source: &Text,
        target: &Text,
        by: &str,
        at: i64,
    ) -> Result<()> {
        if source.is_blank() || target.is_blank() {
            return Err(Error::new("tm.both_texts", &[]));
        }
        self.together(|m| {
            let old: Option<i64> = m
                .db
                .prepare_cached("SELECT source FROM entries WHERE id = ?")?
                .query_row([id], |r| r.get(0))
                .optional()?;
            let old = old.ok_or_else(|| Error::new("tm.entry_gone", &[]))?;
            let new = m.source_id(source)?;
            let person = m.person(by)?;
            m.db.prepare_cached(
                "UPDATE entries SET source = ?, text = ?, tags = ?, changed_by = ?, changed_at = ? WHERE id = ?",
            )?
            .execute(params![new, target.chars(), tags_of(target), person, at, id])?;
            if new != old {
                m.drop_source(old)?;
            }
            Ok(())
        })
    }

    /// Takes many entries out, as one change.
    ///
    /// # Errors
    /// When the file cannot be written.
    pub fn remove_all(&mut self, ids: &[EntryId]) -> Result<()> {
        self.together(|m| ids.iter().try_for_each(|&id| m.remove(id)))
    }

    /// Gives the TM another name.
    ///
    /// # Errors
    /// When the file cannot be written.
    pub fn rename(&mut self, name: &str) -> Result<()> {
        self.db
            .execute("UPDATE tm SET value = ? WHERE key = 'name'", [name])?;
        name.clone_into(&mut self.name);
        Ok(())
    }

    /// Writes the whole TM to a new file, also while somebody else writes in it.
    ///
    /// # Errors
    /// When the file exists already or cannot be written.
    pub fn copy_to(&self, path: &Path) -> Result<()> {
        if path.exists() {
            return Err(Error::new("project.exists", &[&path.display()]));
        }
        self.db
            .execute("VACUUM INTO ?", [path.to_string_lossy()])
            .map_err(|e| Error::new("file.not_written", &[&path.display(), &e]))?;
        Ok(())
    }

    /// Makes one file of a TM that nobody has open, so that it can be moved: what is still in its journal goes into it.
    ///
    /// # Errors
    /// When somebody has it open, or it cannot be written.
    pub fn close_up(path: &Path) -> Result<()> {
        let busy = || Error::new("tm.in_use", &[&path.display()]);
        let flags = OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NO_MUTEX;
        let db = Connection::open_with_flags(path, flags).map_err(|_| busy())?;
        let mode: String = db
            .pragma_update_and_check(None, "journal_mode", "DELETE", |r| r.get(0))
            .map_err(|_| busy())?;
        if mode == "delete" {
            Ok(())
        } else {
            Err(busy())
        }
    }
}
