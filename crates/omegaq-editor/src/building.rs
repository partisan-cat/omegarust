// SPDX-License-Identifier: GPL-3.0-or-later
//! What a manager does to the documents and languages of a project on a server, from their copy of it. The server does it;
//! the copy is fetched again afterwards. And pre-translation with the TMs that are there.

use std::{path::PathBuf, sync::atomic::Ordering, time::Instant};

use gpui_kit::*;
use omegaq_core::{
    Language, Result,
    actions::{What, When},
    library::Pretranslation,
    project::{Choices, DocumentId, Overwrite, SegmentId, slices::Slicing},
    tm::Fill,
    wire::{
        Build, Built, Filled, Filling, Inventory, Linked, NewFile, NewVersion, Resource, Sort,
        ToFill, Updates,
    },
};
use omegaq_net::{Of, Server};

use crate::{
    away::Start,
    editor::Editor,
    texts::{language, t, tw},
    work::Incoming,
};

/// So many segments are asked for at once.
const SOME: usize = 500;

/// A file that becomes a new version of a document: sent already, or a version that the server has.
#[derive(Clone, Debug)]
pub struct Newest {
    pub document: DocumentId,
    pub path: PathBuf,
    pub arrival: Option<String>,
    pub version: Option<DocumentId>,
    pub how: Option<omegaq_core::formats::Options>,
}

impl Newest {
    fn there(&self) -> NewVersion {
        NewVersion {
            document: self.document,
            arrival: self.arrival.clone().unwrap_or_default(),
            name: crate::terms::file_name(&self.path),
            version: self.version,
            how: self.how.clone(),
        }
    }
}

/// What the server is asked about new versions.
pub fn updates(all: &[Newest], choices: &Choices) -> Updates {
    Updates {
        files: all.iter().map(Newest::there).collect(),
        choices: choices.clone(),
    }
}

/// Makes a TM and a term base for each new language, and uses them. Gives their names.
fn resources(
    server: &Server,
    project: i64,
    name: &str,
    source: &Language,
    languages: &[(Language, usize)],
) -> Result<Vec<String>> {
    let mut out = Vec::new();
    for (target, _) in languages {
        for sort in [Sort::Tm, Sort::Terms] {
            let new = Resource {
                sort,
                name: format!("{name} ({})", target.code()),
                source: source.code().to_owned(),
                target: target.code().to_owned(),
                ..Resource::default()
            };
            let new: Resource = server.post("/library", &new)?;
            let path = format!(
                "/projects/{project}/languages/{}/library/{}",
                target.code(),
                new.id
            );
            let writes = Linked {
                writes: true,
                ..Linked::default()
            };
            let _: Vec<Linked> = server.put(&path, &writes)?;
            out.push(new.name);
        }
    }
    out.dedup();
    Ok(out)
}

/// Pre-translates new documents in every language. What there is to say about it.
fn fill_new(
    server: &Server,
    project: i64,
    documents: &[DocumentId],
    fills: &[Pretranslation],
) -> Result<Vec<String>> {
    let mut out = Vec::new();
    if fills.is_empty() || documents.is_empty() {
        return Ok(out);
    }
    for of in server.inventory(project)?.languages {
        let (mut filled, mut wanted) = (0, 0);
        for how in fills {
            wanted = 0;
            for document in documents {
                let asked = Filling {
                    document: Some(*document),
                    how: *how,
                    overwrite: Overwrite::Nothing,
                    from: None,
                };
                let done = server.pretranslate(project, &of.language, &asked, |_| true)?;
                filled += done.filled;
                wanted += done.wanted;
            }
        }
        wanted = wanted.max(filled);
        let name = language(of.language.code());
        out.push(tw("fill.language", &[&name, &filled, &wanted]));
    }
    Ok(out)
}

impl Editor {
    /// Whether the person may change the documents of the open project; says it if not.
    pub fn may_build(&mut self, cx: &mut Context<Self>) -> bool {
        let may = self.link.as_ref().is_none_or(|l| l.manager);
        if !may {
            self.say_bad(t("away.for_managers"), cx);
        }
        may
    }

