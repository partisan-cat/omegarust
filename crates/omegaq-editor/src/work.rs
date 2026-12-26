// SPDX-License-Identifier: GPL-3.0-or-later
//! The open project as the editor sees it: one document in one language, and what is done to its segments. No windows
//! here, so that it can be tested.

use std::{
    collections::BTreeSet,
    path::{Path, PathBuf},
};

use omegaq_core::{
    Error, Language, Result, TagCheck, Text,
    formats::{
        Format, Mark, Options,
        marks::{READY, found},
        read_file,
    },
    project::{
        Attached, Cutting, Document, Origin, Overwrite, Own, Project, Segment, SegmentId, TooLong,
        Unconfirmed, context, entry,
    },
    pseudo::Pseudo,
    tm::{Entry, Fill, Wanted, shelf::memories_of},
    workflow::{Order, Role, Step},
};

/// A document to put in a project.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Incoming {
    pub path: PathBuf,
    pub options: Options,
    pub cutting: Cutting,
}

/// What a file says about itself before it is in a project.
#[derive(Clone, Debug)]
pub struct Facts {
    pub format: Format,
    /// As it seems to want to be read.
    pub options: Options,
    pub source: Option<Language>,
    pub target: Option<Language>,
    /// How often each ready-made rule finds something in its texts.
    pub found: [usize; READY.len()],
    /// It is a table with a column for each language.
    pub is_table: bool,
}

/// Segments whose translation is another one than the matches know.
#[derive(Debug, Default)]
struct Pending {
    /// Any of the document, and there may be other segments than before.
    whole: bool,
    segments: BTreeSet<SegmentId>,
    confirmed: BTreeSet<SegmentId>,
}

/// What the matches must be told: see [`omegaq_core::tm::Shelf::changed`].
#[derive(Debug)]
pub struct Changes {
    pub whole: Option<String>,
    pub segments: Vec<(SegmentId, Option<Entry>)>,
    /// These go into the TMs.
    pub confirmed: Vec<Entry>,
}

pub struct Work {
    project: Project,
    path: PathBuf,
    documents: Vec<Document>,
    document: usize,
    language: Language,
    pub role: Role,
    segments: Vec<Segment>,
    faces: bool,
    pending: Pending,
}

/// The files that a pseudo-translation wrote.
#[derive(Debug)]
pub struct Made {
    pub folder: PathBuf,
    pub files: usize,
    pub too_long: Vec<TooLong>,
}

/// How far the document is.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Progress {
    pub segments: usize,
    pub translated: usize,
    /// By the step of the role that works.
    pub confirmed: usize,
    pub drafts: usize,
}

/// What a command on several segments did.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Done {
    pub changed: usize,
    /// They were already so.
    pub already: usize,
    /// Locked, confirmed by a later step, or without a translation.
    pub left: usize,
}

impl Work {
    pub fn open(path: &Path, person: &str) -> Result<Self> {
        Self::with(Project::open(path, person)?, path)
    }

    /// A new project with its documents. When one cannot be read, there is no project either.
    pub fn create(
        path: &Path,
        name: &str,
        source: &Language,
        targets: &[Language],
        person: &str,
        files: &[Incoming],
    ) -> Result<Self> {
        let mut project = Project::create(path, name, source, targets, person)?;
        if let Err(e) = add(&mut project, files) {
            drop(project);
            std::fs::remove_file(path)?;
            return Err(e);
        }
        Self::with(project, path)
    }

    fn with(project: Project, path: &Path) -> Result<Self> {
        let language = project
            .targets()
            .next()
            .cloned()
            .ok_or_else(|| Error::new("project.no_target", &[]))?;
        let mut out = Self {
            documents: project.documents()?,
            project,
            path: path.to_owned(),
            document: 0,
            language,
            role: Role::Works(Step::Translator),
            segments: Vec::new(),
            faces: false,
            pending: Pending::default(),
        };
        out.reload()?;
        out.pending = Pending::default();
        Ok(out)
    }

    pub fn add_documents(&mut self, files: &[Incoming]) -> Result<()> {
        add(&mut self.project, files)?;
        self.documents = self.project.documents()?;
        self.document = self.documents.len().saturating_sub(files.len());
        self.reload()
    }

