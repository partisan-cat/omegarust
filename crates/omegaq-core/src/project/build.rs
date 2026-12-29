// SPDX-License-Identifier: GPL-3.0-or-later
//! What a manager does to the documents and languages of a project that is on a server, and what there is to know about
//! them. The server does it in its project; copies see that the project has changed and are fetched again.

use std::collections::{HashMap, HashSet};

use super::{Choices, DocumentId, Project, SegmentId, Update, slices::Slice};
use crate::{
    Error, Language, Result,
    wire::{Build, Built, InLanguage, Inventory, Looked, NewVersion, Updates},
};

/// The files that somebody has sent, by the names that the server gave them.
pub type Files = HashMap<String, Vec<u8>>;

/// The most slices of a document.
const SLICES: usize = 500;

fn file<'a>(files: &'a Files, arrival: &str) -> Result<&'a [u8]> {
    let found = files.get(arrival).map(Vec::as_slice);
    found.ok_or_else(|| Error::new("server.no_arrival", &[]))
}

/// A name for a document that somebody on another computer has given.
fn named(name: &str) -> Result<&str> {
    let name = name.trim();
    if super::home::can_be(name) && name.chars().count() <= 255 {
        Ok(name)
    } else {
        Err(Error::new("document.bad_name", &[&name]))
    }
}

impl Project {
    /// All of the languages, or none.
    ///
    /// # Errors
    /// As [`Self::add_language`]. The project is then as it was.
    pub fn add_languages(&mut self, all: &[Language]) -> Result<Vec<super::NewLanguage>> {
        let before = self.targets.len();
        let done = self.together(|p| all.iter().map(|l| p.add_language(l)).collect());
        if done.is_err() {
            self.targets.truncate(before);
        }
        done
    }

    /// How far every document is in every language, what was taken out, and which earlier versions there are.
    ///
    /// # Errors
    /// When the file cannot be read.
    pub fn inventory(&self) -> Result<Inventory> {
        let mut out = Inventory::default();
        for language in self.targets() {
            let mut stands: Vec<_> = self.stands(language)?.into_iter().collect();
            let mut words: Vec<_> = self.words_in(language)?.into_iter().collect();
            stands.sort_by_key(|(id, _)| *id);
            words.sort_unstable();
            out.languages.push(InLanguage {
                language: language.clone(),
                stands,
                words,
            });
        }
        for d in self.documents()? {
            let versions = self.versions(d.id)?;
            if !versions.is_empty() {
                out.versions.push((d.id, versions));
            }
            out.documents.push((d.id, d.name));
        }
        out.removed = self.removed_documents()?;
        out.slices = self.slices()?.into_iter().collect();
        out.slices.sort_by_key(|(id, _)| *id);
        Ok(out)
    }

    fn read_version(
        &mut self,
        new: &NewVersion,
        choices: &Choices,
        files: &Files,
    ) -> Result<Update> {
        let kept;
        let (name, bytes) = match new.version {
            Some(version) => {
                kept = self.version_file(new.document, version)?;
                let all = self.documents()?.into_iter();
                let own = all
                    .map(|d| (d.id, d.name))
                    .find(|(id, _)| *id == new.document);
                let own = own.ok_or_else(|| Error::new("document.missing", &[]))?;
                (own.1, kept.as_slice())
            }
            None => (named(&new.name)?.to_owned(), file(files, &new.arrival)?),
        };
        self.read_update(new.document, &name, bytes, new.how.as_ref(), choices)
    }

    /// What new versions of documents would change; for each of them, or why not.
    pub fn look_at_updates(&mut self, updates: &Updates, files: &Files) -> Vec<Result<Looked>> {
        let mut seen = HashSet::new();
        let one = |new: &NewVersion| {
            if !seen.insert(new.document) {
                return Err(Error::new("update.twice", &[]));
            }
            Ok(self.read_version(new, &updates.choices, files)?.looked())
        };
        updates.files.iter().map(one).collect()
    }

    /// The same as a table for Excel, of those that can be taken.
    ///
    /// # Errors
    /// When the file cannot be read.
    pub fn report_on_updates(&mut self, updates: &Updates, files: &Files) -> Result<String> {
        let mut all = Vec::new();
        for new in &updates.files {
            let read = self.read_version(new, &updates.choices, files);
            all.extend(read.ok().filter(Update::is_ready));
        }
        self.update_report(&all.iter().collect::<Vec<_>>())
    }

