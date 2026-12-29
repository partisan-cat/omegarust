// SPDX-License-Identifier: GPL-3.0-or-later
//! One TM: a file, an `SQLite` database, or only in memory. It stays on the disk while it is searched, so that a TM of
//! a million entries takes hardly more memory than a small one.
//!
//! A search looks first for the very same text, and then for the 300 sources that share the most words with it, the
//! nearest in length first; those are compared word by word.

use std::{
    collections::{HashMap, HashSet},
    path::Path,
    sync::LazyLock,
    time::Duration,
};

use regex::Regex;
use rusqlite::{Connection, OpenFlags, OptionalExtension as _, Row, config::DbConfig, params};
use unicode_normalization::{UnicodeNormalization, is_nfc};

use super::words::{self, Words, similarity};
use crate::{
    Error, Language, Result, Text,
    project::{
        now,
        outside::{Odd, Sort, vouch},
        tags_of, text_from,
    },
};

/// "OmT1": says that an `SQLite` file is a TM of ours.
const APPLICATION: i32 = 0x4F6D_5431;
const SCHEMA: i32 = 1;

/// How many sources that share words are compared.
const CANDIDATES: usize = 300;
/// A word in more sources than this, and in more than a fiftieth of them, tells little: it is only looked at when there
/// are not two rarer ones.
const COMMON: usize = 1000;
/// The most bytes of a block of `places`: more would not fit in a page of the file with its key.
const BLOCK: usize = 900;
/// So many places are gathered before they are written.
const GATHERED: usize = 400_000;

pub const CONTEXT: u8 = 101;
pub const DOUBLE_CONTEXT: u8 = 102;

/// What [`Memory::put`] did with an entry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Put {
    Added,
    Replaced,
    /// The TM had the same translation there.
    Same,
    /// The TM had a newer one, which stays.
    Older,
}

pub type EntryId = i64;
type SourceId = i64;

/// Where a text is, to know it from the same text elsewhere.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct Context {
    /// The string's name or context; empty if it has none.
    pub name: String,
    /// The source text before it. `None`: not known; empty: it is the first.
    pub before: Option<String>,
    pub after: Option<String>,
}

impl Context {
    /// How good a match with the very same text is.
    #[must_use]
    pub fn rate(&self, entry: &Self) -> u8 {
        let named = !self.name.is_empty() && self.name == entry.name;
        let around = self.before.is_some()
            && self.after.is_some()
            && self.before == entry.before
            && self.after == entry.after
            // alone in its document: that says nothing
            && !(self.before.as_deref() == Some("") && self.after.as_deref() == Some(""));
        match (named, around) {
            (true, true) => DOUBLE_CONTEXT,
            (false, false) => 100,
            _ => CONTEXT,
        }
    }

    fn says_something(&self) -> bool {
        let there = |s: &Option<String>| s.as_ref().is_some_and(|s| !s.is_empty());
        !self.name.is_empty() || there(&self.before) || there(&self.after)
    }
}

/// A source and its translation.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct Entry {
    pub source: Text,
    pub target: Text,
    pub context: Context,
    /// The document it was translated in.
    pub document: String,
    pub created_by: String,
    /// Milliseconds since 1970; 0 when it is not known.
    pub created_at: i64,
    pub changed_by: String,
    pub changed_at: i64,
    /// What else a TMX file said about it.
    pub more: Vec<(String, String)>,
}

/// An entry found for a text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Match {
    /// 102 and 101: the same text in the same place; 100: the same text; less: a text like it.
    pub rate: u8,
    pub id: EntryId,
    pub entry: Entry,
}

/// An open TM.
pub struct Memory {
    pub(crate) db: Connection,
    pub(super) name: String,
    source: Language,
    target: Language,
    words: Words,
    sources: usize,
    /// Places not written yet.
    gathered: HashMap<String, Vec<(SourceId, u32)>>,
    waiting: usize,
    /// Inside [`Self::together`].
    together: bool,
    /// How many words of the text searched each source has; all 0 between searches.
    shared: Vec<u16>,
}

impl std::fmt::Debug for Memory {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Memory({})", self.name)
    }
}

/// Words, numbers and signs, as they are counted to choose what to compare.
static TOKEN: LazyLock<Option<Regex>> = LazyLock::new(|| {
    Regex::new(r"<[^<>\t\n\x0B\x0C\r ]{1,12}>|[\p{L}\p{M}\p{N}_]+|[^\t\n\x0B\x0C\r ]").ok()
});

fn tokens(text: &str) -> Vec<&str> {
    TOKEN
        .as_ref()
        .map(|t| t.find_iter(text.trim()).map(|m| m.as_str()).collect())
        .unwrap_or_default()
}