    /// Everything into the project file itself; see [`Project::settle`].
    pub fn settle(&self) -> Result<()> {
        self.project.settle()
    }

    pub fn name(&self) -> &str {
        self.project.name()
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn source_language(&self) -> &Language {
        self.project.source()
    }

    pub fn languages(&self) -> Vec<Language> {
        self.project.targets().cloned().collect()
    }

    pub fn language(&self) -> &Language {
        &self.language
    }

    pub fn documents(&self) -> &[Document] {
        &self.documents
    }

    pub fn document(&self) -> Option<&Document> {
        self.documents.get(self.document)
    }

    pub fn show(&mut self, document: usize, language: Language) -> Result<()> {
        if document < self.documents.len() {
            self.document = document;
        }
        self.language = language;
        self.reload()?;
        self.pending = Pending::default();
        Ok(())
    }

    pub fn document_index(&self) -> usize {
        self.document
    }

    fn reload(&mut self) -> Result<()> {
        self.pending.whole = true;
        self.segments = match self.documents.get(self.document) {
            Some(d) => self.project.segments(d.id, &self.language)?,
            None => Vec::new(),
        };
        self.faces = match self.documents.get(self.document) {
            Some(d) => d.format.has_faces(&self.project.options(d.id)?),
            None => false,
        };
        Ok(())
    }

    /// Whether a translation of this document can have bold and the like where the source has none.
    pub fn has_faces(&self) -> bool {
        self.faces
    }

    pub fn segments(&self) -> &[Segment] {
        &self.segments
    }

    pub fn get(&self, row: usize) -> Option<&Segment> {
        self.segments.get(row)
    }

    pub fn row_of(&self, id: SegmentId) -> Option<usize> {
        self.segments.iter().position(|s| s.id == id)
    }

    /// Reads some rows again. When there may be more or fewer rows than before, all.
    fn refresh(&mut self, rows: &[usize]) -> Result<()> {
        // a PO header can change how many plural forms there are
        if rows.len() > 50 || rows.iter().any(|&r| self.is_header(r)) {
            return self.reload();
        }
        for &row in rows {
            if let Some(s) = self.segments.get_mut(row) {
                self.pending.segments.insert(s.id);
                *s = self.project.segment(s.id, &self.language)?;
            }
        }
        Ok(())
    }

    fn is_header(&self, row: usize) -> bool {
        self.get(row).is_some_and(|s| s.header)
    }

    /// Why the text of a row cannot be changed now, if so.
    pub fn why_not(&self, row: usize) -> Option<Error> {
        let s = self.get(row)?;
        if s.locked {
            return Some(Error::new("segment.locked", &[]));
        }
        s.confirmations()
            .may_change(self.role)
            .err()
            .map(Into::into)
    }

    /// What is wrong with the tags of a row that has a translation.
    pub fn tags(&self, row: usize) -> TagCheck {
        match self.get(row) {
            Some(s) => match s.target() {
                Some(t) if !t.is_empty() => t.check_tags_in(&s.source, self.faces),
                _ => TagCheck::default(),
            },
            None => TagCheck::default(),
        }
    }

    pub fn keep_draft(&mut self, row: usize, text: &Text) -> Result<()> {
        let Some(id) = self.get(row).map(|s| s.id) else {
            return Ok(());
        };
        self.project
            .keep_draft(id, &self.language, self.role, text)?;
        self.refresh(&[row])
    }

    /// Confirms the open segment with the text in its box.
    pub fn confirm(&mut self, row: usize, text: &Text) -> Result<()> {
        let Some(id) = self.get(row).map(|s| s.id) else {
            return Ok(());
        };
        self.project
            .confirm(id, &self.language, self.role, Order::SameTime, Some(text))?;
        self.pending.confirmed.insert(id);
        self.refresh(&[row])
    }

    fn step(&self) -> Option<Step> {
        match self.role {
            Role::Works(step) => Some(step),
            Role::Lqa => None,
        }
    }

    /// Does something to those rows that can take it, as one change.
    fn on_rows(
        &mut self,
        rows: &[usize],
        already: impl Fn(&Segment) -> bool,
        possible: impl Fn(&Segment) -> bool,
        change: impl Fn(&mut Project, &Segment, &Language, Role) -> Result<()>,
    ) -> Result<Done> {
        let mut done = Done::default();
        let mut todo = Vec::new();
        for &row in rows {
            match self.get(row) {
                Some(s) if already(s) => done.already += 1,
                Some(s) if possible(s) => todo.push(row),
                Some(_) => done.left += 1,
                None => {}
            }
        }
        done.changed = todo.len();
        let (role, language) = (self.role, self.language.clone());
        let segments = &self.segments;
        self.project.together(|p| {
            for s in todo.iter().filter_map(|&r| segments.get(r)) {
                change(p, s, &language, role)?;
            }
            Ok(())
        })?;
        self.refresh(&todo)?;
        Ok(done)
    }

    fn open_to(role: Role) -> impl Fn(&Segment) -> bool {
        move |s| !s.locked && s.confirmations().may_change(role).is_ok()
    }

    /// Confirms each row that has a text.
    pub fn confirm_rows(&mut self, rows: &[usize]) -> Result<Done> {
        let Some(step) = self.step() else {
            return Err(omegaq_core::workflow::Refused::LqaOnlyRecords.into());
        };
        let open = Self::open_to(self.role);
        let ids: Vec<SegmentId> = rows
            .iter()
            .filter_map(|&r| self.get(r))
            .map(|s| s.id)
            .collect();
        let done = self.on_rows(
            rows,
            |s| s.confirmations().has(step) && s.draft.is_none(),
            |s| open(s) && s.target().is_some_and(|t| !t.is_blank()),
            |p, s, l, role| p.confirm(s.id, l, role, Order::SameTime, None),
        )?;
        self.pending.confirmed.extend(ids);
        Ok(done)
    }

    pub fn take_back(&mut self, rows: &[usize]) -> Result<Done> {
        let Some(step) = self.step() else {
            return Err(omegaq_core::workflow::Refused::LqaOnlyRecords.into());
        };
        let open = Self::open_to(self.role);
        self.on_rows(
            rows,
            |s| !s.confirmations().has(step),
            open,
            |p, s, l, role| p.take_back(s.id, l, role),
        )
    }

    /// The source as the translation; not confirmed.
    pub fn copy_source(&mut self, rows: &[usize]) -> Result<Done> {
        let open = Self::open_to(self.role);
        self.on_rows(
            rows,
            |s| s.draft.is_none() && s.translation.as_ref() == Some(&s.source),
            open,
            |p, s, l, role| p.register(s.id, l, role, Some(&s.source), Origin::Program),
        )
    }

    pub fn clear(&mut self, rows: &[usize]) -> Result<Done> {
        let open = Self::open_to(self.role);
        self.on_rows(
            rows,
            |s| s.target().is_none(),
            open,
            |p, s, l, role| p.register(s.id, l, role, None, Origin::Typed),
        )
    }

    /// Back to the registered text.
    pub fn discard_draft(&mut self, row: usize) -> Result<bool> {
        let Some(s) = self.get(row).filter(|s| s.draft.is_some()) else {
            return Ok(false);
        };
        let (id, text) = (s.id, s.translation.clone());
        self.project
            .register(id, &self.language, self.role, text.as_ref(), Origin::Typed)?;
        self.refresh(&[row])?;
        Ok(true)
    }

    /// Locks the rows; unlocks them if all are locked. Says which of the two.
    pub fn lock(&mut self, rows: &[usize]) -> Result<(bool, Done)> {
        let lock = rows.iter().filter_map(|&r| self.get(r)).any(|s| !s.locked);
        let done = self.on_rows(
            rows,
            |s| s.locked == lock,
            |_| true,
            |p, s, l, _| p.set_locked(s.id, l, lock),
        )?;
        Ok((lock, done))
    }

    /// Joins a row with the next one. Gives the row of the new segment.
    pub fn join(&mut self, row: usize) -> Result<usize> {
        let Some(id) = self.get(row).map(|s| s.id) else {
            return Ok(row);
        };
        self.project.join(id, &self.language, self.role)?;
        self.reload()?;
        Ok(row)
    }

    /// Splits a row at a place of its source.
    pub fn split(&mut self, row: usize, at: usize) -> Result<()> {
        let Some(id) = self.get(row).map(|s| s.id) else {
            return Ok(());
        };
        self.project.split(id, &self.language, self.role, at)?;
        self.reload()
    }

    /// Takes the last change back. Gives the row to show; `None` when there was nothing to take back.
    pub fn undo(&mut self) -> Result<Option<usize>> {
        let Some(id) = self.project.undo()? else {
            return Ok(None);
        };
        self.reload()?;
        Ok(Some(self.row_of(id).unwrap_or_default()))
    }

    /// The next row that still waits for the role's confirmation, round the document. The open one if there is none.
    pub fn next_unconfirmed(&self, from: usize) -> Option<usize> {
        let waits = |s: &Segment| {
            !s.locked
                && match self.step() {
                    Some(step) => !s.confirmations().has(step),
                    None => s.confirmed.iter().all(Option::is_none),
                }
        };
        let n = self.segments.len();
        (1..=n)
            .map(|i| (from + i) % n)
            .find(|&r| self.get(r).is_some_and(waits))
    }

    pub fn progress(&self) -> Progress {
        let mut out = Progress {
            segments: self.segments.len(),
            ..Progress::default()
        };
        for s in &self.segments {
            out.translated += usize::from(s.translation.is_some());
            out.drafts += usize::from(s.draft.is_some());
            let done = match self.step() {
                Some(step) => s.confirmations().has(step),
                None => s.confirmed.iter().any(Option::is_some),
            };
            out.confirmed += usize::from(done);
        }
        out
    }

    /// The last step somebody confirmed anything at in this document, or the role's: with it, a segment is complete.
    pub fn last_step(&self) -> usize {
        let used = self
            .segments
            .iter()
            .filter_map(|s| s.confirmed.iter().rposition(Option::is_some));
        used.max()
            .unwrap_or_default()
            .max(self.step().map_or(0, |s| s as usize))
    }

    pub fn comments(&self, row: usize) -> Vec<omegaq_core::project::Comment> {
        self.get(row)
            .and_then(|s| self.project.comments(s.id, &self.language).ok())
            .unwrap_or_default()
    }

    pub fn comment(&mut self, row: usize, text: &str) -> Result<()> {
        match self.get(row).map(|s| s.id) {
            Some(id) => self.project.comment(id, &self.language, text),
            None => Ok(()),
        }
    }

    pub fn history(&self, row: usize) -> Vec<omegaq_core::project::Event> {
        self.get(row)
            .and_then(|s| self.project.history(s.id, &self.language).ok())
            .unwrap_or_default()
    }

    /// The translation that the file had and the row did not get: because its source changed, or because it was not
    /// clear which part of it was this row's.
    pub fn file_text(&self, row: usize) -> Option<Text> {
        let s = self.get(row)?;
        if s.origin.is_some() {
            return None;
        }
        self.project.file_translation(s.unit, &self.language).ok()?
    }

    /// How many segments have no translation at all.
    pub fn empty(&self) -> usize {
        let none = |s: &&Segment| s.target().is_none_or(Text::is_empty);
        self.segments.iter().filter(none).count()
    }

    /// How many translations nobody has confirmed, besides those that came with the file and are still as they were.
    pub fn not_confirmed(&self) -> usize {
        let new = |s: &&Segment| {
            let old = s.origin == Some(Origin::File) && s.draft.is_none();
            let confirmed = s.draft.is_none() && s.confirmed.iter().any(Option::is_some);
            s.target().is_some_and(|t| !t.is_empty()) && !old && !confirmed
        };
        self.segments.iter().filter(new).count()
    }

    /// Where the translated document goes when nobody says: a folder for the language, beside the project.
    pub fn export_path(&self) -> Option<PathBuf> {
        let folder = self.path.parent()?.join(self.language.code());
        Some(folder.join(&self.document()?.name))
    }

    /// Writes the translated document, whole or not at all.
    pub fn export(&self, to: &Path, unconfirmed: Unconfirmed) -> Result<()> {
        let Some(document) = self.document() else {
            return Ok(());
        };
        let bytes = self
            .project
            .export(document.id, &self.language, unconfirmed)?;
        write_whole(to, &bytes)
    }

    /// Where a table with all languages goes; `None` when the document has no place for them.
    pub fn export_all_path(&self) -> Option<PathBuf> {
        let document = self.document()?;
        if !self.project.holds_all(document.id).ok()? {
            return None;
        }
        let name = Path::new(&document.name);
        let codes: Vec<&str> = self.project.targets().map(Language::code).collect();
        let name = format!(
            "{} - {}.{}",
            name.file_stem()?.to_string_lossy(),
            codes.join(" "),
            name.extension()?.to_string_lossy()
        );
        Some(self.path.parent()?.join(name))
    }

    /// Writes the document with the translations into every language of the project.
    pub fn export_all(&self, to: &Path, unconfirmed: Unconfirmed) -> Result<()> {
        let Some(document) = self.document() else {
            return Ok(());
        };
        let bytes = self
            .project
            .export_together(document.id, &self.languages(), unconfirmed)?;
        write_whole(to, &bytes)
    }

    /// Writes documents with made-up translations, in a folder beside the project. The project stays as it is.
    pub fn pseudo(
        &self,
        documents: &[Document],
        languages: &[Language],
        how: Pseudo,
    ) -> Result<Made> {
        let folder = self.path.parent().unwrap_or(Path::new("")).join("pseudo");
        let mut out = Made {
            folder: folder.clone(),
            files: 0,
            too_long: Vec::new(),
        };
        for document in documents {
            // a table takes all languages at once
            let together = languages.len() > 1 && self.project.holds_all(document.id)?;
            let sets: Vec<&[Language]> = if together {
                vec![languages]
            } else {
                languages.chunks(1).collect()
            };
            for set in sets {
                let (bytes, too_long) = self.project.pseudo(document.id, set, how)?;
                let place = match set {
                    [one] => folder.join(one.code()),
                    _ => folder.clone(),
                };
                write_whole(&place.join(&document.name), &bytes)?;
                out.files += 1;
                out.too_long.extend(too_long);
            }
        }
        Ok(out)
    }
}

/// Writes a file whole or not at all.
fn write_whole(to: &Path, bytes: &[u8]) -> Result<()> {
    let wrong = |e: std::io::Error| Error::new("file.not_written", &[&to.display(), &e]);
    if let Some(folder) = to.parent() {
        std::fs::create_dir_all(folder).map_err(wrong)?;
    }
    let mut other = to.as_os_str().to_owned();
    other.push(".new");
    std::fs::write(&other, bytes).map_err(wrong)?;
    std::fs::rename(&other, to).map_err(wrong)
}

impl Work {
    // ------------------------------------------------------------------ matches

