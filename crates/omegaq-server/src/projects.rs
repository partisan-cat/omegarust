// SPDX-License-Identifier: GPL-3.0-or-later
//! The projects of the server: a file for each. An open one has a thread of its own, which does one thing after the
//! other, so that nobody writes over anybody. Only what the gate lets through gets at one ([`InProject`]).

use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex, MutexGuard, PoisonError,
        mpsc::{Receiver, RecvTimeoutError, Sender, channel},
    },
    thread::JoinHandle,
    time::{Duration, Instant},
};

use omegaq_core::{
    Error, Language, Result,
    forget::Forgotten,
    project::{Mark, Project, Segment, SegmentId, Touched, context, entry},
    screenshots::Picture,
    tm::{Context, Wanted},
    wire::{Near, News, Since},
};

use crate::{
    access::Reach,
    gate::{InProject, slices},
    library::Tms,
    log::Log,
    searching::{Books, Reading},
};

/// A project that nobody has asked for in this time is closed.
const IDLE: Duration = Duration::from_mins(10);

type Job = Box<dyn FnOnce(Result<&mut Desk>) + Send>;
type All = HashMap<i64, (Sender<Job>, JoinHandle<()>)>;
type Open = Mutex<All>;

pub struct Projects {
    folder: PathBuf,
    open: Arc<Open>,
    log: Arc<Log>,
}

/// An open project, and what is searched in it.
pub struct Desk {
    pub project: Project,
    log: Arc<Log>,
    searched: Reading,
    /// How many changes the project had, and how it was then.
    structure: (u64, (i64, i64)),
    sights: HashMap<Within, Arc<Sight>>,
    plans: HashMap<(Language, i64), Arc<Plan>>,
    marks: HashMap<Language, Marks>,
    /// The pictures in the documents, by the segments of a language.
    pictured: HashMap<Language, Arc<Shown>>,
    /// Who is in which segment, by sign-in.
    near: HashMap<i64, Here>,
    /// When it was opened; and a number that goes up with the changes since.
    epoch: i64,
    now: i64,
    /// Nobody works in it: it was only opened for a backup, and is closed again at once.
    passing: bool,
}

impl Desk {
    /// The way to what is searched for a language.
    ///
    /// # Errors
    /// When the project cannot be read.
    pub fn books(&mut self, language: &Language) -> Result<Books> {
        let project = &self.project;
        let own = || project.own_work(language);
        (self.searched).of(project.source(), language, &self.log, own)
    }

    /// Takes translations of a document that have changed into what is searched, and what somebody has confirmed (`true`)
    /// into the TMs.
    ///
    /// # Errors
    /// When the project cannot be read.
    pub fn changed(
        &mut self,
        document: i64,
        language: &Language,
        these: &[(SegmentId, bool)],
        tms: &Tms,
    ) -> Result<()> {
        let writes = these.iter().any(|(_, confirmed)| *confirmed)
            && tms.files.iter().any(|(_, writes)| *writes);
        if these.is_empty() || !writes && !self.searched.has(language) {
            return Ok(());
        }
        let documents = self.project.documents()?;
        let name = documents.into_iter().find(|d| d.id == document);
        let name = name.map(|d| d.name).unwrap_or_default();
        let mut confirmed = Vec::new();
        let mut now = Vec::new();
        for (id, by_step) in these {
            let (s, context) = self.around(document, language, *id)?;
            let new = entry(&s, &context, &name);
            confirmed.extend(new.clone().filter(|_| *by_step && writes));
            now.push((s.id, new));
        }
        self.books(language)?.tell(tms, &self.log, now, confirmed);
        Ok(())
    }

    /// Forgets how the documents are cut, if they are cut in another way now.
    fn look_at_structure(&mut self) -> Result<()> {
        let changes = self.project.changes_so_far();
        if self.structure.0 != changes {
            let structure = self.project.structure()?;
            if self.structure.1.1 != structure.1 {
                self.sights.clear();
                self.plans.clear();
                self.pictured.clear();
            }
            self.structure = (changes, structure);
        }
        Ok(())
    }

