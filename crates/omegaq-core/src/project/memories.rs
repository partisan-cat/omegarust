// SPDX-License-Identifier: GPL-3.0-or-later
//! What a project has to do with TMs: which ones it uses, and what of its own work can be a match.

use std::{
    path::{Path, PathBuf},
    time::Duration,
};

use rusqlite::{Connection, OpenFlags, params};

use super::{Origin, Project, Segment, SegmentId, now};
use crate::{
    Error, Language, Result, Text,
    library::Kind,
    tm::{Context, Entry, Fill},
    workflow::{Order, Role},
};

/// A TM that a project uses.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Attached {
    pub id: i64,
    pub path: PathBuf,
    /// Confirmed translations go into it.
    pub writes: bool,
}

/// A registered translation of the project, as a TM would have it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Own {
    /// Below 0: it is no segment's; the file has it for a source that has changed since.
    pub segment: SegmentId,
    pub entry: Entry,
}

/// Which segments pre-translation may fill. Never a locked one, one that somebody confirmed, or a file's header.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Overwrite {
    /// Those with nothing in them.
    #[default]
    Nothing,
    /// Also those that an earlier pre-translation filled and nobody touched since.
    Filled,
    /// Every one that is not confirmed, drafts too.
    Unconfirmed,
}

impl Overwrite {
    #[must_use]
    pub fn takes(self, segment: &Segment) -> bool {
        let free = !segment.locked
            && !segment.header
            && segment.confirmed.iter().all(Option::is_none)
            && !segment.source.is_blank();
        free && match self {
            Self::Nothing => segment.target().is_none(),
            Self::Filled => {
                segment.draft.is_none()
                    && (segment.translation.is_none() || segment.origin == Some(Origin::Memory))
            }
            Self::Unconfirmed => true,
        }
    }
}

/// Where a segment of a document is, by its name and the ones around it. `segments` are all of the document's, in
/// order.
#[must_use]
pub fn context(segments: &[Segment], at: usize) -> Context {
    let source = |i: Option<usize>| {
        i.and_then(|i| segments.get(i))
            .map(|s| s.source.spelled())
            .unwrap_or_default()
    };
    let name = segments.get(at).map(|s| {
        let name = if s.name.is_empty() {
            &s.context
        } else {
            &s.name
        };
        match s.form {
            // the forms of a plural have the same name, and often the same source
            Some(form) if !name.is_empty() => format!("{name}[{form}]"),
            _ => name.clone(),
        }
    });
    Context {
        name: name.unwrap_or_default(),
        before: Some(source(at.checked_sub(1))),
        after: Some(source(at.checked_add(1))),
    }
}

/// [`context`] of each segment.
#[must_use]
pub fn contexts(segments: &[Segment]) -> Vec<Context> {
    (0..segments.len()).map(|i| context(segments, i)).collect()
}

/// A segment as an entry, if it has a registered translation that others can use.
#[must_use]
pub fn entry(segment: &Segment, context: &Context, document: &str) -> Option<Entry> {
    let target = segment.translation.clone().filter(|t| !t.is_blank())?;
    if segment.header || segment.source.is_blank() {
        return None;
    }
    // who confirmed it last, or nobody
    let last = segment.confirmed.iter().flatten().max_by_key(|c| c.at);
    let first = segment.confirmed.iter().flatten().min_by_key(|c| c.at);
    let by = |c: Option<&super::Confirmed>| c.map(|c| c.by.clone()).unwrap_or_default();
    Some(Entry {
        source: segment.source.clone(),
        target,
        context: context.clone(),
        document: document.to_owned(),
        created_by: by(first),
        created_at: first.map_or(0, |c| c.at),
        changed_by: by(last),
        changed_at: last.map_or(0, |c| c.at),
        more: Vec::new(),
    })
}

/// Opens the file of a project only for its TMs and term bases, whoever has it open besides.
fn for_resources(project: &Path) -> Result<Connection> {
    let wrong = || Error::new("project.not_one", &[&project.display()]);
    let flags = OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NO_MUTEX;
    let db = Connection::open_with_flags(project, flags).map_err(|_| wrong())?;
    let is: i32 = db
        .pragma_query_value(None, "application_id", |r| r.get(0))
        .map_err(|_| wrong())?;
    if is != super::APPLICATION {
        return Err(wrong());
    }
    db.busy_timeout(Duration::from_secs(5))?;
    Ok(db)
}

fn table(kind: Kind) -> &'static str {
    match kind {
        Kind::Tm => "memories",
        Kind::Terms => "term_bases",
    }
}

/// The rows of a project that are this file, and their languages.
fn rows_of(db: &Connection, project: &Path, kind: Kind, file: &Path) -> Result<Vec<(i64, String)>> {
    let folder = project.parent().unwrap_or(Path::new(""));
    // the file itself may be gone from there already
    let real = |p: &Path| {
        let of = p.parent().and_then(|f| std::fs::canonicalize(f).ok());
        let path = match (of, p.file_name()) {
            (Some(of), Some(name)) => of.join(name),
            _ => p.to_owned(),
        };
        if cfg!(windows) {
            PathBuf::from(path.to_string_lossy().to_lowercase())
        } else {
            path
        }
    };
    let file = real(file);
    let sql = format!(
        "SELECT t.id, l.code, t.path FROM {} t JOIN languages l ON l.id = t.language ORDER BY t.id",
        table(kind)
    );
    let mut q = db.prepare(&sql)?;
    let rows = q.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get::<_, String>(2)?)))?;
    let mut out = Vec::new();
    for row in rows {
        let (id, language, path) = row?;
        if real(&folder.join(path)) == file {
            out.push((id, language));
        }
    }
    Ok(out)
}