    /// Does what a manager wants: all of it, or nothing.
    ///
    /// # Errors
    /// When it cannot be done. The project is then as it was.
    pub fn build(&mut self, build: &Build, files: &Files) -> Result<Built> {
        let mut out = Built::default();
        match build {
            Build::Add { files: new } => {
                self.together(|p| {
                    for f in new {
                        let bytes = file(files, &f.arrival)?;
                        let name = named(&f.name)?;
                        let added = p.add_document(name, bytes, &f.options, &f.cutting)?;
                        out.documents.push(added.id);
                    }
                    Ok(())
                })?;
            }
            Build::Update(updates) => {
                let mut to_do: Vec<(Language, Vec<SegmentId>)> = Vec::new();
                let mut seen = HashSet::new();
                self.together(|p| {
                    for new in &updates.files {
                        if !seen.insert(new.document) {
                            return Err(Error::new("update.twice", &[]));
                        }
                        let read = p.read_version(new, &updates.choices, files)?;
                        let done = p.update_document(&read, &updates.choices)?;
                        out.documents.push(new.document);
                        for (language, mut segments) in done.to_do {
                            match to_do.iter_mut().find(|(l, _)| *l == language) {
                                Some((_, all)) => all.append(&mut segments),
                                None => to_do.push((language, segments)),
                            }
                        }
                    }
                    Ok(())
                })?;
                out.to_do = to_do;
            }
            Build::Languages { all } => {
                let added = self.add_languages(all)?;
                out.languages = added
                    .into_iter()
                    .map(|l| (l.language, l.translations))
                    .collect();
            }
            Build::Rename { document, name } => self.rename_document(*document, named(name)?)?,
            Build::Remove { document } => self.remove_document(*document)?,
            Build::PutBack { document } => self.put_back_document(*document)?,
            Build::Delete { document } => self.delete_document(*document)?,
            Build::DeleteVersion { document, version } => {
                self.delete_version(*document, *version)?;
            }
            Build::Slices { document, slices } => self.cut_there(*document, slices)?,
            Build::Marks { documents, rules } => {
                self.has_documents(documents)?;
                self.together(|p| documents.iter().try_for_each(|d| p.set_marks(*d, rules)))?;
                out.documents.clone_from(documents);
            }
            Build::TakeOut {
                documents,
                only_count,
            } => {
                self.has_documents(documents)?;
                out.taken_out = self.take_out_of(documents, *only_count)?;
            }
        }
        Ok(out)
    }

    fn has_documents(&self, these: &[DocumentId]) -> Result<()> {
        let all = self.documents()?;
        if these.iter().all(|id| all.iter().any(|d| d.id == *id)) {
            Ok(())
        } else {
            Err(Error::new("document.missing", &[]))
        }
    }

    fn cut_there(&mut self, document: DocumentId, slices: &[Slice]) -> Result<()> {
        let mut names = HashSet::new();
        let fits = |s: &Slice| {
            let n = s.name.chars().count();
            (1..=50).contains(&n) && !s.name.contains(char::is_control)
        };
        let mut all = slices.iter();
        if slices.len() > SLICES || !all.all(|s| fits(s) && names.insert(&s.name)) {
            return Err(Error::new("server.odd_slices", &[]));
        }
        if !self.documents()?.iter().any(|d| d.id == document) {
            return Err(Error::new("document.missing", &[]));
        }
        let Some(any) = self.targets().next().cloned() else {
            return Ok(());
        };
        // who works on one is said in the team
        let slices = slices.iter().map(|s| Slice {
            people: std::collections::BTreeMap::new(),
            ..s.clone()
        });
        let slicing = self.slicing_by(document, &any, slices.collect())?;
        if slicing.parts.len() != names.len().max(1) && names.len() > 1 {
            // not in the order of the document, or not at paragraphs of it
            return Err(Error::new("server.odd_slices", &[]));
        }
        self.set_slicing(document, &slicing)
    }
}

impl Update {
    /// What there is to know about it before it is taken.
    #[must_use]
    pub fn looked(&self) -> Looked {
        Looked {
            document: self.document,
            findings: self.findings.clone(),
            ready: self.is_ready(),
            same: self.is_same(),
            options: self.options().clone(),
            sums: self
                .languages()
                .map(|l| (l.clone(), self.sums(l)))
                .collect(),
        }
    }
}
