// SPDX-License-Identifier: GPL-3.0-or-later
//! The queries of the project's query sheet: which segments they are about, what is new, and new ones that go into the
//! sheet. How the sheet is made is said in a window of its own ([`crate::querywindow`]).

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, Instant, SystemTime},
};

use gpui_kit::{
    component::{
        Icon, Sizable as _,
        button::{Button, ButtonVariants as _},
        input::Input,
        tooltip::Tooltip,
    },
    prelude::FluentBuilder as _,
    *,
};
use omegaq_core::{
    Error, Language, Result,
    formats::read_file,
    project::SegmentId,
    queries::{
        Asked, Cloud, Format, Place, Query, QuerySheet, Seen, Service, State, ask, connect,
        read_with_pictures,
    },
    screenshots::{Inside, Picture, here},
};

use omegaq_net::{Account, needs_sign_in};

use crate::{
    commands::Command,
    editor::{Editor, Page},
    layout::Pane,
    look::Look,
    querywindow::For,
    texts::{language, t, tw},
    tmlist::moment,
};

/// How often the sheet is looked at.
const AGAIN: Duration = Duration::from_secs(20);

/// The same for one that has to be asked for over the internet.
const AGAIN_AWAY: Duration = Duration::from_secs(60);

/// Something else says that a sheet has changed.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Stamp {
    /// When a file was written, and how long it is.
    File(SystemTime, u64),
    Version(String),
}

/// Where the sheet is, and the way to it.
#[derive(Clone)]
enum Way {
    File(PathBuf),
    Cloud(Arc<Account>, Cloud),
}

/// The bytes of a sheet, with a name that says what they are.
type Sheet = (PathBuf, Arc<Vec<u8>>);

impl Way {
    /// `None`: it is as it was at `before`.
    fn read(&self, before: Option<&Stamp>) -> Result<Option<(Sheet, Option<Stamp>)>> {
        match self {
            Self::File(file) => {
                let about = std::fs::metadata(file).ok();
                let now = about.and_then(|a| Some(Stamp::File(a.modified().ok()?, a.len())));
                if now.is_some() && now.as_ref() == before {
                    return Ok(None);
                }
                let bytes = read_file(file)?;
                Ok(Some(((file.clone(), Arc::new(bytes)), now)))
            }
            Self::Cloud(account, cloud) => {
                let file = account.file(cloud)?;
                let now = Some(Stamp::Version(file.version.clone()));
                if now.as_ref() == before {
                    return Ok(None);
                }
                let (name, bytes) = account.read(&file)?;
                Ok(Some(((name, Arc::new(bytes)), now)))
            }
        }
    }

    fn ask(&self, format: &Format, new: &[Asked]) -> Result<()> {
        match self {
            Self::File(file) => ask(file, format, new),
            Self::Cloud(account, cloud) => account.ask(cloud, format, new),
        }
    }
}

pub struct Queries {
    pub sheet: Option<QuerySheet>,
    /// Its own one, or that of all projects.
    format: Option<Format>,
    path: Option<PathBuf>,
    /// It is not on this computer.
    cloud: Option<Cloud>,
    /// Somebody has to sign in before it can be read.
    pub sign_in: bool,
    /// The file is not on this computer, or not there.
    lost: bool,
    stamp: Option<Stamp>,
    /// What was read last: the pictures are in it.
    read: Option<Sheet>,
    all: Vec<Query>,
    /// The segments of each of them.
    segments: Vec<Vec<SegmentId>>,
    /// Whether somebody else has answered or asked it, and the person has not seen that.
    news: Vec<bool>,
    /// Those of each segment, by their places in `all`.
    of: HashMap<SegmentId, Vec<usize>>,
    /// `None`: the sheet is read for the first time, and nothing in it is news.
    seen: Option<Seen>,
    linked: HashMap<String, SegmentId>,
    waiting: Vec<Asked>,
    /// Written just now: they are no news when the sheet is read again.
    own: Vec<Asked>,
    /// Why the sheet could not be read or written.
    wrong: Option<String>,
    looked_at: Instant,
    /// Something is being read or written.
    running: bool,
    /// Goes up when another sheet is used.
    number: u64,
    /// How much news was told.
    told: usize,
    /// The segment whose queries are on the screen.
    viewing: Option<SegmentId>,
}

impl Default for Queries {
    fn default() -> Self {
        Self {
            sheet: None,
            format: None,
            path: None,
            cloud: None,
            sign_in: false,
            lost: false,
            stamp: None,
            read: None,
            all: Vec::new(),
            segments: Vec::new(),
            news: Vec::new(),
            of: HashMap::new(),
            seen: None,
            linked: HashMap::new(),
            waiting: Vec::new(),
            own: Vec::new(),
            wrong: None,
            looked_at: Instant::now(),
            running: false,
            number: 0,
            told: 0,
            viewing: None,
        }
    }
}

