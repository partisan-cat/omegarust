// SPDX-License-Identifier: GPL-3.0-or-later
//! A project: one file, an `SQLite` database, with the documents, their segments and all the work on them.
//!
//! Every change is one transaction, written to the disk before the call returns. If the program or the computer stops
//! in the middle, the file has either the whole change or nothing of it.

mod aside;
mod away;
mod build;
pub mod compare;
pub mod corrections;
mod cuts;
mod documents;
mod edit;
mod export;
mod highlights;
mod home;
mod instep;
pub mod lqa;
pub mod lqa_report;
mod marks;
mod memories;
pub(crate) mod outside;
mod overview;
pub mod progress;
mod quality;
mod queries;
mod read;
mod recut;
mod review;
pub mod screenshots;
mod settings;
pub mod slices;
mod touched;
mod track;
mod undo;
mod update;
mod views;
pub mod waiting;

use std::{
    cell::Cell,
    collections::HashMap,
    path::Path,
    rc::Rc,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use rusqlite::{
    Connection, OpenFlags, OptionalExtension as _, Savepoint, config::DbConfig, params,
};

pub use aside::{Aside, Asides, Passed};
pub use away::{Away, Happened, Mark, Recorded, Said, Sent, State, Worked, Written};
pub use build::Files;
pub use cuts::next_is_hidden;
use cuts::own_cut;
pub(crate) use documents::cut_source;
pub use documents::{Added, Cutting, Document};
pub use edit::{Origin, Severity};
pub use export::{TooLong, Unconfirmed};
pub use highlights::{Highlight, Highlights};
pub use home::{Details, NewLanguage, Removed, Stand};
pub use marks::TakenOut;
use memories::for_reading;
pub use memories::{Attached, Overwrite, Own, context, contexts, entry};
pub(crate) use memories::{resource_moved, uses_of};
pub use overview::{Change, Growth, Overview, Progress};
pub use quality::Ignored;
pub use read::{Comment, Confirmed, Event, Segment};
pub use recut::Cut;
pub use review::Taken;
pub use settings::Setting;
pub use touched::Touched;
pub use update::{Band, Choices, Earlier, Fate, Line, Sums, Takes, Update, Updated, Version};
pub use views::View;

use crate::{
    Error, Language, Result, Tag, Text,
    limits::Finder,
    segmentation::{Rules, RulesFile, srx},
};

/// "OmQ1": says that an `SQLite` file is one of ours.
const APPLICATION: i32 = 0x4F6D_5131;
/// The version of `schema.sql`. A file with a higher one was made by a newer program.
const SCHEMA: i32 = 10;
/// What version 3 has more than 2.
const LOOK: &str = "ALTER TABLE units ADD COLUMN look TEXT;";
/// What version 5 has more: a column. Its limits are among the values of `project`.
const ROOM: &str = "ALTER TABLE units ADD COLUMN room TEXT;";
/// What version 6 has more, besides the table of the highlights.
const TRACKED: &str = "ALTER TABLE translations ADD COLUMN tracked TEXT;";

const OPEN_TO_EARLIER: &str = "open_to_earlier";

/// What version 8 has more: a document can be taken out and put back.
const REMOVED: &str = "ALTER TABLE documents ADD COLUMN removed TEXT; \
     ALTER TABLE documents ADD COLUMN removed_at INTEGER; \
     ALTER TABLE documents ADD COLUMN removed_by INTEGER REFERENCES people;";

/// What version 9 has more, besides the table of the earlier translations.
const VERSIONS: &str = "ALTER TABLE documents ADD COLUMN version_of INTEGER REFERENCES documents ON DELETE CASCADE; \
     ALTER TABLE documents ADD COLUMN version TEXT;";

/// What version 10 has more: the correction of an LQA error, and what became of it.
const LQA: &str = "ALTER TABLE lqa_errors ADD COLUMN before TEXT; \
     ALTER TABLE lqa_errors ADD COLUMN before_tags TEXT; \
     ALTER TABLE lqa_errors ADD COLUMN proposal TEXT; \
     ALTER TABLE lqa_errors ADD COLUMN proposal_tags TEXT; \
     ALTER TABLE lqa_errors ADD COLUMN state TEXT NOT NULL DEFAULT 'open'; \
     ALTER TABLE lqa_errors ADD COLUMN answer TEXT NOT NULL DEFAULT ''; \
     ALTER TABLE lqa_errors ADD COLUMN answered_by INTEGER REFERENCES people; \
     ALTER TABLE lqa_errors ADD COLUMN answered_at INTEGER;";

/// The ids of the database. They are never used again for something else.
pub type DocumentId = i64;
pub type SegmentId = i64;

/// An open project.
pub struct Project {
    pub(crate) db: Connection,
    name: String,
    source: Language,
    /// The target languages and their ids.
    targets: Vec<(i64, Language)>,
    /// Who works in it.
    person: String,
    /// Compiled sentence rules, by their id and the language.
    rules: HashMap<(i64, Language), Rc<Rules>>,
    /// What the last changes changed, to go back.
    undo: Vec<Vec<undo::Before>>,
    /// What others have cut in the open project of a server, which they may take back.
    cuts: Vec<(String, undo::Before)>,
    /// Inside [`Self::together`].
    together: bool,
    /// What says how long the translations may be, ready for use.
    finder: Finder,
    /// The steps whose changes are tracked.
    tracks: [bool; 3],
    /// An earlier role may change what a later one has confirmed.
    open_to_earlier: bool,
    lqa: lqa::Lqa,
    /// The segment and the language of the last draft, and the draft it had before, if nothing else was changed since:
    /// more of it is one change.
    drafted: Option<(SegmentId, i64, Option<Text>)>,
    /// It is a copy of what somebody has to do on a server.
    away: Option<Away>,
    /// How many changes there were when nothing of a copy was left to send.
    all_sent: Cell<Option<u64>>,
    /// Why the segments of these documents cannot be changed now.
    closed: HashMap<DocumentId, Error>,
    /// The person manages the project that this is a copy of.
    manages: bool,
}

impl std::fmt::Debug for Project {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Project({})", self.name)
    }
}

