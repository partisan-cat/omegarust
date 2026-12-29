// SPDX-License-Identifier: GPL-3.0-or-later
//! Working in a project of a server: the grid has a copy of what the person may read, on this computer, and both sides
//! are kept in step while it is open. What cannot be sent waits in the copy.

use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

use gpui_kit::*;
use omegaq_core::{
    Error, Language, Result, Text,
    files::person_folder,
    project::{Project, SegmentId, Sent, State},
    terms::{Entry, Status},
    tm::{self, Offer, concordance},
    wire::{
        Hits, Inventory, Linked, Match, Mine, Near, NewTerm, News, Opened, Part, Person, Since,
        Sort, Took,
    },
    workflow::Role,
};
use omegaq_net::{Of, Server};

use crate::{
    editor::{Editor, Page},
    server::{Sure, Tab},
    texts::{t, tw},
    work::Work,
};

/// How often both sides are asked what is new.
const EVERY: Duration = Duration::from_secs(3);
/// The same after something went wrong.
const LATER: Duration = Duration::from_secs(10);
/// How long the server's matches for a segment are good.
const GOOD: Duration = Duration::from_secs(60);
/// The folder for the term bases, beside the copies.
const TERMS: &str = "terms";
/// The most segments that are sent at a time.
const MOST: usize = 500;

/// The connection of the open project, if it is a copy of one on a server.
pub struct Link {
    pub of: Of,
    pub server: String,
    /// The person manages the project.
    pub manager: bool,
    /// What the person is in each document.
    parts: HashMap<i64, Vec<Part>>,
    pub since: Since,
    /// The team's version when the rights were read.
    team: Option<i64>,
    pub busy: bool,
    pub next: Instant,
    /// What is wrong at the moment; `None`: both are in step, or will be soon.
    pub trouble: Option<Error>,
    /// How many segments have something that the server does not have yet.
    pub unsent: usize,
    /// Versions of segments that the server will never take.
    pub refused: HashSet<(SegmentId, i64)>,
    /// The term bases that came from there, and the one for new terms.
    bases: Vec<PathBuf>,
    adds_to: Option<(i64, PathBuf)>,
    /// Matches from there, and when they came; `None`: they were asked for.
    offers: HashMap<SegmentId, (Instant, Option<Vec<Offer>>)>,
    /// Who else is in segments that the person may read.
    pub near: Vec<Near>,
    /// What this program has joined and split, the last one last: how many changes of the copy could be taken back then,
    /// and the segments that came of it.
    pub cuts: Vec<(usize, Vec<State>)>,
    /// Where the documents were written to.
    pub exports: HashMap<i64, PathBuf>,
    /// The documents and languages of the project, for a manager who has asked for them.
    pub inventory: Option<Inventory>,
    /// This person has changed them, and the copy is from before.
    pub is_old: bool,
}

/// Where in a copy to begin.
#[derive(Clone, Debug, Default)]
pub struct Start {
    pub document: Option<i64>,
    pub segment: Option<SegmentId>,
    pub part: Option<Part>,
    /// The copy is fetched again, also when it is the open one.
    pub again: bool,
    /// Begins on the page of the project.
    pub home: bool,
    /// Segments for a view of this name.
    pub list: Option<(String, Vec<SegmentId>)>,
}

/// A copy that is ready to be opened.
struct Ready {
    file: PathBuf,
    /// Nothing, if the server does not answer.
    there: Option<There>,
    /// Texts that wait beside their segments now.
    beside: usize,
    /// Work that is only in an older copy: in how many segments, and where that is.
    left: Option<(usize, PathBuf)>,
    trouble: Option<Error>,
}

struct There {
    opened: Opened,
    bases: Vec<(i64, PathBuf, bool)>,
}

/// The folder for the copies of a project.
fn folder(server: &str, user: &str, project: i64) -> Option<PathBuf> {
    let plain = |name: &str| -> String {
        let name = name
            .trim_start_matches("https://")
            .trim_start_matches("http://");
        let fits = |c: char| c.is_alphanumeric() || "-_.".contains(c);
        name.chars()
            .map(|c| if fits(c) { c } else { '_' })
            .collect()
    };
    let folder = person_folder()?.join("copies");
    let folder = folder.join(plain(server)).join(plain(user));
    Some(folder.join(project.to_string()))
}

/// The file of a copy: the one that is there, whatever the project was called then, or a new name.
fn file_in(folder: &Path, name: &str, language: &Language) -> PathBuf {
    let end = format!(" ({}).omegaq", language.code());
    let there = std::fs::read_dir(folder).into_iter().flatten().flatten();
    let there = there.map(|e| e.path()).find(|p| {
        let name = p.file_name().map(|n| n.to_string_lossy().into_owned());
        name.is_some_and(|n| n.ends_with(&end))
    });
    there.unwrap_or_else(|| folder.join(format!("{}{end}", plain(name))))
}

/// A name that a file can have.
fn plain(name: &str) -> String {
    let odd = |c: char| c.is_control() || "<>:\"/\\|?*".contains(c);
    let name: String = name.chars().map(|c| if odd(c) { '_' } else { c }).collect();
    name.trim().trim_matches('.').chars().take(80).collect()
}

/// "Farm (es-419).omegaq", and not an older one that was kept: "Farm (es-419) (1).omegaq".
fn is_copy(file: &Path) -> bool {
    let name = file.file_name().map(|n| n.to_string_lossy().into_owned());
    let name = name.unwrap_or_default();
    let inside = name
        .strip_suffix(").omegaq")
        .and_then(|n| n.rsplit_once('('));
    inside.is_some_and(|(_, code)| code.parse::<u32>().is_err() && code.parse::<Language>().is_ok())
}