impl Queries {
    fn find_news(&mut self) {
        let of = |query: &Query| {
            let Some(seen) = &self.seen else {
                return false;
            };
            match seen.get(&query.key()) {
                Some(news) => *news != query.news(),
                None => query.state != State::Closed,
            }
        };
        self.news = self.all.iter().map(of).collect();
    }

    fn is_news(&self, query: usize) -> bool {
        self.news.get(query).copied().unwrap_or_default()
    }

    /// How much news there is about segments of the project, for whoever translates into a language: answers, and
    /// queries without one.
    fn count_news(&self, to: &Language) -> [usize; 2] {
        let mut out = [0; 2];
        for (i, (query, segments)) in self.all.iter().zip(&self.segments).enumerate() {
            if self.is_news(i) && !segments.is_empty() && query.is_for(to) {
                // somebody may answer and leave the status as it was
                let asks = query.state == State::Open && query.answers.is_empty();
                out[usize::from(asks)] += 1;
            }
        }
        out
    }

    fn see(&mut self, places: &[usize]) -> bool {
        let mut changed = false;
        for &i in places {
            if let (Some(q), Some(seen)) = (self.all.get(i), &mut self.seen) {
                changed |= seen.insert(q.key(), q.news()) != Some(q.news());
            }
        }
        if changed {
            self.find_news();
        }
        changed
    }

    /// The bytes of the sheet as it was read last.
    pub fn bytes(&self) -> Option<Arc<Vec<u8>>> {
        self.read.as_ref().map(|(_, bytes)| Arc::clone(bytes))
    }

    /// The file of a service that it is.
    pub fn cloud(&self) -> Option<&Cloud> {
        self.cloud.as_ref()
    }

    fn failed(&mut self, e: &Error) {
        self.sign_in = needs_sign_in(e);
        self.lost = self.path.as_ref().is_some_and(|p| !p.is_file());
        self.wrong = Some(e.to_string());
    }

    fn here(&self, segment: SegmentId) -> &[usize] {
        self.of.get(&segment).map(Vec::as_slice).unwrap_or_default()
    }

    /// For the filter: whether a query of a segment is open, and whether there is news. Those of other languages
    /// are there, but wait for nothing here.
    pub fn states(&self, to: &Language) -> HashMap<SegmentId, (bool, bool)> {
        let mut out: HashMap<SegmentId, (bool, bool)> = HashMap::new();
        for (segment, places) in &self.of {
            let of = |i: &&usize| self.all.get(**i).is_some_and(|q| q.is_for(to));
            let own = || places.iter().filter(of);
            let open = own().any(|i| self.all[*i].state == State::Open);
            let news = own().any(|i| self.is_news(*i));
            out.insert(*segment, (open, news));
        }
        for asked in &self.waiting {
            out.entry(asked.segment).or_default().0 = true;
        }
        out
    }

    /// The question about a segment that nobody has answered, of this language or of all.
    pub fn open_question(&self, segment: SegmentId, to: &Language) -> Option<&str> {
        let mut all = self.here(segment).iter().filter_map(|i| self.all.get(*i));
        all.find(|q| q.state == State::Open && q.is_for(to))
            .map(|q| q.question.as_str())
    }
}

fn state_name(state: State) -> String {
    t(match state {
        State::Open => "queries.state.open",
        State::Answered => "queries.state.answered",
        State::Closed => "queries.state.closed",
    })
}

fn colour(state: State, look: Look) -> Rgba {
    match state {
        State::Open => look.warning,
        State::Answered => look.accent,
        State::Closed => look.text3,
    }
}

impl Editor {
    // ------------------------------------------------------------------ reading

    /// Takes what the project says about its query sheet, and reads it.
    pub fn load_queries(&mut self, cx: &mut Context<Self>) {
        let library = self.library();
        let Some(o) = &mut self.open else {
            return;
        };
        let kept = o.work.queries();
        let number = o.queries.number + 1;
        o.queries = Queries {
            number,
            ..Queries::default()
        };
        let Some(kept) = self.tell(kept, cx) else {
            return;
        };
        let Some(o) = &mut self.open else {
            return;
        };
        let q = &mut o.queries;
        (q.sheet, q.waiting, q.seen, q.linked) = (kept.sheet, kept.waiting, kept.seen, kept.linked);
        if let Some(sheet) = &q.sheet {
            q.format = sheet.own.clone().or_else(|| library.query_format());
            let beside = o.work.path().parent().unwrap_or(Path::new(""));
            let place = || here(&beside.join(&sheet.file), &self.settings.moved);
            q.path = (!sheet.file.is_empty() && sheet.cloud.is_none()).then(place);
            q.cloud = sheet.cloud.clone();
            q.wrong = if q.path.is_none() && q.cloud.is_none() {
                Some(t("queries.no_file"))
            } else if q.format.is_none() {
                Some(t("queries.no_format"))
            } else {
                None
            };
            // whoever opens a project with a query sheet sees the queries, unless they closed the pane once
            if self.settings.queries.is_none() {
                self.show_queries(cx);
            }
        }
        self.look_at_queries(true, cx);
    }

