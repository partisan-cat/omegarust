// SPDX-License-Identifier: GPL-3.0-or-later
//! What a project does by itself when something happens: after documents come in or are updated, and when a document is
//! finished. The events and actions are those of the Java version (`AutomatedAction`).
//!
//! An action has three parts, so that long work does not stop the window: [`Project::prepare`] takes what it needs out
//! of the project, [`Prepared::run`] works on that anywhere, and [`Project::finish`] puts the result in.

use std::{
    collections::HashMap,
    fmt::Display,
    path::{Path, PathBuf},
};

use serde::{Deserialize, Serialize};

use crate::{
    Error, Language, Result,
    files::{file_name, person_folder, write_whole},
    library::Pretranslation,
    limits::{Limits, Measurer},
    message,
    project::{
        DocumentId, Ignored, Overwrite, Own, Project, Segment, SegmentId, Unconfirmed, context,
        entry,
    },
    qa::{Checker, Finding, Gate, Item, Profile, Severity, report},
    spelling::Speller,
    terms::{Glossary, Platform, bases_of},
    tm::{
        Entry, Fill, Memory, Put, Shelf, Wanted,
        analysis::{Analysis, Bands, Weights, csv},
        shelf::memories_of,
    },
    workflow::{Role, Step},
};

const ACTIONS: &str = "actions";
const DONE: &str = "actions_done";
/// So many lines of what was done are kept.
const LINES: usize = 200;

fn text(key: &str, with: &[&dyn Display]) -> String {
    let with: Vec<String> = with.iter().map(ToString::to_string).collect();
    let with: Vec<&str> = with.iter().map(String::as_str).collect();
    message::text(key, &with)
}

/// What starts an action.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum When {
    /// Documents came into the project.
    #[default]
    Import,
    /// Documents got a new version.
    Update,
    /// The translator has confirmed all of a document in a language.
    Translator,
    Reviewer1,
    Reviewer2,
    /// One that a newer version has.
    #[serde(other)]
    Unknown,
}

impl When {
    pub const ALL: [Self; 5] = [
        Self::Import,
        Self::Update,
        Self::Translator,
        Self::Reviewer1,
        Self::Reviewer2,
    ];

    /// The step that is done, if that is what it says.
    #[must_use]
    pub fn done(step: Step) -> Self {
        match step {
            Step::Translator => Self::Translator,
            Step::Reviewer1 => Self::Reviewer1,
            Step::Reviewer2 => Self::Reviewer2,
        }
    }

    /// Its name among the texts.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Import => "actions.when.import",
            Self::Update => "actions.when.update",
            Self::Translator => "actions.when.translator",
            Self::Reviewer1 => "actions.when.reviewer1",
            Self::Reviewer2 => "actions.when.reviewer2",
            Self::Unknown => "actions.unknown",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum What {
    /// Fills segments from the TMs.
    #[default]
    Pretranslate,
    /// Writes an analysis in the project's folder of reports.
    Analyse,
    /// The same with what QA finds.
    Check,
    /// Puts translations in the master TM.
    Master,
    /// Writes the translated documents. Those with QA errors are held back if the QA settings say so.
    Export,
    #[serde(other)]
    Unknown,
}

impl What {
    pub const ALL: [Self; 5] = [
        Self::Pretranslate,
        Self::Analyse,
        Self::Check,
        Self::Master,
        Self::Export,
    ];

    /// Its name among the texts.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Pretranslate => "actions.what.pretranslate",
            Self::Analyse => "actions.what.analyse",
            Self::Check => "actions.what.check",
            Self::Master => "actions.what.master",
            Self::Export => "actions.what.export",
            Self::Unknown => "actions.unknown",
        }
    }
}

/// Which translations go into the master TM.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Which {
    /// Those that anybody confirmed.
    #[default]
    Confirmed,
    /// Those that reviewer 1 or 2 confirmed.
    Reviewer1,
    Reviewer2,
    /// All of them.
    Translated,
}