/// The words among them, each once.
fn distinct<'a>(tokens: &[&'a str]) -> Vec<&'a str> {
    let mut seen = HashSet::new();
    tokens
        .iter()
        .copied()
        .filter(|t| t.starts_with(char::is_alphanumeric) && seen.insert(*t))
        .collect()
}

fn composed(s: &str) -> String {
    if is_nfc(s) {
        s.to_owned()
    } else {
        s.nfc().collect()
    }
}

/// FNV-1a with 64 bits. It is kept in the file.
#[allow(clippy::cast_possible_wrap)]
pub(super) fn hash(text: &str) -> i64 {
    text.bytes().fold(0xCBF2_9CE4_8422_2325_u64, |n, b| {
        (n ^ u64::from(b)).wrapping_mul(0x0100_0000_01B3)
    }) as i64
}

fn put_number(mut n: u64, out: &mut Vec<u8>) {
    loop {
        let low = (n & 0x7F) as u8;
        n >>= 7;
        out.push(if n > 0 { low | 0x80 } else { low });
        if n == 0 {
            break;
        }
    }
}

fn take_number(bytes: &mut std::slice::Iter<'_, u8>) -> Option<u64> {
    let mut n = 0;
    for shift in (0..64).step_by(7) {
        let b = *bytes.next()?;
        n |= u64::from(b & 0x7F) << shift;
        if b & 0x80 == 0 {
            return Some(n);
        }
    }
    None
}

/// The sources of a block, and their lengths.
fn read_block(first: SourceId, bytes: &[u8], mut each: impl FnMut(SourceId, u32)) {
    let mut bytes = bytes.iter();
    let mut id = first;
    while let (Some(step), Some(length)) = (take_number(&mut bytes), take_number(&mut bytes)) {
        id += i64::try_from(step).unwrap_or_default();
        each(id, u32::try_from(length).unwrap_or(u32::MAX));
    }
}

/// The places as blocks: the first source and the bytes.
fn write_blocks(places: &[(SourceId, u32)]) -> Vec<(SourceId, Vec<u8>)> {
    let mut out: Vec<(SourceId, Vec<u8>)> = Vec::new();
    let mut last = 0;
    for &(id, length) in places {
        if out.last().is_none_or(|(_, b)| b.len() >= BLOCK) {
            out.push((id, Vec::new()));
            last = id;
        }
        if let Some((_, bytes)) = out.last_mut() {
            put_number(u64::try_from(id - last).unwrap_or_default(), bytes);
            put_number(u64::from(length), bytes);
        }
        last = id;
    }
    out
}

fn numbers(bytes: &[u8]) -> Vec<u32> {
    let (four, _) = bytes.as_chunks();
    four.iter().map(|&b| u32::from_le_bytes(b)).collect()
}

fn on_open(path: &Path) -> impl Fn(rusqlite::Error) -> Error + '_ {
    |e| match e.sqlite_error_code() {
        Some(rusqlite::ErrorCode::NotADatabase) => Error::new("tm.not_one", &[&path.display()]),
        Some(rusqlite::ErrorCode::DatabaseBusy | rusqlite::ErrorCode::DatabaseLocked) => {
            Error::new("tm.busy", &[&path.display()])
        }
        _ => Error::new("tm.database", &[&path.display(), &e]),
    }
}

fn prepare(db: &Connection) -> Result<()> {
    db.set_db_config(DbConfig::SQLITE_DBCONFIG_DEFENSIVE, true)?;
    db.set_db_config(DbConfig::SQLITE_DBCONFIG_TRUSTED_SCHEMA, false)?;
    db.busy_timeout(Duration::from_secs(5))?;
    // read by one window while another one writes
    db.pragma_update_and_check(None, "journal_mode", "WAL", |_| Ok(()))?;
    // a power cut can cost the last entries, never the file; the project has them too
    db.pragma_update(None, "synchronous", "NORMAL")?;
    // at most 12 MB of the file in memory, whatever its size
    db.pragma_update(None, "cache_size", -12_000)?;
    db.set_prepared_statement_cache_capacity(32);
    Ok(())
}

impl Memory {
    /// Makes a new, empty TM.
    ///
    /// # Errors
    /// When the file exists already or cannot be written.
    pub fn create(path: &Path, name: &str, source: &Language, target: &Language) -> Result<Self> {
        std::fs::File::create_new(path).map_err(|e| {
            if e.kind() == std::io::ErrorKind::AlreadyExists {
                Error::new("project.exists", &[&path.display()])
            } else {
                Error::new("file.not_written", &[&path.display(), &e])
            }
        })?;
        Self::begin(
            Connection::open(path).map_err(on_open(path))?,
            name,
            source,
            target,
        )
    }

    /// A TM that is gone when it is closed.
    ///
    /// # Errors
    /// Only when there is no memory left.
    pub fn temporary(source: &Language, target: &Language) -> Result<Self> {
        Self::begin(Connection::open_in_memory()?, "", source, target)
    }

