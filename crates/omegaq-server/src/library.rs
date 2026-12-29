// SPDX-License-Identifier: GPL-3.0-or-later
//! The server's TMs and term bases: their files, by their ids. Only who keeps the library, or works in a project that
//! uses one, gets at one: every function wants the pass that says so.

use std::{
    collections::HashMap,
    io::BufWriter,
    path::{Path, PathBuf},
    sync::{
        Mutex, MutexGuard, PoisonError,
        atomic::{AtomicU64, Ordering},
    },
    time::SystemTime,
};

use omegaq_core::{
    Error, Language, Result,
    forget::Forgotten,
    library as core,
    terms::{Base, By, Entry, Status, Term},
    tm::{Memory, Put, tmx},
    wire::{Brought, Linked, NewTerm, Resource, Sort},
};

use crate::{
    Server,
    gate::{InProject, Keeper, Speaking},
    projects::delete,
    store,
};

/// So many entries go into a TM at once. Between them others can write: what somebody confirms does not wait long.
const AT_ONCE: usize = 5000;
/// The most bytes of a term base, which is read whole.
const TERMS: u64 = 64 * 1024 * 1024;
/// The most characters of a term, and of its note.
const TERM: usize = 500;
const NOTE: usize = 5000;

/// The TMs of a project for a language, and how the library was when somebody asked.
#[derive(Clone, Debug)]
pub struct Tms {
    pub files: Vec<(PathBuf, bool)>,
    /// Their names, in the same order.
    pub names: Vec<String>,
    pub changed: u64,
}

pub struct Library {
    files: core::Library,
    /// Goes up when a project has to open its TMs anew.
    changed: AtomicU64,
    /// Term bases are read, changed and written whole, one after the other.
    writing: Mutex<()>,
    /// One long import at a time.
    bringing: Mutex<()>,
    /// How many entries each has, for the file as it was then.
    counted: Mutex<HashMap<i64, (Stamp, usize)>>,
}

type Stamp = [Option<(SystemTime, u64)>; 2];

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

fn kind(sort: Sort) -> core::Kind {
    match sort {
        Sort::Tm => core::Kind::Tm,
        Sort::Terms => core::Kind::Terms,
    }
}

fn languages(r: &Resource) -> Result<[Language; 2]> {
    Ok([r.source.parse()?, r.target.parse()?])
}

/// What was wrong with a file, without its place on this computer.
fn odd(e: &Error, file: &Path) -> Error {
    let said = e.to_string().replace(&file.display().to_string(), "...");
    Error::new("server.odd_file", &[&said])
}

/// Somebody has a file open that is to be moved.
fn busy(e: Error) -> Error {
    if e.key == "tm.in_use" {
        Error::new("server.resource_busy", &[])
    } else {
        e
    }
}

/// When something was done, as term bases have it: "2026-12-28 14:05", UTC.
#[must_use]
pub fn day_and_time(ms: i64) -> String {
    let (y, m, d, s) = tmx::date(ms);
    format!("{y:04}-{m:02}-{d:02} {:02}:{:02}", s / 3600, s / 60 % 60)
}

impl Library {
    #[must_use]
    pub fn new(folder: PathBuf) -> Self {
        Self {
            files: core::Library::new(folder),
            changed: AtomicU64::default(),
            writing: Mutex::default(),
            bringing: Mutex::default(),
            counted: Mutex::default(),
        }
    }

    fn file(&self, sort: Sort, id: i64) -> PathBuf {
        let ending = match sort {
            Sort::Tm => "omegatm",
            Sort::Terms => "tsv",
        };
        self.files.folder(kind(sort)).join(format!("{id}.{ending}"))
    }

    /// One, as the library of the core knows it.
    fn one(&self, r: &Resource) -> core::Resource {
        core::Resource {
            kind: kind(r.sort),
            name: r.id.to_string(),
            path: self.file(r.sort, r.id),
            about: core::About::default(),
        }
    }

    fn has_changed(&self) {
        self.changed.fetch_add(1, Ordering::SeqCst);
    }

    // ----- for who keeps it

    /// Makes a new, empty one.
    ///
    /// # Errors
    /// When there is one of that name, or it cannot be written.
    pub fn create(&self, server: &Server, keeper: &Keeper, r: &Resource) -> Result<i64> {
        let [source, target] = languages(r)?;
        server.store.add_resource(r, keeper.me().person().id, |id| {
            let about = core::About::default();
            let name = id.to_string();
            let one = self
                .files
                .create(kind(r.sort), &name, &source, &target, about)?;
            if r.sort == Sort::Tm {
                Memory::open(&one.path)?.rename(&r.name)?;
            }
            Ok(())
        })
    }

