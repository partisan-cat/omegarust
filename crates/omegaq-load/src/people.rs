// SPDX-License-Identifier: GPL-3.0-or-later
//! The made-up people. Each works in a copy of their own, which is a file as on any computer, and asks the server the
//! same things in the same order as the editor (`away.rs` there): both sides every three seconds, matches for the segment
//! that they are in, rates for those in sight, words now and then.

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
    thread::sleep,
    time::{Duration, Instant},
};

use omegaq_core::{
    Error, Language,
    project::{Project, SegmentId, Sent},
    wire::{
        Build, Filling, Hits, Linked, Listed, Match, Mine, NewVersion, Opened, Person, Search,
        SignIn, SignedIn, Since, Took, Updates,
    },
    workflow::{Order, Role, Step},
};
use omegaq_net::{Of, Place, Server, take_answers};

use crate::{
    Result,
    data::{Dice, SEARCHES},
    measured::Stats,
};

/// As the editor does.
const EVERY: Duration = Duration::from_secs(3);
const LATER: Duration = Duration::from_secs(10);
const MOST: usize = 500;
const IN_SIGHT: usize = 40;

/// What everybody knows.
pub struct Common {
    pub place: Place,
    pub password: String,
    pub stats: Stats,
    pub end: Instant,
    pub length: Duration,
    /// Seconds for a segment.
    pub pace: f64,
    /// People who change something and have not finished yet.
    pub at_work: AtomicUsize,
}

/// Somebody is at work until this goes, however that comes.
pub struct AtWork(pub Arc<Common>);

impl Drop for AtWork {
    fn drop(&mut self) {
        self.0.at_work.fetch_sub(1, Ordering::SeqCst);
    }
}

/// What a linguist leaves: a project cannot go from one thread to another, but this can.
pub struct Left {
    pub of: Of,
    pub given: Vec<Given>,
    pub only_here: usize,
    pub unsent: usize,
    /// All segments of the copy.
    pub texts: Vec<(SegmentId, Option<String>)>,
}

impl Common {
    fn time_left(&self) -> bool {
        Instant::now() < self.end
    }

    /// How much of the run is over, 0 to 1.
    fn part(&self) -> f64 {
        let left = self.end.saturating_duration_since(Instant::now());
        1. - left.as_secs_f64() / self.length.as_secs_f64()
    }

    pub fn sign_in(&self, user: &str) -> Result<(Server, Person)> {
        self.stats
            .time("sign in", || sign_in(&self.place, user, &self.password))
    }

    /// Waits about so many seconds, and not longer than the run.
    fn pause(&self, seconds: f64, dice: &mut Dice) {
        let wait = Duration::from_secs_f64(seconds * dice.about_one());
        sleep(wait.min(self.end.saturating_duration_since(Instant::now())));
    }
}

pub fn sign_in(place: &Place, user: &str, password: &str) -> Result<(Server, Person)> {
    let mut server = Server::new(place.clone(), "")?;
    let asked = SignIn {
        user: user.into(),
        password: password.into(),
        device: "omegaq-load".into(),
    };
    match server.sign_in(&asked)? {
        SignedIn::Token { person, .. } => Ok((server, person)),
        _ => Err("the server asks for something else".into()),
    }
}

/// A text that somebody has confirmed and that the server has got.
#[derive(Clone, Debug)]
pub struct Given {
    pub project: i64,
    pub who: String,
    pub segment: SegmentId,
    pub text: String,
}

/// Somebody who translates or reviews.
pub struct Linguist {
    pub common: Arc<Common>,
    pub user: String,
    pub reviews: bool,
    /// "large"
    pub size: String,
    pub of: Of,
    pub file: PathBuf,
    pub seed: u64,
}

/// While they work.
pub struct Working {
    is: Linguist,
    server: Server,
    person: Person,
    /// Closed only while it is fetched again.
    copy: Option<Project>,
    dice: Dice,
    /// What they may see, in its order, and whether the translator and the reviewer have confirmed it.
    list: Vec<SegmentId>,
    done: HashMap<SegmentId, [bool; 2]>,
    since: Since,
    next: Instant,
    at: Option<SegmentId>,
    /// Up to where the rates in the list are known.
    rated: usize,
    edits: usize,
    given: Vec<Given>,
    /// The server did not take these, and only the copy has them.
    only_here: usize,
}

type Said<T> = std::result::Result<T, Error>;

impl Linguist {
    fn step(&self) -> Step {
        if self.reviews {
            Step::Reviewer1
        } else {
            Step::Translator
        }
    }