    /// Opens the pane with the queries.
    pub fn show_queries(&mut self, cx: &mut Context<Self>) {
        self.settings.queries = Some(true);
        self.settings.side = true;
        self.show_found_pane(Some(Pane::Queries), cx);
        self.save_settings(cx);
    }

    /// Now and then: whether somebody has written in the sheet, and whether what waits can go there.
    pub fn queries_now_and_then(&mut self, cx: &mut Context<Self>) {
        let due = |q: &Queries| {
            let often = if q.cloud.is_some() { AGAIN_AWAY } else { AGAIN };
            (q.path.is_some() || q.cloud.is_some()) && !q.sign_in && q.looked_at.elapsed() > often
        };
        if self.open.as_ref().is_some_and(|o| due(&o.queries)) {
            self.look_at_queries(false, cx);
        }
    }

    /// `None`: it is said nowhere, or nobody is signed in where it is.
    fn way_to_queries(&mut self, cx: &mut Context<Self>) -> Option<Way> {
        let q = &self.open.as_ref()?.queries;
        if let Some(path) = &q.path {
            return Some(Way::File(path.clone()));
        }
        let cloud = q.cloud.clone()?;
        let service = cloud.service;
        if service == Service::Unknown {
            let q = &mut self.open.as_mut()?.queries;
            q.wrong = Some(t("queries.newer"));
            return None;
        }
        if let Some(account) = self.online.account(service) {
            return Some(Way::Cloud(account, cloud));
        }
        // it may be known from another day; whoever asks comes back when it has been looked up
        if self.online.looked(service) {
            let wrong = tw("queries.sign_in", &[&cloud.name, &service.name()]);
            let q = &mut self.open.as_mut()?.queries;
            (q.sign_in, q.wrong) = (true, Some(wrong));
            cx.notify();
        } else {
            self.look_up_sign_in(service, cx);
        }
        None
    }

    /// Somebody has signed in, or it is known that nobody has.
    pub fn queries_after_sign_in(&mut self, cx: &mut Context<Self>) {
        let of_cloud = self.open.as_mut().filter(|o| o.queries.cloud.is_some());
        if let Some(o) = of_cloud {
            (o.queries.sign_in, o.queries.wrong) = (false, None);
            self.look_at_queries(true, cx);
        }
    }

    /// Reads the sheet if it has changed since; `again`: in any case.
    fn look_at_queries(&mut self, again: bool, cx: &mut Context<Self>) {
        let Some(o) = &mut self.open else {
            return;
        };
        let q = &mut o.queries;
        q.looked_at = Instant::now();
        let (Some(format), false) = (q.format.clone(), q.running) else {
            return;
        };
        let (before, number) = (q.stamp.clone().filter(|_| !again), q.number);
        let Some(way) = self.way_to_queries(cx) else {
            return;
        };
        if let Some(o) = &mut self.open {
            o.queries.running = true;
        }
        let read = cx.background_executor().spawn(async move {
            let ((name, bytes), now) = match way.read(before.as_ref()) {
                Ok(Some(read)) => read,
                Ok(None) => return None,
                Err(e) => return Some(Err(e)),
            };
            let read = read_with_pictures(&name, &bytes).and_then(|(grid, pictures)| {
                if format.fits(&grid) {
                    Ok(format.read_with(&grid, &pictures))
                } else {
                    Err(Error::new("queries.no_columns", &[]))
                }
            });
            Some(read.map(|all| (all, (name, bytes), now)))
        });
        cx.spawn(async move |this, cx| {
            let read = read.await;
            this.update(cx, |this, cx| {
                let Some(o) = this.open.as_mut().filter(|o| o.queries.number == number) else {
                    return;
                };
                o.queries.running = false;
                this.keep_renewed(cx);
                let Some(o) = &mut this.open else {
                    return;
                };
                if let Some(read) = read {
                    match read {
                        Ok((all, sheet, stamp)) => {
                            o.queries.stamp = stamp;
                            o.queries.read = Some(sheet);
                            (o.queries.wrong, o.queries.lost) = (None, false);
                            this.take_queries(all, cx);
                        }
                        // while somebody writes it, it is not there for a moment: what was read stays
                        Err(e) => o.queries.failed(&e),
                    }
                    cx.notify();
                } else if o.queries.cloud.is_some()
                    && o.queries.waiting.is_empty()
                    && o.queries.wrong.take().is_some()
                {
                    // it could not be reached for a while
                    cx.notify();
                }
                this.write_waiting(cx);
            })
            .ok();
        })
        .detach();
    }