    /// Says what one is called, for what comes out of it.
    ///
    /// # Errors
    /// When it cannot be written.
    pub fn rename(&self, _: &Keeper, r: &Resource) -> Result<()> {
        if r.sort == Sort::Tm {
            Memory::open(&self.file(r.sort, r.id))?.rename(&r.name)?;
        }
        Ok(())
    }

    /// How many entries each has.
    pub fn count(&self, _: &Keeper, all: &mut [Resource]) {
        for r in all {
            r.entries = self.entries(r).unwrap_or_default();
        }
    }

    fn entries(&self, r: &Resource) -> Result<usize> {
        let file = self.file(r.sort, r.id);
        let mut journal = file.clone().into_os_string();
        journal.push("-wal");
        let of = |p: &Path| {
            let m = std::fs::metadata(p).ok()?;
            Some((m.modified().ok()?, m.len()))
        };
        let stamp = [of(&file), of(Path::new(&journal))];
        if let Some((then, n)) = lock(&self.counted).get(&r.id)
            && *then == stamp
        {
            return Ok(*n);
        }
        let n = match r.sort {
            Sort::Tm => Memory::open(&file)?.len()?,
            Sort::Terms => self.base(r)?.entries.len(),
        };
        lock(&self.counted).insert(r.id, (stamp, n));
        Ok(n)
    }

    /// Puts the entries of a file in one. The file is read to its end first: a damaged one changes nothing.
    ///
    /// # Errors
    /// When it is not a file of this format, or it cannot be written.
    pub fn bring(
        &self,
        keeper: &Keeper,
        r: &Resource,
        file: &Path,
        format: &str,
    ) -> Result<Brought> {
        let _one = lock(&self.bringing);
        match r.sort {
            Sort::Tm => self.bring_tm(keeper, r, file, format),
            Sort::Terms => self.bring_terms(r, file, format),
        }
    }

    fn bring_tm(&self, _: &Keeper, r: &Resource, file: &Path, format: &str) -> Result<Brought> {
        let [source, target] = languages(r)?;
        let mut out = Brought::default();
        // what came is read beside the TM first
        let mut beside = file.as_os_str().to_owned();
        beside.push(".read");
        let beside = PathBuf::from(beside);
        let from = if format == "tmx" {
            let mut new = Memory::create(&beside, "", &source, &target)?;
            let bytes =
                std::fs::File::open(file).map_err(|e| Error::new("server.trouble", &[&e]))?;
            let read = tmx::import(bytes, &mut new).map_err(|e| odd(&e, file));
            let read = read.inspect_err(|_| forget(&beside))?;
            out.left_out = read.left_out;
            new
        } else {
            Memory::vouch(file).map_err(|e| odd(&e, file))?;
            let new = Memory::open(file).map_err(|e| odd(&e, file))?;
            new.is_for(&source, &target).map_err(|e| odd(&e, file))?;
            new
        };
        let mut to = Memory::open(&self.file(r.sort, r.id))?;
        if !to.is_empty()? {
            self.files.keep(&self.one(r))?;
        }
        let mut waiting = Vec::new();
        let mut put = |waiting: &mut Vec<omegaq_core::tm::Entry>| {
            let done = to.together(|to| {
                for e in waiting.iter() {
                    match to.put(e)? {
                        Put::Added => out.added += 1,
                        Put::Replaced => out.replaced += 1,
                        Put::Same | Put::Older => out.had += 1,
                    }
                }
                Ok(())
            });
            waiting.clear();
            done
        };
        let read = from.each(|m| {
            waiting.push(m.entry);
            if waiting.len() >= AT_ONCE {
                put(&mut waiting)?;
            }
            Ok(true)
        });
        let done = read.and_then(|()| put(&mut waiting));
        drop(from);
        forget(&beside);
        done?;
        Ok(out)
    }

    fn bring_terms(&self, r: &Resource, file: &Path, format: &str) -> Result<Brought> {
        if std::fs::metadata(file).is_ok_and(|m| m.len() > TERMS) {
            return Err(Error::new("server.too_large", &[]));
        }
        let [source, target] = languages(r)?;
        // the name says the format
        let named = file.with_extension(format);
        std::fs::rename(file, &named).map_err(|e| Error::new("server.trouble", &[&e]))?;
        let read = Base::open(&named, &source, &target).map_err(|e| odd(&e, &named));
        let _ = std::fs::remove_file(&named);
        let new = read?.entries;
        if new.is_empty() {
            return Err(Error::new("server.no_terms", &[]));
        }
        let _writing = lock(&self.writing);
        let mut base = self.base(r)?;
        if !base.entries.is_empty() {
            self.files.keep(&self.one(r))?;
        }
        let added = base.take_in(&new)?;
        Ok(Brought {
            added,
            had: new.len() - added,
            ..Brought::default()
        })
    }

