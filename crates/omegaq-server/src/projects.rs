// SPDX-License-Identifier: GPL-3.0-or-later
//! The projects of the server: a file for each. An open one has a thread of its own, which does one thing after the
//! other, so that nobody writes over anybody. Only what the gate lets through gets at one ([`InProject`]).

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex, MutexGuard, PoisonError,
        mpsc::{Receiver, RecvTimeoutError, Sender, channel},
    },
    thread::JoinHandle,
    time::Duration,
};

use omegaq_core::{Error, Result, project::Project};

use crate::gate::InProject;

/// A project that nobody has asked for in this time is closed.
const IDLE: Duration = Duration::from_mins(10);

type Job = Box<dyn FnOnce(Result<&mut Project>) + Send>;
type All = HashMap<i64, (Sender<Job>, JoinHandle<()>)>;
type Open = Mutex<All>;

pub struct Projects {
    folder: PathBuf,
    open: Arc<Open>,
}

fn lock(open: &Open) -> MutexGuard<'_, All> {
    open.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The life of an open project.
fn life(file: &Path, id: i64, jobs: &Receiver<Job>, open: &Open) {
    let mut project = match Project::open(file, "") {
        Ok(p) => p,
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
        match jobs.recv_timeout(IDLE) {
            Ok(job) => job(Ok(&mut project)),
            Err(RecvTimeoutError::Disconnected) => break,
            Err(RecvTimeoutError::Timeout) => {
                let mut all = lock(open);
                if let Ok(job) = jobs.try_recv() {
                    drop(all);
                    job(Ok(&mut project));
                } else {
                    // closed before anybody can open it again
                    let _ = project.settle();
                    drop(project);
                    all.remove(&id);
                    return;
                }
            }
        }
    }
    let _ = project.settle();
}

impl Projects {
    #[must_use]
    pub fn new(folder: PathBuf) -> Self {
        Self {
            folder,
            open: Arc::default(),
        }
    }

    fn file(&self, id: i64) -> PathBuf {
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
        let (id, person) = (pass.project(), pass.person().name.clone());
        let (answer, answered) = channel();
        let mut job: Job = Box::new(move |project| {
            let done = project.and_then(|p| {
                p.work_as(&person);
                work(p)
            });
            let _ = answer.send(done);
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
                .spawn(move || life(&file, id, &to_do, &open))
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