    /// Fetches the copy as the editor does before it opens one.
    fn fetch(&self, server: &Server, person: &Person) -> Said<Project> {
        let stats = &self.common.stats;
        let kind = format!("open the copy [{}]", self.size);
        let left = stats.time(&kind, || {
            let _: Opened = server.get(&format!("/projects/{}", self.of.project))?;
            let left = server.fetch_copy(&self.of, person, &self.file)?;
            let path = format!(
                "/projects/{}/languages/{}/library",
                self.of.project,
                self.of.language.code()
            );
            let _: Vec<Linked> = server.get(&path)?;
            Ok::<_, Error>(left)
        })?;
        if let Some((n, _)) = left {
            stats.count("segments whose work stayed in an older copy", n);
        }
        Project::open(&self.file, &person.name)
    }

    pub fn begin(self) -> Result<Working> {
        let (server, person) = self.common.sign_in(&self.user)?;
        let _: Vec<Mine> = self
            .common
            .stats
            .time("what I have to do", || server.get("/me/assignments"))?;
        let copy = loop {
            match self.fetch(&server, &person) {
                Ok(copy) => break copy,
                Err(e) if !self.common.time_left() => return Err(e.into()),
                Err(_) => sleep(LATER),
            }
        };
        let mut out = Working {
            server,
            person,
            copy: Some(copy),
            dice: Dice::new(self.seed),
            list: Vec::new(),
            done: HashMap::new(),
            since: Since::default(),
            next: Instant::now() + EVERY,
            at: None,
            rated: 0,
            edits: 0,
            given: Vec::new(),
            only_here: 0,
            is: self,
        };
        out.read()?;
        Ok(out)
    }
}

impl Working {
    fn stats(&self) -> &Stats {
        &self.is.common.stats
    }

    fn here(&self) -> Said<&Project> {
        self.copy.as_ref().ok_or_else(|| Error::new("closed", &[]))
    }

    fn here_mut(&mut self) -> Said<&mut Project> {
        self.copy.as_mut().ok_or_else(|| Error::new("closed", &[]))
    }

    fn sized(&self, kind: &str) -> String {
        format!("{kind} [{}]", self.is.size)
    }

    fn read(&mut self) -> Said<()> {
        self.list.clear();
        self.done.clear();
        self.rated = 0;
        for document in self.here()?.documents()? {
            for s in self.here()?.segments(document.id, &self.is.of.language)? {
                if !s.header {
                    self.list.push(s.id);
                    let confirmed = [s.confirmed[0].is_some(), s.confirmed[1].is_some()];
                    self.done.insert(s.id, confirmed);
                }
            }
        }
        Ok(())
    }

    fn look_at(&mut self, id: SegmentId) -> Said<()> {
        let s = self.here()?.segment(id, &self.is.of.language)?;
        self.done
            .insert(id, [s.confirmed[0].is_some(), s.confirmed[1].is_some()]);
        Ok(())
    }

    /// The whole day of somebody.
    pub fn day(mut self, at_work: AtWork) -> Said<Left> {
        self.work()?;
        self.hand_in()?;
        drop(at_work);
        while self.is.common.at_work.load(Ordering::SeqCst) > 0 {
            sleep(Duration::from_millis(100));
        }
        self.last()
    }

    /// Works until the end of the run.
    fn work(&mut self) -> Said<()> {
        while self.is.common.time_left() {
            // now and then somebody goes back to something that they have done, which a reviewer may have seen since
            let again = !self.is.reviews && self.edits > 0 && self.dice.below(20) == 0;
            let id = if again {
                self.earlier()
            } else {
                self.next_one()
            };
            match id {
                Some(id) => self.edit(id, again)?,
                None => self.wait(20.)?,
            }
        }
        Ok(())
    }

    fn next_one(&self) -> Option<SegmentId> {
        let reviews = self.is.reviews;
        let open = |id: &&SegmentId| match self.done.get(id) {
            Some([translated, reviewed]) if reviews => *translated && !reviewed,
            Some([translated, _]) => !translated,
            None => false,
        };
        self.list.iter().find(open).copied()
    }

    fn earlier(&mut self) -> Option<SegmentId> {
        let own: Vec<SegmentId> = self.given.iter().map(|g| g.segment).collect();
        self.dice.one(&own).copied()
    }