/// Fetches the term bases that the project uses.
fn bases(server: &Server, of: &Of, file: &Path) -> Result<Vec<(i64, PathBuf, bool)>> {
    let path = format!("/projects/{}/languages/{}", of.project, of.language.code());
    let all: Vec<Linked> = server.get(&format!("{path}/library"))?;
    let mut out = Vec::new();
    for l in all.into_iter().filter(|l| l.sort == Sort::Terms) {
        // the pane shows it by its name
        let to = file.with_file_name(TERMS).join(l.id.to_string());
        let odd = |e: std::io::Error| Error::new("file.not_written", &[&to.display(), &e]);
        std::fs::create_dir_all(&to).map_err(odd)?;
        let to = to.join(format!("{}.tsv", plain(&l.name)));
        server.fetch_file(&format!("{path}/terms/{}", l.id), &to)?;
        out.push((l.id, to, l.writes));
    }
    Ok(out)
}

/// Brings a copy in step, or fetches it. A server that does not answer is no trouble if there is a copy already.
fn prepare(server: &Server, person: &Person, of: &Of, file: PathBuf) -> Result<Ready> {
    let mut out = Ready {
        file,
        there: None,
        beside: 0,
        left: None,
        trouble: None,
    };
    let opened: Opened = match server.get(&format!("/projects/{}", of.project)) {
        Ok(opened) => opened,
        // away, or of a version that this program cannot talk to: what is here can still be read and worked on
        Err(e)
            if ["server.away", "server.update", "server.older"].contains(&e.key)
                && out.file.exists() =>
        {
            out.trouble = Some(e);
            return Ok(out);
        }
        Err(e) => return Err(e),
    };
    let mut fetch = true;
    if out.file.exists() {
        let mut copy = Project::open(&out.file, &person.name)?;
        let kept = server.keep_in_step(of, None, &mut copy)?;
        copy.settle()?;
        (out.beside, fetch) = (kept.beside, kept.other);
    } else if let Some(folder) = out.file.parent() {
        let odd = |e: std::io::Error| Error::new("file.not_written", &[&folder.display(), &e]);
        std::fs::create_dir_all(folder).map_err(odd)?;
    }
    if fetch {
        out.left = server.fetch_copy(of, person, &out.file)?;
    }
    let bases = bases(server, of, &out.file)?;
    out.there = Some(There { opened, bases });
    Ok(out)
}

/// Uses the term bases that came with a copy, and not those that the project does not use any more.
fn use_bases(work: &mut Work, all: &[(i64, PathBuf, bool)]) -> Result<()> {
    let folder = work.path().parent().map(|f| f.join(TERMS));
    let files: Vec<PathBuf> = work
        .term_files()?
        .into_iter()
        .map(|(path, _)| path)
        .collect();
    let attached: Vec<i64> = work.term_bases()?.iter().map(|a| a.id).collect();
    for (path, id) in files.iter().zip(attached) {
        let from_there = folder.as_ref().is_some_and(|f| path.starts_with(f));
        if from_there && !all.iter().any(|(_, p, _)| p == path) {
            work.detach_terms(id)?;
        }
    }
    for (_, path, writes) in all {
        work.attach_terms(path, *writes)?;
    }
    Ok(())
}

/// Matches from the server like the ones from here.
fn offers(all: Vec<Match>, source: &Text) -> Vec<Offer> {
    let one = |m: Match| Offer {
        from: if m.from.is_empty() {
            tm::From::Project
        } else {
            tm::From::Memory(m.from)
        },
        found: tm::Match {
            rate: m.rate,
            id: 0,
            entry: tm::Entry {
                source: Text::from_spelled(&m.source, source),
                target: Text::from_spelled(&m.target, source),
                context: tm::Context::default(),
                document: m.document,
                created_by: m.by.clone(),
                created_at: m.at,
                changed_by: m.by,
                changed_at: m.at,
                more: Vec::new(),
            },
        },
    };
    all.into_iter().map(one).collect()
}

/// The best of both, without those that say the same.
pub fn together(own: &[Offer], theirs: &[Offer], source: &Text, most: usize) -> Vec<Offer> {
    let mut out = own.to_vec();
    for o in theirs {
        let text = o.fitted(source);
        let same = |k: &&mut Offer| {
            k.found.entry.source == o.found.entry.source && k.fitted(source) == text
        };
        match out.iter_mut().find(same) {
            // in its place in the document, only the server knows it from another project
            Some(k) if k.found.rate < o.found.rate => *k = o.clone(),
            Some(_) => {}
            None => out.push(o.clone()),
        }
    }
    out.sort_by_key(|o| std::cmp::Reverse(o.found.rate));
    out.truncate(most);
    out
}

impl Link {
    fn part(&self, document: i64, role: Role) -> Option<Part> {
        let own = self.parts.get(&document).map_or(&[][..], Vec::as_slice);
        let now = |p: &&Part| p.step().map_or(Role::Lqa, Role::Works) == role;
        own.iter().find(now).copied()
    }

    /// Whether the person may work as this in a document.
    pub fn allows(&self, document: i64, role: Role) -> bool {
        self.manager || self.part(document, role).is_some()
    }
}