    /// The segments of a document in a language, and the slices that they are in.
    ///
    /// # Errors
    /// When the project cannot be read.
    pub fn plan(&mut self, document: i64, language: &Language) -> Result<Arc<Plan>> {
        self.look_at_structure()?;
        let key = (language.clone(), document);
        if let Some(plan) = self.plans.get(&key) {
            return Ok(Arc::clone(plan));
        }
        if self.plans.len() >= SIGHTS {
            self.plans.clear();
        }
        let all = slices(&self.project, document, language)?;
        let plan = Arc::new(Plan {
            places: (all.iter().enumerate())
                .map(|(i, (id, _))| (*id, i))
                .collect(),
            all,
        });
        self.plans.insert(key, Arc::clone(&plan));
        Ok(plan)
    }

    /// A segment with what is around it, without reading the whole document.
    ///
    /// # Errors
    /// When there is no such segment, or the project cannot be read.
    pub fn around(
        &mut self,
        document: i64,
        language: &Language,
        id: SegmentId,
    ) -> Result<(Segment, Context)> {
        let plan = self.plan(document, language)?;
        let none = || Error::new("server.no_segment", &[]);
        let at = *plan.places.get(&id).ok_or_else(none)?;
        let from = at.saturating_sub(1);
        let mut near = Vec::with_capacity(3);
        for (id, _) in plan.all.iter().skip(from).take(at + 2 - from) {
            near.push(self.project.segment(*id, language)?);
        }
        let context = context(&near, at - from);
        Ok((near.swap_remove(at - from), context))
    }

    /// A segment as something to find matches for.
    ///
    /// # Errors
    /// As [`Self::around`].
    pub fn wanted(&mut self, document: i64, language: &Language, id: SegmentId) -> Result<Wanted> {
        let (segment, context) = self.around(document, language, id)?;
        Ok(Wanted {
            segment: id,
            source: segment.source,
            context,
        })
    }

    /// The segments that somebody may read in a language, in the order of the project, and what a copy of them looks
    /// like. `of` says how much of each document.
    ///
    /// # Errors
    /// When the project cannot be read.
    pub fn sight(&mut self, language: &Language, of: Vec<(i64, Reach)>) -> Result<Arc<Sight>> {
        self.look_at_structure()?;
        if self.sights.len() >= SIGHTS {
            self.sights.clear();
        }
        let key = (language.clone(), of);
        if let Some(sight) = self.sights.get(&key) {
            return Ok(Arc::clone(sight));
        }
        let mut segments = Vec::new();
        for (document, reach) in &key.1 {
            let plan = self.plan(*document, language)?;
            let own = plan.all.iter();
            let own = own.filter(|(_, slice)| reach.has(slice.as_deref()));
            segments.extend(own.map(|(id, _)| *id));
        }
        let sight = Arc::new(Sight {
            shape: Project::shape_of(self.structure.1.0, &segments),
            among: segments.iter().copied().collect(),
            segments,
        });
        self.sights.insert(key, Arc::clone(&sight));
        Ok(sight)
    }

    /// The pictures in the Excel documents, by the segments that they are about.
    ///
    /// # Errors
    /// When the project cannot be read.
    pub fn pictured(&mut self, language: &Language) -> Result<Arc<Shown>> {
        self.look_at_structure()?;
        if let Some(all) = self.pictured.get(language) {
            return Ok(Arc::clone(all));
        }
        let all = Arc::new(self.project.pictured(language)?);
        self.pictured.insert(language.clone(), Arc::clone(&all));
        Ok(all)
    }

