// SPDX-License-Identifier: GPL-3.0-or-later
//! TMs and term bases of this computer that go to a server.

use std::path::{Path, PathBuf};

use omegaq_core::{
    Error, Language, Result,
    terms::{ENDINGS, import::is_list},
    tm::{Memory, tmx},
    wire::{Brought, Linked, Resource, Sort},
};

use super::Server;

/// A TM or a term base of this computer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Own {
    pub file: PathBuf,
    pub sort: Sort,
    /// As the server knows the format.
    format: &'static str,
    /// Which languages it is for, if it says so itself.
    pub languages: Option<[Language; 2]>,
}

impl Own {
    /// What a file is.
    ///
    /// # Errors
    /// When it is neither a TM nor a term base, or it cannot be read.
    pub fn of(file: &Path) -> Result<Self> {
        let ending = file.extension().unwrap_or_default().to_string_lossy();
        let ending = ending.to_lowercase();
        let (sort, format, languages) = match ending.as_str() {
            "omegatm" => {
                let tm = Memory::open(file)?;
                let languages = [tm.source_language().clone(), tm.target_language().clone()];
                (Sort::Tm, "omegatm", Some(languages))
            }
            "tmx" => {
                let from = std::fs::File::open(file);
                let from = from.map_err(|e| Error::new("file.not_read", &[&file.display(), &e]))?;
                let (source, targets) = tmx::languages(from)?;
                // with several, the person says which one
                let only = match &targets[..] {
                    [one] => source.parse().ok().zip(one.parse().ok()),
                    _ => None,
                };
                (Sort::Tm, "tmx", only.map(|(s, t)| [s, t]))
            }
            e if ENDINGS.contains(&e) || e == "xlsx" || e == "xlsm" => {
                if is_list(file)? {
                    return Err(Error::new("server.list_first", &[&file.display()]));
                }
                let format = match e {
                    "csv" => "csv",
                    "tbx" => "tbx",
                    _ => "tsv",
                };
                (Sort::Terms, format, None)
            }
            _ => return Err(Error::new("server.no_tm_file", &[&file.display()])),
        };
        Ok(Self {
            file: file.to_owned(),
            sort,
            format,
            languages,
        })
    }

    /// What it is called, unless somebody says something else.
    #[must_use]
    pub fn name(&self) -> String {
        let stem = self.file.file_stem().unwrap_or_default();
        stem.to_string_lossy().into_owned()
    }
}

impl Server {
    /// Puts the entries of a file in a TM or term base of the server.
    ///
    /// # Errors
    /// When the file cannot be read, or the server is away or says no.
    pub fn bring(&self, own: &Own, to: i64) -> Result<Brought> {
        let path = format!("/library/{to}/bring/{}", own.format);
        if own.format != "omegatm" {
            return self.send_file(&path, &own.file);
        }
        // whole, also what is still in its journal
        let name = format!("omegaq-{}-{to}.omegatm", std::process::id());
        let copy = std::env::temp_dir().join(name);
        let _ = std::fs::remove_file(&copy);
        let sent = Memory::open(&own.file)?
            .copy_to(&copy)
            .and_then(|()| self.send_file(&path, &copy));
        let _ = std::fs::remove_file(&copy);
        sent
    }

    /// Makes a TM or term base of the server out of one of this computer.
    ///
    /// # Errors
    /// As [`Self::bring`], or when the server has one of that name.
    pub fn put_there(
        &self,
        own: &Own,
        name: &str,
        [source, target]: &[Language; 2],
    ) -> Result<(Resource, Brought)> {
        let new = Resource {
            sort: own.sort,
            name: name.to_owned(),
            source: source.code().to_owned(),
            target: target.code().to_owned(),
            ..Resource::default()
        };
        let made: Resource = self.post("/library", &new)?;
        match self.bring(own, made.id) {
            Ok(brought) => Ok((made, brought)),
            Err(e) => {
                // nothing is left of it
                let _ = self.delete(&format!("/library/{}", made.id));
                Err(e)
            }
        }
    }

    /// Lets a project of the server use, for a language, what it uses on this computer (`true`: it is written). What the
    /// server has under the same name and for the same languages is used as it is there; the others are brought. How
    /// many there are, and why some are not.
    ///
    /// # Errors
    /// When the server is away or says no to the project.
    pub fn put_uses(
        &self,
        project: i64,
        [source, target]: &[Language; 2],
        files: &[(PathBuf, bool)],
    ) -> Result<(usize, Vec<Error>)> {
        let mut there: Vec<Resource> = self.get("/library")?;
        let (mut n, mut errors) = (0, Vec::new());
        for (file, writes) in files {
            let done = Own::of(file).and_then(|own| {
                let name = own.name();
                let same = |r: &&Resource| {
                    r.sort == own.sort && r.name.to_lowercase() == name.to_lowercase()
                };
                let r = if let Some(known) = there.iter().find(same) {
                    known.clone()
                } else {
                    let languages = [source.clone(), target.clone()];
                    self.put_there(&own, &name, &languages)?.0
                };
                self.link(project, target, r.id, *writes)?;
                Ok(r)
            });
            match done {
                Ok(r) => {
                    n += 1;
                    there.push(r);
                }
                Err(e) => errors.push(e),
            }
        }
        Ok((n, errors))
    }

    /// Lets a project use a TM or term base for a language, or says anew whether it is written.
    ///
    /// # Errors
    /// When the server is away or says no.
    pub fn link(
        &self,
        project: i64,
        language: &Language,
        id: i64,
        writes: bool,
    ) -> Result<Vec<Linked>> {
        let path = format!(
            "/projects/{project}/languages/{}/library/{id}",
            language.code()
        );
        let asked = Linked {
            writes,
            ..Linked::default()
        };
        self.put(&path, &asked)
    }
}