    fn take_queries(&mut self, all: Vec<Query>, cx: &mut Context<Self>) {
        let Some(o) = &mut self.open else {
            return;
        };
        let q = &mut o.queries;
        q.all = all;
        let every: Vec<usize> = (0..q.all.len()).collect();
        let mut keep = false;
        if q.seen.is_none() {
            q.seen = Some(Seen::new());
            keep = q.see(&every);
        } else if !q.own.is_empty() {
            let own = std::mem::take(&mut q.own);
            let mine: Vec<usize> = (every.into_iter())
                .filter(|i| {
                    let query = &q.all[*i];
                    // the sheet need not have a column for all that was asked
                    let same = |a: &str, b: &str| b.is_empty() || a.trim() == b;
                    own.iter().any(|a| {
                        a.question.trim() == query.question
                            && same(&a.id, &query.id)
                            && same(&a.source, &query.source)
                    })
                })
                .collect();
            keep = q.see(&mine);
        }
        q.find_news();
        // its pictures may have other names now
        o.screens
            .forget_those(|p| matches!(p, Picture::Part(Inside::Queries, _)));
        if keep {
            let kept = o.work.set_seen_queries(o.queries.seen.as_ref());
            self.tell(kept, cx);
        }
        self.connect_queries(cx);
        self.want_screenshots(cx);
        self.tell_news(cx);
    }

    /// Finds again which segments the queries are about: the segments may be other ones now.
    pub fn connect_queries(&mut self, cx: &mut Context<Self>) {
        let Some(o) = &mut self.open else {
            return;
        };
        if o.queries.all.is_empty() {
            o.queries.of.clear();
            o.queries.segments.clear();
            return;
        }
        let all = o.work.all_segments();
        let Some(all) = self.tell(all, cx) else {
            return;
        };
        let Some(o) = &mut self.open else {
            return;
        };
        let places = all.iter().flat_map(|(document, segments)| {
            segments.iter().filter(|s| !s.header).map(move |s| Place {
                segment: s.id,
                document,
                name: &s.name,
                context: &s.context,
                source: &s.source,
            })
        });
        let q = &mut o.queries;
        q.segments = connect(&q.all, places);
        let there = |id: SegmentId| all.iter().any(|(_, s)| s.iter().any(|s| s.id == id));
        for (query, segments) in q.all.iter().zip(&mut q.segments) {
            if let Some(&id) = q.linked.get(&query.key())
                && there(id)
            {
                *segments = vec![id];
            }
        }
        q.of.clear();
        for (i, segments) in q.segments.iter().enumerate() {
            for id in segments {
                q.of.entry(*id).or_default().push(i);
            }
        }
        // the ones without an answer first, then the last ones
        for places in q.of.values_mut() {
            places.sort_by_key(|i| (q.all[*i].state, std::cmp::Reverse(*i)));
        }
        cx.notify();
    }

    fn tell_news(&mut self, cx: &mut Context<Self>) {
        let Some(o) = &mut self.open else {
            return;
        };
        let to = o.work.language().clone();
        let [answers, questions] = o.queries.count_news(&to);
        let n = answers + questions;
        if n > o.queries.told {
            let mut said = Vec::new();
            if answers > 0 {
                said.push(tw("queries.news.answers", &[&answers]));
            }
            if questions > 0 {
                said.push(tw("queries.news.questions", &[&questions]));
            }
            self.say(said.join(" "), cx);
        }
        if let Some(o) = &mut self.open {
            o.queries.told = n;
        }
    }

    /// What is new in the sheet, for the line under the grid; it stays there until the person has seen it.
    pub fn queries_status(&self, cx: &Context<Self>) -> Option<AnyElement> {
        let o = self.open.as_ref()?;
        let [answers, questions] = o.queries.count_news(o.work.language());
        let mut said = Vec::new();
        if answers > 0 {
            said.push(tw("queries.status.answers", &[&answers]));
        }
        if questions > 0 {
            said.push(tw("queries.status.questions", &[&questions]));
        }
        if said.is_empty() {
            return None;
        }
        let look = self.look;
        Some(
            div()
                .id("queries-status")
                .role(gpui_kit::Role::Button)
                .aria_label(said.join(", "))
                .flex()
                .gap_1()
                .items_center()
                .cursor_pointer()
                .text_color(look.accent)
                .font_weight(FontWeight::SEMIBOLD)
                .child(
                    Icon::empty()
                        .path("icons/message-circle-more.svg")
                        .size(px(12.))
                        .text_color(look.accent),
                )
                .child(said.join(", "))
                .on_click(cx.listener(|this, _, window, cx| {
                    this.enter_page(Page::Queries, window, cx);
                }))
                .into_any_element(),
        )
    }

    /// What is on the screen now has been seen once the person goes on.
    pub fn queries_of(&mut self, segment: Option<SegmentId>, cx: &mut Context<Self>) {
        let shown = self.settings.side && self.settings.layout.place(Pane::Queries).is_some();
        let Some(o) = &mut self.open else {
            return;
        };
        let q = &mut o.queries;
        let before = std::mem::replace(&mut q.viewing, segment.filter(|_| shown));
        let Some(before) = before.filter(|b| Some(*b) != segment) else {
            return;
        };
        let places = q.here(before).to_vec();
        if q.see(&places) {
            let kept = o.work.set_seen_queries(o.queries.seen.as_ref());
            self.tell(kept, cx);
        }
    }

