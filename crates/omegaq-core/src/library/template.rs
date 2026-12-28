// SPDX-License-Identifier: GPL-3.0-or-later
//! What new projects of a kind have in common: languages, how documents are read, TMs and term bases, QA, limits.

use std::path::Path;

use serde::{Deserialize, Serialize};

use super::{About, Kind, Library, name_of};
use crate::{
    Error, Language, Result,
    actions::Action,
    formats::{Mark, Options},
    limits::Limits,
    project::{Attached, Cutting, Details, Project, lqa::Lqa},
    qa::Profiles,
    queries::QuerySheet,
    screenshots::Screenshots,
    segmentation::OwnRules,
    terms::Platform,
    tm::Filling,
    workflow::Step,
};

/// New TMs or term bases for a project: one for each language.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Making {
    pub new: bool,
    /// How they are called; see [`name_of`].
    pub pattern: String,
}

/// What pre-translation does with a new project.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Pretranslation {
    /// The lowest match that is used, 50 to 102.
    pub lowest: u8,
    /// Matches from here on are confirmed; 0: none.
    pub confirm_from: u8,
    /// Matches from there on are locked too; from 101% on when none is confirmed.
    pub lock: bool,
}

impl Default for Pretranslation {
    fn default() -> Self {
        Self {
            lowest: 100,
            confirm_from: 0,
            lock: false,
        }
    }
}

impl Pretranslation {
    #[must_use]
    pub fn confirms(self) -> bool {
        self.confirm_from > 0
    }