    /// Time goes by, and both sides are kept in step meanwhile.
    fn wait(&mut self, seconds: f64) -> Said<()> {
        let common = Arc::clone(&self.is.common);
        let until = Instant::now() + Duration::from_secs_f64(seconds * self.dice.about_one());
        let until = until.min(common.end);
        while Instant::now() < until {
            if Instant::now() >= self.next {
                self.keep_in_step()?;
            }
            sleep(
                self.next
                    .min(until)
                    .saturating_duration_since(Instant::now()),
            );
        }
        Ok(())
    }

    fn edit(&mut self, id: SegmentId, again: bool) -> Said<()> {
        self.enter(id);
        self.wait(self.is.common.pace)?;
        if !self.is.common.time_left() {
            return Ok(());
        }
        self.edits += 1;
        let language = self.is.of.language.clone();
        let Ok(now) = self.here()?.segment(id, &language) else {
            // a new version of the document came meanwhile
            return Ok(());
        };
        let user = &self.is.user;
        let text = if self.is.reviews {
            let text = now
                .target()
                .map(|t| t.chars().to_owned())
                .unwrap_or_default();
            let text = text.split(" [seen").next().unwrap_or_default();
            format!("{text} [seen by {user}, {}]", self.edits)
        } else {
            let again = if again { ", again" } else { "" };
            format!("[{}] text {} by {user}{again}", language.code(), self.edits)
        };
        let role = Role::Works(self.is.step());
        let done = self.here_mut()?.confirm(
            id,
            &language,
            role,
            Order::SameTime,
            Some(&text.as_str().into()),
        );
        match done {
            Ok(()) => {
                self.stats().count("texts that somebody confirmed", 1);
                self.look_at(id)?;
            }
            // a reviewer was there meanwhile: the editor says the same
            Err(e) => self
                .stats()
                .count(&format!("confirming was refused in the copy: {}", e.key), 1),
        }
        if self.edits.is_multiple_of(15) {
            self.search();
        }
        Ok(())
    }

    /// Goes into a segment.
    fn enter(&mut self, id: SegmentId) {
        self.at = Some(id);
        let (of, code) = (&self.is.of, self.is.of.language.code());
        if let Some(document) = self
            .here()
            .and_then(Project::documents)
            .ok()
            .and_then(|d| d.first().map(|d| d.id))
        {
            let path = format!(
                "/projects/{}/documents/{document}/{code}/{id}/matches",
                of.project
            );
            let found = self.stats().time("matches of a segment", || {
                self.server.get::<Vec<Match>>(&path)
            });
            self.stats()
                .count("matches that were found", found.map_or(0, |f| f.len()));
        }
        let place = self.list.iter().position(|i| *i == id).unwrap_or_default();
        if place >= self.rated {
            let to = (place + IN_SIGHT).min(self.list.len());
            let path = format!("/projects/{}/languages/{code}/rates", of.project);
            let ids = &self.list[place..to];
            let done = self.stats().time("rates of the segments in sight", || {
                self.server.post::<Vec<(SegmentId, u8)>>(&path, &ids)
            });
            if done.is_ok() {
                self.rated = to;
            }
        }
    }

    fn search(&mut self) {
        let of = &self.is.of;
        let path = format!(
            "/projects/{}/languages/{}/concordance",
            of.project,
            of.language.code()
        );
        let query = self.dice.one(&SEARCHES).copied().unwrap_or_default();
        let asked = Search {
            query: query.into(),
            ..Search::default()
        };
        let _ = self
            .stats()
            .time("concordance", || self.server.post::<Hits>(&path, &asked));
    }

    /// Sends what is new here and takes what is new there. A server that does not answer is no reason to stop.
    fn keep_in_step(&mut self) -> Said<()> {
        self.next = Instant::now() + EVERY;
        let sent = self.here()?.unsent(None, MOST)?;
        let all: Vec<Sent> = sent.iter().map(|(s, _)| s.clone()).collect();
        let since = self.since.at(self.at, self.at.is_some());
        let kind = self.sized(if all.is_empty() {
            "ask what is new"
        } else {
            "send work, and ask what is new"
        });
        let done = self.stats().time(&kind, || {
            self.server.exchange(&self.is.of, None, &all, since)
        });
        let Ok((took, news)) = done else {
            self.next = Instant::now() + LATER;
            return Ok(());
        };
        self.remember(&all, &took);
        let (kept, changed) = take_answers(self.here_mut()?, &sent, took)?;
        self.stats().count(
            "texts that wait beside a segment, because somebody else was first",
            kept.beside,
        );
        for id in changed {
            self.look_at(id)?;
        }
        let stale = self
            .here()?
            .stale(&news.marks, news.epoch != self.since.epoch)?;
        let mut fits = self.here_mut()?.has_shape(news.ground, news.shape)?;
        if !fits && self.here()?.has_ground(news.ground)? {
            if let Ok(cuts) = self.server.cuts(&self.is.of) {
                self.here_mut()?.take_cuts(&cuts)?;
            }
            fits = self.here_mut()?.has_shape(news.ground, news.shape)?;
        }
        let Some(ids) = stale.filter(|_| fits) else {
            return self.renew();
        };
        if !ids.is_empty() {
            let kind = self.sized("fetch what others have changed");
            let states = self
                .stats()
                .time(&kind, || self.server.states(&self.is.of, &ids));
            let Ok(states) = states else {
                return Ok(());
            };
            for state in &states {
                self.here_mut()?.take_state(state)?;
                self.look_at(state.segment)?;
            }
        }
        self.since = Since {
            epoch: news.epoch,
            now: news.now,
            ..Since::default()
        };
        Ok(())
    }