impl Which {
    pub const ALL: [Self; 4] = [
        Self::Confirmed,
        Self::Reviewer1,
        Self::Reviewer2,
        Self::Translated,
    ];

    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Confirmed => "actions.which.confirmed",
            Self::Reviewer1 => "actions.which.reviewer1",
            Self::Reviewer2 => "actions.which.reviewer2",
            Self::Translated => "actions.which.translated",
        }
    }

    fn takes(self, s: &Segment) -> bool {
        let from = |step: usize| s.confirmed[step..].iter().any(Option::is_some);
        s.draft.is_none()
            && match self {
                Self::Confirmed => from(0),
                Self::Reviewer1 => from(1),
                Self::Reviewer2 => from(2),
                Self::Translated => true,
            }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Action {
    pub when: When,
    pub what: What,
    /// How [`What::Pretranslate`] is done.
    pub fill: Pretranslation,
    /// What [`What::Master`] takes.
    pub which: Which,
}

impl Action {
    /// What it does, for people.
    #[must_use]
    pub fn describe(&self) -> String {
        let what = text(self.what.name(), &[]);
        match self.what {
            What::Pretranslate => {
                let mut out = text("actions.fill", &[&what, &self.fill.lowest]);
                if self.fill.confirms() {
                    out += &text("actions.fill.confirm", &[&self.fill.confirm_from]);
                }
                if self.fill.lock {
                    out += &text("actions.fill.lock", &[]);
                }
                out
            }
            What::Master => format!("{what} ({})", text(self.which.name(), &[])),
            _ => what,
        }
    }
}

/// What an action did, for the list of what was done.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Line {
    pub at: i64,
    pub said: String,
    /// The file that it wrote, if it is one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub file: Option<PathBuf>,
    pub failed: bool,
}

/// What QA needs.
#[derive(Debug)]
struct Checks {
    source: Language,
    profile: Profile,
    bases: Vec<(PathBuf, bool)>,
    platforms: Vec<Platform>,
    limits: Limits,
    beside: PathBuf,
    ignored: Ignored,
}

impl Checks {
    /// What it finds, and whether somebody ignored it.
    fn run(
        &self,
        language: &Language,
        items: &[Item],
        go_on: &dyn Fn() -> bool,
    ) -> Result<Option<Vec<(Finding, bool)>>> {
        let (glossary, _) = Glossary::open(&self.source, language, &self.bases);
        let glossary = glossary.with_platforms(&self.platforms);
        let speller = Speller::open(language, person_folder().as_deref())?;
        if let Some(speller) = &speller {
            speller.set_terms(&glossary);
        }
        let measurer = Measurer::open(&self.limits, language, std::slice::from_ref(&self.beside));
        let checker = Checker::new(&self.profile, language)
            .with_speller(speller.as_ref())
            .with_measurer(Some(&measurer));
        let targets: HashMap<SegmentId, _> = items
            .iter()
            .map(|i| (i.segment, i.target.as_ref()))
            .collect();
        let found = checker.all(items, &glossary, |_| go_on());
        Ok(found.map(|all| {
            let of = |f: Finding| {
                let target = targets.get(&f.segment).copied().flatten();
                let ignored = self.ignored.has(&f, target);
                (f, ignored)
            };
            all.into_iter().map(of).collect()
        }))
    }
}

/// Whether a step has been done for a whole document. `segments` are all of the document's; a locked one is as good as
/// done, since nobody can confirm it.
#[must_use]
pub fn is_done(segments: &[Segment], step: Step) -> bool {
    let place = Step::ALL.iter().position(|&s| s == step).unwrap_or(0);
    let mut count = segments
        .iter()
        .filter(|s| !s.header && !s.source.is_blank())
        .peekable();
    count.peek().is_some() && count.all(|s| s.locked || s.confirmed[place].is_some())
}

/// A document to write: its name, its place among the names of the findings, where it goes, and its bytes.
type ToWrite = (String, usize, PathBuf, Vec<u8>);

#[derive(Debug)]
enum Job {
    Fill {
        own: Vec<Own>,
        tms: Vec<(PathBuf, bool)>,
        wanted: Vec<Wanted>,
    },
    Analyse {
        own: Vec<Own>,
        tms: Vec<(PathBuf, bool)>,
        documents: Vec<(String, Vec<Wanted>)>,
    },
    Check {
        checks: Box<Checks>,
        items: Vec<Item>,
        names: Vec<String>,
    },
    Master {
        tm: PathBuf,
        entries: Vec<Entry>,
        left: usize,
    },
    Export {
        checks: Box<Checks>,
        items: Vec<Item>,
        files: Vec<ToWrite>,
    },
}

/// An action with all it needs, in one language.
#[derive(Debug)]
pub struct Prepared {
    action: Action,
    source: Language,
    language: Language,
    /// Where reports go, and what their names begin with.
    reports: PathBuf,
    name: String,
    job: Job,
}

/// What the caller says besides.
#[derive(Clone, Copy, Debug)]
pub struct Around<'a> {
    /// The date and the time, for the names of reports: "2026-12-27 14.32".
    pub moment: &'a str,
    pub weights: Weights,
    /// The words of the analysis (see [`csv`]).
    pub word: fn(&str) -> String,
}