    /// The marks that are other ones than when somebody asked the last time; all of them if that is too long ago.
    ///
    /// # Errors
    /// When the project cannot be read.
    pub fn news(&mut self, language: &Language, since: Since) -> Result<News> {
        let known = self.marks.entry(language.clone()).or_default();
        let (at, touched) = self.project.touched(language, known.at)?;
        let read = match &touched {
            Touched::These(ids) if ids.is_empty() => HashMap::new(),
            Touched::These(ids) => {
                let mut read = self.project.marks_among(language, ids)?;
                // the last thing beside a segment that nobody had touched can go
                for id in ids.iter().filter(|id| known.marks.contains_key(id)) {
                    read.entry(*id).or_default();
                }
                read
            }
            Touched::All => {
                let mut read = self.project.marks_of(language)?;
                for id in known.marks.keys() {
                    read.entry(*id).or_default();
                }
                read
            }
        };
        let next = self.now + 1;
        let mut news = false;
        for (id, mark) in read {
            let kept = known.marks.entry(id).or_insert((Mark(-1, -1), 0));
            if kept.0 != mark {
                *kept = (mark, next);
                news = true;
            }
        }
        if news {
            self.now = next;
        }
        known.at = Some(at);
        #[cfg(debug_assertions)]
        for (id, mark) in self.project.marks_of(language)? {
            debug_assert_eq!(known.marks.get(&id).map(|k| k.0), Some(mark));
        }
        let since = if since.epoch == self.epoch {
            since.now
        } else {
            0
        };
        let marks = known.marks.iter();
        let marks = marks.filter(|(_, (_, at))| *at > since);
        let marks = marks.map(|(id, (mark, _))| (*id, *mark)).collect();
        self.look_at_structure()?;
        Ok(News {
            epoch: self.epoch,
            now: self.now,
            ground: self.structure.1.0,
            marks,
            ..News::default()
        })
    }

    /// The project has other documents or languages now, or somebody has tried it.
    pub fn rebuilt(&mut self) {
        self.searched.clear();
        self.sights.clear();
        self.plans.clear();
        self.pictured.clear();
        self.structure.0 = u64::MAX;
    }

    /// See [`Project::structure`].
    #[must_use]
    pub fn ground(&self) -> i64 {
        self.structure.1.0
    }

    /// Remembers where somebody is, and gives the others who are in segments that they may read.
    pub fn is_here(
        &mut self,
        session: i64,
        language: &Language,
        since: Since,
        sight: &Sight,
    ) -> Vec<Near> {
        let now = Instant::now();
        self.near.retain(|_, h| now.duration_since(h.when) < AWAY);
        let name = self.project.person().to_owned();
        let others = self.near.iter().filter(|(other, h)| {
            **other != session && h.language == *language && h.near.name != name
        });
        let others = others.map(|(_, h)| h.near.clone());
        let mut out: Vec<Near> = others
            .filter(|n| sight.among.contains(&n.segment))
            .collect();
        out.sort_by(|a, b| (&a.name, a.segment).cmp(&(&b.name, b.segment)));
        match since.at.filter(|id| sight.among.contains(id)) {
            Some(segment) => {
                let here = Here {
                    near: Near {
                        name,
                        segment,
                        typing: since.typing,
                    },
                    language: language.clone(),
                    when: now,
                };
                self.near.insert(session, here);
            }
            None => {
                self.near.remove(&session);
            }
        }
        out
    }

    /// Segments of a document were joined or split: these are gone, and these are new.
    ///
    /// # Errors
    /// When the project cannot be read.
    pub fn recut(
        &mut self,
        document: i64,
        language: &Language,
        gone: &[SegmentId],
        new: &[SegmentId],
        tms: &Tms,
    ) -> Result<()> {
        if !self.searched.has(language) {
            return Ok(());
        }
        let gone = gone.iter().map(|id| (*id, None)).collect();
        self.books(language)?.tell(tms, &self.log, gone, Vec::new());
        let new: Vec<_> = new.iter().map(|id| (*id, false)).collect();
        self.changed(document, language, &new, tms)
    }
}

/// The pictures of segments.
type Shown = HashMap<SegmentId, Vec<Picture>>;

/// A language, and how much of each document.
type Within = (Language, Vec<(i64, Reach)>);

/// Who has not asked for so long is not there any more. An open editor asks every three seconds.
const AWAY: Duration = Duration::from_secs(12);

/// Where somebody is.
struct Here {
    near: Near,
    language: Language,
    when: Instant,
}

/// So many of them are kept.
const SIGHTS: usize = 64;