    // ------------------------------------------------------------------ asking

    /// Goes to the box for a question about the open segment.
    pub fn begin_asking(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let ready = self
            .open
            .as_ref()
            .is_some_and(|o| o.queries.sheet.is_some());
        if !ready {
            return self.open_query_window(For::Project, window, cx);
        }
        self.show_queries(cx);
        self.question.update(cx, |s, cx| s.focus(window, cx));
        cx.notify();
    }

    pub fn ask_query(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let question = self.question.read(cx).value().trim().to_owned();
        let person = self.person_here();
        self.save_typed(cx);
        let Some(o) = &mut self.open else {
            return;
        };
        let Some(s) = o.work.get(o.active).filter(|_| !question.is_empty()) else {
            return;
        };
        let document = o.work.home_of(o.active);
        let asked = Asked {
            segment: s.id,
            id: if s.name.is_empty() {
                s.context.clone()
            } else {
                s.name.clone()
            },
            source: s.source.spelled(),
            question,
            language: o.work.language().code().to_owned(),
            file: document.map(|(d, _)| d.name.clone()).unwrap_or_default(),
            project: o.work.name().to_owned(),
            translation: s.target().map(|t| t.spelled()).unwrap_or_default(),
            screenshot: match o.screens.of(s.id).first().map(|s| &s.picture) {
                Some(Picture::File(name) | Picture::Link(name)) => name.clone(),
                _ => String::new(),
            },
            by: person,
            on: moment(omegaq_core::project::Project::time())
                .chars()
                .take(10)
                .collect(),
        };
        o.queries.waiting.push(asked);
        let kept = o.work.set_waiting_queries(&o.queries.waiting);
        if self.tell(kept, cx).is_some() {
            self.question
                .update(cx, |s, cx| s.set_value("", window, cx));
        }
        self.write_waiting(cx);
        cx.notify();
    }

