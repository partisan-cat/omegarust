// SPDX-License-Identifier: GPL-3.0-or-later
//! The library: a folder with the TMs, term bases and project templates that any project can use. The files are the
//! usual ones, so that a person can copy, send or keep them like any other; what is known about a TM or a term base is
//! in a small file beside it.
//!
//! How it is arranged comes from OmegaQ's Java version (its `ResourceLibrary`).

mod keeping;
mod template;

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

pub use keeping::{Deed, Event, User, Version};
pub use template::{Made, Making, Pretranslation, SetUp, Template, step_name};

use crate::{
    Error, Language, Result,
    files::{file_name, write_whole},
    project::now,
    queries, screenshots,
    terms::Base,
    tm::Memory,
};

/// How the query sheets of all projects are made.
const QUERIES: &str = "query-sheet.json";
const SCREENSHOTS: &str = "screenshots.json";

/// What the library has.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Kind {
    Tm,
    Terms,
}

impl Kind {
    pub const ALL: [Self; 2] = [Self::Tm, Self::Terms];

    fn folder(self) -> &'static str {
        match self {
            Self::Tm => "tm",
            Self::Terms => "terms",
        }
    }

    /// The ending of new ones.
    fn ending(self) -> &'static str {
        match self {
            Self::Tm => "omegatm",
            Self::Terms => "tsv",
        }
    }

    fn is(self, file: &Path) -> bool {
        match self {
            Self::Tm => file.extension().is_some_and(|e| e == "omegatm"),
            Self::Terms => Base::is_one(file),
        }
    }
}

/// What is known about a TM or a term base, besides what is in it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct About {
    /// The languages, as codes; empty when nobody said them.
    pub source: String,
    pub target: String,
    pub client: String,
    pub subject: String,
    pub domain: String,
    pub description: String,
    /// The project that it was made for.
    pub project: String,
    pub created_by: String,
    /// In milliseconds since 1970.
    pub created_at: i64,
}

impl About {
    /// The two languages.
    ///
    /// # Errors
    /// When nobody said them.
    pub fn languages(&self) -> Result<[Language; 2]> {
        let missing = |_| Error::new("library.say_languages", &[]);
        Ok([
            self.source.parse().map_err(missing)?,
            self.target.parse().map_err(missing)?,
        ])
    }
}

/// A TM or a term base of the library.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Resource {
    pub kind: Kind,
    /// That of its file, without the ending.
    pub name: String,
    pub path: PathBuf,
    pub about: About,
}

impl Resource {
    /// Whether it is for these languages, as far as anybody said for which it is. The country does not matter.
    #[must_use]
    pub fn fits(&self, source: &Language, target: &Language) -> bool {
        let is = |code: &str, l: &Language| {
            code.parse::<Language>()
                .map_or(code.is_empty(), |c| c.same_base(l))
        };
        is(&self.about.source, source) && is(&self.about.target, target)
    }
}

/// The library in a folder. The folder need not be there: it is made with the first thing that goes in.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Library {
    root: PathBuf,
}

/// Where the description of a TM or a term base is.
fn described(path: &Path) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(".json");
    name.into()
}

impl Library {
    #[must_use]
    pub fn new(root: PathBuf) -> Self {
        Self { root }
    }

    #[must_use]
    pub fn root(&self) -> &Path {
        &self.root
    }

    #[must_use]
    pub fn folder(&self, kind: Kind) -> PathBuf {
        self.root.join(kind.folder())
    }

    /// All of a kind, by name. One that somebody put in the folder by hand is there too.
    ///
    /// # Errors
    /// When the folder is there and cannot be read.
    pub fn list(&self, kind: Kind) -> Result<Vec<Resource>> {
        self.in_folder(kind, &self.folder(kind))
    }

    fn in_folder(&self, kind: Kind, folder: &Path) -> Result<Vec<Resource>> {
        let mut out: Vec<Resource> = files_of(folder)?
            .into_iter()
            .filter(|path| kind.is(path))
            .map(|path| Resource {
                kind,
                name: stem(&path),
                about: about(kind, &path),
                path,
            })
            .collect();
        out.sort_by_cached_key(|r| (r.name.to_lowercase(), r.path.clone()));
        Ok(out)
    }

    /// The one of a name, capitals or not: on Windows that is the same file.
    ///
    /// # Errors
    /// As [`Self::list`].
    pub fn find(&self, kind: Kind, name: &str) -> Result<Option<Resource>> {
        let name = file_name(name).to_lowercase();
        let mut all = self.list(kind)?.into_iter();
        Ok(all.find(|r| r.name.to_lowercase() == name))
    }

    /// Makes a new, empty one.
    ///
    /// # Errors
    /// When there is one of that name, or the folder cannot be written.
    pub fn create(
        &self,
        kind: Kind,
        name: &str,
        source: &Language,
        target: &Language,
        about: About,
    ) -> Result<Resource> {
        let name = file_name(name);
        if let Some(there) = self.find(kind, &name)? {
            return Err(Error::new("project.exists", &[&there.path.display()]));
        }
        let folder = self.folder(kind);
        std::fs::create_dir_all(&folder)
            .map_err(|e| Error::new("file.not_written", &[&folder.display(), &e]))?;
        let path = folder.join(format!("{name}.{}", kind.ending()));
        match kind {
            Kind::Tm => Memory::create(&path, &name, source, target).map(|_| ())?,
            Kind::Terms => Base::create(&path)?,
        }
        let about = About {
            source: source.to_string(),
            target: target.to_string(),
            created_at: now(),
            ..about
        };
        let out = Resource {
            kind,
            name,
            path,
            about,
        };
        out.describe()?;
        self.note(&out, Deed::Created, &out.about.created_by, None, "")?;
        Ok(out)
    }

