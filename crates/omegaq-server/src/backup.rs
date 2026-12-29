// SPDX-License-Identifier: GPL-3.0-or-later
//! Backups: every night a folder with everything that the server keeps. Each file in it is opened and looked through
//! when it is written, and has its sum in a list, so that a damaged one is found before somebody needs it. A file that
//! nobody has changed since the last backup is there again without taking up room.

use std::{
    collections::BTreeMap,
    fs,
    io::Read as _,
    path::{Component, Path, PathBuf},
    sync::{
        Mutex, MutexGuard, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
    time::UNIX_EPOCH,
};

use omegaq_core::{
    Error, Result,
    files::write_whole,
    tm::{Memory, tmx},
    wire::{Backup, Gone, Stores, Thing},
};
use rusqlite::{Connection, OpenFlags};
use serde::{Deserialize, Serialize};
use sha2::{Digest as _, Sha256};
use tokio::sync::Notify;

use crate::{Server, certificate, disk, folder, store};

/// The list of a backup. It is written last: a folder without it is not a backup.
const LIST: &str = "backup.json";
const DATABASE: &str = "server.db";
/// The end of the name of one that is being made.
const PART: &str = ".part";
const MINUTE: i64 = 60 * 1000;
const HOUR: i64 = 60 * MINUTE;
const DAY: i64 = 24 * HOUR;
/// The last one is read again after so long.
const AGAIN: i64 = 7 * DAY;
/// None but the newest is older than this, however many are to stay.
const OLDEST: i64 = 90 * DAY;
/// Without a new one for so long, something is wrong.
const LATE: i64 = 2 * DAY;

/// When a file was written last, and how large it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Stamp {
    at: u64,
    size: u64,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
struct Kept {
    size: u64,
    sha256: String,
    /// It was written for this backup, and is not the one of an earlier backup.
    new: bool,
    /// How the original was. Not there if somebody was changing it.
    stamp: Option<Stamp>,
}

/// What is in a backup.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
struct List {
    made: i64,
    program: String,
    files: BTreeMap<String, Kept>,
    /// What could not be put there.
    trouble: Vec<String>,
    checked: i64,
    /// What was wrong when it was read the last time.
    damaged: Vec<String>,
}

/// Something to do beside the requests.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Job {
    Make,
    Check(i64),
}

#[derive(Default)]
struct State {
    asked: Vec<Job>,
    now: Option<Job>,
    /// When it was tried the last time and why it did not work.
    failed: Option<(i64, Error)>,
    /// When the newest one was made, and whether nothing is wrong with it.
    newest: Option<(i64, bool)>,
}

pub struct Backups {
    folder: Option<PathBuf>,
    keep: usize,
    /// Minutes after midnight, UTC.
    at: u32,
    /// The folder is on the computer's disk with everything else.
    beside: bool,
    state: Mutex<State>,
    /// Somebody has asked for something.
    pub wake: Notify,
    stop: AtomicBool,
}

fn trouble(e: &std::io::Error) -> Error {
    Error::new("server.trouble", &[e])
}

fn stopped() -> Error {
    Error::new("server.stopping", &[])
}

/// How a file is now; `None` if it is not there, or something of it is still beside it.
fn stamp(file: &Path) -> Option<Stamp> {
    let mut beside = file.as_os_str().to_owned();
    beside.push("-wal");
    if fs::metadata(beside).is_ok_and(|m| m.len() > 0) {
        return None;
    }
    let m = fs::metadata(file).ok()?;
    let at = m.modified().ok()?.duration_since(UNIX_EPOCH).ok()?;
    Some(Stamp {
        at: u64::try_from(at.as_nanos()).ok()?,
        size: m.len(),
    })
}

/// The size of a file, and its sum.
fn sum(file: &Path, stop: &AtomicBool) -> Result<(u64, String)> {
    let mut from = fs::File::open(file).map_err(|e| trouble(&e))?;
    let (mut all, mut size, mut room) = (Sha256::new(), 0, vec![0; 1024 * 1024]);
    loop {
        if stop.load(Ordering::Relaxed) {
            return Err(stopped());
        }
        let n = from.read(&mut room).map_err(|e| trouble(&e))?;
        if n == 0 {
            break;
        }
        all.update(&room[..n]);
        size += n as u64;
    }
    let sum = all.finalize().iter().fold(String::new(), |mut out, b| {
        use std::fmt::Write as _;
        let _ = write!(out, "{b:02x}");
        out
    });
    Ok((size, sum))
}