    /// Keeps in mind what the server has got, to look for it at the end.
    fn remember(&mut self, sent: &[Sent], took: &[Took]) {
        for (sent, took) in sent.iter().zip(took) {
            let text = sent.work.as_ref().and_then(|w| w.text.as_ref());
            let Some(Ok(text)) = text.map(omegaq_core::project::Written::text) else {
                continue;
            };
            if took.no.is_some() && !took.kept {
                self.only_here += 1;
                continue;
            }
            self.given.push(Given {
                project: self.is.of.project,
                who: self.is.user.clone(),
                segment: sent.segment,
                text: text.chars().to_owned(),
            });
        }
    }

    /// The project has other segments than the copy.
    fn renew(&mut self) -> Said<()> {
        self.stats()
            .count("copies that were fetched again after a new version", 1);
        self.here()?.settle()?;
        // the editor closes it, too
        self.copy = None;
        let fetched = self.is.fetch(&self.server, &self.person);
        let is_new = fetched.is_ok();
        let copy = fetched.or_else(|_| Project::open(&self.is.file, &self.person.name))?;
        self.copy = Some(copy);
        match is_new {
            true => {
                self.since = Since::default();
                self.read()?;
            }
            false => self.next = Instant::now() + LATER,
        }
        Ok(())
    }

    /// The end of the day: everything goes to the server, and the work is handed in.
    fn hand_in(&mut self) -> Said<()> {
        self.at = None;
        for _ in 0..30 {
            self.keep_in_step()?;
            if self.here()?.count_unsent()? == 0 {
                break;
            }
            sleep(Duration::from_secs(1));
        }
        let mine: Vec<Mine> = self.server.get("/me/assignments")?;
        for one in mine {
            let path = format!(
                "/projects/{}/assignments/{}/deliver",
                one.project, one.assignment.id
            );
            // a reviewer can hand in only after the translator
            for _ in 0..30 {
                let done = self.stats().time("hand in the work", || {
                    match self.server.post::<serde_json::Value>(&path, &()) {
                        Err(e) if e.key == "server.turn" => Ok(false),
                        done => done.map(|_| true),
                    }
                });
                if done.unwrap_or(true) {
                    break;
                }
                sleep(Duration::from_secs(1));
            }
        }
        Ok(())
    }

    /// Once more after everybody has finished: now both sides have to be the same.
    fn last(mut self) -> Said<Left> {
        self.keep_in_step()?;
        self.keep_in_step()?;
        self.here()?.settle()?;
        Ok(Left {
            unsent: self.here()?.count_unsent()?,
            texts: self.texts()?,
            of: self.is.of,
            given: self.given,
            only_here: self.only_here,
        })
    }

    /// The copy as it is: the texts of all segments.
    fn texts(&self) -> Said<Vec<(SegmentId, Option<String>)>> {
        let mut out = Vec::with_capacity(self.list.len());
        for d in self.here()?.documents()? {
            let all = self.here()?.segments(d.id, &self.is.of.language)?;
            out.extend(
                all.iter()
                    .map(|s| (s.id, s.translation.as_ref().map(|t| t.chars().to_owned()))),
            );
        }
        Ok(out)
    }
}

