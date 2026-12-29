// SPDX-License-Identifier: GPL-3.0-or-later
//! The copies in which people work on what they have to do on a server: how they come here, and how they keep in step.

use std::path::{Path, PathBuf};

use omegaq_core::{
    Error, Language, Result,
    project::{Away, Cut, Project, SegmentId, Sent, State},
    wire::{Doings, News, Outcome, Part, Person, SEGMENTS, Sending, Settings, Since, Took},
};

use super::Server;

/// The most bytes of texts in one request; the server takes a megabyte.
const BYTES: usize = 400_000;

/// A project of a server, in a language.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Of {
    pub project: i64,
    pub language: Language,
}

impl Of {
    pub(crate) fn path(&self) -> String {
        format!(
            "/projects/{}/languages/{}",
            self.project,
            self.language.code()
        )
    }
}

/// What keeping a copy in step has done.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Kept {
    /// Texts that wait beside their segments now, because somebody else was first or the person may not change them any
    /// more. Why the last one.
    pub beside: usize,
    pub why: Option<Error>,
    /// The project has other segments for the person than the copy: it has to be fetched again.
    pub other: bool,
}

fn with(file: &Path, end: &str) -> PathBuf {
    let mut name = file.as_os_str().to_owned();
    name.push(end);
    PathBuf::from(name)
}

/// Takes away a project file that nobody has open.
fn remove(file: &Path) {
    for end in ["", "-wal", "-shm"] {
        let _ = std::fs::remove_file(with(file, end));
    }
}

impl Server {
    /// Fetches the person's copy to `file`. If there is an older one, what it has and the server does not goes into the
    /// new one. How many segments the person has worked on there that they do not have any more: then the older copy stays
    /// beside the new one, and this says where.
    ///
    /// # Errors
    /// When the server is away or says no, or a file cannot be written. The older copy is as it was then.
    pub fn fetch_copy(
        &self,
        of: &Of,
        person: &Person,
        file: &Path,
    ) -> Result<Option<(usize, PathBuf)>> {
        let new = with(file, ".new");
        remove(&new);
        self.fetch_file(&format!("{}/copy", of.path()), &new)?;
        let made = self.make_copy(of, person, file, &new);
        if made.is_err() {
            remove(&new);
        }
        let left = made?;
        let odd = |e: std::io::Error| Error::new("file.not_written", &[&file.display(), &e]);
        let mut kept = None;
        if left > 0 {
            let mut n = 1;
            let place = loop {
                let end = format!(" ({n}).omegaq");
                let place = file.with_extension("");
                let place = with(&place, &end);
                if !place.exists() {
                    break place;
                }
                n += 1;
            };
            std::fs::rename(file, &place).map_err(odd)?;
            kept = Some((left, place));
        }
        for end in ["-wal", "-shm"] {
            let _ = std::fs::remove_file(with(file, end));
        }
        std::fs::rename(&new, file).map_err(odd)?;
        Ok(kept)
    }

    fn make_copy(&self, of: &Of, person: &Person, file: &Path, new: &Path) -> Result<usize> {
        // the server is one that the person has accepted; still, a file is looked at before it is opened
        Project::vouch(new)?;
        let mut copy = Project::open(new, &person.name)?;
        copy.belongs_to(Away {
            server: self.place().address.clone(),
            project: of.project,
            user: person.user.clone(),
            name: person.name.clone(),
        })?;
        let mut left = 0;
        if file.exists() {
            let old = Project::open(file, &person.name)?;
            left = copy.carry_over(&old)?;
            old.settle()?;
        }
        copy.settle()?;
        Ok(left)
    }

    /// Sends what somebody has done, and asks for what is new.
    ///
    /// # Errors
    /// When the server is away or says no. What it has got before that comes the next time as if it was new, and does no
    /// harm.
    pub fn exchange(
        &self,
        of: &Of,
        part: Option<Part>,
        sent: &[Sent],
        since: Since,
    ) -> Result<(Vec<Took>, News)> {
        let mut took = Vec::with_capacity(sent.len());
        let mut rest = sent;
        while !rest.is_empty() {
            let mut bytes = 0;
            let fits = rest.iter().take(SEGMENTS).take_while(|s| {
                bytes += serde_json::to_string(s).map_or(0, |s| s.len());
                bytes < BYTES
            });
            let n = fits.count().max(1);
            let sending = Sending {
                part,
                all: rest[..n].to_vec(),
            };
            let these: Vec<Took> = self.post(&format!("{}/work", of.path()), &sending)?;
            took.extend(these);
            rest = &rest[n..];
        }
        let news = self.post(&format!("{}/news", of.path()), &since)?;
        Ok((took, news))
    }

    /// Some segments as they are on the server.
    ///
    /// # Errors
    /// When the server is away or says no.
    pub fn states(&self, of: &Of, ids: &[SegmentId]) -> Result<Vec<State>> {
        let mut out = Vec::with_capacity(ids.len());
        for some in ids.chunks(SEGMENTS) {
            let these: Vec<State> = self.post(&format!("{}/segments", of.path()), &some)?;
            out.extend(these);
        }
        Ok(out)
    }