/// Reads all of a database that was just written, and makes one file of it.
fn look_through(file: &Path) -> Result<()> {
    let db = Connection::open_with_flags(file, OpenFlags::SQLITE_OPEN_READ_WRITE)?;
    db.pragma_update_and_check(None, "journal_mode", "DELETE", |_| Ok(()))?;
    let said: String = db.pragma_query_value(None, "integrity_check", |r| r.get(0))?;
    if said == "ok" {
        Ok(())
    } else {
        Err(Error::new("server.trouble", &[&said]))
    }
}

/// The file of a list; nothing else of the computer, whatever the list says.
fn inside(folder: &Path, name: &str) -> Result<PathBuf> {
    let plain = |c: Component<'_>| matches!(c, Component::Normal(_));
    if name.is_empty() || !Path::new(name).components().all(plain) || name.contains(['\\', ':']) {
        return Err(Error::new("server.no_backup", &[]));
    }
    Ok(folder.join(name))
}

impl List {
    fn read(folder: &Path) -> Result<Self> {
        let none = || Error::new("server.no_backup", &[]);
        let bytes = fs::read(folder.join(LIST)).map_err(|_| none())?;
        serde_json::from_slice(&bytes).map_err(|_| none())
    }

    fn write(&self, folder: &Path) -> Result<()> {
        let bytes = serde_json::to_vec_pretty(self).unwrap_or_default();
        write_whole(&folder.join(LIST), &bytes)
    }

    /// Reads every file and says what is wrong.
    fn check(&self, folder: &Path, stop: &AtomicBool) -> Result<Vec<String>> {
        let mut out = Vec::new();
        for (name, kept) in &self.files {
            match sum(&inside(folder, name)?, stop) {
                Ok((size, sum)) if size == kept.size && sum == kept.sha256 => {}
                Err(e) if e.key == "server.stopping" => return Err(e),
                Err(_) | Ok(_) => out.push(name.clone()),
            }
        }
        if !self.files.contains_key(DATABASE) {
            out.push(DATABASE.into());
        }
        Ok(out)
    }

    fn told(&self) -> Backup {
        let sizes = |new: bool| {
            let of = self.files.values().filter(|f| f.new || !new);
            of.map(|f| f.size).sum()
        };
        Backup {
            made: self.made,
            size: sizes(false),
            new: sizes(true),
            files: self.files.len(),
            projects: (self.files.keys())
                .filter(|n| n.starts_with("projects/"))
                .count(),
            trouble: self.trouble.clone(),
            checked: self.checked,
            damaged: self.damaged.clone(),
        }
    }
}

/// All finished ones of a folder, the newest first.
fn all(folder: &Path) -> Vec<(PathBuf, List)> {
    let mut out = Vec::new();
    for entry in fs::read_dir(folder).into_iter().flatten().flatten() {
        let path = entry.path();
        if path.extension().is_none()
            && let Ok(list) = List::read(&path)
        {
            out.push((path, list));
        }
    }
    out.sort_by_key(|(_, l)| std::cmp::Reverse(l.made));
    out
}

/// "2026-12-28 020000": no colons, for the names of folders.
fn name_of(ms: i64) -> String {
    let (y, m, d, s) = tmx::date(ms);
    let (h, min, s) = (s / 3600, s / 60 % 60, s % 60);
    format!("{y:04}-{m:02}-{d:02} {h:02}{min:02}{s:02}")
}

/// A backup on its way.
struct Making<'a> {
    server: &'a Server,
    to: PathBuf,
    before: Option<(PathBuf, List)>,
    list: List,
}