    fn begin(mut db: Connection, name: &str, source: &Language, target: &Language) -> Result<Self> {
        prepare(&db)?;
        let tx = db.transaction()?;
        tx.execute_batch(include_str!("schema.sql"))?;
        for (key, value) in [
            ("name", name),
            ("source", source.code()),
            ("target", target.code()),
            ("created", &now().to_string()),
            ("words", &words::RULES.to_string()),
        ] {
            tx.execute("INSERT INTO tm VALUES (?, ?)", [key, value])?;
        }
        tx.pragma_update(None, "application_id", APPLICATION)?;
        tx.pragma_update(None, "user_version", SCHEMA)?;
        tx.commit()?;
        Self::with(db)
    }

    /// Opens a TM.
    ///
    /// # Errors
    /// When there is no such file, it is not a TM, or it is from a newer version.
    pub fn open(path: &Path) -> Result<Self> {
        if !path.is_file() {
            return Err(Error::new("tm.missing", &[&path.display()]));
        }
        let flags = OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NO_MUTEX;
        let db = Connection::open_with_flags(path, flags).map_err(on_open(path))?;
        let get = |pragma: &str| db.pragma_query_value(None, pragma, |r| r.get::<_, i32>(0));
        if get("application_id").map_err(on_open(path))? != APPLICATION {
            return Err(Error::new("tm.not_one", &[&path.display()]));
        }
        if get("user_version").map_err(on_open(path))? > SCHEMA {
            return Err(Error::new("tm.newer", &[&path.display()]));
        }
        prepare(&db)?;
        Self::with(db)
    }

    /// Looks at a TM from outside before anything opens it: it has the tables of a TM and nothing else, and it is whole.
    ///
    /// # Errors
    /// When it is not one.
    pub fn vouch(path: &Path) -> Result<()> {
        let sort = Sort {
            application: APPLICATION,
            version: SCHEMA,
            schema: include_str!("schema.sql"),
        };
        vouch(path, &sort).map_err(|odd| match odd {
            Odd::Newer => Error::new("tm.newer", &[&"TM"]),
            Odd::Damaged => Error::new("tm.damaged", &[&"TM", &"quick_check"]),
            Odd::Other(_) | Odd::Old => Error::new("tm.not_one", &[&"file"]),
        })
    }

    fn with(db: Connection) -> Result<Self> {
        let get = |key: &str| -> Result<String> {
            Ok(db.query_row("SELECT value FROM tm WHERE key = ?", [key], |r| r.get(0))?)
        };
        let source: Language = get("source")?.parse()?;
        let sources = db.query_row("SELECT count(*) FROM sources", [], |r| r.get::<_, i64>(0))?;
        Ok(Self {
            name: get("name")?,
            target: get("target")?.parse()?,
            words: Words::of(&source),
            source,
            sources: usize::try_from(sources).unwrap_or_default(),
            gathered: HashMap::new(),
            waiting: 0,
            together: false,
            shared: Vec::new(),
            db,
        })
    }

    #[must_use]
    pub fn name(&self) -> &str {
        &self.name
    }

    #[must_use]
    pub fn source_language(&self) -> &Language {
        &self.source
    }

    #[must_use]
    pub fn target_language(&self) -> &Language {
        &self.target
    }

    /// Whether the TM is for these languages; the country does not matter.
    ///
    /// # Errors
    /// When it is not; the message says for which it is.
    pub fn is_for(&self, source: &Language, target: &Language) -> Result<()> {
        if self.source.same_base(source) && self.target.same_base(target) {
            return Ok(());
        }
        let (name, is, to) = (&self.name, &self.source, &self.target);
        Err(Error::new("tm.languages", &[name, is, to, source, target]))
    }

    /// How many entries it has.
    ///
    /// # Errors
    /// When the file cannot be read.
    pub fn len(&self) -> Result<usize> {
        let n: i64 = self
            .db
            .query_row("SELECT count(*) FROM entries", [], |r| r.get(0))?;
        Ok(usize::try_from(n).unwrap_or_default())
    }

    /// # Errors
    /// When the file cannot be read.
    pub fn is_empty(&self) -> Result<bool> {
        Ok(self.len()? == 0)
    }

    /// Does several changes as one, which is also much faster: all of them, or none if one fails.
    ///
    /// # Errors
    /// The one of `changes`, or when the file cannot be written.
    pub fn together<T>(&mut self, changes: impl FnOnce(&mut Self) -> Result<T>) -> Result<T> {
        if self.together {
            return changes(self);
        }
        let sources = self.sources;
        self.db.execute_batch("BEGIN IMMEDIATE")?;
        self.together = true;
        let done = changes(self).and_then(|v| {
            self.write_gathered()?;
            self.db.execute_batch("COMMIT")?;
            Ok(v)
        });
        self.together = false;
        if done.is_err() {
            self.gathered.clear();
            self.waiting = 0;
            self.sources = sources;
            // the first error is the one to tell
            let _ = self.db.execute_batch("ROLLBACK");
        }
        done
    }

