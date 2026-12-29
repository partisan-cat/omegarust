// SPDX-License-Identifier: GPL-3.0-or-later
//! What a manager does to the documents and languages of a project on a server, and pre-translation there.

use std::path::Path;

use omegaq_core::{
    Error, Language, Result,
    project::SegmentId,
    wire::{
        Arrived, Build, Built, Filled, Filling, FillsFound, Inventory, Looked, No, Pictured,
        Settings, ToFill, Updates,
    },
};

use crate::{Of, Server};

/// The largest picture that is fetched.
const LARGEST: u64 = 50 * 1024 * 1024;

impl Server {
    /// Sends a file for a project, where it waits. Gives the name under which it does.
    ///
    /// # Errors
    /// When the file cannot be read, or the server is away or says no.
    pub fn arrive(&self, project: i64, file: &Path) -> Result<String> {
        let path = format!("/projects/{project}/arrivals");
        let arrived: Arrived = self.send_file(&path, file)?;
        Ok(arrived.arrival)
    }

    /// Does something to the documents or languages.
    ///
    /// # Errors
    /// When the server is away or says no; then nothing of it was done, unless only the answer was lost.
    pub fn build(&self, project: i64, build: &Build) -> Result<Built> {
        self.post(&format!("/projects/{project}/build"), build)
    }

    /// What new versions would change: for each of them, or why not.
    ///
    /// # Errors
    /// When the server is away or says no.
    pub fn look_at_updates(&self, project: i64, asked: &Updates) -> Result<Vec<Result<Looked>>> {
        let path = format!("/projects/{project}/look");
        let all: Vec<std::result::Result<Looked, No>> = self.post(&path, asked)?;
        Ok(all.into_iter().map(|l| l.map_err(Into::into)).collect())
    }

    /// The same as a table for Excel.
    ///
    /// # Errors
    /// When the server is away or says no.
    pub fn report_on_updates(&self, project: i64, asked: &Updates) -> Result<String> {
        self.post(&format!("/projects/{project}/report"), asked)
    }

    /// What there is to know about the documents.
    ///
    /// # Errors
    /// When the server is away or says no.
    pub fn inventory(&self, project: i64) -> Result<Inventory> {
        self.get(&format!("/projects/{project}/documents"))
    }

    /// The settings that a copy in this language has.
    ///
    /// # Errors
    /// When the server is away or says no.
    pub fn settings(&self, of: &Of) -> Result<Settings> {
        self.get(&format!("{}/settings", of.path()))
    }

    /// Changes settings. Why it did not take some of them.
    ///
    /// # Errors
    /// When the server is away or says no to all of them.
    pub fn change_settings(&self, project: i64, all: &Settings) -> Result<Vec<Error>> {
        let done: Vec<Option<No>> = self.put(&format!("/projects/{project}/settings"), all)?;
        Ok(done.into_iter().flatten().map(Error::from).collect())
    }

    /// The pictures in the documents that are about the segments of a copy.
    ///
    /// # Errors
    /// When the server is away or says no.
    pub fn pictured(&self, of: &Of) -> Result<Pictured> {
        self.get(&format!("{}/pictures", of.path()))
    }

    /// One of the pictures of a segment, by its place among them.
    ///
    /// # Errors
    /// When the server is away or says no.
    pub fn picture(&self, of: &Of, segment: SegmentId, at: usize) -> Result<Vec<u8>> {
        let path = format!("{}/segments/{segment}/pictures/{at}", of.path());
        self.fetch_bytes(&path, LARGEST)
    }

    /// Fetches the file of an earlier version of a document.
    ///
    /// # Errors
    /// When the server is away or says no, or the file cannot be written.
    pub fn version(&self, project: i64, document: i64, version: i64, to: &Path) -> Result<()> {
        let path = format!("/projects/{project}/documents/{document}/versions/{version}");
        self.fetch_file(&path, to)
    }

    /// Fills in what the matches have for a language, on the server. `goes_on` is asked after each step, with what is done.
    ///
    /// # Errors
    /// When the server is away or says no. What the steps before did stays.
    pub fn pretranslate(
        &self,
        project: i64,
        language: &Language,
        asked: &Filling,
        mut goes_on: impl FnMut(&Filled) -> bool,
    ) -> Result<Filled> {
        let path = format!(
            "/projects/{project}/languages/{}/pretranslate",
            language.code()
        );
        let (mut asked, mut all) = (*asked, Filled::default());
        loop {
            let one: Filled = self.post(&path, &asked)?;
            all.wanted += one.wanted;
            all.filled += one.filled;
            all.sure += one.sure;
            all.unclear += one.unclear;
            all.next = one.next;
            if one.next.is_none() || !goes_on(&all) {
                return Ok(all);
            }
            asked.from = one.next;
        }
    }

    /// What the matches have for some segments of a copy. Not all of them at once: see [`FillsFound::looked`].
    ///
    /// # Errors
    /// When the server is away or says no.
    pub fn fills(&self, of: &Of, asked: &ToFill) -> Result<FillsFound> {
        self.post(&format!("{}/fills", of.path()), asked)
    }
}