    /// Writes in the sheet what waits for it. If that cannot be done now, it goes on waiting.
    fn write_waiting(&mut self, cx: &mut Context<Self>) {
        let Some(o) = &mut self.open else {
            return;
        };
        let q = &mut o.queries;
        let (Some(format), false) = (q.format.clone(), q.running) else {
            return;
        };
        if q.waiting.is_empty() || q.sign_in {
            return;
        }
        let (new, number) = (q.waiting.clone(), q.number);
        let Some(way) = self.way_to_queries(cx) else {
            return;
        };
        if let Some(o) = &mut self.open {
            o.queries.running = true;
        }
        let written = cx.background_executor().spawn(async move {
            let done = way.ask(&format, &new);
            (done, new)
        });
        cx.spawn(async move |this, cx| {
            let (done, new) = written.await;
            this.update(cx, |this, cx| {
                let Some(o) = this.open.as_mut().filter(|o| o.queries.number == number) else {
                    return;
                };
                o.queries.running = false;
                match done {
                    Ok(()) => {
                        o.queries.wrong = None;
                        o.queries.waiting.retain(|a| !new.contains(a));
                        let n = new.len();
                        o.queries.own.extend(new);
                        let kept = o.work.set_waiting_queries(&o.queries.waiting);
                        this.tell(kept, cx);
                        this.say(tw("queries.written", &[&n]), cx);
                        this.look_at_queries(true, cx);
                    }
                    Err(e) => {
                        let said = e.to_string();
                        // told once, and then it stands in the pane
                        if o.queries.wrong.as_ref() != Some(&said) {
                            this.say_bad(format!("{said} {}", t("queries.waits")), cx);
                        }
                        if let Some(o) = &mut this.open {
                            o.queries.failed(&e);
                        }
                    }
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    // ------------------------------------------------------------------ the grid and the pane

    /// The mark beside the number of a segment that has queries.
    pub fn query_mark(&self, segment: SegmentId) -> Option<AnyElement> {
        let o = self.open.as_ref()?;
        let (q, to) = (&o.queries, o.work.language());
        let places = q.here(segment);
        let waits = q.waiting.iter().any(|a| a.segment == segment);
        let mut own = places
            .iter()
            .filter(|i| q.all.get(**i).is_some_and(|q| q.is_for(to)));
        let news = own.clone().any(|i| q.is_news(*i));
        let own = own.next();
        let first = own.or(places.first()).and_then(|i| q.all.get(*i));
        if first.is_none() && !waits {
            return None;
        }
        let other = own.is_none() && !waits;
        let state = first.map_or(State::Open, |f| if waits { State::Open } else { f.state });
        let look = self.look;
        let (icon, colour) = if news {
            ("message-circle-more", look.accent)
        } else if other {
            ("message-circle", look.text3)
        } else if state == State::Open {
            ("message-circle-question-mark", look.warning)
        } else {
            ("message-circle-check", look.text3)
        };
        let mut tip = vec![if news {
            t("queries.new")
        } else if other {
            t("queries.other")
        } else {
            state_name(state)
        }];
        tip.extend(first.map(|f| f.question.clone()));
        let tip = tip.join("\n");
        Some(
            div()
                .id("query")
                .child(
                    Icon::empty()
                        .path(format!("icons/{icon}.svg"))
                        .size(px(13.))
                        .text_color(colour),
                )
                .tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
                .into_any_element(),
        )
    }

    /// The pictures of a query; a name is that of a file of the screenshots' folder.
    fn pictures_of_query(&self, query: &Query) -> Vec<Picture> {
        let Some(o) = &self.open else {
            return Vec::new();
        };
        let mut out: Vec<Picture> = Vec::new();
        for picture in &query.pictures {
            let found = o.screens.folder().resolved(picture);
            let found = if found.is_empty() {
                vec![picture.clone()]
            } else {
                found
            };
            out.extend(found);
        }
        out.dedup();
        out
    }

    /// The pictures of the queries that the page shows first.
    pub fn want_pictures_of_queries(&mut self, cx: &mut Context<Self>) {
        let Some(o) = &self.open else {
            return;
        };
        let q = &o.queries;
        let mut order: Vec<usize> = (0..q.all.len()).collect();
        order.sort_by_key(|i| (!q.is_news(*i), q.all[*i].state, *i));
        let all = order.into_iter().map(|i| &q.all[i]);
        let all = all.flat_map(|q| self.pictures_of_query(q)).take(20);
        let all = all.collect();
        self.want_pictures(all, cx);
    }

    /// Those of the queries about a segment.
    pub fn pictures_of_queries(&self, segment: SegmentId) -> Vec<Picture> {
        let Some(o) = &self.open else {
            return Vec::new();
        };
        let all = o.queries.here(segment).iter();
        let all = all.filter_map(|i| o.queries.all.get(*i));
        all.flat_map(|q| self.pictures_of_query(q))
            .filter(|p| !matches!(p, Picture::Name(_)))
            .collect()
    }

    /// One query, as the pane and the page show it.
    fn query_lines(&self, q: &Queries, i: usize, cx: &mut Context<Self>) -> Div {
        let look = self.look;
        let query = &q.all[i];
        let small =
            |text: String, colour: Rgba| div().text_size(px(11.)).text_color(colour).child(text);
        let mut about = Vec::new();
        if !query.language.is_empty() {
            let code = query.language.parse::<Language>();
            about.push(code.map_or_else(|_| query.language.clone(), |l| language(l.code())));
        }
        for part in [&query.asked_by, &query.asked_on] {
            if !part.is_empty() {
                about.push(part.clone());
            }
        }
        let mut answered = Vec::new();
        for part in [&query.answered_by, &query.answered_on] {
            if !part.is_empty() {
                answered.push(part.clone());
            }
        }
        div()
            .child(
                div()
                    .flex()
                    .gap_2()
                    .items_center()
                    .child(small(state_name(query.state), colour(query.state, look)))
                    .when(q.is_news(i), |d| {
                        d.child(
                            small(t("queries.new"), look.accent).font_weight(FontWeight::SEMIBOLD),
                        )
                    })
                    .child(small(about.join(" · "), look.text3)),
            )
            .child(div().text_color(look.text).child(query.question.clone()))
            .children(query.answers.iter().map(|(heading, answer)| {
                let name = if heading.is_empty() {
                    t("queries.answer")
                } else {
                    heading.clone()
                };
                let name = [vec![name], answered.clone()].concat().join(" · ");
                div()
                    .pl_2()
                    .pt_1()
                    .child(small(name, look.text2))
                    .child(div().text_color(look.text).child(answer.clone()))
            }))
            .children(
                self.pictures_of_query(query)
                    .iter()
                    .enumerate()
                    .map(|(n, picture)| {
                        let id = SharedString::from(format!("query-shot-{i}-{n}"));
                        div().pt_1().child(self.picture(id, picture, px(160.), cx))
                    }),
            )
    }

    fn find_sheet_button(&self, cx: &mut Context<Self>) -> Button {
        Button::new("queries-lost")
            .xsmall()
            .label(t("queries.lost"))
            .on_click(cx.listener(|this, _, window, cx| this.find_query_sheet(window, cx)))
    }

    pub fn queries_here(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let look = self.look;
        let Some(o) = &self.open else {
            return Vec::new();
        };
        let q = &o.queries;
        let mut out: Vec<AnyElement> = Vec::new();
        if q.sheet.is_none() {
            out.push(self.hint(t("queries.none")).into_any_element());
            if !self.manages() {
                return out;
            }
            out.push(
                div()
                    .pt_1()
                    .flex()
                    .child(
                        Button::new("queries-set-up")
                            .xsmall()
                            .label(Command::QuerySheet.short())
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.open_query_window(For::Project, window, cx);
                            })),
                    )
                    .into_any_element(),
            );
            return out;
        }
        let segment = o.work.get(o.active).map(|s| s.id);
        let border = |d: Div| d.py_1().border_b_1().border_color(look.border);
        let box_ = Input::new(&self.question)
            .small()
            .aria_label(t("queries.ask"));
        out.push(div().pb_1().child(box_).into_any_element());
        if let Some(wrong) = &q.wrong {
            let colour = if q.sign_in { look.warning } else { look.error };
            let said = div().pb_1().text_size(px(11.)).text_color(colour);
            out.push(said.child(wrong.clone()).into_any_element());
        }
        if q.sign_in {
            out.push(
                div()
                    .pb_1()
                    .flex()
                    .child(self.sign_in_button(cx))
                    .into_any_element(),
            );
        }
        if q.lost {
            let button = self.find_sheet_button(cx);
            out.push(div().pb_1().flex().child(button).into_any_element());
        }
        for i in segment.map(|s| q.here(s)).unwrap_or_default() {
            if *i < q.all.len() {
                out.push(border(self.query_lines(q, *i, cx)).into_any_element());
            }
        }
        for asked in q.waiting.iter().filter(|a| Some(a.segment) == segment) {
            let waits = div().text_size(px(11.)).text_color(look.warning);
            out.push(
                border(div())
                    .child(waits.child(t("queries.waiting")))
                    .child(asked.question.clone())
                    .into_any_element(),
            );
        }
        let (open, all) = (
            q.all.iter().filter(|q| q.state == State::Open).count(),
            q.all.len(),
        );
        out.push(
            div()
                .id("queries-all")
                .role(gpui_kit::Role::Button)
                .pt_1()
                .cursor_pointer()
                .text_size(px(11.))
                .text_color(look.accent)
                .child(tw("queries.count", &[&all, &open]))
                .on_click(cx.listener(|this, _, window, cx| {
                    this.enter_page(Page::Queries, window, cx);
                }))
                .into_any_element(),
        );
        out
    }

    // ------------------------------------------------------------------ the page

    pub fn queries_page(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some(o) = &self.open else {
            return div().into_any_element();
        };
        let look = self.look;
        let q = &o.queries;
        let to = o.work.language().clone();
        let mut parts: Vec<AnyElement> = Vec::new();
        parts.push(
            div()
                .flex()
                .gap_2()
                .items_center()
                .child(
                    Button::new("queries-again")
                        .small()
                        .label(t("queries.again"))
                        .on_click(cx.listener(|this, _, _, cx| this.look_at_queries(true, cx))),
                )
                .children(self.manages().then(|| {
                    Button::new("queries-sheet")
                        .small()
                        .label(Command::QuerySheet.short())
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.open_query_window(For::Project, window, cx);
                        }))
                }))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_color(look.text3)
                        .children(q.path.as_ref().map(|p| p.display().to_string())),
                )
                .into_any_element(),
        );
        if let Some(wrong) = &q.wrong {
            let said = div().pt_1().text_color(look.error).child(wrong.clone());
            parts.push(said.into_any_element());
        }
        if q.lost {
            let button = self.find_sheet_button(cx);
            parts.push(div().pt_1().flex().child(button).into_any_element());
        }
        let here = o.work.get(o.active);
        let number = here.map(|_| o.work.number(o.active));
        // those of this language first; the ones that belong to nothing are asked about at the end
        let mut groups: [Vec<usize>; 3] = Default::default();
        for (i, query) in q.all.iter().enumerate() {
            let none = q.segments.get(i).is_none_or(Vec::is_empty);
            let group = if none {
                2
            } else {
                usize::from(!query.is_for(&to))
            };
            groups[group].push(i);
        }
        let titles = [
            "queries.group.mine",
            "queries.group.others",
            "queries.group.loose",
        ];
        for (group, title) in groups.iter_mut().zip(titles) {
            if group.is_empty() {
                continue;
            }
            group.sort_by_key(|i| (!q.is_news(*i), q.all[*i].state, *i));
            let title = tw(title, &[&language(to.code()), &group.len()]);
            parts.push(self.heading(title).into_any_element());
            for &i in group.iter().take(500) {
                let query = &q.all[i];
                let segment = q.segments.get(i).and_then(|s| s.first()).copied();
                let about = [&query.id, &query.source].map(|s| s.replace('\n', " "));
                let about: Vec<String> = about.into_iter().filter(|s| !s.is_empty()).collect();
                let button = if let Some(segment) = segment {
                    Button::new(("query-go", i))
                        .ghost()
                        .xsmall()
                        .label(t("queries.go"))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.go_to_query(segment, window, cx);
                        }))
                } else {
                    let label = number
                        .map_or_else(|| t("queries.link.none"), |n| tw("queries.link", &[&n]));
                    Button::new(("query-link", i))
                        .ghost()
                        .xsmall()
                        .label(label)
                        .on_click(cx.listener(move |this, _, _, cx| this.link_query(i, cx)))
                };
                parts.push(
                    div()
                        .py_2()
                        .border_b_1()
                        .border_color(look.border)
                        .flex()
                        .gap_3()
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .child(
                                    div()
                                        .truncate()
                                        .text_color(look.text2)
                                        .child(about.join(" · ")),
                                )
                                .child(self.query_lines(q, i, cx)),
                        )
                        .when(q.linked.contains_key(&query.key()), |d| {
                            d.child(
                                Button::new(("query-unlink", i))
                                    .ghost()
                                    .xsmall()
                                    .label(t("queries.unlink"))
                                    .on_click(
                                        cx.listener(move |this, _, _, cx| this.unlink_query(i, cx)),
                                    ),
                            )
                        })
                        .child(button)
                        .into_any_element(),
                );
            }
        }
        if q.all.is_empty() && q.wrong.is_none() {
            parts.push(self.hint(t("queries.empty")).pt_2().into_any_element());
        }
        self.framed_page(t("queries.title"), t("queries.help"), parts, cx)
            .into_any_element()
    }

    fn go_to_query(&mut self, segment: SegmentId, window: &mut Window, cx: &mut Context<Self>) {
        let document = self.open.as_ref().and_then(|o| o.work.document_of(segment));
        self.leave_page(window, cx);
        if let Some(document) = document {
            self.go_to_segment(document, segment, window, cx);
        }
        self.show_queries(cx);
    }

    /// Which queries people have connected, when somebody else has done it.
    pub fn take_linked(&mut self, linked: HashMap<String, SegmentId>, cx: &mut Context<Self>) {
        if let Some(o) = &mut self.open
            && o.queries.linked != linked
        {
            o.queries.linked = linked;
            self.connect_queries(cx);
        }
    }

    /// Says that a query is about the open segment.
    fn link_query(&mut self, query: usize, cx: &mut Context<Self>) {
        let Some(o) = &mut self.open else {
            return;
        };
        let (Some(q), Some(s)) = (o.queries.all.get(query), o.work.get(o.active)) else {
            return;
        };
        o.queries.linked.insert(q.key(), s.id);
        let kept = o.work.set_linked_queries(&o.queries.linked);
        self.tell(kept, cx);
        self.connect_queries(cx);
    }

    fn unlink_query(&mut self, query: usize, cx: &mut Context<Self>) {
        let Some(o) = &mut self.open else {
            return;
        };
        let Some(q) = o.queries.all.get(query) else {
            return;
        };
        o.queries.linked.remove(&q.key());
        let kept = o.work.set_linked_queries(&o.queries.linked);
        self.tell(kept, cx);
        self.connect_queries(cx);
    }
}