impl Editor {
    /// The server, if the person is signed in at the one that the open copy belongs to.
    pub fn there(&self) -> Option<(Server, Of)> {
        let link = self.link.as_ref()?;
        let server = self.on_server.way_in()?;
        (server.place().address == link.server).then(|| (server, link.of.clone()))
    }

    /// Who works in the open project: the account, if it is one of a server.
    pub fn person_here(&self) -> String {
        let away = self.open.as_ref().and_then(|o| o.work.away());
        away.map_or_else(|| self.settings.person(), |a| a.name.clone())
    }

    // ------------------------------------------------------------------ opening

    /// Opens what the person has to do in a project of the server, in a language, in the grid.
    pub fn open_there(
        &mut self,
        project: i64,
        name: &str,
        language: Language,
        start: Start,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (Some(server), Some(person)) = (self.on_server.way_in(), self.on_server.person.clone())
        else {
            return self.say_bad(t("server.sign_in.first"), cx);
        };
        let of = Of { project, language };
        let here = self
            .link
            .as_ref()
            .is_some_and(|l| l.of == of && l.server == server.place().address && !l.is_old);
        if here && start.segment.is_none() && !start.again {
            self.page = Page::Grid;
            self.begin_there(&start, window, cx);
            if start.home {
                self.enter_page(Page::Home, window, cx);
            }
            return;
        }
        let Some(folder) = folder(&server.place().address, &person.user, project) else {
            return self.say_bad(t("away.no_folder"), cx);
        };
        let file = file_in(&folder, name, &of.language);
        // the copy must not be open while it is looked at beside the window
        self.close_project(window, cx);
        self.page = Page::Server;
        let then =
            move |this: &mut Self, ready: Ready, window: &mut Window, cx: &mut Context<Self>| {
                this.open_copy(ready, &start, window, cx);
            };
        self.with_server(move |s| prepare(s, &person, &of, file), then, window, cx);
    }

    fn open_copy(
        &mut self,
        ready: Ready,
        start: &Start,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let done = Work::open(&ready.file, "");
        let Some(mut work) = self.tell(done, cx) else {
            return;
        };
        if let Some(there) = &ready.there {
            let done = use_bases(&mut work, &there.bases);
            self.tell(done, cx);
        }
        self.start_work(work, window, cx);
        self.begin_link(window, cx);
        if let (Some(there), Some(link)) = (&ready.there, &mut self.link) {
            link.adds_to = there.bases.iter().find(|b| b.2).map(|b| (b.0, b.1.clone()));
            link.bases = there.bases.iter().map(|b| b.1.clone()).collect();
        }
        if let Some(there) = &ready.there {
            self.take_rights(&there.opened);
        }
        self.begin_there(start, window, cx);
        if start.home {
            self.enter_page(Page::Home, window, cx);
        }
        if let (Some((name, all)), Some(o)) = (&start.list, &mut self.open) {
            let seen = o.work.list_view(name, all);
            if let Some(seen) = self.tell(seen, cx).filter(|n| *n > 0) {
                self.say(tw("update.view.made", &[&seen]), cx);
            }
        }
        if let Some(e) = ready.trouble {
            self.say_bad(tw("away.without", &[&e]), cx);
        }
        self.say_beside(ready.beside, cx);
        if let Some((n, file)) = ready.left {
            self.say_with_file(tw("away.left", &[&n, &file.display()]), &file, cx);
        }
        if ready.there.is_some() {
            self.read_mine(window, cx);
        }
    }

    /// The open project is a copy, wherever it was opened from.
    pub fn begin_link(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(o) = &self.open else {
            return;
        };
        let Some(away) = o.work.away().cloned() else {
            return;
        };
        self.link = Some(Link {
            of: Of {
                project: away.project,
                language: o.work.language().clone(),
            },
            server: away.server.clone(),
            manager: false,
            parts: HashMap::new(),
            since: Since::default(),
            team: None,
            busy: false,
            next: Instant::now(),
            trouble: None,
            unsent: o.work.count_unsent().unwrap_or_default(),
            refused: HashSet::new(),
            bases: Vec::new(),
            adds_to: None,
            offers: HashMap::new(),
            near: Vec::new(),
            cuts: Vec::new(),
            exports: HashMap::new(),
            inventory: None,
            is_old: false,
        });
        if self.on_server.way_in().is_none() && self.settings.server.address == away.server {
            self.sign_in_again(window, cx);
        }
    }

    /// What the person is in each document, and which cannot be worked on now.
    fn take_rights(&mut self, opened: &Opened) {
        let (Some(o), Some(link)) = (&mut self.open, &mut self.link) else {
            return;
        };
        link.manager = opened.about.manager;
        o.work.manage(link.manager);
        let code = link.of.language.code();
        let work = || opened.work.iter().filter(|w| w.language == code);
        link.parts = work().map(|w| (w.document, w.parts.clone())).collect();
        let closed = work().filter_map(|w| Some((w.document, Error::from(w.closed.clone()?))));
        o.work.close_documents(closed.collect());
        self.fit_role();
    }

    /// Works as what the person is in the open document.
    pub fn fit_role(&mut self) {
        let (Some(o), Some(link)) = (&mut self.open, &self.link) else {
            return;
        };
        let Some(document) = o.work.document().map(|d| d.id) else {
            return;
        };
        if link.parts.is_empty() || link.allows(document, o.work.role) {
            return;
        }
        let first = link.parts.get(&document).and_then(|p| p.first());
        if let Some(part) = first {
            o.work.role = part.step().map_or(Role::Lqa, Role::Works);
        }
    }

