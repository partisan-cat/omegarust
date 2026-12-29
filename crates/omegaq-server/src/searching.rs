// SPDX-License-Identifier: GPL-3.0-or-later
//! What is searched for a language of a project: its TMs and its own translations. It has a thread of its own, so that
//! nobody who saves or opens something waits for somebody else's search. It does one thing after the other, and so it
//! finds what was handed to it before.

use std::{
    collections::HashMap,
    sync::{
        Arc,
        mpsc::{Receiver, Sender, channel},
    },
    thread::JoinHandle,
};

use omegaq_core::{
    Error, Language, Result,
    project::{Own, SegmentId},
    tm::{Entry, Shelf},
};

use crate::{library::Tms, log::Log};

enum Job {
    Do(Tms, Box<dyn FnOnce(&mut Shelf) + Send>),
    /// The TMs are closed, so that a file can be moved. Who comes next opens them again.
    LetGo(Sender<()>),
    End,
}

/// The way to it. One that was kept while the project was built anew leads nowhere: see [`Books::ask`].
#[derive(Clone)]
pub struct Books(Sender<Job>);

impl Books {
    /// Searches, and waits for what it finds. `None`: it was closed meanwhile, and the project has another one now.
    ///
    /// # Errors
    /// As `work` says.
    pub fn ask<T: Send + 'static>(
        &self,
        tms: &Tms,
        work: impl FnOnce(&mut Shelf) -> Result<T> + Send + 'static,
    ) -> Result<Option<T>> {
        let (answer, answered) = channel();
        self.0
            .send(Job::Do(
                tms.clone(),
                Box::new(move |shelf| {
                    let _ = answer.send(work(shelf));
                }),
            ))
            .ok()
            .and_then(|()| answered.recv().ok())
            .transpose()
    }

    /// Hands it translations that have changed; those in `confirmed` go into the TMs that are written.
    pub fn tell(
        &self,
        tms: &Tms,
        log: &Arc<Log>,
        now: Vec<(SegmentId, Option<Entry>)>,
        confirmed: Vec<Entry>,
    ) {
        let log = Arc::clone(log);
        let work = move |shelf: &mut Shelf| {
            // the project has it in any case
            let done = shelf.changed(&[], now).and_then(|()| {
                if confirmed.is_empty() {
                    return Ok(());
                }
                shelf.confirmed(&confirmed)
            });
            if let Err(e) = done {
                log.wrong(&e.to_string());
            }
        };
        let _ = self.0.send(Job::Do(tms.clone(), Box::new(work)));
    }
}

/// The thread, and the way to it. It ends with this, when it has done what was handed to it.
struct Seat {
    books: Books,
    thread: Option<JoinHandle<()>>,
}

impl Drop for Seat {
    fn drop(&mut self) {
        let _ = self.books.0.send(Job::End);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

fn life(source: &Language, language: &Language, own: Vec<Own>, jobs: &Receiver<Job>, log: &Log) {
    let mut shelf = match Shelf::open(source, language, &[], own) {
        Ok((shelf, _)) => shelf,
        Err(e) => return log.wrong(&e.to_string()),
    };
    // how the library was when the TMs were opened
    let mut opened = None;
    for job in jobs {
        match job {
            Job::Do(tms, work) => {
                // somebody who has asked earlier can come later
                if opened.is_none_or(|at| at < tms.changed) {
                    for e in shelf.set_memories(&tms.files) {
                        log.wrong(&e.to_string());
                    }
                    opened = Some(tms.changed);
                }
                work(&mut shelf);
            }
            Job::LetGo(done) => {
                shelf.set_memories(&[]);
                opened = None;
                let _ = done.send(());
            }
            Job::End => return,
        }
    }
}

/// So many languages of a project are ready to be searched.
const SEATS: usize = 8;

/// Those of a project.
#[derive(Default)]
pub struct Reading(HashMap<Language, Seat>);

impl Reading {
    /// Whether there is one for the language.
    #[must_use]
    pub fn has(&self, language: &Language) -> bool {
        let one = self.0.get(language);
        one.is_some_and(|s| s.thread.as_ref().is_some_and(|t| !t.is_finished()))
    }

    /// The one for a language. `own` gives the project's translations, if they are needed.
    ///
    /// # Errors
    /// As `own` says, or when there can be no thread.
    pub fn of(
        &mut self,
        source: &Language,
        language: &Language,
        log: &Arc<Log>,
        own: impl FnOnce() -> Result<Vec<Own>>,
    ) -> Result<Books> {
        if !self.has(language) {
            if self.0.len() >= SEATS {
                self.0.clear();
            }
            let own = own()?;
            let (jobs, to_do) = channel();
            let (source, target, log) = (source.clone(), language.clone(), Arc::clone(log));
            let thread = std::thread::Builder::new()
                .name(format!("search {}", language.code()))
                .spawn(move || life(&source, &target, own, &to_do, &log))
                .map_err(|_| Error::new("server.trouble", &[&"search"]))?;
            let seat = Seat {
                books: Books(jobs),
                thread: Some(thread),
            };
            self.0.insert(language.clone(), seat);
        }
        let one = self.0.get(language).map(|s| s.books.clone());
        one.ok_or_else(|| Error::new("server.trouble", &[&"search"]))
    }

    /// They are opened again when somebody needs them.
    pub fn clear(&mut self) {
        self.0.clear();
    }

    /// Closes the TMs, when what was handed to them is in them.
    pub fn let_go(&self) {
        let waits: Vec<_> = (self.0.values())
            .filter_map(|seat| {
                let (done, waited) = channel();
                seat.books.0.send(Job::LetGo(done)).ok().map(|()| waited)
            })
            .collect();
        for waited in waits {
            let _ = waited.recv();
        }
    }
}