/// What came of an action.
#[derive(Debug)]
pub struct Outcome {
    action: Action,
    language: Language,
    fills: Vec<Fill>,
    said: String,
    file: Option<PathBuf>,
}

impl Outcome {
    /// Whether it has something to put in the segments of a language.
    #[must_use]
    pub fn changes(&self, language: &Language) -> bool {
        !self.fills.is_empty() && self.language == *language
    }
}

impl Prepared {
    /// How many steps it has, to show how far it is.
    #[must_use]
    pub fn size(&self) -> usize {
        match &self.job {
            Job::Fill { wanted, .. } => wanted.len(),
            Job::Analyse { documents, .. } => documents.iter().map(|(_, w)| w.len()).sum(),
            _ => 0,
        }
    }

    /// What it is doing, for people.
    #[must_use]
    pub fn describe(&self) -> String {
        let what = text(self.action.what.name(), &[]);
        text("actions.doing", &[&what, &self.language])
    }

    /// Does it. `step` is told of each step, and says whether to go on. `None`: it was stopped.
    ///
    /// # Errors
    /// When something that it needs cannot be read or written.
    pub fn run(self, around: Around<'_>, step: &dyn Fn() -> bool) -> Result<Option<Outcome>> {
        let (action, language) = (self.action, self.language.clone());
        let mut out = Outcome {
            action,
            language: self.language.clone(),
            fills: Vec::new(),
            said: String::new(),
            file: None,
        };
        let report = |kind: &str| {
            let name = file_name(&text(kind, &[&self.name, &language, &around.moment]));
            let mut to = self.reports.join(&name);
            // one that is there already stays
            for n in 2.. {
                if !to.exists() {
                    break;
                }
                let stem = name.trim_end_matches(".csv");
                to = self.reports.join(format!("{stem} ({n}).csv"));
            }
            to
        };
        match self.job {
            Job::Fill { own, tms, wanted } => {
                let (mut shelf, _) = Shelf::open(&self.source, &language, &tms, own)?;
                let how = action.fill.filling();
                let all = wanted.len();
                for w in wanted {
                    if !step() {
                        return Ok(None);
                    }
                    out.fills.extend(shelf.fill(&w, &how)?);
                }
                out.said = text("actions.did.fill", &[&language, &out.fills.len(), &all]);
            }
            Job::Analyse {
                own,
                tms,
                documents,
            } => {
                let (mut shelf, _) = Shelf::open(&self.source, &language, &tms, own)?;
                let mut analysis = Analysis::default();
                let mut counted: Vec<(String, Bands)> = Vec::new();
                for (name, wanted) in documents {
                    let mut bands = Bands::default();
                    for w in &wanted {
                        if !step() {
                            return Ok(None);
                        }
                        shelf.analyse(&mut analysis, &mut bands, w, &name)?;
                    }
                    counted.push((name, bands));
                }
                let mut total = Bands::default();
                counted.iter().for_each(|(_, b)| total.add(b));
                let to = report("actions.file.analysis");
                let table = csv(&counted, &around.weights, &around.word);
                write_whole(&to, table.as_bytes())?;
                let words = total.total().size.words;
                let weighted = crate::tm::analysis::number(around.weights.words(&total));
                out.said = text("actions.did.analyse", &[&language, &words, &weighted]);
                out.file = Some(to);
            }
            Job::Check {
                checks,
                items,
                names,
            } => {
                let Some(found) = checks.run(&language, &items, step)? else {
                    return Ok(None);
                };
                let [bad, warnings] = [Severity::Error, Severity::Warning].map(|s| {
                    let open = found.iter().filter(|(f, i)| !i && f.severity == s);
                    open.count()
                });
                out.said = text("actions.did.check", &[&language, &bad, &warnings]);
                if !found.is_empty() {
                    let to = report("actions.file.check");
                    let all: Vec<(&Finding, bool)> = found.iter().map(|(f, i)| (f, *i)).collect();
                    write_whole(&to, self::report(&all, &items, &names).as_bytes())?;
                    out.file = Some(to);
                }
            }
            Job::Master { tm, entries, left } => {
                let mut memory = Memory::open(&tm)?;
                memory.is_for(&self.source, &language)?;
                let [mut added, mut replaced, mut there, mut older] = [0_usize; 4];
                memory.together(|m| {
                    for e in &entries {
                        match m.put(e)? {
                            Put::Added => added += 1,
                            Put::Replaced => replaced += 1,
                            Put::Same => there += 1,
                            Put::Older => older += 1,
                        }
                    }
                    Ok(())
                })?;
                let name = memory.name().to_owned();
                let with: [&dyn Display; 5] = [&language, &name, &added, &replaced, &there];
                out.said = text("actions.did.master", &with);
                if older > 0 {
                    out.said.push(' ');
                    out.said += &text("actions.did.master.older", &[&older]);
                }
                if left > 0 {
                    out.said.push(' ');
                    out.said += &text("actions.did.master.left", &[&left]);
                }
            }
            Job::Export {
                checks,
                items,
                files,
            } => {
                let mut held: Vec<&str> = Vec::new();
                if checks.profile.gate == Gate::Block {
                    let Some(found) = checks.run(&language, &items, step)? else {
                        return Ok(None);
                    };
                    let bad = |place: usize| {
                        let mut of = found.iter();
                        of.any(|(f, i)| !i && f.severity == Severity::Error && f.document == place)
                    };
                    let wrong = files.iter().filter(|(_, place, ..)| bad(*place));
                    held = wrong.map(|(name, ..)| name.as_str()).collect();
                }
                let mut written = 0;
                for (name, _, to, bytes) in &files {
                    if held.contains(&name.as_str()) {
                        continue;
                    }
                    write_whole(to, bytes)?;
                    written += 1;
                    let folder = to.parent().map(Path::to_owned);
                    // one file is shown, several by their folder
                    out.file = if files.len() == 1 {
                        Some(to.clone())
                    } else {
                        folder
                    };
                }
                out.said = text("actions.did.export", &[&language, &written]);
                if !held.is_empty() {
                    out.said.push(' ');
                    out.said += &text("actions.did.export.held", &[&held.join(", ")]);
                }
            }
        }
        Ok(Some(out))
    }
}