impl Making<'_> {
    /// Puts a file there: the one of the last backup if nobody has changed the original since, or what `write` writes.
    fn put(&mut self, name: &str, from: &Path, write: impl Fn(&Path) -> Result<()>) -> Result<()> {
        let stop = &self.server.backups.stop;
        if stop.load(Ordering::Relaxed) {
            return Err(stopped());
        }
        let to = self.to.join(name);
        if let Some(parent) = to.parent() {
            folder(parent)?;
        }
        let was = stamp(from);
        let (old, list) = self.before.as_ref().map(|(f, l)| (f, l)).unzip();
        let same = list.and_then(|l| l.files.get(name));
        if let (Some(old), Some(kept)) = (old, same.filter(|k| was.is_some() && k.stamp == was))
            && !list.is_some_and(|l| l.damaged.iter().any(|d| d == name))
        {
            let old = old.join(name);
            if fs::hard_link(&old, &to).is_ok() {
                let kept = Kept {
                    new: false,
                    ..kept.clone()
                };
                self.list.files.insert(name.into(), kept);
                return Ok(());
            }
            // this disk cannot have one file in two places
            let _ = fs::remove_file(&to);
        }
        disk::room(&self.to, self.server.options.room)?;
        let done = write(&to).and_then(|()| {
            if [".db", ".omegaq", ".omegatm"]
                .iter()
                .any(|e| name.ends_with(e))
            {
                look_through(&to)?;
            }
            sum(&to, stop)
        });
        match done {
            Ok((size, sha256)) => {
                // it can have been changed meanwhile
                let stamp = was.filter(|w| stamp(from) == Some(*w));
                let kept = Kept {
                    size,
                    sha256,
                    new: true,
                    stamp,
                };
                self.list.files.insert(name.into(), kept);
                Ok(())
            }
            Err(e) if ["server.stopping", "server.full"].contains(&e.key) => Err(e),
            // the others are put there nevertheless
            Err(e) => {
                self.server.log.wrong(&format!("backup of {name}: {e}"));
                let _ = fs::remove_file(&to);
                self.list.trouble.push(name.into());
                Ok(())
            }
        }
    }

    fn files_of(&mut self, folder: &Path, name: &str) -> Result<()> {
        let mut all: Vec<_> = match fs::read_dir(folder) {
            Ok(all) => all.flatten().map(|e| e.path()).collect(),
            Err(_) => return Ok(()),
        };
        all.sort();
        for path in all {
            let Some(own) = path.file_name().and_then(|n| n.to_str()) else {
                continue;
            };
            let name = format!("{name}/{own}");
            if path.is_dir() {
                self.files_of(&path, &name)?;
            } else if name.ends_with(".omegatm") {
                self.put(&name, &path, |to| Memory::open(&path)?.copy_to(to))?;
            } else if !["-wal", "-shm", "-journal"]
                .iter()
                .any(|e| name.ends_with(e))
            {
                let library = &self.server.library;
                self.put(&name, &path, |to| library.copy_file(&path, to))?;
            }
        }
        Ok(())
    }

    fn all(&mut self) -> Result<()> {
        let server = self.server;
        let data = &server.options.data;
        // the database first: every project that is in it is there afterwards, too
        let database = data.join(DATABASE);
        self.put(DATABASE, &database, |to| server.store.copy_to(to))?;
        if self.list.files.is_empty() {
            return Err(Error::new("server.trouble", &[&DATABASE]));
        }
        for name in certificate::FILES.into_iter().chain([crate::SETTINGS]) {
            let from = data.join(name);
            if from.is_file() {
                self.put(name, &from, |to| {
                    fs::copy(&from, to).map(|_| ()).map_err(|e| trouble(&e))
                })?;
            }
        }
        for id in server.store.all_projects()? {
            let from = server.projects.file(id);
            let name = format!("projects/{id}.omegaq");
            self.put(&name, &from, |to| server.projects.copy(id, to))?;
        }
        self.files_of(&data.join("library"), "library")?;
        self.files_of(&data.join("updates"), "updates")
    }
}