/// Somebody who takes a new copy now and then, while the others work.
pub fn takes_copies(
    common: &Common,
    user: &str,
    of: &Of,
    size: &str,
    file: &Path,
    seed: u64,
) -> Result<()> {
    let mut dice = Dice::new(seed);
    common.pause((common.length.as_secs_f64() / 4.).min(480.), &mut dice);
    if !common.time_left() {
        return Ok(());
    }
    let (server, person) = common.sign_in(user)?;
    while common.time_left() {
        let kind = format!("fetch a new copy [{size}]");
        let _ = common
            .stats
            .time(&kind, || server.fetch_copy(of, &person, file));
        common.pause(180., &mut dice);
    }
    Ok(())
}

/// A project, as its managers need it.
#[derive(Clone, Debug)]
pub struct Managed {
    pub id: i64,
    pub document: i64,
    pub size: String,
    pub languages: Vec<Language>,
    pub update: PathBuf,
}

/// Looks at how far everything is, every minute.
pub fn watches(common: &Common, user: &str, projects: &[Managed]) -> Result<()> {
    let mut dice = Dice::new(1001);
    let (server, _) = common.sign_in(user)?;
    while common.time_left() {
        let _ = common.stats.time("the list of projects", || {
            server.get::<Vec<Listed>>("/projects")
        });
        for p in projects {
            let kind = format!("a project with its progress [{}]", p.size);
            let _ = common.stats.time(&kind, || {
                server.get::<Opened>(&format!("/projects/{}", p.id))
            });
        }
        common.pause(60., &mut dice);
    }
    Ok(())
}

/// Pre-translates every project, then opens one after the other, as for an analysis or QA, which the editor does itself.
pub fn prepares(common: &Common, user: &str, projects: &[Managed], folder: &Path) -> Result<()> {
    let mut dice = Dice::new(1002);
    let (server, person) = common.sign_in(user)?;
    common.pause((common.length.as_secs_f64() / 20.).min(30.), &mut dice);
    for p in projects {
        for language in &p.languages {
            let kind = format!("pre-translate a language [{}]", p.size);
            let goes_on = |_: &_| common.time_left();
            let done = common.stats.time(&kind, || {
                server.pretranslate(p.id, language, &Filling::default(), goes_on)
            });
            common.stats.count(
                "segments that were pre-translated",
                done.map_or(0, |d| d.filled),
            );
        }
    }
    for round in 0.. {
        common.pause(240., &mut dice);
        if !common.time_left() {
            break;
        }
        let Some(p) = projects.get(round % projects.len().max(1)) else {
            break;
        };
        let Some(language) = p.languages.get(round % p.languages.len().max(1)) else {
            break;
        };
        let of = Of {
            project: p.id,
            language: language.clone(),
        };
        let file = folder.join(format!("prepares-{}-{}.omegaq", p.id, language.code()));
        let kind = format!("a manager opens a whole language [{}]", p.size);
        let _ = common
            .stats
            .time(&kind, || server.fetch_copy(&of, &person, &file));
    }
    Ok(())
}

/// Brings the new version of each document after a third of the run, and exports after two thirds.
pub fn updates(common: &Common, user: &str, projects: &[Managed], folder: &Path) -> Result<()> {
    let mut dice = Dice::new(1003);
    let (server, _) = common.sign_in(user)?;
    let mut done = vec![[false; 2]; projects.len()];
    while common.time_left() {
        common.pause((common.length.as_secs_f64() / 60.).min(20.), &mut dice);
        for (i, (p, [updated, exported])) in projects.iter().zip(&mut done).enumerate() {
            #[allow(clippy::cast_precision_loss)]
            let after = i as f64 * 0.05;
            if !*updated && common.part() > 1. / 3. + after {
                *updated = true;
                let kind = format!("a new version of the document [{}]", p.size);
                let built = common.stats.time(&kind, || {
                    let arrival = server.arrive(p.id, &p.update)?;
                    let updates = Updates {
                        files: vec![NewVersion {
                            document: p.document,
                            arrival,
                            name: "strings.po".into(),
                            ..NewVersion::default()
                        }],
                        ..Updates::default()
                    };
                    for looked in server.look_at_updates(p.id, &updates)? {
                        looked?;
                    }
                    server.build(p.id, &Build::Update(updates))
                });
                if let Err(e) = built {
                    common
                        .stats
                        .note(format!("the new version of {} was not taken: {e}", p.size));
                }
            }
            if !*exported && common.part() > 2. / 3. + after {
                *exported = true;
                let kind = format!("export a language [{}]", p.size);
                let to = folder.join(format!("export-{}.po", p.id));
                let language = p.languages.first();
                let _ = common.stats.time(&kind, || {
                    server.export(p.id, p.document, language, false, &to)
                });
            }
        }
    }
    Ok(())
}
