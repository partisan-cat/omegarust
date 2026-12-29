// SPDX-License-Identifier: GPL-3.0-or-later
//! What happens to the TMs and term bases of the library: other names, copies, earlier versions, those that were deleted,
//! who uses them, and what was done to each.
//!
//! What is kept, and when, comes from OmegaQ's Java version (`LocalLibrarySource`, `LibraryLog`, `UsedBy`).

use std::{
    io::Write as _,
    path::{Path, PathBuf},
};

use serde::{Deserialize, Serialize};

use super::{Kind, Library, Resource, about, described, files_of, stem};
use crate::{
    Error, Language, Result,
    files::file_name,
    project::{now, resource_moved, uses_of},
    tm::{
        Memory,
        tmx::{stamp, time},
    },
};

/// So many earlier versions are kept of each.
const VERSIONS: usize = 10;

/// What can be done to a TM or term base.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Deed {
    Created,
    /// Entries of a file came in.
    Added,
    Edited,
    Exported,
    Renamed,
    /// It is a copy of another one.
    Copied,
    Deleted,
    /// It was deleted, and is there again.
    PutBack,
    /// An earlier version is in its place.
    Restored,
}

impl Deed {
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Created => "created",
            Self::Added => "added",
            Self::Edited => "edited",
            Self::Exported => "exported",
            Self::Renamed => "renamed",
            Self::Copied => "copied",
            Self::Deleted => "deleted",
            Self::PutBack => "put_back",
            Self::Restored => "restored",
        }
    }
}

/// A line of the library's log.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Event {
    /// In milliseconds since 1970.
    pub at: i64,
    pub by: String,
    kind: String,
    pub name: String,
    pub deed: Deed,
    /// How many entries it was about.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub entries: Option<usize>,
    /// The other file or name.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub detail: String,
}

/// A copy of a file from before a change.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Version {
    pub path: PathBuf,
    /// In milliseconds since 1970.
    pub at: i64,
    pub size: u64,
}

/// Who uses a TM or term base.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum User {
    Project {
        path: PathBuf,
        languages: Vec<Language>,
    },
    /// By its name.
    Template(String),
}

fn moved(from: &Path, to: &Path) -> Result<()> {
    std::fs::rename(from, to).map_err(|e| Error::new("file.not_written", &[&to.display(), &e]))
}

fn copied(from: &Path, to: &Path) -> Result<()> {
    std::fs::copy(from, to)
        .map(|_| ())
        .map_err(|e| Error::new("file.not_written", &[&to.display(), &e]))
}

fn folder(path: &Path) -> Result<()> {
    std::fs::create_dir_all(path)
        .map_err(|e| Error::new("file.not_written", &[&path.display(), &e]))
}

/// The ending of a file, with its dot.
fn ending(path: &Path) -> String {
    path.extension()
        .map(|e| format!(".{}", e.to_string_lossy()))
        .unwrap_or_default()
}

impl Resource {
    /// Makes sure that nobody has it open, so that its file can be moved.
    fn close_up(&self) -> Result<()> {
        match self.kind {
            Kind::Tm => Memory::close_up(&self.path),
            Kind::Terms => Ok(()),
        }
    }

    fn copy_to(&self, to: &Path) -> Result<()> {
        match self.kind {
            Kind::Tm => Memory::open(&self.path)?.copy_to(to),
            Kind::Terms => copied(&self.path, to),
        }
    }
}

impl Library {
    fn log_file(&self) -> PathBuf {
        self.root.join("events.jsonl")
    }