/// The languages for which a project uses a TM or term base. The project is not open.
pub(crate) fn uses_of(project: &Path, kind: Kind, file: &Path) -> Result<Vec<Language>> {
    uses_in(&for_resources(project)?, project, kind, file)
}

/// Says to a project, which is not open, that a TM or term base is somewhere else now.
pub(crate) fn resource_moved(project: &Path, kind: Kind, from: &Path, to: &Path) -> Result<()> {
    moved_in(&for_resources(project)?, project, kind, from, to)
}

fn uses_in(db: &Connection, project: &Path, kind: Kind, file: &Path) -> Result<Vec<Language>> {
    let rows = rows_of(db, project, kind, file)?;
    rows.into_iter().map(|(_, l)| l.parse()).collect()
}

fn moved_in(db: &Connection, project: &Path, kind: Kind, from: &Path, to: &Path) -> Result<()> {
    let sql = format!("UPDATE {} SET path = ? WHERE id = ?", table(kind));
    for (id, _) in rows_of(db, project, kind, from)? {
        db.execute(&sql, params![to.to_string_lossy(), id])?;
    }
    Ok(())
}

impl Project {
    /// The languages for which this project, whose file is `own`, uses a TM or term base.
    ///
    /// # Errors
    /// When the project cannot be read.
    pub fn uses(&self, own: &Path, kind: Kind, file: &Path) -> Result<Vec<Language>> {
        uses_in(&self.db, own, kind, file)
    }

    /// Takes a TM or term base from its new place. It may not be at the old one any more.
    ///
    /// # Errors
    /// When the project cannot be written.
    pub fn resource_moved(&self, own: &Path, kind: Kind, from: &Path, to: &Path) -> Result<()> {
        moved_in(&self.db, own, kind, from, to)
    }

    /// The TMs in use for a language, in the order they came.
    ///
    /// # Errors
    /// When the language is not of the project, or the file cannot be read.
    pub fn memories(&self, language: &Language) -> Result<Vec<Attached>> {
        let mut q = self.db.prepare_cached(
            "SELECT id, path, writes FROM memories WHERE language = ? ORDER BY id",
        )?;
        let rows = q.query_map([self.target(language)?], |r| {
            Ok(Attached {
                id: r.get(0)?,
                path: r.get::<_, String>(1)?.into(),
                writes: r.get(2)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Uses a TM for a language, or says anew whether it is written.
    ///
    /// # Errors
    /// When the language is not of the project, or the file cannot be written.
    pub fn attach(
        &mut self,
        language: &Language,
        path: &std::path::Path,
        writes: bool,
    ) -> Result<()> {
        self.db.execute(
            "INSERT INTO memories (language, path, writes) VALUES (?, ?, ?) \
             ON CONFLICT DO UPDATE SET writes = excluded.writes",
            params![self.target(language)?, path.to_string_lossy(), writes],
        )?;
        Ok(())
    }

    /// Does not use a TM any more. The TM itself stays as it is.
    ///
    /// # Errors
    /// When the file cannot be written.
    pub fn detach(&mut self, id: i64) -> Result<()> {
        self.db.execute("DELETE FROM memories WHERE id = ?", [id])?;
        Ok(())
    }

    /// Every registered translation into a language, for other segments to use.
    ///
    /// # Errors
    /// When the language is not of the project, or the file cannot be read.
    pub fn own_work(&self, language: &Language) -> Result<Vec<Own>> {
        let mut out = Vec::new();
        for document in self.documents()? {
            let segments = self.segments(document.id, language)?;
            for (s, context) in segments.iter().zip(contexts(&segments)) {
                // the file has a translation made for an older source: a match with its differences
                if let (true, Some(previous)) = (s.starts, &s.previous)
                    && let Some(target) = self.file_translation(s.unit, language)?
                {
                    let source = Text::from_spelled(previous, &s.source);
                    out.push(Own {
                        segment: -s.unit,
                        entry: Entry {
                            source,
                            target,
                            document: document.name.clone(),
                            ..Entry::default()
                        },
                    });
                }
                if let Some(entry) = entry(s, &context, &document.name) {
                    out.push(Own {
                        segment: s.id,
                        entry,
                    });
                }
            }
        }
        Ok(out)
    }

    /// Puts the translations that were found in their segments, as one change; confirms or locks the sure ones.
    ///
    /// # Errors
    /// When the role may not change one of the segments, or the file cannot be written.
    pub fn fill(
        &mut self,
        language: &Language,
        role: Role,
        fills: &[Fill],
        confirm: bool,
        lock: bool,
    ) -> Result<()> {
        self.together(|p| {
            let texts = fills.iter().map(|f| (f.segment, Some(f.text.clone())));
            p.register_all(language, role, Origin::Memory, texts)?;
            for f in fills.iter().filter(|f| f.sure) {
                if confirm {
                    p.confirm(f.segment, language, role, Order::SameTime, None)?;
                }
                if lock {
                    p.set_locked(f.segment, language, true)?;
                }
            }
            Ok(())
        })
    }

    /// Now, for an entry that is made at this moment.
    #[must_use]
    pub fn time() -> i64 {
        now()
    }
}