/// How a document is cut in a language.
pub struct Plan {
    /// Its segments, and the name of the slice of each, if it has some.
    pub all: Vec<(SegmentId, Option<String>)>,
    /// Where each segment is among them.
    pub places: HashMap<SegmentId, usize>,
}

impl Plan {
    /// The slice of a segment that is in the document.
    pub fn slice(&self, id: SegmentId) -> Option<&str> {
        self.all.get(*self.places.get(&id)?)?.1.as_deref()
    }
}

/// What somebody may read of a project in a language.
pub struct Sight {
    pub segments: Vec<SegmentId>,
    pub among: HashSet<SegmentId>,
    pub shape: i64,
}

/// The marks of a language, and since when each is as it is.
#[derive(Default)]
struct Marks {
    /// See [`Project::touched`].
    at: Option<i64>,
    marks: HashMap<SegmentId, (Mark, i64)>,
}

/// Deletes a database with what is beside it. One that is not there is gone, too.
///
/// # Errors
/// When it is there and cannot be deleted.
pub fn delete(file: &Path) -> Result<()> {
    for beside in ["-wal", "-shm", ""] {
        let mut name = file.as_os_str().to_owned();
        name.push(beside);
        match std::fs::remove_file(name) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
                return Err(Error::new("server.trouble", &[&e]));
            }
            _ => {}
        }
    }
    Ok(())
}

fn lock(open: &Open) -> MutexGuard<'_, All> {
    open.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The life of an open project.
fn life(file: &Path, id: i64, jobs: &Receiver<Job>, open: &Open, log: Arc<Log>) {
    let opened = Project::open(file, "").and_then(|p| p.watch().map(|()| p));
    let mut desk = match opened {
        Ok(project) => Desk {
            project,
            log,
            searched: Reading::default(),
            structure: (u64::MAX, (0, 0)),
            near: HashMap::new(),
            sights: HashMap::new(),
            plans: HashMap::new(),
            marks: HashMap::new(),
            pictured: HashMap::new(),
            epoch: crate::store::now(),
            now: 0,
            passing: true,
        },
        Err(e) => {
            // whoever waits is told, and the next one tries again
            let mut all = lock(open);
            all.remove(&id);
            for job in jobs.try_iter() {
                job(Err(e.clone()));
            }
            return;
        }
    };
    loop {
        let wait = if desk.passing { Duration::ZERO } else { IDLE };
        match jobs.recv_timeout(wait) {
            Ok(job) => job(Ok(&mut desk)),
            Err(RecvTimeoutError::Disconnected) => break,
            Err(RecvTimeoutError::Timeout) => {
                let mut all = lock(open);
                if let Ok(job) = jobs.try_recv() {
                    drop(all);
                    job(Ok(&mut desk));
                } else {
                    // closed before anybody can open it again
                    let _ = desk.project.settle();
                    drop(desk);
                    all.remove(&id);
                    return;
                }
            }
        }
    }
    let _ = desk.project.settle();
}

impl Projects {
    #[must_use]
    pub fn new(folder: PathBuf, log: Arc<Log>) -> Self {
        Self {
            folder,
            open: Arc::default(),
            log,
        }
    }

    /// Where a project is. Only its own thread opens it.
    #[must_use]
    pub fn file(&self, id: i64) -> PathBuf {
        self.folder.join(format!("{id}.omegaq"))
    }