fn prepare(db: &Connection) -> Result<()> {
    // a project file may come from anywhere: it cannot run functions, nor break its own structure
    db.set_db_config(DbConfig::SQLITE_DBCONFIG_DEFENSIVE, true)?;
    db.set_db_config(DbConfig::SQLITE_DBCONFIG_TRUSTED_SCHEMA, false)?;
    db.busy_timeout(Duration::from_millis(500))?;
    // one program at a time has it open, which also works in a shared folder
    db.pragma_update(None, "locking_mode", "EXCLUSIVE")?;
    db.pragma_update_and_check(None, "journal_mode", "WAL", |_| Ok(()))?;
    // on the disk before a change is said to be done
    db.pragma_update(None, "synchronous", "FULL")?;
    db.pragma_update(None, "foreign_keys", true)?;
    // no texts of a project in files elsewhere
    db.pragma_update(None, "temp_store", "MEMORY")?;
    db.set_prepared_statement_cache_capacity(64);
    Ok(())
}

/// A database error, told as what it means when opening.
fn on_open(path: &Path) -> impl Fn(rusqlite::Error) -> Error + '_ {
    |e| match e.sqlite_error_code() {
        Some(rusqlite::ErrorCode::DatabaseBusy | rusqlite::ErrorCode::DatabaseLocked) => {
            Error::new("project.open_elsewhere", &[&path.display()])
        }
        Some(rusqlite::ErrorCode::NotADatabase) => {
            Error::new("project.not_one", &[&path.display()])
        }
        _ => e.into(),
    }
}

impl Project {
    /// Makes a new, empty project.
    ///
    /// # Errors
    /// When the file exists already or cannot be written, or a target language is the source, or there is none.
    pub fn create(
        path: &Path,
        name: &str,
        source: &Language,
        targets: &[Language],
        person: &str,
    ) -> Result<Self> {
        if targets.is_empty() {
            return Err(Error::new("project.no_target", &[]));
        }
        if targets.contains(source) {
            return Err(Error::new("project.same_language", &[source]));
        }
        // makes sure that nothing is written over, even if two do it at once
        std::fs::File::create_new(path).map_err(|e| {
            if e.kind() == std::io::ErrorKind::AlreadyExists {
                Error::new("project.exists", &[&path.display()])
            } else {
                Error::new("file.not_written", &[&path.display(), &e])
            }
        })?;
        let mut db = Connection::open(path).map_err(on_open(path))?;
        prepare(&db)?;
        let tx = db.transaction()?;
        tx.execute_batch(include_str!("schema.sql"))?;
        for (key, value) in [("name", name), ("created", &now().to_string())] {
            tx.execute("INSERT INTO project VALUES (?, ?)", params![key, value])?;
        }
        tx.execute(
            "INSERT INTO languages (code, source) VALUES (?, 1)",
            [source.code()],
        )?;
        for target in targets {
            tx.execute(
                "INSERT OR IGNORE INTO languages (code, source) VALUES (?, 0)",
                [target.code()],
            )?;
        }
        tx.execute(
            "INSERT INTO rules (name, srx) VALUES ('default', ?)",
            [srx::DEFAULT],
        )?;
        tx.pragma_update(None, "application_id", APPLICATION)?;
        tx.pragma_update(None, "user_version", SCHEMA)?;
        tx.commit()?;
        Self::with(db, person)
    }