    /// What changed since this was last asked, for the matches.
    pub fn take_changes(&mut self) -> Option<Changes> {
        let pending = std::mem::take(&mut self.pending);
        if !pending.whole && pending.segments.is_empty() && pending.confirmed.is_empty() {
            return None;
        }
        let document = self.document()?.name.clone();
        let mut out = Changes {
            whole: pending.whole.then(|| document.clone()),
            segments: Vec::new(),
            confirmed: Vec::new(),
        };
        for (i, s) in self.segments.iter().enumerate() {
            let confirmed = pending.confirmed.contains(&s.id);
            if !pending.whole && !confirmed && !pending.segments.contains(&s.id) {
                continue;
            }
            let now = entry(s, &context(&self.segments, i), &document);
            if confirmed && s.confirmed.iter().any(Option::is_some) {
                out.confirmed.extend(now.clone());
            }
            out.segments.push((s.id, now));
        }
        Some(out)
    }

    /// Whether [`Self::take_changes`] has something to tell.
    pub fn has_changes(&self) -> bool {
        let p = &self.pending;
        p.whole || !p.segments.is_empty() || !p.confirmed.is_empty()
    }

    /// The language's translations in the whole project.
    pub fn own_work(&self) -> Result<Vec<Own>> {
        self.project.own_work(&self.language)
    }