/// Where translated documents go: a folder for the language, beside the project.
fn export_place(project: &Path, language: &Language, name: &str) -> PathBuf {
    let folder = project.parent().unwrap_or(Path::new(""));
    folder.join(language.code()).join(name)
}

impl Project {
    /// What this project does by itself, in its order.
    ///
    /// # Errors
    /// When the file cannot be read.
    pub fn actions(&self) -> Result<Vec<Action>> {
        let kept = self.value(ACTIONS)?;
        let read = kept.and_then(|v| serde_json::from_str(&v).ok());
        Ok(read.unwrap_or_default())
    }

    /// # Errors
    /// When the file cannot be written.
    pub fn set_actions(&mut self, all: &[Action]) -> Result<()> {
        let written = serde_json::to_string(all).unwrap_or_default();
        self.set_value(ACTIONS, &written)
    }

    /// The actions for something that has happened, in their order.
    ///
    /// # Errors
    /// When the file cannot be read.
    pub fn actions_for(&self, when: When) -> Result<Vec<Action>> {
        let mut all = self.actions()?;
        all.retain(|a| a.when == when && a.what != What::Unknown);
        Ok(all)
    }

    /// The documents with one of these segments in which a step is all done.
    ///
    /// # Errors
    /// When the file cannot be read.
    pub fn done_with(
        &self,
        these: &[SegmentId],
        language: &Language,
        step: Step,
    ) -> Result<Vec<DocumentId>> {
        let mut out = Vec::new();
        for d in self.documents_of(these)? {
            if is_done(&self.segments(d, language)?, step) {
                out.push(d);
            }
        }
        Ok(out)
    }

    /// What actions did, the last one first.
    ///
    /// # Errors
    /// When the file cannot be read.
    pub fn actions_done(&self) -> Result<Vec<Line>> {
        let kept = self.value(DONE)?;
        let read = kept.and_then(|v| serde_json::from_str(&v).ok());
        Ok(read.unwrap_or_default())
    }

    fn checks(&self, path: &Path, language: &Language) -> Result<Box<Checks>> {
        Ok(Box::new(Checks {
            source: self.source().clone(),
            profile: self.profiles()?.of(language).clone(),
            bases: bases_of(self, path, language)?,
            platforms: self.platforms()?,
            limits: self.limits()?,
            beside: path.parent().unwrap_or(Path::new("")).to_owned(),
            ignored: self.ignored(language)?,
        }))
    }