    #[must_use]
    pub fn filling(self) -> Filling {
        Filling {
            lowest: self.lowest,
            sure_from: if self.confirms() {
                self.confirm_from
            } else {
                101
            },
            only_clear: true,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Template {
    pub name: String,
    pub details: Details,
    /// Languages, as codes.
    pub source: String,
    pub targets: Vec<String>,
    /// A segment for each paragraph, entry or cell, and not for each sentence.
    pub whole: bool,
    pub breaks_as_tags: bool,
    /// A message with plural or gender forms is one segment, and not one for each form.
    pub whole_messages: bool,
    pub cuts: OwnRules,
    pub marks: Vec<Mark>,
    pub tms: Making,
    pub terms: Making,
    /// The master TM, which is made if the library has none of its name.
    pub master: Making,
    /// TMs and term bases of the library, by name: each is used for the languages that it is for.
    pub use_tms: Vec<String>,
    pub use_terms: Vec<String>,
    /// Changes are tracked from this step on: its [`step_name`]. Empty: from none.
    pub track_from: String,
    /// An earlier role may change what a later one has confirmed.
    pub open_to_earlier: bool,
    /// How LQA works, if it is not the usual.
    #[serde(skip_serializing_if = "Lqa::is_usual")]
    pub lqa: Lqa,
    /// What QA checks, if it is not the usual.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub qa: Option<Profiles>,
    #[serde(skip_serializing_if = "Limits::is_empty")]
    pub limits: Limits,
    /// The platforms whose segments have terms of their own.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub platforms: Vec<Platform>,
    /// The query sheet of its projects. `None`: they have none.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub queries: Option<QuerySheet>,
    /// Where the screenshots of its projects are.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub screenshots: Option<Screenshots>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pretranslate: Option<Pretranslation>,
    /// What its projects do by themselves.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub actions: Vec<Action>,
}

impl Default for Template {
    fn default() -> Self {
        let making = |pattern: &str| Making {
            new: true,
            pattern: pattern.to_owned(),
        };
        Self {
            name: String::new(),
            details: Details::default(),
            source: String::new(),
            targets: Vec::new(),
            whole: false,
            breaks_as_tags: false,
            whole_messages: false,
            cuts: OwnRules::default(),
            marks: Vec::new(),
            tms: making("{project}-TM-{lang}"),
            terms: making("{project}-TB-{lang}"),
            master: Making {
                new: false,
                ..making("{client}-Master-{lang}")
            },
            use_tms: Vec::new(),
            use_terms: Vec::new(),
            track_from: step_name(Step::Reviewer1).to_owned(),
            open_to_earlier: false,
            lqa: Lqa::default(),
            qa: None,
            limits: Limits::default(),
            platforms: Vec::new(),
            queries: None,
            screenshots: None,
            pretranslate: None,
            actions: Vec::new(),
        }
    }
}

/// A TM or term base that a project got.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Made {
    pub kind: Kind,
    pub name: String,
    /// It was in the library already.
    pub was_there: bool,
}

/// What a project got from a template.
#[derive(Debug, Default)]
pub struct SetUp {
    pub made: Vec<Made>,
    /// What could not be done. The project works without it.
    pub wrong: Vec<Error>,
}

impl Template {
    /// The TMs or term bases of the library that it uses, by name.
    #[must_use]
    pub fn names(&self, kind: Kind) -> &[String] {
        match kind {
            Kind::Tm => &self.use_tms,
            Kind::Terms => &self.use_terms,
        }
    }

    pub(super) fn names_mut(&mut self, kind: Kind) -> &mut Vec<String> {
        match kind {
            Kind::Tm => &mut self.use_tms,
            Kind::Terms => &mut self.use_terms,
        }
    }

    /// # Errors
    /// When the file cannot be read or is not a template.
    pub fn read(file: &Path) -> Result<Self> {
        let bytes =
            std::fs::read(file).map_err(|e| Error::new("file.not_read", &[&file.display(), &e]))?;
        serde_json::from_slice(&bytes)
            .map_err(|_| Error::new("template.not_one", &[&file.display()]))
    }

    /// How documents are cut into segments.
    #[must_use]
    pub fn cutting(&self) -> Cutting {
        if self.whole {
            Cutting::Paragraphs
        } else {
            Cutting::Own(self.cuts.clone())
        }
    }

    /// How documents are read, besides what they say themselves.
    #[must_use]
    pub fn options(&self) -> Options {
        Options {
            marks: self.marks.clone(),
            breaks_as_tags: self.breaks_as_tags,
            forms: !self.whole_messages,
            ..Options::default()
        }
    }

    /// Gives a new project what the template has, besides its languages and documents.
    ///
    /// # Errors
    /// When the project file cannot be written. What the library cannot give is said in the answer.
    pub fn set_up(&self, project: &mut Project, library: &Library) -> Result<SetUp> {
        project.set_details(&self.details)?;
        if let Some(profiles) = &self.qa {
            project.set_profiles(profiles)?;
        }
        if !self.limits.is_empty() {
            project.set_limits(&self.limits)?;
        }
        project.set_open_to_earlier(self.open_to_earlier)?;
        project.set_lqa(&self.lqa)?;
        project.set_platforms(&self.platforms)?;
        project.set_query_sheet(self.queries.as_ref())?;
        project.set_screenshots(self.screenshots.as_ref())?;
        project.set_actions(&self.actions)?;
        let from = Step::ALL
            .iter()
            .position(|&s| step_name(s) == self.track_from);
        for (i, step) in Step::ALL.into_iter().enumerate() {
            project.set_tracks(step, from.is_some_and(|from| i >= from))?;
        }
        let languages: Vec<Language> = project.targets().cloned().collect();
        self.resources(project, library, &languages)
    }

    /// Gives a project its TMs and term bases for these languages: new ones, or those of their name that the library
    /// has already; and the ones that are to be used besides.
    ///
    /// # Errors
    /// When the project file cannot be written.
    pub fn resources(
        &self,
        project: &mut Project,
        library: &Library,
        languages: &[Language],
    ) -> Result<SetUp> {
        let mut out = SetUp::default();
        let project_name = project.name().to_owned();
        let several = project.targets().count() > 1;
        let about = About {
            client: self.details.client.clone(),
            subject: self.details.subject.clone(),
            domain: self.details.domain.clone(),
            project: project.name().to_owned(),
            created_by: project.person().to_owned(),
            ..About::default()
        };
        let source = project.source().clone();
        let named = |pattern: &str, language: &Language| {
            let mut pattern = pattern.trim().to_owned();
            if several && !pattern.contains("{lang}") {
                // one for each language, and never one for all
                pattern.push_str("-{lang}");
            }
            let client = &self.details.client;
            name_of(&pattern, &project_name, &source, language, client)
        };
        for (kind, making, using) in [
            (Kind::Tm, &self.tms, &self.use_tms),
            (Kind::Terms, &self.terms, &self.use_terms),
        ] {
            let all = match library.list(kind) {
                Ok(all) => all,
                Err(e) => {
                    out.wrong.push(e);
                    continue;
                }
            };
            for name in using {
                if !all.iter().any(|r| r.name == *name) {
                    out.wrong.push(Error::new("library.missing", &[name]));
                }
            }
            for language in languages {
                // confirmed translations and new terms go into the new one, else into the first one
                let mut writes = true;
                if making.new {
                    let name = named(&making.pattern, language);
                    let there = library.find(kind, &name)?;
                    let was_there = there.is_some();
                    let new = match there {
                        Some(there) if there.fits(&source, language) => Ok(there),
                        Some(_) => Err(Error::new("library.languages", &[&name])),
                        None => library.create(kind, &name, &source, language, about.clone()),
                    };
                    match new {
                        Ok(new) => {
                            attach(project, kind, language, &new.path, true)?;
                            writes = false;
                            out.made.push(Made {
                                kind,
                                name: new.name,
                                was_there,
                            });
                        }
                        Err(e) => out.wrong.push(e),
                    }
                }
                let used = all.iter().filter(|r| using.contains(&r.name));
                for r in used.filter(|r| r.fits(&source, language)) {
                    let new = out.made.iter().any(|m| m.kind == kind && m.name == r.name);
                    if !new {
                        attach(project, kind, language, &r.path, writes)?;
                        writes = false;
                    }
                }
            }
        }
        if self.master.new {
            for language in languages {
                let name = named(&self.master.pattern, language);
                // it is not this project's alone
                let about = About {
                    project: String::new(),
                    ..about.clone()
                };
                let (there, made) = match library.find(Kind::Tm, &name)? {
                    Some(there) if there.fits(&source, language) => (Ok(there), false),
                    Some(_) => (Err(Error::new("library.languages", &[&name])), false),
                    None => {
                        let new = library.create(Kind::Tm, &name, &source, language, about);
                        (new, true)
                    }
                };
                match there {
                    Ok(tm) => {
                        let is_it = |a: &Attached| a.path == tm.path;
                        let mut used = project.memories(language)?;
                        if !used.iter().any(is_it) {
                            project.attach(language, &tm.path, false)?;
                            used = project.memories(language)?;
                        }
                        let id = used.into_iter().find(is_it).map(|a| a.id);
                        project.set_master(language, id)?;
                        if !out.made.iter().any(|m| m.name == tm.name) {
                            out.made.push(Made {
                                kind: Kind::Tm,
                                name: tm.name,
                                was_there: !made,
                            });
                        }
                    }
                    Err(e) => out.wrong.push(e),
                }
            }
        }
        Ok(out)
    }

    /// What a project has, for others like it. Its TMs and term bases are used too if they are in the library, but for
    /// those that carry the project's name: the others get their own.
    ///
    /// # Errors
    /// When the project file cannot be read.
    pub fn of(project: &Project, project_file: &Path, library: &Library) -> Result<Self> {
        let mut out = Self {
            details: project.details()?,
            source: project.source().to_string(),
            targets: project.targets().map(ToString::to_string).collect(),
            limits: project.limits()?,
            open_to_earlier: project.open_to_earlier(),
            lqa: project.lqa().clone(),
            platforms: project.platforms()?,
            queries: project.query_sheet()?,
            screenshots: project.screenshots()?,
            actions: project.actions()?,
            ..Self::default()
        };
        let profiles = project.profiles()?;
        out.qa = (profiles != Profiles::default()).then_some(profiles);
        let tracked = Step::ALL
            .into_iter()
            .find(|&s| project.tracks(crate::workflow::Role::Works(s)));
        out.track_from = tracked.map(|s| step_name(s).to_owned()).unwrap_or_default();
        // the last document says how they are read now
        if let Some(last) = project.documents()?.last() {
            let options = project.options(last.id)?;
            out.marks = options.marks;
            out.breaks_as_tags = options.breaks_as_tags;
            match project.cutting(last.id)? {
                None => out.whole = true,
                Some(own) => out.cuts = own,
            }
        }
        let folder = project_file.parent().unwrap_or(Path::new(""));
        let mut masters = Vec::new();
        for language in project.targets() {
            if let Some(master) = project.master(language)? {
                let path = folder.join(master.path);
                let all = library.list(Kind::Tm)?;
                if let Some(r) = all.into_iter().find(|r| r.path == path) {
                    if masters.is_empty() {
                        out.master = Making {
                            new: true,
                            pattern: r.name.replace(language.code(), "{lang}"),
                        };
                    }
                    masters.push(r.name);
                }
            }
        }
        for kind in Kind::ALL {
            let all = library.list(kind)?;
            let mut names = Vec::new();
            for language in project.targets() {
                let used = match kind {
                    Kind::Tm => project.memories(language)?,
                    Kind::Terms => project.term_bases(language)?,
                };
                for a in used {
                    let path = folder.join(a.path);
                    let own =
                        |r: &&super::Resource| r.path == path && r.about.project != project.name();
                    if let Some(r) = all.iter().find(own)
                        && !names.contains(&r.name)
                    {
                        names.push(r.name.clone());
                    }
                }
            }
            names.retain(|n| kind != Kind::Tm || !masters.contains(n));
            match kind {
                Kind::Tm => out.use_tms = names,
                Kind::Terms => out.use_terms = names,
            }
        }
        Ok(out)
    }
}

/// "translator", "reviewer1" or "reviewer2".
#[must_use]
pub fn step_name(step: Step) -> &'static str {
    step.key().trim_start_matches("step.")
}

fn attach(
    project: &mut Project,
    kind: Kind,
    language: &Language,
    path: &Path,
    writes: bool,
) -> Result<()> {
    match kind {
        Kind::Tm => project.attach(language, path, writes),
        Kind::Terms => project.attach_terms(language, path, writes),
    }
}