    /// The files of the language's TMs, and whether they are written.
    pub fn memory_files(&self) -> Result<Vec<(PathBuf, bool)>> {
        memories_of(&self.project, &self.path, &self.language)
    }

    pub fn memories(&self) -> Result<Vec<Attached>> {
        self.project.memories(&self.language)
    }

    /// Whether no TM of the language is written: then the next one is, and the others are only read.
    pub fn needs_memory(&self) -> Result<bool> {
        Ok(!self.memories()?.iter().any(|a| a.writes))
    }

    pub fn attach(&mut self, memory: &Path, writes: bool) -> Result<()> {
        self.project.attach(&self.language, memory, writes)
    }

    pub fn detach(&mut self, id: i64) -> Result<()> {
        self.project.detach(id)
    }

    /// A row as something to find matches for.
    pub fn wanted(&self, row: usize) -> Option<Wanted> {
        let s = self.get(row).filter(|s| !s.header)?;
        Some(Wanted {
            segment: s.id,
            source: s.source.clone(),
            context: context(&self.segments, row),
        })
    }

    /// The segments of a document, those that `takes` chooses, as things to find matches for.
    pub fn wanted_in(
        &self,
        document: &Document,
        takes: impl Fn(&Segment) -> bool,
    ) -> Result<Vec<Wanted>> {
        let segments = self.project.segments(document.id, &self.language)?;
        let all = segments.iter().enumerate();
        Ok(all
            .filter(|(_, s)| !s.header && takes(s))
            .map(|(i, s)| Wanted {
                segment: s.id,
                source: s.source.clone(),
                context: context(&segments, i),
            })
            .collect())
    }