    /// Goes on with what the server knows about the documents and languages.
    pub fn with_inventory(
        &mut self,
        then: impl FnOnce(&mut Self, Inventory, &mut Window, &mut Context<Self>) + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.may_build(cx) {
            return;
        }
        let then =
            |this: &mut Self, all: Inventory, window: &mut Window, cx: &mut Context<Self>| {
                if let Some(link) = &mut this.link {
                    link.inventory = Some(all.clone());
                }
                then(this, all, window, cx);
            };
        self.with_there(|s, of| s.inventory(of.project), then, window, cx);
    }

    /// The documents of the project: in a copy, those of the server.
    pub fn documents_here(&self) -> Vec<(DocumentId, String)> {
        if let Some(all) = self.link.as_ref().and_then(|l| l.inventory.as_ref()) {
            return all.documents.clone();
        }
        let all = self.open.as_ref().map(|o| o.work.documents());
        let all = all.unwrap_or_default().iter();
        all.map(|d| (d.id, d.name.clone())).collect()
    }

    /// Brings documents or new versions there, and does then what the project does by itself: of that, the server
    /// pre-translates. `then` is told what there is to say about it.
    pub fn arrive_there(
        &mut self,
        when: When,
        build: impl FnOnce(&Server, &Of) -> Result<Build> + Send + 'static,
        then: impl FnOnce(&mut Self, Built, Vec<String>, &mut Window, &mut Context<Self>) + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.may_build(cx) {
            return;
        }
        let actions = self.open.as_ref().map(|o| o.work.actions_for(when));
        let actions = actions.and_then(Result::ok).unwrap_or_default();
        let fills = actions.iter().filter(|a| a.what == What::Pretranslate);
        let fills: Vec<Pretranslation> = fills.map(|a| a.fill).collect();
        let work = move |s: &Server, of: &Of| {
            let built = s.build(of.project, &build(s, of)?)?;
            // the documents are there whatever becomes of this
            let said = fill_new(s, of.project, &built.documents, &fills);
            Ok((built, said.unwrap_or_else(|e| vec![e.to_string()])))
        };
        let then = |this: &mut Self,
                    (built, said): (Built, Vec<String>),
                    window: &mut Window,
                    cx: &mut Context<Self>| {
            this.is_built();
            then(this, built, said, window, cx);
        };
        self.with_there(work, then, window, cx);
    }

    /// What is here is not how it is there any more.
    fn is_built(&mut self) {
        if let Some(link) = &mut self.link {
            link.inventory = None;
            link.is_old = true;
            link.next = Instant::now();
        }
    }

    /// Does something there.
    pub fn build_there(
        &mut self,
        build: impl FnOnce(&Server, &Of) -> Result<Build> + Send + 'static,
        then: impl FnOnce(&mut Self, Built, &mut Window, &mut Context<Self>) + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.may_build(cx) {
            return;
        }
        let work = move |s: &Server, of: &Of| s.build(of.project, &build(s, of)?);
        let then = |this: &mut Self, built: Built, window: &mut Window, cx: &mut Context<Self>| {
            this.is_built();
            then(this, built, window, cx);
        };
        self.with_there(work, then, window, cx);
    }

    /// Fetches the copy again, and goes to a document.
    pub fn fetch_again(
        &mut self,
        document: Option<DocumentId>,
        list: Option<(String, Vec<SegmentId>)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (Some(o), Some(link)) = (&self.open, &self.link) else {
            return;
        };
        let (of, name) = (link.of.clone(), o.work.name().to_owned());
        let start = Start {
            document,
            list,
            again: true,
            ..Start::default()
        };
        self.open_there(of.project, &name, of.language, start, window, cx);
    }