    pub(super) fn person(&self, name: &str) -> Result<Option<i64>> {
        if name.is_empty() {
            return Ok(None);
        }
        self.db
            .prepare_cached("INSERT OR IGNORE INTO people (name) VALUES (?)")?
            .execute([name])?;
        Ok(Some(
            self.db
                .prepare_cached("SELECT id FROM people WHERE name = ?")?
                .query_row([name], |r| r.get(0))?,
        ))
    }

    /// The source's id; it is added if it is new.
    pub(super) fn source_id(&mut self, source: &Text) -> Result<SourceId> {
        let spelled = composed(&source.spelled());
        let (hash, tags) = (hash(&spelled), tags_of(source));
        let found = self
            .db
            .prepare_cached("SELECT id FROM sources WHERE hash = ? AND text = ? AND tags IS ?")?
            .query_row(params![hash, source.chars(), tags], |r| r.get(0))
            .optional()?;
        if let Some(id) = found {
            return Ok(id);
        }
        let lower = spelled.to_lowercase();
        let all = tokens(&lower);
        let bytes: Vec<u8> = self
            .words
            .numbers(&spelled)
            .iter()
            .flat_map(|n| n.to_le_bytes())
            .collect();
        let length = u32::try_from(all.len()).unwrap_or(u32::MAX);
        self.db
            .prepare_cached(
                "INSERT INTO sources (text, tags, hash, length, words) VALUES (?, ?, ?, ?, ?)",
            )?
            .execute(params![source.chars(), tags, hash, length, bytes])?;
        let id = self.db.last_insert_rowid();
        self.sources += 1;
        for word in distinct(&all) {
            self.waiting += 1;
            match self.gathered.get_mut(word) {
                Some(places) => places.push((id, length)),
                None => {
                    self.gathered.insert(word.to_owned(), vec![(id, length)]);
                }
            }
        }
        if self.waiting >= GATHERED {
            self.write_gathered()?;
        }
        Ok(id)
    }

    fn write_gathered(&mut self) -> Result<()> {
        self.waiting = 0;
        let mut all: Vec<_> = self.gathered.drain().collect();
        all.sort_unstable();
        for (word, new) in all {
            let count = i64::try_from(new.len()).unwrap_or_default();
            let id: i64 = self
                .db
                .prepare_cached(
                    "INSERT INTO words (word, count) VALUES (?, ?) \
                     ON CONFLICT DO UPDATE SET count = count + excluded.count RETURNING id",
                )?
                .query_row(params![word, count], |r| r.get(0))?;
            // the last block goes on if there is room
            let last: Option<(SourceId, Vec<u8>)> = self
                .db
                .prepare_cached(
                    "SELECT block, sources FROM places WHERE word = ? ORDER BY block DESC LIMIT 1",
                )?
                .query_row([id], |r| Ok((r.get(0)?, r.get(1)?)))
                .optional()?;
            let mut places = Vec::new();
            if let Some((first, bytes)) = last.filter(|(_, b)| b.len() < BLOCK) {
                read_block(first, &bytes, |id, length| places.push((id, length)));
            }
            places.extend(new);
            for (block, bytes) in write_blocks(&places) {
                self.db
                    .prepare_cached("INSERT OR REPLACE INTO places VALUES (?, ?, ?)")?
                    .execute(params![id, block, bytes])?;
            }
        }
        Ok(())
    }

