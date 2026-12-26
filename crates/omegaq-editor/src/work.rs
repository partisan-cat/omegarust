// SPDX-License-Identifier: GPL-3.0-or-later
//! The open project as the editor sees it: one document in one language, and what is done to its segments. No windows
//! here, so that it can be tested.

use std::{
    collections::{BTreeSet, HashMap, HashSet},
    path::{Path, PathBuf},
};

use omegaq_core::{
    Error, Language, Result, TagCheck, Text,
    files::write_whole,
    filter::{Filter, Known},
    formats::{Format, Mark, Options, read_file},
    limits::Limits,
    project::{
        Attached, Cutting, Document, Ignored, Origin, Overwrite, Own, Project, Segment, SegmentId,
        TakenOut, TooLong, Unconfirmed, context, entry,
    },
    pseudo::Pseudo,
    qa::{Finding, Item, Profiles},
    terms::bases_of,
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
    /// What there is to translate in it.
    pub texts: Vec<Text>,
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
    /// All of the open document, in its order.
    segments: Vec<Segment>,
    /// The ones that the filter shows, in its order; `None`: all. A row is a place in this list.
    shown: Option<Vec<usize>>,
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
            shown: None,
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
        self.shown = None;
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
        self.shown = None;
        self.reload()?;
        self.pending = Pending::default();
        Ok(())
    }

    pub fn document_index(&self) -> usize {
        self.document
    }

    fn reload(&mut self) -> Result<()> {
        self.pending.whole = true;
        let new = match self.documents.get(self.document) {
            Some(d) => self.project.segments(d.id, &self.language)?,
            None => Vec::new(),
        };
        let old = std::mem::replace(&mut self.segments, new);
        if let Some(shown) = self.shown.take() {
            // what was joined or split is where its first part was
            let known: HashSet<SegmentId> = old.iter().map(|s| s.id).collect();
            let places: HashMap<SegmentId, usize> =
                (self.segments.iter().enumerate().map(|(i, s)| (s.id, i))).collect();
            let fresh = self.segments.iter().enumerate();
            let fresh = fresh
                .filter(|(_, s)| !known.contains(&s.id))
                .map(|(i, _)| i);
            let mut fresh: Vec<usize> = fresh.collect();
            let mut now = Vec::with_capacity(shown.len());
            for i in shown {
                match old.get(i).and_then(|s| places.get(&s.id)) {
                    Some(&place) => now.push(place),
                    None => now.append(&mut fresh),
                }
            }
            self.shown = Some(now);
        }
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

    /// All segments of the document, also those that the filter does not show.
    pub fn segments(&self) -> &[Segment] {
        &self.segments
    }

    /// How many rows there are.
    pub fn len(&self) -> usize {
        self.shown.as_ref().map_or(self.segments.len(), Vec::len)
    }

    /// The segments of the rows.
    pub fn rows(&self) -> impl Iterator<Item = &Segment> {
        (0..self.len()).filter_map(|row| self.get(row))
    }

    /// The place of a row in the document.
    pub fn place(&self, row: usize) -> usize {
        let shown = self.shown.as_ref();
        shown.map_or(row, |s| s.get(row).copied().unwrap_or(usize::MAX))
    }

    /// The row that shows this place of the document.
    pub fn row_at(&self, place: usize) -> Option<usize> {
        match &self.shown {
            Some(shown) => shown.iter().position(|&p| p == place),
            None => (place < self.segments.len()).then_some(place),
        }
    }

    pub fn get(&self, row: usize) -> Option<&Segment> {
        self.segments.get(self.place(row))
    }

    pub fn row_of(&self, id: SegmentId) -> Option<usize> {
        self.row_at(self.segments.iter().position(|s| s.id == id)?)
    }

    /// The row of a segment; one that the filter does not show gets a row where it would be in the document.
    pub fn reveal(&mut self, id: SegmentId) -> Option<usize> {
        let place = self.segments.iter().position(|s| s.id == id)?;
        if let Some(shown) = &mut self.shown
            && !shown.contains(&place)
        {
            let at = shown.iter().position(|&p| p > place);
            shown.insert(at.unwrap_or(shown.len()), place);
        }
        self.row_at(place)
    }

    /// Shows only what a filter lets through, in its order.
    pub fn filter(&mut self, filter: &Filter, known: &Known<'_>) -> Result<()> {
        self.shown = if filter.is_empty() {
            None
        } else {
            Some(filter.apply(&self.segments, known)?)
        };
        Ok(())
    }

    /// The segments with a comment, and with an LQA error.
    pub fn remarked(&self) -> Result<[HashSet<SegmentId>; 2]> {
        self.project.remarked(&self.language)
    }

    /// Reads some rows again. When there may be more or fewer rows than before, all.
    fn refresh(&mut self, rows: &[usize]) -> Result<()> {
        // a PO header can change how many plural forms there are
        if rows.len() > 50 || rows.iter().any(|&r| self.is_header(r)) {
            return self.reload();
        }
        for &row in rows {
            let place = self.place(row);
            if let Some(s) = self.segments.get_mut(place) {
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
        let places: Vec<usize> = todo.iter().map(|&r| self.place(r)).collect();
        let segments = &self.segments;
        self.project.together(|p| {
            for s in places.iter().filter_map(|&r| segments.get(r)) {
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
    pub fn undo(&mut self) -> Result<Undone> {
        let Some(id) = self.project.undo()? else {
            return Ok(Undone::Nothing);
        };
        self.reload()?;
        Ok(self.reveal(id).map_or(Undone::Elsewhere, Undone::Row))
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
        let n = self.len();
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

    /// How many translations of the document have something wrong with their tags.
    pub fn wrong_tags(&self) -> usize {
        let wrong = |s: &&Segment| {
            let target = s.target().filter(|t| !t.is_empty());
            target.is_some_and(|t| !t.check_tags_in(&s.source, self.faces).is_fine())
        };
        self.segments.iter().filter(wrong).count()
    }

    /// The segments in which words can be looked for: of the open document's rows, or of all documents. For each, the
    /// document's number and the place in it.
    pub fn searched(&self, all: bool) -> Result<Vec<(usize, usize, Segment)>> {
        if !all {
            let rows = (0..self.len()).filter_map(|r| Some((self.place(r), self.get(r)?.clone())));
            return Ok(rows.map(|(p, s)| (self.document, p, s)).collect());
        }
        let mut out = Vec::new();
        for (i, d) in self.documents.iter().enumerate() {
            let segments = self.project.segments(d.id, &self.language)?;
            out.extend(segments.into_iter().enumerate().map(|(p, s)| (i, p, s)));
        }
        Ok(out)
    }

    /// Whether the role may change a segment now.
    pub fn may_change(&self, segment: &Segment) -> bool {
        Self::open_to(self.role)(segment)
    }

    /// Puts new translations in segments of any document, as drafts and as one change.
    pub fn put(&mut self, texts: &[(SegmentId, Text)]) -> Result<()> {
        let texts = texts.iter().map(|(id, t)| (*id, t));
        self.project.keep_drafts(&self.language, self.role, texts)?;
        self.reload()
    }

    /// How many segments have no translation at all.
    pub fn empty(&self) -> usize {
        let none = |s: &&Segment| !s.header && s.target().is_none_or(Text::is_empty);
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

    // ------------------------------------------------------------------ terms and QA

    pub fn term_bases(&self) -> Result<Vec<Attached>> {
        self.project.term_bases(&self.language)
    }

    pub fn term_files(&self) -> Result<Vec<(PathBuf, bool)>> {
        bases_of(&self.project, &self.path, &self.language)
    }

    /// The term base that new terms go into.
    pub fn terms_to(&self) -> Option<PathBuf> {
        let files = self.term_files().ok()?;
        files
            .into_iter()
            .find_map(|(path, writes)| writes.then_some(path))
    }

    pub fn attach_terms(&mut self, base: &Path, writes: bool) -> Result<()> {
        self.project.attach_terms(&self.language, base, writes)
    }

    pub fn detach_terms(&mut self, id: i64) -> Result<()> {
        self.project.detach_terms(id)
    }

    /// The segments that QA looks at: of the open document or of all, and the names of the documents.
    pub fn to_check(&self, all: bool) -> Result<(Vec<Item>, Vec<String>)> {
        let names = self.documents.iter().map(|d| d.name.clone()).collect();
        let mut items = Vec::new();
        for (i, d) in self.documents.iter().enumerate() {
            if all || i == self.document {
                items.extend(self.project.to_check(d.id, i, &self.language)?);
            }
        }
        Ok((items, names))
    }

    pub fn item(&self, row: usize) -> Option<Item> {
        let s = self.get(row).filter(|s| !s.locked && !s.header)?;
        let place = self.place(row);
        Some(Item::of(s, self.document, place, self.has_faces()))
    }

    pub fn profiles(&self) -> Result<Profiles> {
        self.project.profiles()
    }

    pub fn set_profiles(&mut self, profiles: &Profiles) -> Result<()> {
        self.project.set_profiles(profiles)
    }

    pub fn limits(&self) -> Result<Limits> {
        self.project.limits()
    }

    /// The segments have their new limits at once.
    pub fn set_limits(&mut self, limits: &Limits) -> Result<()> {
        self.project.set_limits(limits)?;
        self.reload()
    }

    pub fn ignored(&self) -> Result<Ignored> {
        self.project.ignored(&self.language)
    }

    pub fn ignore(&mut self, findings: &[(&Finding, Option<&Text>)], ignored: bool) -> Result<()> {
        self.project.ignore(&self.language, findings, ignored)
    }

    pub fn ignore_kind(&mut self, kind: &str, ignored: bool) -> Result<()> {
        self.project.ignore_kind(&self.language, kind, ignored)
    }

    /// A row as something to find matches for.
    pub fn wanted(&self, row: usize) -> Option<Wanted> {
        let s = self.get(row).filter(|s| !s.header)?;
        Some(Wanted {
            segment: s.id,
            source: s.source.clone(),
            context: context(&self.segments, self.place(row)),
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

    /// Takes what rules have marked out of the documents' translations, or only counts it.
    pub fn take_out_marks(&mut self, documents: &[Document], count: bool) -> Result<TakenOut> {
        let mut all = TakenOut::default();
        self.project.together(|p| {
            for d in documents {
                let one = p.take_out_marks(d.id, count)?;
                all.tags += one.tags;
                all.segments += one.segments;
                all.locked += one.locked;
            }
            Ok(())
        })?;
        if !count {
            self.reload()?;
        }
        Ok(all)
    }

    /// The source texts of the document in sight.
    pub fn texts(&self) -> Vec<Text> {
        let texts = self.segments.iter().filter(|s| !s.header);
        texts.map(|s| s.source.clone()).collect()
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
        texts: units
            // the reader gives as many plural forms as any language has
            .filter(|u| u.form.is_none_or(|f| f < 2))
            .filter(|u| !omegaq_core::formats::is_header(&u.key))
            .map(|u| u.source.clone())
            .collect(),
        options,
        is_table: settled.table.is_some(),
        source: contents.source_language,
        target: contents.target_language,
    })
}

/// Where a change was taken back.
#[derive(Debug, PartialEq, Eq)]
pub enum Undone {
    Nothing,
    Row(usize),
    /// In another document.
    Elsewhere,
}

#[cfg(test)]
mod tests {
    use omegaq_core::filter::{Order, State};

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

    fn show(w: &mut Work, filter: &Filter) {
        let known = Known {
            role: w.role,
            rates: &HashMap::new(),
            commented: &HashSet::new(),
            lqa: &HashSet::new(),
            found: &HashSet::new(),
            measurer: None,
        };
        w.filter(filter, &known).unwrap();
    }

    fn places(w: &Work) -> Vec<usize> {
        (0..w.len()).map(|r| w.place(r)).collect()
    }

    #[test]
    fn rows_of_a_filter_are_worked_on_as_any_others() {
        let folder = Folder::new("filter");
        let mut w = work(&folder);
        let empty = Filter {
            states: vec![State::Empty],
            order: Order::SourceZa,
            ..Filter::default()
        };
        show(&mut w, &empty);
        let shown = places(&w);
        assert!(!shown.contains(&3), "{shown:?}");
        let one = w.rows().position(|s| s.source.spelled() == "One.").unwrap();
        w.confirm(one, &"Uno.".into()).unwrap();
        assert_eq!(
            places(&w),
            shown,
            "a row does not go away under one's hands"
        );
        assert_eq!(w.segments()[1].target().unwrap().spelled(), "Uno.");
        show(&mut w, &empty);
        assert_eq!(w.len(), shown.len() - 1);
        // the undone one is shown again
        assert_eq!(w.undo().unwrap(), Undone::Row(w.row_at(1).unwrap()));
        assert_eq!(w.len(), shown.len());
        show(&mut w, &Filter::default());
        assert_eq!(places(&w), [0, 1, 2, 3, 4, 5]);
    }

    #[test]
    fn many_new_translations_are_one_change() {
        let folder = Folder::new("put");
        let mut w = work(&folder);
        w.confirm(1, &"Uno.".into()).unwrap();
        let ids = [w.segments()[1].id, w.segments()[2].id];
        w.put(&[(ids[0], "UNO.".into()), (ids[1], "DOS.".into())])
            .unwrap();
        let text = |w: &Work, i: usize| w.segments()[i].target().map(Text::spelled);
        assert_eq!(text(&w, 1).as_deref(), Some("UNO."));
        assert_eq!(text(&w, 2).as_deref(), Some("DOS."));
        assert!(matches!(w.undo().unwrap(), Undone::Row(1 | 2)));
        assert_eq!(text(&w, 1).as_deref(), Some("Uno."));
        assert_eq!(text(&w, 2), None);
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
        assert_eq!(w.undo().unwrap(), Undone::Row(1));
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
        assert_eq!(facts.texts.len(), 2);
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
        assert_eq!(w.texts()[1].tags().len(), 2);
        w.keep_draft(1, &Text::from_spelled("<b>Cerrar</b>", &w.texts()[1]))
            .unwrap();
        let would = w.take_out_marks(&documents, true).unwrap();
        assert_eq!((would.tags, would.segments), (2, 1));
        w.take_out_marks(&documents, false).unwrap();
        assert_eq!(w.segments()[1].target().unwrap().spelled(), "Cerrar");
        assert!(w.texts().iter().all(|t| t.tags().is_empty()));
    }
}