    /// Goes where the work begins: a segment, or a document with something left to do.
    fn begin_there(&mut self, start: &Start, window: &mut Window, cx: &mut Context<Self>) {
        let Some(o) = &self.open else {
            return;
        };
        let place = |id: i64| o.work.documents().iter().position(|d| d.id == id);
        let at = match start.segment {
            Some(id) => o.work.document_of(id),
            None => start.document.and_then(place),
        };
        let language = o.work.language().clone();
        if let Some(at) = at.filter(|at| *at != o.work.document_index()) {
            self.show_document(at, language, window, cx);
        }
        if let (Some(part), Some(o)) = (start.part, &mut self.open) {
            o.work.role = part.step().map_or(Role::Lqa, Role::Works);
        }
        self.fit_role();
        let row = self.open.as_ref().and_then(|o| match start.segment {
            Some(id) if o.work.row_of(id).is_some() => o.work.row_of(id),
            _ => o.work.next_unconfirmed(o.work.len().saturating_sub(1)),
        });
        self.rows_changed(row, window, cx);
        self.jump(row.unwrap_or_default(), window, cx);
    }

    // ------------------------------------------------------------------ keeping in step

    /// Sends what is new here, and takes what is new there, if it is time.
    pub fn exchange_now_and_then(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(o), Some(link)) = (&self.open, &self.link) else {
            return;
        };
        if link.busy || Instant::now() < link.next {
            return;
        }
        let Some((server, of)) = self.there() else {
            let unsent = o.work.count_unsent().unwrap_or_default();
            if let Some(link) = &mut self.link {
                link.next = Instant::now() + EVERY;
                link.trouble = Some(Error::new("server.sign_in", &[]));
                if link.unsent != unsent {
                    link.unsent = unsent;
                    cx.notify();
                }
            }
            return;
        };
        // what is being typed waits until it is saved
        let open = o.work.get(o.active).map(|s| s.id);
        let except = open.filter(|_| o.typed.is_some());
        let sent = o.work.unsent(except, MOST);
        let settings = o.work.unsent_settings().unwrap_or_default();
        let part = self.part_now();
        let typing = o.typed.is_some() || o.typed_at.elapsed() < EVERY;
        let open = open.filter(|_| self.page == Page::Grid);
        let Some(link) = &mut self.link else {
            return;
        };
        let mut sent = match sent {
            Ok(sent) => sent,
            Err(e) => {
                (link.next, link.trouble) = (Instant::now() + LATER, Some(e));
                return;
            }
        };
        sent.retain(|(s, here)| !link.refused.contains(&(s.segment, *here)));
        let since = link.since.at(open, typing);
        link.busy = true;
        let done = cx.background_executor().spawn(async move {
            let all: Vec<Sent> = sent.iter().map(|(s, _)| s.clone()).collect();
            let given = if settings.is_empty() {
                Ok(Vec::new())
            } else {
                server.give_settings(of.project, &settings)
            };
            let done = match &given {
                Ok(_) => server.exchange(&of, part, &all, since),
                Err(e) => Err(e.clone()),
            };
            (sent, (settings, given), done)
        });
        cx.spawn_in(window, async move |this, cx| {
            let (sent, (settings, given), done) = done.await;
            this.update_in(cx, |this, window, cx| {
                this.settings_answered(&settings, given, cx);
                this.exchanged(&sent, done, window, cx);
            })
            .ok();
        })
        .detach();
    }

    /// As what somebody works who is more than one thing in the document; a manager is always asked.
    pub fn part_now(&self) -> Option<Part> {
        let (o, link) = (self.open.as_ref()?, self.link.as_ref()?);
        let document = o.work.document()?.id;
        if link.manager {
            let own = |p: &Part| p.step().map_or(Role::Lqa, Role::Works) == o.work.role;
            return Part::ALL.into_iter().find(own);
        }
        let several = link.parts.get(&document).is_some_and(|p| p.len() > 1);
        link.part(document, o.work.role).filter(|_| several)
    }

    fn exchanged(
        &mut self,
        sent: &[(Sent, i64)],
        done: Result<(Vec<Took>, News)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (Some(o), Some(link)) = (&mut self.open, &mut self.link) else {
            return;
        };
        link.busy = false;
        link.next = Instant::now() + EVERY;
        let (took, news) = match done {
            Ok(done) => done,
            Err(e) => {
                link.next = Instant::now() + LATER;
                // somebody else may have opened it, or taken it away
                link.offers.clear();
                link.near.clear();
                link.unsent = o.work.count_unsent().unwrap_or_default();
                let new = link.trouble.as_ref().is_none_or(|t| t.key != e.key);
                link.trouble = Some(e.clone());
                if new {
                    self.say_bad(tw("away.trouble", &[&e]), cx);
                }
                return cx.notify();
            }
        };
        link.trouble = None;
        for (took, (s, here)) in took.iter().zip(sent) {
            if took.no.is_some() && !took.kept {
                link.refused.insert((s.segment, *here));
            }
        }
        if link.near != news.near {
            link.near.clone_from(&news.near);
            cx.notify();
        }
        let all = news.epoch != link.since.epoch;
        let rights = link.team.replace(news.team) != Some(news.team);
        let open = o.work.get(o.active).map(|s| s.id);
        let except = open.filter(|_| o.typed.is_some());
        let answers = o.work.take_answers(sent, took);
        let stale = o.work.stale(&news.marks, all);
        let fits = o.work.has_shape(news.ground, news.shape);
        let cuts_only = o.work.has_ground(news.ground).unwrap_or_default();
        let other = o.work.has_other_settings(news.settings);
        let unsent = o.work.count_unsent();
        if link.unsent != *unsent.as_ref().unwrap_or(&0) {
            link.unsent = unsent.unwrap_or_default();
            cx.notify();
        }
        let Some((kept, changed)) = self.tell(answers, cx) else {
            return;
        };
        let why = kept.why.clone().filter(|_| kept.beside == 0);
        self.say_beside(kept.beside, cx);
        if let Some(why) = why {
            self.say_bad(tw("away.refused", &[&why]), cx);
        }
        self.looks_different(&changed, window, cx);
        if rights && !self.on_server.busy {
            self.read_mine(window, cx);
        }
        let (Some(stale), Some(fits)) = (self.tell(stale, cx), self.tell(fits, cx)) else {
            return;
        };
        if !fits && cuts_only {
            return self.fetch_cuts(news.ground, news.shape, window, cx);
        }
        let Some(ids) = stale.filter(|_| fits) else {
            return self.renew_copy(window, cx);
        };
        if ids.is_empty() {
            if let Some(link) = &mut self.link {
                link.since = Since {
                    epoch: news.epoch,
                    now: news.now,
                    ..Since::default()
                };
            }
            if other.unwrap_or_default() {
                self.fetch_settings(window, cx);
            }
            if self
                .open
                .as_ref()
                .is_some_and(|o| o.screens.wants_documents())
            {
                self.look_at_screenshots(cx);
            }
            return;
        }
        self.fetch_states(ids, except, &news, window, cx);
    }

    fn fetch_states(
        &mut self,
        ids: Vec<SegmentId>,
        except: Option<SegmentId>,
        news: &News,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some((server, of)) = self.there() else {
            return;
        };
        if let Some(link) = &mut self.link {
            link.busy = true;
        }
        let since = Since {
            epoch: news.epoch,
            now: news.now,
            ..Since::default()
        };
        let done = cx
            .background_executor()
            .spawn(async move { server.states(&of, &ids) });
        cx.spawn_in(window, async move |this, cx| {
            let done = done.await;
            this.update_in(cx, |this, window, cx| {
                if let Some(link) = &mut this.link {
                    link.busy = false;
                }
                // the next time it is asked for again
                let Ok(states) = done else {
                    return;
                };
                this.take_states(&states, except, since, window, cx);
            })
            .ok();
        })
        .detach();
    }

    fn take_states(
        &mut self,
        states: &[State],
        except: Option<SegmentId>,
        since: Since,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (Some(o), Some(link)) = (&mut self.open, &mut self.link) else {
            return;
        };
        // somebody may have begun to type while it came
        let open = o.work.get(o.active).map(|s| s.id);
        let typing = open.filter(|_| o.typed.is_some());
        let states: Vec<State> = {
            let here = o.work.unsent(None, usize::MAX).unwrap_or_default();
            let mine: HashSet<SegmentId> = here.iter().map(|(s, _)| s.segment).collect();
            let all = states.iter().filter(|s| !mine.contains(&s.segment));
            all.filter(|s| Some(s.segment) != except).cloned().collect()
        };
        let left_out = typing.is_some() || except.is_some();
        let changed = o.work.take_states(&states, typing);
        if !left_out {
            link.since = since;
        }
        for s in &states {
            // others can have translated something like it
            link.offers.remove(&s.segment);
        }
        if let Some(changed) = self.tell(changed, cx) {
            self.looks_different(&changed, window, cx);
        }
    }

    /// Draws what somebody else has changed, without taking the caret away from whoever types.
    fn looks_different(
        &mut self,
        changed: &[SegmentId],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.asides_changed(cx);
        let show = self.settings.show();
        let changes = self.settings.changes;
        let Some(o) = &mut self.open else {
            return;
        };
        let open = o.work.get(o.active).map(|s| s.id);
        if self.page != Page::Grid {
            return;
        }
        if open.is_some_and(|id| changed.contains(&id)) && o.typed.is_none() {
            let before = o.work.len();
            return self.texts_changed(before, window, cx);
        }
        // comments and versions can be new where the text is the same
        o.comments = o.work.comments(o.active);
        o.history = o.work.history(o.active);
        o.lqa = o.work.lqa_errors(o.active);
        if !changed.is_empty() {
            o.closed.clear();
            o.list.remeasure();
            o.measure(show, changes);
            o.progress = o.work.progress();
            o.last_step = o.work.last_step();
        }
        cx.notify();
    }

    pub fn say_beside(&mut self, n: usize, cx: &mut Context<Self>) {
        if n > 0 {
            self.say_bad(tw("away.beside", &[&n]), cx);
        }
    }

    /// The project has other segments for the person than before: the copy is fetched again, with what was not sent.
    pub fn renew_copy(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(o), Some(link)) = (&self.open, &self.link) else {
            return;
        };
        // not while somebody types, and not under another page
        if self.page != Page::Grid || o.typed.is_some() || o.typed_at.elapsed() < LATER / 2 {
            return;
        }
        let (of, name) = (link.of.clone(), o.work.name().to_owned());
        let start = Start {
            segment: o.work.get(o.active).map(|s| s.id),
            document: o.work.document().map(|d| d.id),
            ..Start::default()
        };
        self.open_there(of.project, &name, of.language, start, window, cx);
        self.say(t("away.renewed"), cx);
    }

    /// The copy is closed: what the server does not have yet is sent beside the window. With `wait`, as the program ends,
    /// for a moment. If it does not arrive, it goes there when the person signs in the next time.
    pub fn send_last(&mut self, wait: bool, cx: &mut Context<Self>) {
        let (Some((server, of)), Some(o)) = (self.there(), &self.open) else {
            return;
        };
        let part = self.part_now();
        let sent = o.work.unsent(None, usize::MAX).unwrap_or_default();
        let all: Vec<Sent> = sent.into_iter().map(|(s, _)| s).collect();
        let settings = o.work.unsent_settings().unwrap_or_default();
        if all.is_empty() && settings.is_empty() {
            return;
        }
        let (done, waits) = std::sync::mpsc::channel();
        cx.background_executor()
            .spawn(async move {
                // the copy takes the answers when it is opened again
                if !settings.is_empty() {
                    let _ = server.give_settings(of.project, &settings);
                }
                let _ = server.exchange(&of, part, &all, Since::default());
                let _ = done.send(());
            })
            .detach();
        if wait {
            let _ = waits.recv_timeout(EVERY);
        }
    }

    /// Sends what waits in copies that nobody has open.
    pub fn send_waiting(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(server), Some(person)) = (self.on_server.way_in(), self.on_server.person.clone())
        else {
            return;
        };
        let work = move || {
            let all = folder(&server.place().address, &person.user, 0)?;
            let mut beside = 0;
            for project in std::fs::read_dir(all.parent()?).ok()?.flatten() {
                let files = std::fs::read_dir(project.path())
                    .into_iter()
                    .flatten()
                    .flatten();
                for file in files.map(|f| f.path()).filter(|f| is_copy(f)) {
                    // the one that is open looks after itself
                    let Ok(mut copy) = Project::open(&file, &person.name) else {
                        continue;
                    };
                    let language = copy.targets().next().cloned();
                    let (Some(away), Some(language)) = (copy.away().cloned(), language) else {
                        continue;
                    };
                    let settings = copy.unsent_settings().unwrap_or_default();
                    if copy.count_unsent().unwrap_or_default() == 0 && settings.is_empty() {
                        continue;
                    }
                    let of = Of {
                        project: away.project,
                        language,
                    };
                    if let Ok(kept) = server.keep_in_step(&of, None, &mut copy) {
                        beside += kept.beside;
                    }
                    let _ = copy.settle();
                }
            }
            Some(beside)
        };
        let done = cx.background_executor().spawn(async move { work() });
        cx.spawn_in(window, async move |this, cx| {
            let beside = done.await.unwrap_or_default();
            this.update(cx, |this, cx| this.say_beside(beside, cx)).ok();
        })
        .detach();
    }

    // ------------------------------------------------------------------ handing in

    /// The person's work that the open document is, with its place in the list.
    pub fn assignment_here(&self) -> Option<&Mine> {
        let (o, link) = (self.open.as_ref()?, self.link.as_ref()?);
        let document = o.work.document()?.id;
        let all = self.on_server.mine.iter().filter(|m| {
            let a = &m.assignment;
            m.project == link.of.project
                && a.language == link.of.language
                && a.document.is_none_or(|d| d == document)
        });
        let role = |m: &&Mine| {
            let part = m.assignment.part;
            part.step().map_or(Role::Lqa, Role::Works) == o.work.role
        };
        let mut all: Vec<&Mine> = all.filter(role).collect();
        all.sort_by_key(|m| m.assignment.delivered.is_some());
        all.first().copied()
    }

    /// Hands in the work of an assignment, after what is in the copy has gone there. It asks again if something is not
    /// confirmed.
    pub fn deliver(&mut self, id: i64, window: &mut Window, cx: &mut Context<Self>) {
        let Some(mine) = self
            .on_server
            .mine
            .iter()
            .find(|m| m.assignment.id == id)
            .cloned()
        else {
            return;
        };
        let Some(person) = self.on_server.person.clone() else {
            return;
        };
        self.save_typed(cx);
        let of = Of {
            project: mine.project,
            language: mine.assignment.language.clone(),
        };
        let here = self.link.as_ref().is_some_and(|l| l.of == of);
        if here && let Some(([errors, _], true)) = self.quality_gate(cx) {
            return self.say_bad(tw("qa.stopped", &[&errors]), cx);
        }
        if self.on_server.sure != Some(Sure::Deliver(id)) {
            let (left, segments) = self.left_of(&mine);
            if left > 0 || !here {
                self.on_server.sure = Some(Sure::Deliver(id));
                let key = if left > 0 { "mine.left" } else { "mine.sure" };
                return self.say(tw(key, &[&left, &segments]), cx);
            }
        }
        let part = Some(mine.assignment.part);
        let sent = self
            .open
            .as_ref()
            .filter(|_| here)
            .map(|o| o.work.unsent(None, usize::MAX));
        let sent = match sent.transpose() {
            Ok(sent) => sent.unwrap_or_default(),
            Err(e) => return self.say_bad(e.to_string(), cx),
        };
        let all: Vec<Sent> = sent.iter().map(|(s, _)| s.clone()).collect();
        let file = folder(&self.settings.server.address, &person.user, mine.project)
            .map(|f| file_in(&f, &mine.name, &of.language))
            .filter(|f| !here && f.exists());
        let work = move |s: &Server| {
            let took = if here {
                s.exchange(&of, part, &all, Since::default())?.0
            } else {
                if let Some(file) = file {
                    // it was closed with something in it
                    let mut copy = Project::open(&file, &person.name)?;
                    s.keep_in_step(&of, part, &mut copy)?;
                    copy.settle()?;
                }
                Vec::new()
            };
            let path = format!("/projects/{}/assignments/{id}/deliver", of.project);
            let done: Result<serde_json::Value> = s.post(&path, &());
            Ok((took, done))
        };
        let then = move |this: &mut Self,
                         (took, done): (Vec<Took>, Result<_>),
                         window: &mut Window,
                         cx: &mut Context<Self>| {
            if let Some(o) = this.open.as_mut().filter(|_| here) {
                let answers = o.work.take_answers(&sent, took);
                this.tell(answers, cx);
            }
            if this.tell(done, cx).is_some() {
                this.say(t("mine.delivered"), cx);
            }
            this.read_mine(window, cx);
        };
        self.with_server(work, then, window, cx);
    }

    /// How many segments of it are not confirmed, and how many there are, as far as is known here.
    fn left_of(&self, mine: &Mine) -> (usize, usize) {
        let there = (mine.segments.saturating_sub(mine.done), mine.segments);
        let (Some(o), Some(link)) = (&self.open, &self.link) else {
            return there;
        };
        let a = &mine.assignment;
        let same = link.of.project == mine.project && link.of.language == a.language;
        let Some(step) = a.part.step() else {
            // LQA confirms nothing
            return (0, mine.segments);
        };
        // of a slice, the copy has just that, if the person has no other work in the document
        let other = |m: &Mine| {
            let b = &m.assignment;
            let there = m.project == mine.project && b.language == a.language;
            there && b.id != a.id && b.document.is_none_or(|d| a.document == Some(d))
        };
        let whole = a.slice.is_none() || !self.on_server.mine.iter().any(other);
        if same && whole {
            // it knows it better than the list, which can be from a while ago
            return o.work.left_at(a.document, step).unwrap_or(there);
        }
        there
    }

    /// Opens work again that was handed in.
    pub fn open_again(&mut self, id: i64, window: &mut Window, cx: &mut Context<Self>) {
        let mine = self.on_server.mine.iter().find(|m| m.assignment.id == id);
        let opened = self.on_server.opened.as_ref().map(|o| o.about.id);
        let Some(project) = mine.map(|m| m.project).or(opened) else {
            return;
        };
        let path = format!("/projects/{project}/assignments/{id}/open-again");
        let work = move |s: &Server| s.post::<serde_json::Value>(&path, &());
        let then = |this: &mut Self, _, window: &mut Window, cx: &mut Context<Self>| {
            if this.page == Page::Server {
                this.read_server(window, cx);
            } else {
                this.read_mine(window, cx);
            }
        };
        self.with_server(work, then, window, cx);
    }

    /// Reads what the person has to do, and what they may do in the open copy.
    pub fn read_mine(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let open = self.link.as_ref().map(|l| l.of.project);
        let work = move |s: &Server| {
            let mine: Vec<Mine> = s.get("/me/assignments")?;
            let opened: Option<Opened> = match open {
                // it can be somebody else's by now
                Some(id) => s.get(&format!("/projects/{id}")).ok(),
                None => None,
            };
            Ok((mine, opened))
        };
        let then = |this: &mut Self,
                    (mine, opened): (Vec<Mine>, Option<Opened>),
                    window: &mut Window,
                    cx: &mut Context<Self>| {
            this.on_server.mine = mine;
            this.on_server.mine.sort_by_key(|m| {
                let a = &m.assignment;
                (
                    a.delivered.is_some(),
                    a.deadline.unwrap_or(i64::MAX),
                    m.name.to_lowercase(),
                )
            });
            if let Some(opened) = opened {
                let state = |this: &Self| {
                    let o = this.open.as_ref();
                    o.map(|o| (o.work.role, o.work.closed().is_some()))
                };
                let before = state(this);
                this.take_rights(&opened);
                if this.page == Page::Grid && state(this) != before {
                    this.rows_changed(None, window, cx);
                }
            }
        };
        self.with_server(work, then, window, cx);
    }

    pub fn my_assignments(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.on_server.tab = Tab::Mine;
        self.enter_page(Page::Server, window, cx);
    }

    // ------------------------------------------------------------------ matches, words and terms

    /// Asks for the matches of the open segment from the server's TMs.
    pub fn ask_offers(&mut self, cx: &mut Context<Self>) {
        let Some((server, of)) = self.there() else {
            return;
        };
        let (Some(o), Some(link)) = (&self.open, &mut self.link) else {
            return;
        };
        let (Some(s), Some(document)) = (o.work.get(o.active), o.work.document()) else {
            return;
        };
        let known = link.offers.get(&s.id);
        if s.header || known.is_some_and(|(at, _)| at.elapsed() < GOOD) {
            return;
        }
        let (id, source) = (s.id, s.source.clone());
        let path = format!(
            "/projects/{}/documents/{}/{}/{id}/matches",
            of.project,
            document.id,
            of.language.code()
        );
        let old = known.and_then(|(_, offers)| offers.clone());
        link.offers.insert(id, (Instant::now(), old));
        let found = cx
            .background_executor()
            .spawn(async move { server.get::<Vec<Match>>(&path).map(|m| offers(m, &source)) });
        cx.spawn(async move |this, cx| {
            let found = found.await;
            this.update(cx, |this, cx| {
                let Some(link) = &mut this.link else {
                    return;
                };
                match found {
                    Ok(offers) => {
                        link.offers.insert(id, (Instant::now(), Some(offers)));
                        this.show_offers(cx);
                    }
                    // what is here is shown; the next time it is asked for again
                    Err(_) => {
                        link.offers.remove(&id);
                    }
                }
            })
            .ok();
        })
        .detach();
    }

    /// The matches that the server gave for a segment.
    pub fn offers_there(&self, id: SegmentId) -> &[Offer] {
        let link = self.link.as_ref();
        let known = link.and_then(|l| l.offers.get(&id)?.1.as_deref());
        known.unwrap_or_default()
    }

    /// Whether the open project is one of a server that answers.
    pub fn is_connected(&self) -> bool {
        self.link.as_ref().is_some_and(|l| l.trouble.is_none()) && self.there().is_some()
    }

    /// Asks the server for the best rates of some segments; for the background. `None`: there is no server to ask.
    pub fn rates_there(
        &self,
    ) -> Option<impl FnOnce(&[SegmentId]) -> HashMap<SegmentId, u8> + Send + use<>> {
        let (server, of) = self.there()?;
        Some(move |ids: &[SegmentId]| {
            let path = format!(
                "/projects/{}/languages/{}/rates",
                of.project,
                of.language.code()
            );
            let rates: Result<Vec<(SegmentId, u8)>> = server.post(&path, &ids);
            rates.unwrap_or_default().into_iter().collect()
        })
    }

    /// Asks the server for words; for the background. `None`: there is no server to ask.
    pub fn words_there(
        &self,
    ) -> Option<impl FnOnce(&concordance::Options) -> Result<Hits> + Send + use<>> {
        let (server, of) = self.there()?;
        Some(move |o: &concordance::Options| {
            let path = format!(
                "/projects/{}/languages/{}/concordance",
                of.project,
                of.language.code()
            );
            let asked = omegaq_core::wire::Search {
                query: o.query.clone(),
                side: String::new(),
                inside: !o.whole_words,
                endings: o.endings,
                match_case: o.match_case,
            };
            server.post(&path, &asked)
        })
    }

    /// Whether a term base came from the server: what is changed in it has to be changed there.
    pub fn is_there(&self, base: &Path) -> bool {
        let link = self.link.as_ref();
        link.is_some_and(|l| l.bases.iter().any(|b| b == base))
    }

    /// Puts a new entry into the server's term base, and fetches it again.
    pub fn add_term_there(
        &mut self,
        entry: &Entry,
        then: impl FnOnce(&mut Self, &mut Window, &mut Context<Self>) + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some((_, of)) = self.there() else {
            return self.say_bad(t("away.terms_offline"), cx);
        };
        let Some((id, file)) = self.link.as_ref().and_then(|l| l.adds_to.clone()) else {
            return self.say_bad(t("away.no_base"), cx);
        };
        // each term of one side with the first of the other
        let mut pairs = Vec::new();
        for (i, source) in entry.source.iter().enumerate() {
            for target in entry
                .target
                .iter()
                .take(if i == 0 { usize::MAX } else { 1 })
            {
                pairs.push(NewTerm {
                    source: source.text.clone(),
                    target: target.text.clone(),
                    note: entry.note.clone(),
                    forbidden: target.matching.status == Status::Forbidden,
                });
            }
        }
        let work = move |s: &Server| {
            let path = format!(
                "/projects/{}/languages/{}/terms",
                of.project,
                of.language.code()
            );
            for pair in &pairs {
                let _: serde_json::Value = s.post(&path, pair)?;
            }
            s.fetch_file(&format!("{path}/{id}"), &file)
        };
        let then = move |this: &mut Self, (), window: &mut Window, cx: &mut Context<Self>| {
            this.load_terms(cx);
            then(this, window, cx);
        };
        self.with_server(work, then, window, cx);
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::{Offer, Text, file_in, offers, together};
    use omegaq_core::wire::Match;

    #[test]
    fn the_file_of_a_copy_keeps_its_name() {
        let folder = std::env::temp_dir().join(format!("omegaq-copies-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let es = "es-419".parse().unwrap();
        let first = file_in(&folder, "Farm: one/two", &es);
        assert_eq!(first.file_name().unwrap(), "Farm_ one_two (es-419).omegaq");
        std::fs::write(&first, "").unwrap();
        // the project has another name now, and another language is another file
        assert_eq!(file_in(&folder, "Barn", &es), first);
        let pt = "pt-BR".parse().unwrap();
        assert_ne!(file_in(&folder, "Barn", &pt), first);
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn matches_of_both_sides() {
        let source = Text::from("The cow.");
        let one = |rate, target: &str, from: &str| Match {
            rate,
            source: "The cow.".into(),
            target: target.into(),
            from: from.into(),
            ..Match::default()
        };
        let own = offers(vec![one(100, "La vaca.", "")], &source);
        let there = offers(
            vec![
                one(101, "La vaca.", "Farm TM"),
                one(100, "Una vaca.", "Farm TM"),
            ],
            &source,
        );
        let all = together(&own, &there, &source, 9);
        let shown: Vec<_> = all
            .iter()
            .map(|o: &Offer| (o.found.rate, o.fitted(&source).chars().to_owned()))
            .collect();
        assert_eq!(
            shown,
            [(101, "La vaca.".to_owned()), (100, "Una vaca.".to_owned())]
        );
    }
}