    /// The earlier versions of one, the last first: when it was so.
    ///
    /// # Errors
    /// When they cannot be read.
    pub fn versions(&self, _: &Keeper, r: &Resource) -> Result<Vec<i64>> {
        let all = self.files.versions(&self.one(r))?;
        Ok(all.into_iter().map(|v| v.at).collect())
    }

    /// Puts an earlier version in its place. The one that is there now is an earlier version then.
    ///
    /// # Errors
    /// When there is none from then, or somebody is searching in it.
    pub fn restore(&self, server: &Server, keeper: &Keeper, r: &Resource, at: i64) -> Result<()> {
        let one = self.one(r);
        let all = self.files.versions(&one)?;
        let version = all.into_iter().find(|v| v.at == at);
        let version = version.ok_or_else(|| Error::new("server.no_version", &[]))?;
        let _bringing = lock(&self.bringing);
        let _writing = lock(&self.writing);
        server.projects.let_go();
        let by = &keeper.me().person().name;
        let done = self.files.restore(&one, &version, by).map_err(busy);
        self.has_changed();
        done?;
        self.rename(keeper, r)
    }

    /// Takes one away that no project uses. Its file stays on the server.
    ///
    /// # Errors
    /// When a project uses it, or somebody is searching in it.
    pub fn remove(&self, server: &Server, keeper: &Keeper, r: &Resource) -> Result<()> {
        server.store.remove_resource(r.id)?;
        self.has_changed();
        server.projects.let_go();
        // that it is gone is what counts; where its file is does not matter
        if let Err(e) = self.files.delete(&self.one(r), &keeper.me().person().name) {
            server.log.wrong(&e.to_string());
        }
        Ok(())
    }

    /// Puts another name in the place of a person's, also in earlier versions and in what was taken away.
    ///
    /// # Errors
    /// When a file cannot be changed; the others are.
    pub fn forget(&self, of: &Forgotten) -> Result<()> {
        let _writing = lock(&self.writing);
        let done = self.files.forget(of);
        self.has_changed();
        done
    }

    /// Where the file of one that was taken away is: in the folder for those, or in its own if it could not be moved.
    fn taken(&self, sort: Sort, id: i64) -> Result<Option<core::Resource>> {
        let all = self.files.deleted(kind(sort))?;
        let name = id.to_string();
        Ok(all.into_iter().find(|r| r.name == name))
    }

    /// How large the file of one is that was taken away.
    #[must_use]
    pub fn size_of_taken(&self, sort: Sort, id: i64) -> u64 {
        let there = self.taken(sort, id).ok().flatten();
        let file = there.map_or_else(|| self.file(sort, id), |r| r.path);
        std::fs::metadata(file).map(|m| m.len()).unwrap_or_default()
    }

    /// Puts one that was taken away back.
    ///
    /// # Errors
    /// When there is another one of that name now, or its file cannot be moved.
    pub fn put_back(&self, server: &Server, by: &str, gone: (Sort, i64, &str)) -> Result<()> {
        let (sort, id, name) = gone;
        server.store.resource_back(id, name)?;
        if let Some(r) = self.taken(sort, id)?
            && let Err(e) = self.files.put_back(&r, by)
        {
            server.store.remove_resource(id)?;
            return Err(busy(e));
        }
        self.has_changed();
        Ok(())
    }

    /// Deletes the files of one that was taken away, also its earlier versions.
    ///
    /// # Errors
    /// When they cannot be deleted.
    pub fn delete(&self, sort: Sort, id: i64) -> Result<()> {
        if let Some(r) = self.taken(sort, id)? {
            self.files.delete_for_good(&r)?;
        }
        let one = core::Resource {
            kind: kind(sort),
            name: id.to_string(),
            path: self.file(sort, id),
            about: core::About::default(),
        };
        for v in self.files.versions(&one)? {
            delete(&v.path)?;
        }
        delete(&one.path)
    }

    /// Copies a file of the library that is written whole, for a backup.
    ///
    /// # Errors
    /// When it cannot be read or written.
    pub fn copy_file(&self, from: &Path, to: &Path) -> Result<()> {
        let _writing = lock(&self.writing);
        let done = std::fs::copy(from, to);
        done.map(|_| ())
            .map_err(|e| Error::new("server.trouble", &[&e]))
    }

    /// Writes one to a file, in one of its formats.
    ///
    /// # Errors
    /// When it cannot be read or written.
    pub fn write(&self, _: &Keeper, r: &Resource, to: &Path, format: &str) -> Result<()> {
        match (r.sort, format) {
            (Sort::Tm, "tmx") => {
                let file = std::fs::File::create_new(to);
                let file = file.map_err(|e| Error::new("server.trouble", &[&e]))?;
                tmx::export(&self.memory(r)?, BufWriter::new(file)).map(|_| ())
            }
            (Sort::Tm, _) => self.memory(r)?.copy_to(to),
            (Sort::Terms, _) => {
                let named = to.with_extension(format);
                self.base(r)?.save_as(&named)?;
                std::fs::rename(&named, to).map_err(|e| Error::new("server.trouble", &[&e]))
            }
        }
    }