    /// Opens a project.
    ///
    /// # Errors
    /// When there is no such file, it is not a project, it is from a newer version, or it is open elsewhere.
    pub fn open(path: &Path, person: &str) -> Result<Self> {
        if !path.is_file() {
            return Err(Error::new("project.missing", &[&path.display()]));
        }
        let db = Connection::open_with_flags(
            path,
            OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )
        .map_err(on_open(path))?;
        // looked at before anything is changed in it
        let get = |pragma: &str| db.pragma_query_value(None, pragma, |r| r.get::<_, i32>(0));
        if get("application_id").map_err(on_open(path))? != APPLICATION {
            return Err(Error::new("project.not_one", &[&path.display()]));
        }
        let version = get("user_version")?;
        if version > SCHEMA {
            return Err(Error::new("project.newer", &[&path.display()]));
        }
        prepare(&db).map_err(|e| {
            if e.key == "project.database" {
                Error::new("project.open_elsewhere", &[&path.display()])
            } else {
                e
            }
        })?;
        if version < SCHEMA {
            // the tables as they are in schema.sql
            let schema = include_str!("schema.sql");
            let table = |name: &str| {
                let start = format!("CREATE TABLE {name} (");
                let place = schema.find(&start).and_then(|from| {
                    let end = schema[from..].find("\n)")?;
                    let end = schema[from + end..].find(';')? + end + 1;
                    Some(from..from + end)
                });
                &schema[place.unwrap_or_default()]
            };
            let mut steps = String::new();
            if version < 2 {
                steps += table("memories");
            }
            if version < 3 {
                steps += LOOK;
            }
            if version < 4 {
                steps += table("term_bases");
                steps += table("qa_ignored");
            }
            if version < 5 {
                steps += ROOM;
            }
            if version < 6 {
                steps += TRACKED;
                steps += table("highlights");
                steps += "CREATE INDEX highlights_of_segment ON highlights (segment, language);";
            }
            if version < 7 {
                steps += table("views");
            }
            if version < 8 {
                steps += REMOVED;
            }
            if version < 9 {
                steps += VERSIONS;
                steps += table("earlier");
            }
            steps += LQA;
            db.execute_batch(&format!(
                "BEGIN; {steps} PRAGMA user_version = {SCHEMA}; COMMIT;"
            ))?;
        }
        let mut project = Self::with(db, person)?;
        if version < 3 {
            // only the look of the texts: without it they are the same
            let _ = project.find_looks();
        }
        Ok(project)
    }

    /// How the texts of the documents look, which older versions did not keep.
    fn find_looks(&mut self) -> Result<()> {
        for document in self.documents()? {
            let options = self.options(document.id)?;
            if !document.format.has_faces(&options) {
                continue;
            }
            let bytes: Vec<u8> = self.db.query_row(
                "SELECT bytes FROM documents WHERE id = ?",
                [document.id],
                |r| r.get(0),
            )?;
            let Ok(contents) = document.format.read(&bytes, &options) else {
                continue;
            };
            let tx = self.db.savepoint()?;
            for unit in contents.units.iter().filter(|u| !u.face.is_plain()) {
                tx.prepare_cached("UPDATE units SET look = ? WHERE document = ? AND key = ?")?
                    .execute(params![unit.face.names(), document.id, unit.key])?;
            }
            tx.commit()?;
        }
        Ok(())
    }

    fn with(db: Connection, person: &str) -> Result<Self> {
        let name = db.query_row("SELECT value FROM project WHERE key = 'name'", [], |r| {
            r.get(0)
        })?;
        let mut source = None;
        let mut targets = Vec::new();
        {
            let mut q = db.prepare("SELECT id, code, source FROM languages ORDER BY id")?;
            let mut rows = q.query([])?;
            while let Some(r) = rows.next()? {
                let language: Language = r.get::<_, String>(1)?.parse()?;
                if r.get(2)? {
                    source = Some(language);
                } else {
                    targets.push((r.get(0)?, language));
                }
            }
        }
        let mut project = Self {
            name,
            source: source.ok_or_else(|| Error::new("project.not_one", &[&"languages"]))?,
            targets,
            person: person.to_owned(),
            rules: HashMap::new(),
            undo: Vec::new(),
            cuts: Vec::new(),
            together: false,
            finder: Finder::default(),
            tracks: [false; 3],
            open_to_earlier: false,
            lqa: lqa::Lqa::default(),
            drafted: None,
            away: None,
            closed: HashMap::new(),
            manages: false,
            all_sent: Cell::new(None),
            db,
        };
        project.away = project.read_away()?;
        project.read_settings()?;
        Ok(project)
    }