    /// Takes out what an action needs for some documents in a language. `path` is where the project is.
    ///
    /// # Errors
    /// When the project cannot be read, or there is no master TM for an action that writes to it.
    pub fn prepare(
        &self,
        path: &Path,
        action: Action,
        documents: &[DocumentId],
        language: &Language,
        unconfirmed: Unconfirmed,
    ) -> Result<Prepared> {
        let all = self.documents()?;
        let these: Vec<_> = all.iter().filter(|d| documents.contains(&d.id)).collect();
        let wanted = |id: DocumentId, takes: &dyn Fn(&Segment) -> bool| -> Result<Vec<Wanted>> {
            let segments = self.segments(id, language)?;
            let places = segments.iter().enumerate();
            let places = places.filter(|(_, s)| !s.header && takes(s));
            Ok(places
                .map(|(i, s)| Wanted {
                    segment: s.id,
                    source: s.source.clone(),
                    context: context(&segments, i),
                })
                .collect())
        };
        let items = || -> Result<Vec<Item>> {
            let mut out = Vec::new();
            for (number, d) in these.iter().enumerate() {
                out.extend(self.to_check(d.id, number, language)?);
            }
            Ok(out)
        };
        let job = match action.what {
            What::Pretranslate => {
                let mut out = Vec::new();
                for d in &these {
                    out.append(&mut wanted(d.id, &|s| Overwrite::Nothing.takes(s))?);
                }
                Job::Fill {
                    own: self.own_work(language)?,
                    tms: memories_of(self, path, language)?,
                    wanted: out,
                }
            }
            What::Analyse => {
                let mut out = Vec::new();
                for d in &these {
                    out.push((d.name.clone(), wanted(d.id, &|_| true)?));
                }
                Job::Analyse {
                    own: self.own_work(language)?,
                    tms: memories_of(self, path, language)?,
                    documents: out,
                }
            }
            What::Check => Job::Check {
                checks: self.checks(path, language)?,
                items: items()?,
                names: these.iter().map(|d| d.name.clone()).collect(),
            },
            What::Master => {
                let master = self.master(language)?;
                let master = master.ok_or_else(|| Error::new("actions.no_master", &[language]))?;
                let folder = path.parent().unwrap_or(Path::new(""));
                let (mut entries, mut left) = (Vec::new(), 0);
                // somebody has yet to choose between two versions of these
                let two = self.with_two_versions(language)?;
                for d in &these {
                    let segments = self.segments(d.id, language)?;
                    for (i, s) in segments.iter().enumerate() {
                        let Some(e) = entry(s, &context(&segments, i), &d.name) else {
                            continue;
                        };
                        if action.which.takes(s) && !two.contains(&s.id) {
                            entries.push(e);
                        } else {
                            left += 1;
                        }
                    }
                }
                Job::Master {
                    tm: folder.join(master.path),
                    entries,
                    left,
                }
            }
            What::Export => {
                let mut files = Vec::new();
                for (number, d) in these.iter().enumerate() {
                    let bytes = self.export(d.id, language, unconfirmed)?;
                    let to = export_place(path, language, &d.name);
                    files.push((d.name.clone(), number, to, bytes));
                }
                Job::Export {
                    checks: self.checks(path, language)?,
                    items: items()?,
                    files,
                }
            }
            What::Unknown => return Err(Error::new("actions.newer", &[])),
        };
        Ok(Prepared {
            action,
            source: self.source().clone(),
            language: language.clone(),
            reports: path.parent().unwrap_or(Path::new("")).join("reports"),
            name: self.name().to_owned(),
            job,
        })
    }

    /// Puts in the project what came of an action, and keeps a line about it. Segments that somebody has worked on
    /// meanwhile stay as they are.
    ///
    /// # Errors
    /// When the file cannot be written.
    pub fn finish(&mut self, outcome: Outcome) -> Result<Line> {
        if !outcome.fills.is_empty() {
            let mut fills = Vec::with_capacity(outcome.fills.len());
            for f in outcome.fills {
                let free = self.segment(f.segment, &outcome.language);
                if free.is_ok_and(|s| Overwrite::Nothing.takes(&s)) {
                    fills.push(f);
                }
            }
            let how = outcome.action.fill;
            let role = Role::Works(Step::Translator);
            self.fill(&outcome.language, role, &fills, how.confirms(), how.lock)?;
        }
        self.note_done(outcome.said, outcome.file, false)
    }

    /// Keeps a line about something that could not be done.
    ///
    /// # Errors
    /// When the file cannot be written.
    pub fn not_done(&mut self, what: &str, why: &Error) -> Result<Line> {
        let said = text("actions.failed", &[&what, why]);
        self.note_done(said, None, true)
    }

    fn note_done(&mut self, said: String, file: Option<PathBuf>, failed: bool) -> Result<Line> {
        let line = Line {
            at: Self::time(),
            said,
            file,
            failed,
        };
        let mut all = self.actions_done()?;
        all.insert(0, line.clone());
        all.truncate(LINES);
        let written = serde_json::to_string(&all).unwrap_or_default();
        self.set_value(DONE, &written)?;
        Ok(line)
    }
}