    /// The paragraphs that somebody has ever cut another way, as they are now.
    ///
    /// # Errors
    /// When the server is away or says no.
    pub fn cuts(&self, of: &Of) -> Result<Vec<Cut>> {
        self.get(&format!("{}/cuts", of.path()))
    }

    /// Joins, splits, locks or records something on the server.
    ///
    /// # Errors
    /// When the server is away or says no; then nothing of it was done, unless only the answer was lost.
    pub fn deeds(&self, of: &Of, doings: &Doings) -> Result<Outcome> {
        self.post(&format!("{}/deeds", of.path()), doings)
    }

    /// Fetches the translated document; `language` `None`: with all the languages of the project in it.
    ///
    /// # Errors
    /// When the server is away or says no, or the file cannot be written.
    pub fn export(
        &self,
        project: i64,
        document: i64,
        language: Option<&Language>,
        only_confirmed: bool,
        to: &Path,
    ) -> Result<()> {
        let language = language
            .map(|l| format!("/{}", l.code()))
            .unwrap_or_default();
        let how = if only_confirmed { "confirmed" } else { "all" };
        let path = format!("/projects/{project}/documents/{document}{language}/export/{how}");
        self.fetch_file(&path, to)
    }

    /// Sends the settings that a manager has changed in a copy. Why some of them were not taken: those are given up.
    fn send_settings(&self, of: &Of, copy: &mut Project) -> Result<Option<Error>> {
        let changed = copy.unsent_settings()?;
        if changed.is_empty() {
            return Ok(None);
        }
        let mut refused = self.give_settings(of.project, &changed)?;
        copy.settings_sent(&changed)?;
        Ok(refused.pop())
    }

    /// Sends settings. Why some of them were not taken: the person can have stopped managing the project, too.
    ///
    /// # Errors
    /// When the server is away. Then they are sent again.
    pub fn give_settings(&self, project: i64, changed: &Settings) -> Result<Vec<Error>> {
        match self.change_settings(project, changed) {
            Err(e) if ["server.away", "server.sign_in"].contains(&e.key) => Err(e),
            Err(e) => Ok(vec![e]),
            done => done,
        }
    }

    /// Brings a copy that nobody works in at the moment in step with the server, both ways.
    ///
    /// # Errors
    /// When the server is away or says no, or the file cannot be written.
    pub fn keep_in_step(&self, of: &Of, part: Option<Part>, copy: &mut Project) -> Result<Kept> {
        let why = self.send_settings(of, copy)?;
        let sent = copy.unsent(None, usize::MAX)?;
        let all: Vec<Sent> = sent.iter().map(|(sent, _)| sent.clone()).collect();
        let (took, news) = self.exchange(of, part, &all, Since::default())?;
        let mut out = take_answers(copy, &sent, took)?.0;
        out.why = out.why.or(why);
        if copy.has_other_settings(news.settings)? {
            copy.take_settings(&self.settings(of)?)?;
        }
        out.other = !copy.has_shape(news.ground, news.shape)?;
        if out.other && copy.has_ground(news.ground)? {
            // somebody has joined or split something, and that is all
            copy.take_cuts(&self.cuts(of)?)?;
            out.other = !copy.has_shape(news.ground, news.shape)?;
            let left: Vec<(Sent, i64)> = copy.unsent(None, usize::MAX)?;
            if !out.other && !left.is_empty() {
                let all: Vec<Sent> = left.iter().map(|(sent, _)| sent.clone()).collect();
                let (took, _) = self.exchange(of, part, &all, Since::default())?;
                out.beside += take_answers(copy, &left, took)?.0.beside;
            }
        }
        match copy.stale(&news.marks, true)? {
            Some(ids) if !out.other => {
                for state in self.states(of, &ids)? {
                    copy.take_state(&state)?;
                }
            }
            _ => out.other = true,
        }
        Ok(out)
    }
}

/// Takes the answers to what was sent into the copy. Gives also the segments that look different here now.
///
/// # Errors
/// When the file cannot be written.
pub fn take_answers(
    copy: &mut Project,
    sent: &[(Sent, i64)],
    took: Vec<Took>,
) -> Result<(Kept, Vec<SegmentId>)> {
    let mut out = Kept::default();
    let mut changed = Vec::new();
    for (took, (sent, here)) in took.into_iter().zip(sent) {
        if let Some(no) = took.no {
            out.why = Some(no.into());
            if !took.kept {
                // it stays here as it is
                continue;
            }
            out.beside += 1;
        }
        if let Some(state) = took.state.filter(|s| s.segment == sent.segment)
            && copy.was_sent(sent, *here, &state)?
        {
            changed.push(sent.segment);
        }
    }
    Ok((out, changed))
}

/// Takes what came of something that was done on the server into the copy. Whether the copy has the segments that it
/// should have.
///
/// # Errors
/// When the file cannot be written.
pub fn take_outcome(copy: &mut Project, outcome: &Outcome) -> Result<bool> {
    copy.take_cuts(&outcome.cuts)?;
    for state in &outcome.states {
        copy.take_state(state)?;
    }
    copy.has_shape(outcome.ground, outcome.shape)
}