    /// Does something in a project, for somebody whom the gate has let in.
    ///
    /// # Errors
    /// When it cannot be opened, or as `work` says.
    pub fn with<T: Send + 'static>(
        &self,
        pass: &impl InProject,
        work: impl FnOnce(&mut Project) -> Result<T> + Send + 'static,
    ) -> Result<T> {
        self.with_desk(pass, move |desk| work(&mut desk.project))
    }

    /// The same with what is searched in it.
    ///
    /// # Errors
    /// As [`Self::with`].
    pub fn with_desk<T: Send + 'static>(
        &self,
        pass: &impl InProject,
        work: impl FnOnce(&mut Desk) -> Result<T> + Send + 'static,
    ) -> Result<T> {
        let person = pass.person().name.clone();
        self.run(pass.project(), move |desk| {
            desk.passing = false;
            desk.project.work_as(&person);
            work(desk)
        })
    }

    /// Writes a copy of a project as it is now, for a backup.
    ///
    /// # Errors
    /// When it cannot be opened, or the copy cannot be written.
    pub fn copy(&self, id: i64, to: &Path) -> Result<()> {
        let file = self.file(id);
        if !file.is_file() {
            return Err(Error::new("server.no_project", &[]));
        }
        let to = to.to_owned();
        self.run(id, move |desk| desk.project.copy_to(&to))
    }

    /// Puts another name in the place of a person's in a project.
    ///
    /// # Errors
    /// When it cannot be opened or written. One whose file is not there any more has no name in it.
    pub fn forget(&self, id: i64, of: &Forgotten) -> Result<()> {
        if !self.file(id).is_file() {
            return Ok(());
        }
        let of = of.clone();
        self.run(id, move |desk| {
            desk.project.forget(&of)?;
            // the texts that are kept ready name who wrote them
            desk.rebuilt();
            Ok(())
        })
    }

    /// How many are open.
    #[must_use]
    pub fn count(&self) -> usize {
        lock(&self.open).len()
    }

    fn run<T: Send + 'static>(
        &self,
        id: i64,
        work: impl FnOnce(&mut Desk) -> Result<T> + Send + 'static,
    ) -> Result<T> {
        let (answer, answered) = channel();
        let mut job: Job = Box::new(move |desk| {
            let _ = answer.send(desk.and_then(work));
        });
        let trouble = || Error::new("server.trouble", &[&"project"]);
        {
            let mut all = lock(&self.open);
            if let Some((jobs, _)) = all.get(&id) {
                match jobs.send(job) {
                    Ok(()) => {
                        drop(all);
                        return answered.recv().map_err(|_| trouble())?;
                    }
                    // its thread has ended by a fault: a new one begins
                    Err(back) => job = back.0,
                }
            }
            let (jobs, to_do) = channel();
            jobs.send(job).map_err(|_| trouble())?;
            let (file, open) = (self.file(id), Arc::clone(&self.open));
            let thread = std::thread::Builder::new()
                .name(format!("project {id}"))
                .spawn({
                    let log = Arc::clone(&self.log);
                    move || life(&file, id, &to_do, &open, log)
                })
                .map_err(|_| trouble())?;
            all.insert(id, (jobs, thread));
        }
        answered.recv().map_err(|_| trouble())?
    }

    /// Takes in a file that has been looked at.
    ///
    /// # Errors
    /// When it cannot be put there.
    pub fn take(&self, id: i64, from: &Path) -> Result<()> {
        std::fs::rename(from, self.file(id)).map_err(|_| Error::new("server.trouble", &[&"move"]))
    }

    /// Closes the TMs that open projects have, so that a file can be moved. They open them again when they need them.
    pub fn let_go(&self) {
        let mut waits = Vec::new();
        for (jobs, _) in lock(&self.open).values() {
            let (done, waited) = channel();
            let job: Job = Box::new(move |desk| {
                if let Ok(desk) = desk {
                    desk.searched.let_go();
                }
                let _ = done.send(());
            });
            if jobs.send(job).is_ok() {
                waits.push(waited);
            }
        }
        for waited in waits {
            let _ = waited.recv();
        }
    }

    /// Deletes the file of a project that was taken away.
    ///
    /// # Errors
    /// When it cannot be deleted.
    pub fn delete(&self, id: i64) -> Result<()> {
        self.close(id);
        delete(&self.file(id))
    }

    /// Closes a project.
    pub fn close(&self, id: i64) {
        let one = lock(&self.open).remove(&id);
        if let Some((jobs, thread)) = one {
            drop(jobs);
            let _ = thread.join();
        }
    }

    /// Closes all of them, with everything in their files.
    pub fn close_all(&self) {
        let all: Vec<_> = lock(&self.open).drain().collect();
        for (_, (jobs, thread)) in all {
            drop(jobs);
            let _ = thread.join();
        }
    }
}