impl Backups {
    #[must_use]
    pub fn new(options: &crate::Options) -> Self {
        let own = options.data.join("backups");
        let folder = options.backups.folder(&own);
        Self {
            beside: folder.as_ref() == Some(&own),
            folder,
            keep: options.keep.max(1),
            at: options.backup_at,
            state: Mutex::default(),
            wake: Notify::new(),
            stop: AtomicBool::new(false),
        }
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn folder(&self) -> Result<&Path> {
        let folder = self.folder.as_deref();
        folder.ok_or_else(|| Error::new("server.no_backups", &[]))
    }

    fn one(&self, made: i64) -> Result<(PathBuf, List)> {
        let all = all(self.folder()?);
        let one = all.into_iter().find(|(_, l)| l.made == made);
        one.ok_or_else(|| Error::new("server.no_backup", &[]))
    }

    /// The server ends: what is being done here is left off.
    pub fn end(&self) {
        self.stop.store(true, Ordering::Relaxed);
    }

    #[must_use]
    pub fn is_ending(&self) -> bool {
        self.stop.load(Ordering::Relaxed)
    }

    /// Whether there is a good one that is not too old. `since`: when the server began; it has some time for the first.
    #[must_use]
    pub fn are_well(&self, since: i64) -> bool {
        let state = self.state();
        self.folder.is_none()
            || state.failed.is_none()
                && match state.newest {
                    Some((made, fine)) => fine && store::now() - made < LATE,
                    None => store::now() - since < HOUR,
                }
    }

    /// The last time before `now` that one was to be made.
    fn last(&self, now: i64) -> i64 {
        let at = i64::from(self.at) * MINUTE;
        (now - at).div_euclid(DAY) * DAY + at
    }

    fn ask(&self, job: Job) -> Result<()> {
        self.folder()?;
        let mut state = self.state();
        if state.now != Some(job) && !state.asked.contains(&job) {
            state.asked.push(job);
        }
        self.wake.notify_one();
        Ok(())
    }

    /// Asks for one now. It is made beside the requests.
    ///
    /// # Errors
    /// When the server makes none.
    pub fn ask_for_one(&self) -> Result<()> {
        self.ask(Job::Make)
    }

    /// Asks for one to be read again.
    ///
    /// # Errors
    /// When there is no such one.
    pub fn ask_to_check(&self, made: i64) -> Result<()> {
        self.one(made)?;
        self.ask(Job::Check(made))
    }

    /// Does what somebody has asked for and what the time has come for.
    pub fn work(&self, server: &Server) {
        let Some(folder) = self.folder.as_deref() else {
            return;
        };
        while !self.stop.load(Ordering::Relaxed) {
            let now = store::now();
            let mut state = self.state();
            let job = if state.asked.is_empty() {
                let all = all(folder);
                let newest = all.first().map(|(_, l)| l);
                let fine = |l: &List| l.trouble.is_empty() && l.damaged.is_empty();
                state.newest = newest.map(|l| (l.made, fine(l)));
                let waits = state.failed.as_ref().is_some_and(|(at, _)| now - at < HOUR);
                match newest {
                    _ if waits => None,
                    Some(l) if l.made >= self.last(now) => {
                        (now - l.checked > AGAIN).then_some(Job::Check(l.made))
                    }
                    _ => Some(Job::Make),
                }
            } else {
                Some(state.asked.remove(0))
            };
            state.now = job;
            drop(state);
            let done = match job {
                None => return,
                Some(Job::Make) => self.make(server, now),
                Some(Job::Check(made)) => self.check(made, now),
            };
            let mut state = self.state();
            state.now = None;
            match done {
                Ok(()) => state.failed = None,
                Err(e) if e.key == "server.stopping" => {}
                Err(e) => {
                    server.log.wrong(&format!("backup: {e}"));
                    state.failed = Some((now, e));
                }
            }
        }
    }

    fn make(&self, server: &Server, mut now: i64) -> Result<()> {
        let to = self.folder()?;
        // each has a second of its own, also when the clock was put back
        if let Some((_, newest)) = all(to).first() {
            now = now.max(newest.made + 1000);
        }
        folder(to)?;
        // what a server left that was ended in the middle
        for entry in fs::read_dir(to).into_iter().flatten().flatten() {
            let path = entry.path();
            if path.to_string_lossy().ends_with(PART) {
                let _ = fs::remove_dir_all(path);
            }
        }
        disk::room(to, server.options.room)?;
        let name = name_of(now);
        let part = to.join(name.clone() + PART);
        folder(&part)?;
        let mut making = Making {
            server,
            to: part.clone(),
            before: all(to).into_iter().next(),
            list: List {
                made: now,
                program: env!("CARGO_PKG_VERSION").into(),
                checked: now,
                ..List::default()
            },
        };
        let done = making.all().and_then(|()| making.list.write(&part));
        let done = done.and_then(|()| fs::rename(&part, to.join(name)).map_err(|e| trouble(&e)));
        if let Err(e) = done {
            let _ = fs::remove_dir_all(&part);
            return Err(e);
        }
        // one that lacks something does not push out those that have it
        if making.list.trouble.is_empty() {
            for (old, _) in all(to).into_iter().skip(self.keep) {
                let _ = fs::remove_dir_all(old);
            }
        }
        // whoever was forgotten is still in them
        for (old, list) in all(to).into_iter().skip(1) {
            if now - list.made > OLDEST {
                let _ = fs::remove_dir_all(old);
            }
        }
        let told = making.list.told();
        server.log.did(&format!(
            "backup of {} projects, {} files, {} bytes, {} of them new",
            told.projects, told.files, told.size, told.new
        ));
        Ok(())
    }

    fn check(&self, made: i64, now: i64) -> Result<()> {
        let (folder, mut list) = self.one(made)?;
        list.damaged = list.check(&folder, &self.stop)?;
        list.checked = now;
        list.write(&folder)
    }

    /// How it is with them, for administrators.
    #[must_use]
    pub fn told(&self) -> Option<Stores> {
        let folder = self.folder.as_deref()?;
        let state = self.state();
        let busy = |job: fn(&Job) -> bool| state.now.iter().chain(&state.asked).any(job);
        Some(Stores {
            folder: folder.display().to_string(),
            beside: self.beside,
            disk: disk::told(folder, 0),
            keep: self.keep,
            next: self.last(store::now()) + DAY,
            making: busy(|j| *j == Job::Make),
            checking: busy(|j| matches!(j, Job::Check(_))),
            failed: (state.failed.as_ref()).map(|(at, e)| (*at, e.clone().into())),
            all: all(folder).iter().map(|(_, l)| l.told()).collect(),
        })
    }

    /// The projects in one.
    ///
    /// # Errors
    /// When there is no such one, or its database cannot be read.
    pub fn projects(&self, made: i64) -> Result<Vec<Gone>> {
        let (folder, list) = self.one(made)?;
        let mut all = store::projects_in(&database_of(&folder)?)?;
        all.retain_mut(|p| {
            let kept = list.files.get(&format!("projects/{}.omegaq", p.id));
            p.size = kept.map(|k| k.size).unwrap_or_default();
            p.thing = Thing::Project;
            kept.is_some()
        });
        Ok(all)
    }

    /// Writes a project of one to a place, and gives the database that says who worked in it.
    ///
    /// # Errors
    /// When it is not there, or not as it was.
    pub fn take_out(&self, made: i64, project: i64, to: &Path) -> Result<Connection> {
        let (folder, list) = self.one(made)?;
        let name = format!("projects/{project}.omegaq");
        let kept = list.files.get(&name);
        let kept = kept.ok_or_else(|| Error::new("server.no_project", &[]))?;
        fs::copy(inside(&folder, &name)?, to).map_err(|e| trouble(&e))?;
        if sum(to, &self.stop)?.1 != kept.sha256 {
            return Err(Error::new("server.backup_damaged", &[&name]));
        }
        database_of(&folder)
    }
}

fn database_of(backup: &Path) -> Result<Connection> {
    let flags = OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX;
    Ok(Connection::open_with_flags(backup.join(DATABASE), flags)?)
}

/// What came of looking at a backup, or of making a server of one.
pub struct Looked {
    /// When it was made, for people.
    pub made: String,
    pub files: usize,
    pub projects: usize,
    /// The files that are not as they were written, or could not be put there.
    pub wrong: Vec<String>,
}

fn looked(list: &List, mut wrong: Vec<String>) -> Looked {
    let told = list.told();
    wrong.extend(list.trouble.iter().cloned());
    Looked {
        made: crate::library::day_and_time(list.made),
        files: told.files,
        projects: told.projects,
        wrong,
    }
}

/// Reads all of a backup.
///
/// # Errors
/// When the folder is not one.
pub fn check(from: &Path) -> Result<Looked> {
    let list = List::read(from)?;
    let wrong = list.check(from, &AtomicBool::new(false))?;
    Ok(looked(&list, wrong))
}

/// Makes the folder of a server of a backup. Everybody has to sign in again.
///
/// # Errors
/// When the folder is not a backup or damaged, or there is something in the new one.
pub fn restore(from: &Path, data: &Path) -> Result<Looked> {
    let go_on = AtomicBool::new(false);
    let list = List::read(from)?;
    if fs::read_dir(data).is_ok_and(|mut d| d.next().is_some()) {
        return Err(Error::new("server.not_empty", &[&data.display()]));
    }
    folder(data)?;
    for (name, kept) in &list.files {
        let to = data.join(name);
        if let Some(parent) = to.parent() {
            folder(parent)?;
        }
        let copied = fs::copy(inside(from, name)?, &to).map_err(|e| trouble(&e));
        // what is there now is what counts
        if copied.is_err() || sum(&to, &go_on)?.1 != kept.sha256 {
            return Err(Error::new("server.backup_damaged", &[name]));
        }
    }
    let store = store::Store::open(&data.join(DATABASE))?;
    store.end_all_sessions()?;
    let out = looked(&list, Vec::new());
    store.note(None, "", "restored", &out.made)?;
    Ok(out)
}