    /// Whether an earlier role may change what a later one has confirmed, which takes back the later confirmations.
    #[must_use]
    pub fn open_to_earlier(&self) -> bool {
        self.open_to_earlier
    }

    /// # Errors
    /// When the file cannot be written.
    pub fn set_open_to_earlier(&mut self, open: bool) -> Result<()> {
        self.set_value(OPEN_TO_EARLIER, if open { "1" } else { "0" })?;
        self.open_to_earlier = open;
        Ok(())
    }

    #[must_use]
    pub fn name(&self) -> &str {
        &self.name
    }

    #[must_use]
    pub fn source(&self) -> &Language {
        &self.source
    }

    pub fn targets(&self) -> impl Iterator<Item = &Language> {
        self.targets.iter().map(|(_, l)| l)
    }

    /// Brings the last changes from the journal (`-wal`) into the project file itself. They are safe without it; but
    /// until then somebody who copies only the project file gets it without them.
    ///
    /// # Errors
    /// When the file cannot be written.
    pub fn settle(&self) -> Result<()> {
        self.db
            .query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(()))?;
        Ok(())
    }

    /// Looks through the whole file for damage.
    ///
    /// # Errors
    /// When there is any; the message says what.
    pub fn check(&self) -> Result<()> {
        let said: String = self
            .db
            .pragma_query_value(None, "integrity_check", |r| r.get(0))?;
        let broken: Option<String> = self
            .db
            .query_row("SELECT \"table\" FROM pragma_foreign_key_check", [], |r| {
                r.get(0)
            })
            .optional()?;
        match (said.as_str(), broken) {
            ("ok", None) => Ok(()),
            ("ok", Some(table)) => Err(Error::new("project.damaged", &[&table])),
            _ => Err(Error::new("project.damaged", &[&said])),
        }
    }

    fn target(&self, language: &Language) -> Result<i64> {
        self.targets
            .iter()
            .find(|(_, l)| l == language)
            .map(|(id, _)| *id)
            .ok_or_else(|| Error::new("project.not_a_target", &[language]))
    }

    /// The sentence rules with an id, for a language.
    fn rules(&mut self, id: i64, language: &Language) -> Result<Rc<Rules>> {
        let key = (id, language.clone());
        if let Some(rules) = self.rules.get(&key) {
            return Ok(Rc::clone(rules));
        }
        let srx: String = self
            .db
            .query_row("SELECT srx FROM rules WHERE id = ?", [id], |r| r.get(0))?;
        let rules = Rc::new(RulesFile::read(&srx)?.for_language(language)?);
        self.rules.insert(key, Rc::clone(&rules));
        Ok(rules)
    }

    /// Starts a change made by the person who works in the project.
    fn change(&mut self) -> Result<(Savepoint<'_>, i64)> {
        let tx = self.db.savepoint()?;
        let person = person_id(&tx, &self.person)?;
        Ok((tx, person))
    }
}

/// The id of a person, who is put in the project if they are new.
fn person_id(db: &Connection, name: &str) -> Result<i64> {
    db.prepare_cached("INSERT OR IGNORE INTO people (name) VALUES (?)")?
        .execute([name])?;
    let mut q = db.prepare_cached("SELECT id FROM people WHERE name = ?")?;
    Ok(q.query_row([name], |r| r.get(0))?)
}

/// Milliseconds since 1970.
pub(crate) fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .ok()
        .and_then(|d| i64::try_from(d.as_millis()).ok())
        .unwrap_or_default()
}

/// The tags of a text as the database has them: JSON, or nothing.
pub(crate) fn tags_of(text: &Text) -> Option<String> {
    if text.tags().is_empty() {
        return None;
    }
    serde_json::to_string(text.tags()).ok()
}

/// A text of the database.
pub(crate) fn text_from(chars: String, tags: Option<&str>) -> Result<Text> {
    let damaged = || Error::new("project.damaged", &[&"tags"]);
    let tags: Vec<Tag> = match tags {
        Some(json) => serde_json::from_str(json).map_err(|_| damaged())?,
        None => Vec::new(),
    };
    Text::from_parts(chars, tags).ok_or_else(damaged)
}

/// A place in a text, as the database counts.
fn place(at: usize) -> i64 {
    i64::try_from(at).unwrap_or(i64::MAX)
}

fn from_place(at: i64) -> usize {
    usize::try_from(at).unwrap_or_default()
}