    /// Opens a document of the project, maybe in another language.
    pub fn go_there(
        &mut self,
        document: DocumentId,
        to: Language,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (Some(o), Some(link)) = (&self.open, &self.link) else {
            return;
        };
        let (project, name) = (link.of.project, o.work.name().to_owned());
        let here = o.work.documents().iter().any(|d| d.id == document);
        let start = Start {
            document: Some(document),
            again: !here,
            ..Start::default()
        };
        self.home = None;
        self.open_there(project, &name, to, start, window, cx);
    }

    // ------------------------------------------------------------------ documents and languages

    pub fn add_there(&mut self, files: Vec<Incoming>, window: &mut Window, cx: &mut Context<Self>) {
        let n = files.len();
        let build = move |s: &Server, of: &Of| {
            let mut new = Vec::new();
            for f in files {
                new.push(NewFile {
                    arrival: s.arrive(of.project, &f.path)?,
                    name: crate::terms::file_name(&f.path),
                    options: f.options,
                    cutting: f.cutting,
                });
            }
            Ok(Build::Add { files: new })
        };
        let then = move |this: &mut Self,
                         built: Built,
                         filled: Vec<String>,
                         window: &mut Window,
                         cx: &mut Context<Self>| {
            this.coming = None;
            this.fetch_again(built.documents.first().copied(), None, window, cx);
            let said = [vec![tw("building.added", &[&n])], filled].concat();
            this.say(said.join("\n"), cx);
        };
        self.say(t("building.sending"), cx);
        self.arrive_there(When::Import, build, then, window, cx);
    }

    /// `with_resources`: each gets a TM and a term base in the library of the server.
    pub fn add_languages_there(
        &mut self,
        all: Vec<Language>,
        with_resources: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.may_build(cx) {
            return;
        }
        let Some(o) = &self.open else {
            return;
        };
        let (name, source) = (o.work.name().to_owned(), o.work.source_language().clone());
        let work = move |s: &Server, of: &Of| {
            let built = s.build(of.project, &Build::Languages { all })?;
            let made = if with_resources {
                resources(s, of.project, &name, &source, &built.languages)
            } else {
                Ok(Vec::new())
            };
            Ok((built, made))
        };
        let then = move |this: &mut Self,
                         (built, made): (Built, Result<Vec<String>>),
                         window: &mut Window,
                         cx: &mut Context<Self>| {
            let of = |(l, n): &(Language, usize)| match n {
                0 => language(l.code()),
                n => tw("project.languages.with", &[&language(l.code()), n]),
            };
            let names: Vec<String> = built.languages.iter().map(of).collect();
            let mut said = vec![tw("project.languages.added", &[&names.join(", ")])];
            match made {
                Ok(made) if made.is_empty() => {}
                Ok(made) => said.push(tw("building.resources", &[&made.join(", ")])),
                // the languages are there all the same
                Err(e) => said.push(e.to_string()),
            }
            if let Some(link) = &mut this.link {
                link.inventory = None;
            }
            this.languages_added(built.languages.first().map(|(l, _)| l.clone()), window, cx);
            this.say(said.join("\n"), cx);
        };
        self.with_there(work, then, window, cx);
    }

    /// Something small on the page of the project, which then shows it.
    pub fn change_there(&mut self, build: Build, window: &mut Window, cx: &mut Context<Self>) {
        let then = |this: &mut Self, _, window: &mut Window, cx: &mut Context<Self>| {
            this.renew_home(window, cx);
        };
        self.build_there(move |_, _| Ok(build), then, window, cx);
    }

    pub fn slice_there(
        &mut self,
        document: DocumentId,
        slicing: &Slicing,
        then: impl FnOnce(&mut Self, &mut Window, &mut Context<Self>) + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let slices = slicing.slices();
        let build = Build::Slices { document, slices };
        let then = |this: &mut Self, _, window: &mut Window, cx: &mut Context<Self>| {
            then(this, window, cx);
        };
        self.build_there(move |_, _| Ok(build), then, window, cx);
    }

    // ------------------------------------------------------------------ pre-translation