    /// Opens a TM to look into it.
    ///
    /// # Errors
    /// When it cannot be read.
    pub fn look(&self, _: &Keeper, r: &Resource) -> Result<Memory> {
        self.memory(r)
    }

    /// The entries of a term base.
    ///
    /// # Errors
    /// When it cannot be read.
    pub fn terms(&self, _: &Keeper, r: &Resource) -> Result<Vec<Entry>> {
        Ok(self.base(r)?.entries)
    }

    fn memory(&self, r: &Resource) -> Result<Memory> {
        Memory::open(&self.file(r.sort, r.id))
    }

    fn base(&self, r: &Resource) -> Result<Base> {
        let [source, target] = languages(r)?;
        Base::open(&self.file(r.sort, r.id), &source, &target)
    }

    // ----- for who works in a project

    /// The TMs that the project uses for a language.
    ///
    /// # Errors
    /// When the server's database cannot be read.
    pub fn tms(&self, server: &Server, pass: &impl InProject, language: &Language) -> Result<Tms> {
        // read first: a change after this is seen the next time
        let changed = self.changed.load(Ordering::SeqCst);
        let all = server.store.uses(pass.project(), language)?;
        let all: Vec<Linked> = all.into_iter().filter(|l| l.sort == Sort::Tm).collect();
        Ok(Tms {
            files: all
                .iter()
                .map(|l| (self.file(l.sort, l.id), l.writes))
                .collect(),
            names: all.into_iter().map(|l| l.name).collect(),
            changed,
        })
    }

    /// What a project uses is another now.
    pub fn linked(&self) {
        self.has_changed();
    }

    /// Writes a copy of a term base that the project uses for the language.
    ///
    /// # Errors
    /// When it does not use such a one, or it cannot be read.
    pub fn copy_terms(&self, server: &Server, pass: &Speaking, id: i64, to: &Path) -> Result<()> {
        let all = server.store.uses(pass.project(), pass.language())?;
        let one = all.iter().find(|l| l.id == id && l.sort == Sort::Terms);
        let one = one.ok_or_else(|| Error::new("server.no_resource", &[]))?;
        let _writing = lock(&self.writing);
        let done = std::fs::copy(self.file(one.sort, one.id), to);
        done.map_err(|e| Error::new("server.trouble", &[&e]))?;
        Ok(())
    }

    /// Adds a term to the project's term base for new ones.
    ///
    /// # Errors
    /// When there is none, only managers add terms, or one of the two is missing or there already.
    pub fn add_term(&self, server: &Server, pass: &Speaking, new: &NewTerm) -> Result<()> {
        pass.may_add_terms()?;
        let all = server.store.uses(pass.project(), pass.language())?;
        let one = all.iter().find(|l| l.writes && l.sort == Sort::Terms);
        let one = one.ok_or_else(|| Error::new("server.no_term_base", &[]))?;
        let long = |s: &str, most: usize| s.chars().count() > most;
        if long(&new.source, TERM) || long(&new.target, TERM) || long(&new.note, NOTE) {
            return Err(Error::new("server.too_long", &[]));
        }
        let mut target = Term::typed(&new.target);
        if new.forbidden {
            target.matching.status = Status::Forbidden;
        }
        let entry = Entry {
            note: new.note.trim().to_owned(),
            project: pass.seen().about().name.clone(),
            source: vec![Term::typed(&new.source)],
            target: vec![target],
            ..Entry::default()
        };
        if entry.source[0].text.is_empty() || entry.target[0].text.is_empty() {
            return Err(Error::new("server.odd_term", &[]));
        }
        entry
            .check()
            .map_err(|_| Error::new("server.odd_term", &[]))?;
        let r = server.store.resources(Some(one.id))?.into_iter().next();
        let r = r.ok_or_else(|| Error::new("server.no_term_base", &[]))?;
        let _writing = lock(&self.writing);
        let by = By {
            person: &pass.person().name,
            at: &day_and_time(store::now()),
        };
        if self.base(&r)?.add_new(&[entry], by)? == 0 {
            return Err(Error::new("server.has_term", &[]));
        }
        Ok(())
    }
}

/// Deletes what was only for a moment.
fn forget(file: &Path) {
    for more in ["", "-wal", "-shm"] {
        let mut name = file.as_os_str().to_owned();
        name.push(more);
        let _ = std::fs::remove_file(name);
    }
}