    /// How the query sheets of all projects are made, but for those that have a format of their own; `None`: nobody has
    /// said it yet.
    #[must_use]
    pub fn query_format(&self) -> Option<queries::Format> {
        let bytes = std::fs::read(self.root.join(QUERIES)).ok()?;
        serde_json::from_slice(&bytes).ok()
    }

    /// # Errors
    /// When the folder cannot be written.
    pub fn set_query_format(&self, format: &queries::Format) -> Result<()> {
        let json = serde_json::to_vec_pretty(format).unwrap_or_default();
        write_whole(&self.root.join(QUERIES), &json)
    }

    /// How screenshots find their segments in all projects, but for those that have rules of their own.
    #[must_use]
    pub fn screenshot_rules(&self) -> Option<screenshots::Rules> {
        let bytes = std::fs::read(self.root.join(SCREENSHOTS)).ok()?;
        serde_json::from_slice(&bytes).ok()
    }

    /// # Errors
    /// When the folder cannot be written.
    pub fn set_screenshot_rules(&self, rules: &screenshots::Rules) -> Result<()> {
        let json = serde_json::to_vec_pretty(rules).unwrap_or_default();
        write_whole(&self.root.join(SCREENSHOTS), &json)
    }

    fn templates_folder(&self) -> PathBuf {
        self.root.join("templates")
    }

    /// The templates, by name. A file that is not a template is not among them.
    ///
    /// # Errors
    /// When the folder is there and cannot be read.
    pub fn templates(&self) -> Result<Vec<Template>> {
        let files = files_of(&self.templates_folder())?.into_iter();
        let mut out: Vec<Template> = files
            .filter(|f| f.extension().is_some_and(|e| e == "json"))
            .filter_map(|f| Template::read(&f).ok())
            .collect();
        out.sort_by_cached_key(|t| t.name.to_lowercase());
        Ok(out)
    }

    /// Keeps a template under its name, in the place of one that has it.
    ///
    /// # Errors
    /// When it has no name, or the folder cannot be written.
    pub fn save_template(&self, template: &Template) -> Result<()> {
        if template.name.trim().is_empty() {
            return Err(Error::new("template.no_name", &[]));
        }
        let json = serde_json::to_vec_pretty(template).unwrap_or_default();
        write_whole(&self.template_file(&template.name), &json)
    }

    /// Takes a template away. The projects that were made with it stay as they are.
    ///
    /// # Errors
    /// When its file cannot be deleted.
    pub fn delete_template(&self, name: &str) -> Result<()> {
        let file = self.template_file(name);
        std::fs::remove_file(&file)
            .map_err(|e| Error::new("file.not_written", &[&file.display(), &e]))
    }

    fn template_file(&self, name: &str) -> PathBuf {
        let name = file_name(name);
        self.templates_folder().join(format!("{name}.json"))
    }
}

impl Resource {
    /// Writes down what is known about it.
    ///
    /// # Errors
    /// When the folder cannot be written.
    pub fn describe(&self) -> Result<()> {
        let json = serde_json::to_vec_pretty(&self.about).unwrap_or_default();
        write_whole(&described(&self.path), &json)
    }
}

fn stem(path: &Path) -> String {
    let stem = path.file_stem().unwrap_or_default();
    stem.to_string_lossy().into_owned()
}

/// The files in a folder; none when there is no such folder.
fn files_of(folder: &Path) -> Result<Vec<PathBuf>> {
    let wrong = |e: std::io::Error| Error::new("file.not_read", &[&folder.display(), &e]);
    let all = match std::fs::read_dir(folder) {
        Ok(all) => all,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(wrong(e)),
    };
    let mut out = Vec::new();
    for entry in all {
        let path = entry.map_err(wrong)?.path();
        if path.is_file() {
            out.push(path);
        }
    }
    Ok(out)
}

/// What is known about a file. A TM without a description says itself for which languages it is.
fn about(kind: Kind, path: &Path) -> About {
    let read = std::fs::read(described(path)).ok();
    if let Some(about) = read.and_then(|b| serde_json::from_slice(&b).ok()) {
        return about;
    }
    let mut out = About::default();
    if kind == Kind::Tm
        && let Ok(tm) = Memory::open(path)
    {
        out.source = tm.source_language().to_string();
        out.target = tm.target_language().to_string();
    }
    out
}

/// A name from a pattern: `{project}`, `{lang}` (the target language), `{source}` and `{client}` are replaced. Without
/// a client, the dash that joins it to the rest goes too.
#[must_use]
pub fn name_of(
    pattern: &str,
    project: &str,
    source: &Language,
    target: &Language,
    client: &str,
) -> String {
    let mut pattern = pattern.to_owned();
    if client.trim().is_empty() {
        for joined in ["{client}-", "-{client}", "{client} ", " {client}"] {
            pattern = pattern.replace(joined, "");
        }
    }
    let name = pattern
        .replace("{lang}", target.code())
        .replace("{source}", source.code())
        .replace("{client}", client)
        .replace("{project}", project);
    file_name(&name)
}