    /// Pre-translates with the TMs of the server. A manager has it done there; the others fill in their copy, and what they
    /// did goes there as always.
    pub fn pretranslate_there(
        &mut self,
        (all, languages): (bool, bool),
        how: Pretranslation,
        overwrite: Overwrite,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.save_typed(cx);
        let (Some(o), Some(link)) = (&self.open, &self.link) else {
            return;
        };
        let wanted = o.work.to_fill(all || languages, overwrite);
        let (manager, view) = (link.manager, o.work.view().is_some());
        let document = o
            .work
            .document()
            .map(|d| d.id)
            .filter(|_| !all && !languages);
        let Some(wanted) = self.tell(wanted, cx) else {
            return;
        };
        let ids: Vec<SegmentId> = wanted.iter().map(|w| w.segment).collect();
        if !manager || view && !all && !languages {
            return self.fill_from_there(ids, how, window, cx);
        }
        let (done, stop) = self.begin_busy(if languages { 0 } else { ids.len() }, cx);
        let asked = Filling {
            document,
            how,
            overwrite,
            from: None,
        };
        let work = move |s: &Server, of: &Of| {
            let targets = if languages {
                let all = s.inventory(of.project)?.languages.into_iter();
                all.map(|l| l.language).collect()
            } else {
                vec![of.language.clone()]
            };
            let mut out: Vec<(Language, Filled)> = Vec::new();
            for to in targets {
                let before = done.load(Ordering::Relaxed);
                let filled = s.pretranslate(of.project, &to, &asked, |f| {
                    done.store(before + f.wanted, Ordering::Relaxed);
                    !stop.load(Ordering::Relaxed)
                })?;
                out.push((to, filled));
                if stop.load(Ordering::Relaxed) {
                    break;
                }
            }
            Ok(out)
        };
        let then = move |this: &mut Self,
                         all: Vec<(Language, Filled)>,
                         _: &mut Window,
                         cx: &mut Context<Self>| {
            this.busy = None;
            let one = |(l, f): &(Language, Filled)| {
                tw(
                    "fill.language",
                    &[&language(l.code()), &f.filled, &f.wanted],
                )
            };
            let mut said: Vec<String> = all.iter().map(one).collect();
            let unclear: usize = all.iter().map(|(_, f)| f.unclear).sum();
            if unclear > 0 && how.confirms() {
                said.push(tw("fill.unclear", &[&unclear]));
            }
            this.say(said.join("\n"), cx);
        };
        self.with_there(work, then, window, cx);
    }

    fn fill_from_there(
        &mut self,
        ids: Vec<SegmentId>,
        how: Pretranslation,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let count = ids.len();
        let (done, stop) = self.begin_busy(count, cx);
        let filling = how.filling();
        let work = move |s: &Server, of: &Of| {
            let mut out: Vec<Fill> = Vec::new();
            let mut at = 0;
            while at < ids.len() && !stop.load(Ordering::Relaxed) {
                let asked = ToFill {
                    segments: ids.iter().skip(at).take(SOME).copied().collect(),
                    lowest: filling.lowest,
                    sure_from: filling.sure_from,
                };
                let some = s.fills(of, &asked)?;
                for f in some.found {
                    out.push(Fill {
                        segment: f.segment,
                        text: f.text.text()?,
                        rate: f.rate,
                        sure: f.sure,
                        unclear: f.unclear,
                    });
                }
                at += some.looked.max(1);
                done.store(at, Ordering::Relaxed);
            }
            Ok(out)
        };
        let then =
            move |this: &mut Self, fills: Vec<Fill>, _: &mut Window, cx: &mut Context<Self>| {
                this.busy = None;
                let Some(o) = &mut this.open else {
                    return;
                };
                let confirm = how.confirms();
                // only a manager locks
                let kept = o.work.fill(&fills, confirm, false);
                o.progress = o.work.progress();
                if this.tell(kept, cx).is_none() {
                    return;
                }
                let sure = fills.iter().filter(|f| f.sure && confirm).count();
                let left = count - fills.len();
                this.say(tw("fill.done", &[&fills.len(), &left, &sure]), cx);
                this.load_matches(cx);
            };
        self.with_there(work, then, window, cx);
    }
}