/// What a project keeps about its queries.
#[derive(Debug, Default)]
pub struct Kept {
    pub sheet: Option<QuerySheet>,
    pub waiting: Vec<Asked>,
    pub seen: Option<Seen>,
    pub linked: HashMap<String, SegmentId>,
}

/// The name that a project keeps of a file: only its name if it is beside the project.
pub fn beside(project: &Path, file: &Path) -> String {
    let near = |p: &Path| p.parent().map(Path::to_owned);
    if near(project) == near(file)
        && let Some(name) = file.file_name()
    {
        return name.to_string_lossy().into_owned();
    }
    file.to_string_lossy().into_owned()
}

/// Reads a sheet for the window that asks how it is made.
pub fn read_sheet(file: &Path) -> Result<omegaq_core::formats::table::Grid> {
    omegaq_core::queries::open_sheet(file)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::{HashMap, Language, Queries, Query, Seen, State};

    fn query(question: &str, language: &str, state: State) -> Query {
        Query {
            source: "Quit".into(),
            question: question.into(),
            state,
            language: language.into(),
            ..Query::default()
        }
    }

    #[test]
    fn queries_of_other_languages_wait_for_nothing() {
        let mut q = Queries {
            all: vec![
                query("a", "fr", State::Open),
                query("b", "All", State::Closed),
                query("c", "es-AR", State::Open),
            ],
            segments: vec![vec![1], vec![1, 2], vec![2]],
            of: HashMap::from([(1, vec![0, 1]), (2, vec![2, 1])]),
            seen: Some(Seen::new()),
            ..Queries::default()
        };
        q.find_news();
        let to: Language = "es-AR".parse().unwrap();
        let states = q.states(&to);
        assert_eq!(states[&1], (false, false));
        assert_eq!(states[&2], (true, true));
        assert_eq!(q.count_news(&to), [0, 1]);
        assert_eq!(q.open_question(1, &to), None);
        assert_eq!(q.open_question(2, &to), Some("c"));
        // what was seen is no news any more, until something changes
        assert!(q.see(&[2]));
        assert_eq!(q.count_news(&to), [0, 0]);
        q.all[2].answers = vec![(String::new(), "Yes".into())];
        q.find_news();
        assert_eq!(q.count_news(&to), [1, 0]);
    }
}