    /// Adds an entry. If the same source has the same translation in the same context, that one is only made newer.
    ///
    /// # Errors
    /// When the file cannot be written.
    pub fn add(&mut self, entry: &Entry) -> Result<EntryId> {
        self.together(|m| {
            let source = m.source_id(&entry.source)?;
            let context = &entry.context;
            let same: Option<(EntryId, i64)> = m
                .db
                .prepare_cached(
                    "SELECT id, changed_at FROM entries WHERE source = ? AND text = ? AND tags IS ? AND name = ? \
                     AND before IS ? AND after IS ?",
                )?
                .query_row(
                    params![
                        source,
                        entry.target.chars(),
                        tags_of(&entry.target),
                        context.name,
                        context.before,
                        context.after
                    ],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .optional()?;
            if let Some((id, changed)) = same {
                if entry.changed_at > changed {
                    m.renew(id, entry)?;
                }
                return Ok(id);
            }
            m.insert(source, entry)
        })
    }

    /// Adds an entry that is the only translation for its place: one for the same source in the same context gets its
    /// translation, instead of staying beside it.
    ///
    /// # Errors
    /// When the file cannot be written.
    pub fn replace(&mut self, entry: &Entry) -> Result<EntryId> {
        self.together(|m| {
            let source = m.source_id(&entry.source)?;
            match m.in_place(source, entry)? {
                Some(id) => m.renew(id, entry).map(|()| id),
                None => m.insert(source, entry),
            }
        })
    }

    /// Like [`Memory::replace`], but a translation that is newer than the entry stays.
    ///
    /// # Errors
    /// When the file cannot be written.
    pub fn put(&mut self, entry: &Entry) -> Result<Put> {
        self.together(|m| {
            let source = m.source_id(&entry.source)?;
            let Some(id) = m.in_place(source, entry)? else {
                m.insert(source, entry)?;
                return Ok(Put::Added);
            };
            let (text, tags, changed): (String, Option<String>, i64) =
                m.db.prepare_cached("SELECT text, tags, changed_at FROM entries WHERE id = ?")?
                    .query_row([id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
            if text == entry.target.chars() && tags == tags_of(&entry.target) {
                return Ok(Put::Same);
            }
            if changed > entry.changed_at && entry.changed_at > 0 {
                return Ok(Put::Older);
            }
            m.renew(id, entry)?;
            Ok(Put::Replaced)
        })
    }

    /// The newest entry for the same source in the same place; without a context, in the same document.
    fn in_place(&self, source: SourceId, entry: &Entry) -> Result<Option<EntryId>> {
        let context = &entry.context;
        let found = self
            .db
            .prepare_cached(
                "SELECT id FROM entries WHERE source = ?1 AND name = ?2 AND before IS ?3 AND after IS ?4 \
                 AND (?5 OR document = ?6) ORDER BY changed_at DESC LIMIT 1",
            )?
            .query_row(
                params![
                    source,
                    context.name,
                    context.before,
                    context.after,
                    context.says_something(),
                    entry.document
                ],
                |r| r.get(0),
            )
            .optional()?;
        Ok(found)
    }

    /// Adds an entry beside whatever is there.
    pub(crate) fn insert_new(&mut self, entry: &Entry) -> Result<EntryId> {
        let source = self.source_id(&entry.source)?;
        self.insert(source, entry)
    }

    fn insert(&mut self, source: SourceId, e: &Entry) -> Result<EntryId> {
        let (created, changed) = (self.person(&e.created_by)?, self.person(&e.changed_by)?);
        self.db
            .prepare_cached(
                "INSERT INTO entries (source, text, tags, name, before, after, document, created_by, created_at, \
                 changed_by, changed_at, more) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
            )?
            .execute(params![
                source,
                e.target.chars(),
                tags_of(&e.target),
                e.context.name,
                e.context.before,
                e.context.after,
                e.document,
                created,
                e.created_at,
                changed,
                e.changed_at,
                (!e.more.is_empty()).then(|| serde_json::to_string(&e.more).unwrap_or_default())
            ])?;
        Ok(self.db.last_insert_rowid())
    }

    fn renew(&mut self, id: EntryId, e: &Entry) -> Result<()> {
        let changed = self.person(&e.changed_by)?;
        self.db
            .prepare_cached(
                "UPDATE entries SET text = ?, tags = ?, document = ?, changed_by = ?, changed_at = ? WHERE id = ?",
            )?
            .execute(params![
                e.target.chars(),
                tags_of(&e.target),
                e.document,
                changed,
                e.changed_at,
                id
            ])?;
        Ok(())
    }

    /// Takes an entry out, and its source if no other entry has it.
    ///
    /// # Errors
    /// When the file cannot be written.
    pub fn remove(&mut self, id: EntryId) -> Result<()> {
        self.together(|m| {
            let source: Option<SourceId> =
                m.db.prepare_cached("DELETE FROM entries WHERE id = ? RETURNING source")?
                    .query_row([id], |r| r.get(0))
                    .optional()?;
            source.map_or(Ok(()), |source| m.drop_source(source))
        })
    }

    /// Takes a source out if no entry has it any more.
    pub(super) fn drop_source(&mut self, source: SourceId) -> Result<()> {
        self.together(|m| {
            let used: bool =
                m.db.prepare_cached("SELECT EXISTS (SELECT 1 FROM entries WHERE source = ?)")?
                    .query_row([source], |r| r.get(0))?;
            if used {
                return Ok(());
            }
            // what is only gathered is in no block yet
            m.write_gathered()?;
            let text =
                m.db.prepare_cached("DELETE FROM sources WHERE id = ? RETURNING text, tags")?
                    .query_row([source], |r| {
                        Ok((r.get::<_, String>(0)?, r.get::<_, Option<String>>(1)?))
                    })?;
            let text = text_from(text.0, text.1.as_deref())?;
            let lower = composed(&text.spelled()).to_lowercase();
            for word in distinct(&tokens(&lower)) {
                m.take_out(word, source)?;
            }
            m.sources = m.sources.saturating_sub(1);
            Ok(())
        })
    }

    fn take_out(&self, word: &str, source: SourceId) -> Result<()> {
        let id: Option<i64> = self
            .db
            .prepare_cached("UPDATE words SET count = count - 1 WHERE word = ? RETURNING id")?
            .query_row([word], |r| r.get(0))
            .optional()?;
        let Some(id) = id else { return Ok(()) };
        let found: Option<(SourceId, Vec<u8>)> = self
            .db
            .prepare_cached(
                "SELECT block, sources FROM places WHERE word = ? AND block <= ? ORDER BY block DESC LIMIT 1",
            )?
            .query_row(params![id, source], |r| Ok((r.get(0)?, r.get(1)?)))
            .optional()?;
        let Some((block, bytes)) = found else {
            return Ok(());
        };
        let mut places = Vec::new();
        read_block(block, &bytes, |id, length| {
            if id != source {
                places.push((id, length));
            }
        });
        self.db
            .prepare_cached("DELETE FROM places WHERE word = ? AND block = ?")?
            .execute(params![id, block])?;
        for (block, bytes) in write_blocks(&places) {
            self.db
                .prepare_cached("INSERT INTO places VALUES (?, ?, ?)")?
                .execute(params![id, block, bytes])?;
        }
        Ok(())
    }

    /// The sources to compare a text with: those that have the most of its words, then the nearest in length, then the
    /// oldest.
    fn candidates(&mut self, lower: &str) -> Result<Vec<SourceId>> {
        let all = tokens(lower);
        let mut found: Vec<(usize, i64)> = Vec::new();
        for word in distinct(&all) {
            let known: Option<(i64, i64)> = self
                .db
                .prepare_cached("SELECT id, count FROM words WHERE word = ?")?
                .query_row([word], |r| Ok((r.get(0)?, r.get(1)?)))
                .optional()?;
            if let Some((id, count)) = known {
                found.push((usize::try_from(count).unwrap_or_default(), id));
            }
        }
        found.sort_unstable();
        let common = COMMON.max(self.sources / 50);
        let shared = &mut self.shared;
        let mut touched: Vec<(usize, u32)> = Vec::new();
        for (n, &(count, word)) in found.iter().enumerate() {
            if count > common && n >= 2 {
                break;
            }
            let mut q = self.db.prepare_cached(
                "SELECT block, sources FROM places WHERE word = ? ORDER BY block",
            )?;
            let mut rows = q.query([word])?;
            while let Some(r) = rows.next()? {
                let bytes = r.get_ref(1)?.as_blob().map_err(rusqlite::Error::from)?;
                read_block(r.get(0)?, bytes, |id, length| {
                    let i = usize::try_from(id).unwrap_or_default();
                    if i >= shared.len() {
                        shared.resize(i + 1 + i / 8, 0);
                    }
                    if shared[i] == 0 {
                        touched.push((i, length));
                    }
                    shared[i] = shared[i].saturating_add(1);
                });
            }
        }
        let wanted = u32::try_from(all.len()).unwrap_or(u32::MAX);
        let mut order: Vec<(u16, u32, usize)> = touched
            .into_iter()
            .map(|(i, length)| {
                let n = std::mem::take(&mut shared[i]);
                (u16::MAX - n, length.abs_diff(wanted), i)
            })
            .collect();
        if order.len() > CANDIDATES {
            order.select_nth_unstable(CANDIDATES);
            order.truncate(CANDIDATES);
        }
        order.sort_unstable();
        Ok(order
            .into_iter()
            .filter_map(|(.., i)| i64::try_from(i).ok())
            .collect())
    }

    /// The best entries for a text: at most `most`, each at least `lowest` (50 or more), the best first and then the
    /// newest. The same translation of the same source comes once. Only entries that `allowed` takes are given.
    ///
    /// # Errors
    /// When the file cannot be read.
    pub fn find(
        &mut self,
        source: &Text,
        context: &Context,
        lowest: u8,
        most: usize,
        allowed: &dyn Fn(&Match) -> bool,
    ) -> Result<Vec<Match>> {
        let spelled = composed(&source.spelled());
        if spelled.trim().is_empty() {
            return Ok(Vec::new());
        }
        let mut good: Vec<(u8, SourceId)> = Vec::new();
        {
            let mut q = self
                .db
                .prepare_cached("SELECT id, text, tags FROM sources WHERE hash = ? ORDER BY id")?;
            let mut rows = q.query([hash(&spelled)])?;
            while let Some(r) = rows.next()? {
                let text = text_from(r.get(1)?, r.get::<_, Option<String>>(2)?.as_deref())?;
                if composed(&text.spelled()) == spelled {
                    good.push((100, r.get(0)?));
                }
            }
        }
        if lowest < 100 {
            let same = good.len();
            let words = self.words.numbers(&spelled);
            for id in self.candidates(&spelled.to_lowercase())? {
                if good[..same].iter().any(|&(_, s)| s == id) {
                    continue;
                }
                let rate = self
                    .db
                    .prepare_cached("SELECT words FROM sources WHERE id = ?")?
                    .query_row([id], |r| {
                        let other = r.get_ref(0)?.as_blob()?;
                        let (a, b) = (words.len(), other.len() / 4);
                        // too short or too long to be near enough
                        Ok(if 100 * a.min(b) < usize::from(lowest) * a.max(b) {
                            0
                        } else {
                            similarity(&words, &numbers(other)).min(99)
                        })
                    })?;
                if rate >= lowest {
                    good.push((rate, id));
                }
            }
        }
        let mut out: Vec<Match> = Vec::new();
        for (rate, id) in good {
            for m in self.entries_of(id)? {
                if allowed(&m) {
                    let rate = if rate == 100 {
                        context.rate(&m.entry.context)
                    } else {
                        rate
                    };
                    out.push(Match { rate, ..m });
                }
            }
        }
        best_first(&mut out);
        out.truncate(most);
        Ok(out)
    }

    fn entries_of(&self, source: SourceId) -> Result<Vec<Match>> {
        self.select("e.source = ?", source)
    }

    pub(super) fn select(&self, only: &str, id: i64) -> Result<Vec<Match>> {
        let mut q = self
            .db
            .prepare_cached(&format!("{ENTRIES} WHERE {only} ORDER BY e.id"))?;
        let mut rows = q.query([id])?;
        let mut out = Vec::new();
        while let Some(r) = rows.next()? {
            out.push(entry(r)?);
        }
        Ok(out)
    }

    /// Goes through all entries, from the first to the last, until `each` says no.
    ///
    /// # Errors
    /// When the file cannot be read, and the one of `each`.
    pub fn each(&self, mut each: impl FnMut(Match) -> Result<bool>) -> Result<()> {
        let mut q = self.db.prepare(&format!("{ENTRIES} ORDER BY e.id"))?;
        let mut rows = q.query([])?;
        while let Some(r) = rows.next()? {
            if !each(entry(r)?)? {
                break;
            }
        }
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
        if said == "ok" {
            Ok(())
        } else {
            Err(Error::new("tm.damaged", &[&self.name, &said]))
        }
    }
}

const ENTRIES: &str = "SELECT e.id, s.text, s.tags, e.text, e.tags, e.name, e.before, e.after, e.document, \
     coalesce(c.name, ''), e.created_at, coalesce(p.name, ''), e.changed_at, e.more FROM entries e \
     JOIN sources s ON s.id = e.source LEFT JOIN people c ON c.id = e.created_by \
     LEFT JOIN people p ON p.id = e.changed_by";

fn entry(r: &Row<'_>) -> Result<Match> {
    let text = |at| text_from(r.get(at)?, r.get::<_, Option<String>>(at + 1)?.as_deref());
    Ok(Match {
        rate: 100,
        id: r.get(0)?,
        entry: Entry {
            source: text(1)?,
            target: text(3)?,
            context: Context {
                name: r.get(5)?,
                before: r.get(6)?,
                after: r.get(7)?,
            },
            document: r.get(8)?,
            created_by: r.get(9)?,
            created_at: r.get(10)?,
            changed_by: r.get(11)?,
            changed_at: r.get(12)?,
            more: r
                .get::<_, Option<String>>(13)?
                .and_then(|m| serde_json::from_str(&m).ok())
                .unwrap_or_default(),
        },
    })
}

/// Sorts matches, the best first and then the newest, and leaves each pair of texts once.
pub fn best_first(all: &mut Vec<Match>) {
    all.sort_by_key(|m| std::cmp::Reverse((m.rate, m.entry.changed_at)));
    let mut seen = HashSet::new();
    all.retain(|m| seen.insert((m.entry.source.spelled(), m.entry.target.spelled())));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn memory() -> Memory {
        Memory::temporary(&"en".parse().unwrap(), &"es-AR".parse().unwrap()).unwrap()
    }

    fn pair(source: &str, target: &str, at: i64) -> Entry {
        Entry {
            source: source.into(),
            target: target.into(),
            changed_at: at,
            ..Entry::default()
        }
    }

    fn found(m: &mut Memory, text: &str) -> Vec<(u8, String)> {
        m.find(&text.into(), &Context::default(), 50, 10, &|_| true)
            .unwrap()
            .into_iter()
            .map(|m| (m.rate, m.entry.target.spelled()))
            .collect()
    }

    #[test]
    fn found_by_likeness() {
        let mut m = memory();
        m.add(&pair("Open the file", "Abrir el archivo", 1))
            .unwrap();
        m.add(&pair("Open the file", "Abra el archivo", 2)).unwrap();
        m.add(&pair("Open the file", "Abrir el archivo", 3))
            .unwrap();
        m.add(&pair("Close the red window", "Cerrar la ventana roja", 1))
            .unwrap();
        m.add(&pair("...", "…", 1)).unwrap();
        assert_eq!(m.len().unwrap(), 4);
        assert_eq!(
            found(&mut m, "Open the file"),
            [
                (100, "Abrir el archivo".into()),
                (100, "Abra el archivo".into())
            ]
        );
        // capitals and endings hardly matter, but it is not the same text
        assert_eq!(
            found(&mut m, "opening the file")[0],
            (99, "Abrir el archivo".into())
        );
        assert_eq!(
            found(&mut m, "Close the window"),
            [(66, "Cerrar la ventana roja".into())]
        );
        assert_eq!(found(&mut m, "...").len(), 1);
        assert!(found(&mut m, "Nothing like it").is_empty() && found(&mut m, " ").is_empty());
    }

    #[test]
    fn the_same_place_goes_first() {
        let mut m = memory();
        let at = |name: &str, before: &str, after: &str| Context {
            name: name.into(),
            before: Some(before.into()),
            after: Some(after.into()),
        };
        let mut add = |target: &str, context: Context| {
            let e = Entry {
                context,
                ..pair("Open", target, 1)
            };
            m.replace(&e).unwrap()
        };
        add("Abrir", at("menu", "File", "Close"));
        add("Abierto", at("state", "", "Shut"));
        let third = add("Abra", at("", "Door", ""));
        let mut rates = |context: &Context, skip: Option<EntryId>| -> Vec<(u8, String)> {
            m.find(&"Open".into(), context, 50, 10, &|m| Some(m.id) != skip)
                .unwrap()
                .into_iter()
                .map(|m| (m.rate, m.entry.target.spelled()))
                .collect()
        };
        assert_eq!(
            rates(&at("menu", "File", "Close"), None)[0],
            (102, "Abrir".into())
        );
        assert_eq!(rates(&at("menu", "x", "y"), None)[0], (101, "Abrir".into()));
        assert_eq!(rates(&at("", "", "Shut"), None)[0], (101, "Abierto".into()));
        assert_eq!(rates(&at("", "", ""), None)[0].0, 100);
        assert_eq!(rates(&at("", "Door", ""), Some(third)).len(), 2);
        // corrected: the old translation does not stay
        add_again(&mut m, "Ábrela", at("", "Door", ""));
        assert_eq!(m.len().unwrap(), 3);
    }

    fn add_again(m: &mut Memory, target: &str, context: Context) {
        m.replace(&Entry {
            context,
            ..pair("Open", target, 9)
        })
        .unwrap();
    }

    #[test]
    fn what_is_taken_out_is_not_found() {
        let mut m = memory();
        let ids: Vec<_> = m
            .together(|m| {
                (0..2500)
                    .map(|i| {
                        m.add(&pair(
                            &format!("Level number{i} of the game"),
                            &format!("Nivel {i}"),
                            1,
                        ))
                    })
                    .collect::<Result<_>>()
            })
            .unwrap();
        assert_eq!(
            found(&mut m, "Level number7 of the game")[0],
            (100, "Nivel 7".into())
        );
        for i in [0, 7, 1200, 2499] {
            m.remove(ids[i]).unwrap();
        }
        assert_ne!(found(&mut m, "Level number7 of the game")[0].0, 100);
        assert_eq!(m.candidates("number7").unwrap(), Vec::<i64>::new());
        assert_eq!(m.candidates("number1201").unwrap().len(), 1);
        let count = |m: &Memory| -> i64 {
            let mut n = 0;
            let mut q = m.db.prepare("SELECT p.block, p.sources FROM places p JOIN words w ON w.id = p.word WHERE w.word = 'level'").unwrap();
            let mut rows = q.query([]).unwrap();
            while let Some(r) = rows.next().unwrap() {
                let bytes: Vec<u8> = r.get(1).unwrap();
                assert!(bytes.len() <= BLOCK + 20);
                read_block(r.get(0).unwrap(), &bytes, |_, length| {
                    assert_eq!(length, 5);
                    n += 1;
                });
            }
            n
        };
        assert_eq!(count(&m), 2496);
        // a change that fails leaves nothing
        let failed: Result<()> = m.together(|m| {
            m.add(&pair("Level next", "Otro", 1))?;
            Err(Error::new("tm.damaged", &[]))
        });
        assert!(failed.is_err());
        assert_eq!((count(&m), m.len().unwrap()), (2496, 2496));
    }

    #[test]
    fn numbers_of_any_size() {
        for n in [0, 1, 127, 128, 300, u64::from(u32::MAX), u64::MAX] {
            let mut bytes = Vec::new();
            put_number(n, &mut bytes);
            assert_eq!(take_number(&mut bytes.iter()), Some(n));
        }
        assert_eq!(take_number(&mut [0x80_u8].iter()), None);
    }
}