    /// Those that pre-translation may fill.
    pub fn to_fill(&self, document: &Document, overwrite: Overwrite) -> Result<Vec<Wanted>> {
        let open = Self::open_to(self.role);
        self.wanted_in(document, |s| overwrite.takes(s) && open(s))
    }

    pub fn fill(&mut self, fills: &[Fill], confirm: bool, lock: bool) -> Result<()> {
        self.project
            .fill(&self.language, self.role, fills, confirm, lock)?;
        self.reload()
    }

    // ------------------------------------------------------------------ marked tags

    /// The rules by which tags are marked in a document.
    pub fn marks(&self, document: &Document) -> Result<Vec<Mark>> {
        Ok(self.project.options(document.id)?.marks)
    }

    pub fn set_marks(&mut self, documents: &[Document], marks: &[Mark]) -> Result<()> {
        self.project
            .together(|p| documents.iter().try_for_each(|d| p.set_marks(d.id, marks)))?;
        self.reload()
    }

    /// How often each ready-made rule finds something in the document in sight.
    pub fn found(&self) -> [usize; READY.len()] {
        found(
            self.segments
                .iter()
                .filter(|s| !s.header)
                .map(|s| &s.source),
        )
    }
}

/// All of the files, or none.
fn add(project: &mut Project, files: &[Incoming]) -> Result<()> {
    let mut read = Vec::new();
    for file in files {
        let bytes = read_file(&file.path)?;
        let name = file.path.file_name().unwrap_or_default().to_string_lossy();
        read.push((name.into_owned(), bytes, file));
    }
    project.together(|p| {
        for (name, bytes, file) in &read {
            p.add_document(name, bytes, &file.options, &file.cutting)?;
        }
        Ok(())
    })
}

/// Looks at a file, for the window where it is put in a project. `None` when it cannot be read: that is said when it
/// goes in.
pub fn facts(file: &Path, source: &Language, targets: &[Language]) -> Option<Facts> {
    let bytes = std::fs::read(file).ok()?;
    let format = Format::of(file, &bytes)?;
    // what is guessed is guessed again when it goes in, for the languages that it has then
    let options = Options::default();
    let settled = format.settled(&bytes, &options, source, targets).ok()?;
    let contents = format.read(&bytes, &settled).ok()?;
    let units = contents.units.iter();
    Some(Facts {
        format,
        found: found(
            units
                // the reader gives as many plural forms as any language has
                .filter(|u| u.form.is_none_or(|f| f < 2))
                .filter(|u| !omegaq_core::formats::is_header(&u.key))
                .map(|u| &u.source),
        ),
        options,
        is_table: settled.table.is_some(),
        source: contents.source_language,
        target: contents.target_language,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Folder(PathBuf);

    impl Folder {
        fn new(name: &str) -> Self {
            let path =
                std::env::temp_dir().join(format!("omegaq-work-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&path);
            std::fs::create_dir_all(&path).unwrap();
            Self(path)
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    const PO: &str = "msgid \"\"\nmsgstr \"Language: es\\n\"\n\nmsgid \"One. Two.\"\nmsgstr \"\"\n\nmsgid \"Copy %s\"\n\
                      msgstr \"Copiar %s\"\n\nmsgid \"%d a\"\nmsgid_plural \"%d b\"\nmsgstr[0] \"\"\nmsgstr[1] \"\"\n";

    fn plain(path: PathBuf) -> Incoming {
        Incoming {
            path,
            options: Options::default(),
            cutting: Cutting::default(),
        }
    }

    fn work(folder: &Folder) -> Work {
        let file = folder.0.join("a.po");
        std::fs::write(&file, PO).unwrap();
        let (en, es) = ("en".parse().unwrap(), "es".parse().unwrap());
        Work::create(
            &folder.0.join("p.omegaq"),
            "P",
            &en,
            &[es],
            "Ana",
            &[plain(file)],
        )
        .unwrap()
    }

    #[test]
    fn a_small_job_from_beginning_to_end() {
        let folder = Folder::new("job");
        let mut w = work(&folder);
        // header, two sentences, one entry, two plural forms
        assert_eq!(w.segments().len(), 6);
        assert_eq!(w.next_unconfirmed(0), Some(1));
        w.confirm(1, &"Uno.".into()).unwrap();
        w.keep_draft(2, &"Do".into()).unwrap();
        assert_eq!(
            w.progress(),
            Progress {
                segments: 6,
                translated: 2,
                confirmed: 1,
                drafts: 1
            }
        );
        w.confirm(2, &"Dos.".into()).unwrap();
        assert!(w.tags(3).is_fine());
        w.keep_draft(3, &"Copiar".into()).unwrap();
        assert_eq!(w.tags(3).missing.len(), 1);
        assert!(w.discard_draft(3).unwrap() && !w.discard_draft(3).unwrap());
        assert!(w.tags(3).is_fine());
        let done = w.copy_source(&[4, 5]).unwrap();
        assert_eq!(done.changed, 2);
        let done = w.confirm_rows(&[1, 3, 4, 5]).unwrap();
        assert_eq!(
            done,
            Done {
                changed: 3,
                already: 1,
                left: 0
            }
        );
        // three rows confirmed at once are taken back at once
        w.undo().unwrap();
        assert_eq!(w.progress().confirmed, 2);
        w.confirm_rows(&[3, 4, 5]).unwrap();
        // the header, translated as text
        w.confirm(
            0,
            &"Language: es_AR\nPlural-Forms: nplurals=3; plural=x;".into(),
        )
        .unwrap();
        assert_eq!(w.segments().len(), 7);

        let to = w.export_path().unwrap();
        assert!(to.ends_with("es/a.po"));
        w.export(&to, Unconfirmed::Translation).unwrap();
        let out = std::fs::read_to_string(&to).unwrap();
        assert!(out.contains("msgstr \"Uno. Dos.\"") && out.contains("Language: es_AR\\n"));
        assert!(out.contains("msgstr[1] \"%d b\"\nmsgstr[2] \"\""), "{out}");
    }

    #[test]
    fn locks_roles_and_cuts() {
        let folder = Folder::new("locks");
        let mut w = work(&folder);
        assert_eq!(
            w.lock(&[1, 2]).unwrap(),
            (
                true,
                Done {
                    changed: 2,
                    ..Done::default()
                }
            )
        );
        assert_eq!(w.why_not(1).unwrap().key, "segment.locked");
        assert_eq!(
            w.copy_source(&[1, 2, 4]).unwrap(),
            Done {
                changed: 1,
                already: 0,
                left: 2
            }
        );
        assert!(!w.lock(&[1, 2]).unwrap().0);
        w.role = Role::Lqa;
        assert_eq!(w.why_not(1).unwrap().key, "workflow.lqa");
        assert!(w.confirm_rows(&[1]).is_err());
        w.role = Role::Works(Step::Translator);
        w.join(1).unwrap();
        assert_eq!(w.get(1).unwrap().source.chars(), "One. Two.");
        w.split(1, 5).unwrap();
        assert_eq!(w.get(1).unwrap().source.chars(), "One.");
        w.undo().unwrap();
        assert_eq!(w.undo().unwrap(), Some(1));
        assert_eq!(w.segments().len(), 6);
    }

    #[test]
    fn a_bad_file_leaves_nothing_behind() {
        let folder = Folder::new("bad");
        let file = folder.0.join("a.xlf");
        std::fs::write(&file, "<b/>").unwrap();
        let path = folder.0.join("p.omegaq");
        let (en, es) = ("en".parse().unwrap(), "es".parse().unwrap());
        assert!(Work::create(&path, "P", &en, &[es], "Ana", &[plain(file)]).is_err());
        assert!(!path.exists());
    }

    #[test]
    fn what_the_matches_are_told() {
        let folder = Folder::new("told");
        let mut w = work(&folder);
        // all of it was given when the project was opened
        assert!(w.take_changes().is_none());
        assert_eq!(w.own_work().unwrap().len(), 1);
        w.confirm(1, &"Uno.".into()).unwrap();
        let told = w.take_changes().unwrap();
        assert!(told.whole.is_none() && told.segments.len() == 1);
        assert_eq!(told.confirmed[0].target.chars(), "Uno.");
        assert_eq!(told.confirmed[0].context.after.as_deref(), Some("Two."));
        w.keep_draft(2, &"D".into()).unwrap();
        let told = w.take_changes().unwrap();
        assert!(told.confirmed.is_empty() && told.segments[0].1.is_none());
        w.undo().unwrap();
        assert_eq!(w.take_changes().unwrap().whole.as_deref(), Some("a.po"));
        assert!(w.wanted(0).is_none(), "the header has no matches");

        let document = w.document().unwrap().clone();
        let free = w.to_fill(&document, Overwrite::Nothing).unwrap();
        // the draft stays, and so does what the file had
        assert_eq!(free.len(), 3);
        let fills: Vec<Fill> = free
            .iter()
            .map(|f| Fill {
                segment: f.segment,
                text: "x".into(),
                rate: 100,
                sure: f.segment == free[0].segment,
                unclear: false,
            })
            .collect();
        w.fill(&fills, true, true).unwrap();
        assert_eq!((w.progress().confirmed, w.progress().translated), (1, 4));
        assert!(w.get(1).unwrap().locked);
        w.undo().unwrap();
        assert_eq!(w.progress().translated, 1);
    }

    #[test]
    fn tags_are_marked_by_the_persons_rules() {
        let folder = Folder::new("marks");
        let file = folder.0.join("n.po");
        std::fs::write(
            &file,
            "msgid \"Open {0}\"\nmsgstr \"\"\n\nmsgid \"<b>Close</b>\"\nmsgstr \"\"\n",
        )
        .unwrap();
        let facts = facts(&file, &"en".parse().unwrap(), &[]).unwrap();
        assert_eq!(facts.found.iter().sum::<usize>(), 3);
        let path = folder.0.join("p.omegaq");
        let (en, es) = ("en".parse().unwrap(), "es".parse().unwrap());
        let files = [Incoming {
            path: file,
            options: facts.options,
            cutting: Cutting::default(),
        }];
        let mut w = Work::create(&path, "P", &en, &[es], "Ana", &files).unwrap();
        let documents = w.documents().to_vec();
        assert!(w.marks(&documents[0]).unwrap().is_empty());
        w.keep_draft(1, &"Cerrar".into()).unwrap();
        assert!(w.tags(1).is_fine());
        let rules = ["braces", "html"].map(|n| Mark::ready(n).unwrap());
        w.set_marks(&documents, &rules).unwrap();
        assert_eq!(w.tags(1).missing.len(), 2);
        assert_eq!(w.found().iter().sum::<usize>(), 3);
    }
}