    /// Writes down what was done.
    ///
    /// # Errors
    /// When the folder cannot be written.
    pub fn note(
        &self,
        r: &Resource,
        deed: Deed,
        by: &str,
        entries: Option<usize>,
        detail: &str,
    ) -> Result<()> {
        let event = Event {
            at: now(),
            by: by.to_owned(),
            kind: r.kind.folder().to_owned(),
            name: r.name.clone(),
            deed,
            entries,
            detail: detail.to_owned(),
        };
        let path = self.log_file();
        let wrong = |e: std::io::Error| Error::new("file.not_written", &[&path.display(), &e]);
        folder(&self.root)?;
        let line = serde_json::to_string(&event).unwrap_or_default() + "\n";
        let mut file = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&path)
            .map_err(wrong)?;
        file.write_all(line.as_bytes()).map_err(wrong)
    }

    /// What was done to one, the last first, also under the names that it had before.
    ///
    /// # Errors
    /// When the log is there and cannot be read. A damaged line is left out.
    pub fn history(&self, r: &Resource) -> Result<Vec<Event>> {
        let path = self.log_file();
        let text = match std::fs::read(&path) {
            Ok(bytes) => String::from_utf8_lossy(&bytes).into_owned(),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(e) => return Err(Error::new("file.not_read", &[&path.display(), &e])),
        };
        let mut name = r.name.to_lowercase();
        let mut out = Vec::new();
        let events = text
            .lines()
            .rev()
            .filter_map(|l| serde_json::from_str::<Event>(l).ok())
            .filter(|e| e.kind == r.kind.folder());
        for e in events {
            let renamed = e.deed == Deed::Renamed && e.detail.to_lowercase() == name;
            if renamed {
                name = e.name.to_lowercase();
            } else if e.name.to_lowercase() != name {
                continue;
            }
            // before this, the name was another one's
            let first = matches!(e.deed, Deed::Created | Deed::Copied);
            out.push(e);
            if first {
                break;
            }
        }
        Ok(out)
    }

    /// Every file of a kind: those in use, their earlier versions, and those that were deleted.
    pub(crate) fn every_file(&self, kind: Kind) -> Result<Vec<PathBuf>> {
        let mut out = Vec::new();
        for folder in [
            self.folder(kind),
            self.versions_folder(kind),
            self.deleted_folder(kind),
        ] {
            out.extend(files_of(&folder)?.into_iter().filter(|f| kind.is(f)));
        }
        Ok(out)
    }

    /// Every file that says something about them.
    pub(crate) fn descriptions(&self) -> Result<Vec<PathBuf>> {
        let mut out = vec![self.log_file()];
        for kind in [Kind::Tm, Kind::Terms] {
            for file in self.every_file(kind)? {
                out.push(described(&file));
            }
        }
        out.retain(|f| f.is_file());
        Ok(out)
    }

    fn versions_folder(&self, kind: Kind) -> PathBuf {
        self.root.join("history").join(kind.folder())
    }

    /// Keeps a copy of one as it is now, before something is done to it that takes entries out or brings many in.
    /// Only the last ten stay.
    ///
    /// # Errors
    /// When it cannot be read or the folder cannot be written.
    pub fn keep(&self, r: &Resource) -> Result<()> {
        let to = self.versions_folder(r.kind);
        folder(&to)?;
        let mut at = now();
        let file = |at| {
            to.join(format!(
                "{} {}{}",
                stem(&r.path),
                stamp(at),
                ending(&r.path)
            ))
        };
        // two in one second
        while file(at).exists() {
            at += 1000;
        }
        r.copy_to(&file(at))?;
        for old in self.versions(r)?.iter().skip(VERSIONS) {
            // if it cannot be deleted now, it can the next time
            let _ = std::fs::remove_file(&old.path);
        }
        Ok(())
    }

    /// The earlier versions of one, the last first.
    ///
    /// # Errors
    /// When their folder is there and cannot be read.
    pub fn versions(&self, r: &Resource) -> Result<Vec<Version>> {
        let name = stem(&r.path).to_lowercase();
        let ending = ending(&r.path).to_lowercase();
        let own = |path: PathBuf| {
            let file = stem(&path);
            let (of, when) = file.rsplit_once(' ')?;
            if of.to_lowercase() != name || self::ending(&path).to_lowercase() != ending {
                return None;
            }
            Some(Version {
                at: time(when)?,
                size: std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0),
                path,
            })
        };
        let files = files_of(&self.versions_folder(r.kind))?.into_iter();
        let mut out: Vec<Version> = files.filter_map(own).collect();
        out.sort_by_key(|v| std::cmp::Reverse(v.at));
        Ok(out)
    }

    /// Puts an earlier version in the place of one, which is kept as an earlier version itself.
    ///
    /// # Errors
    /// When somebody has it open, or a file cannot be written.
    pub fn restore(&self, r: &Resource, version: &Version, by: &str) -> Result<()> {
        r.close_up()?;
        let mut new = r.path.as_os_str().to_owned();
        new.push(".new");
        let new = PathBuf::from(new);
        // first, as the version may be the one that goes when another is kept
        copied(&version.path, &new)?;
        let done = self
            .keep(r)
            .and_then(|()| r.close_up())
            .and_then(|()| moved(&new, &r.path));
        if let Err(e) = done {
            let _ = std::fs::remove_file(&new);
            return Err(e);
        }
        if r.kind == Kind::Tm {
            // it can be from before another name
            Memory::open(&r.path)?.rename(&r.name)?;
        }
        self.note(r, Deed::Restored, by, None, &stamp(version.at))
    }

    /// Gives one another name, also in the templates and in these projects, which must not be open.
    ///
    /// # Errors
    /// When there is one of that name, somebody has it open, or a file cannot be written.
    pub fn rename(
        &self,
        r: &Resource,
        name: &str,
        by: &str,
        projects: &[PathBuf],
    ) -> Result<Resource> {
        if name.trim().is_empty() {
            return Err(Error::new("library.no_name", &[]));
        }
        let name = file_name(name);
        if let Some(there) = self.find(r.kind, &name)?
            && there.path != r.path
        {
            return Err(Error::new("project.exists", &[&there.path.display()]));
        }
        let used = self.users(r, projects);
        r.close_up()?;
        let versions = self.versions(r)?;
        let to = r.path.with_file_name(name.clone() + &ending(&r.path));
        moved(&r.path, &to)?;
        if described(&r.path).is_file() {
            moved(&described(&r.path), &described(&to))?;
        }
        let out = Resource {
            kind: r.kind,
            name: name.clone(),
            path: to,
            about: r.about.clone(),
        };
        if r.kind == Kind::Tm {
            Memory::open(&out.path)?.rename(&name)?;
        }
        for v in versions {
            let file = format!("{name} {}{}", stamp(v.at), ending(&v.path));
            // it is only not found under the new name
            let _ = moved(&v.path, &v.path.with_file_name(file));
        }
        self.note(r, Deed::Renamed, by, None, &name)?;
        for user in used {
            match user {
                User::Project { path, .. } => {
                    resource_moved(&path, r.kind, &r.path, &out.path)?;
                }
                User::Template(template) => {
                    let mut all = self.templates()?;
                    if let Some(t) = all.iter_mut().find(|t| t.name == template) {
                        for used in t.names_mut(r.kind).iter_mut().filter(|n| **n == r.name) {
                            used.clone_from(&name);
                        }
                        self.save_template(t)?;
                    }
                }
            }
        }
        Ok(out)
    }

    /// Makes another one with the same entries.
    ///
    /// # Errors
    /// When there is one of that name, or a file cannot be written.
    pub fn copy(&self, r: &Resource, name: &str, by: &str) -> Result<Resource> {
        if name.trim().is_empty() {
            return Err(Error::new("library.no_name", &[]));
        }
        let name = file_name(name);
        if let Some(there) = self.find(r.kind, &name)? {
            return Err(Error::new("project.exists", &[&there.path.display()]));
        }
        let path = self.folder(r.kind).join(name.clone() + &ending(&r.path));
        r.copy_to(&path)?;
        let mut about = r.about.clone();
        by.clone_into(&mut about.created_by);
        about.created_at = now();
        let out = Resource {
            kind: r.kind,
            name,
            path,
            about,
        };
        if out.kind == Kind::Tm {
            Memory::open(&out.path)?.rename(&out.name)?;
        }
        out.describe()?;
        self.note(&out, Deed::Copied, by, None, &r.name)?;
        Ok(out)
    }

    fn deleted_folder(&self, kind: Kind) -> PathBuf {
        self.root.join("deleted").join(kind.folder())
    }

    /// Takes one out of the library. Its file stays in the library's folder until [`Self::delete_for_good`].
    ///
    /// # Errors
    /// When somebody has it open, or its file cannot be moved.
    pub fn delete(&self, r: &Resource, by: &str) -> Result<()> {
        r.close_up()?;
        let folder_to = self.deleted_folder(r.kind);
        folder(&folder_to)?;
        let file = |n: usize| {
            let name = match n {
                1 => r.name.clone(),
                n => format!("{} ({n})", r.name),
            };
            folder_to.join(name + &ending(&r.path))
        };
        let to = (1..).map(file).find(|f| !f.exists()).unwrap_or_default();
        moved(&r.path, &to)?;
        let about = described(&r.path);
        if about.is_file() {
            moved(&about, &described(&to))?;
        }
        self.note(r, Deed::Deleted, by, None, "")
    }

    /// Those that were deleted and are still there.
    ///
    /// # Errors
    /// When their folder is there and cannot be read.
    pub fn deleted(&self, kind: Kind) -> Result<Vec<Resource>> {
        self.in_folder(kind, &self.deleted_folder(kind))
    }

    /// Puts a deleted one back.
    ///
    /// # Errors
    /// When there is one of its name again, or its file cannot be moved.
    pub fn put_back(&self, r: &Resource, by: &str) -> Result<Resource> {
        if let Some(there) = self.find(r.kind, &r.name)? {
            return Err(Error::new("project.exists", &[&there.path.display()]));
        }
        folder(&self.folder(r.kind))?;
        let to = self.folder(r.kind).join(r.name.clone() + &ending(&r.path));
        moved(&r.path, &to)?;
        let out = Resource {
            path: to,
            ..r.clone()
        };
        let old = described(&r.path);
        if old.is_file() {
            moved(&old, &described(&out.path))?;
        }
        self.note(&out, Deed::PutBack, by, None, "")?;
        Ok(out)
    }

    /// Deletes the file of a deleted one.
    ///
    /// # Errors
    /// When it is not a deleted one or cannot be deleted.
    pub fn delete_for_good(&self, r: &Resource) -> Result<()> {
        let gone = self.deleted_folder(r.kind);
        if r.path.parent() != Some(&*gone) {
            return Err(Error::new("library.missing", &[&r.name]));
        }
        std::fs::remove_file(&r.path)
            .map_err(|e| Error::new("file.not_written", &[&r.path.display(), &e]))?;
        // the description of nothing does no harm
        let _ = std::fs::remove_file(described(&r.path));
        Ok(())
    }

    /// Which of these projects, and which templates, use one. A project that cannot be read, or that somebody has open, is
    /// left out: the one that is open here says it itself ([`Project::uses`](crate::project::Project::uses)).
    #[must_use]
    pub fn users(&self, r: &Resource, projects: &[PathBuf]) -> Vec<User> {
        let mut out = Vec::new();
        for path in projects {
            let languages = uses_of(path, r.kind, &r.path).unwrap_or_default();
            if !languages.is_empty() {
                let path = path.clone();
                out.push(User::Project { path, languages });
            }
        }
        let templates = self.templates().unwrap_or_default().into_iter();
        out.extend(
            templates
                .filter(|t| t.names(r.kind).contains(&r.name))
                .map(|t| User::Template(t.name)),
        );
        out
    }

    /// Puts a file in the library as it is: a TM of `OmegaQ`, or a term base. A TMX goes into a new TM instead
    /// ([`Self::create`]).
    ///
    /// # Errors
    /// When there is one of that name, or the file is not one of that kind.
    pub fn bring(&self, kind: Kind, file: &Path, name: &str, by: &str) -> Result<Resource> {
        if !kind.is(file) {
            return Err(Error::new("library.not_one", &[&file.display()]));
        }
        let from = Resource {
            kind,
            name: stem(file),
            path: file.to_owned(),
            about: about(kind, file),
        };
        folder(&self.folder(kind))?;
        let out = self.copy(&from, name, by)?;
        Ok(out)
    }
}
