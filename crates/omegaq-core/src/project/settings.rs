// SPDX-License-Identifier: GPL-3.0-or-later
//! The settings of a project that is on a server. Its managers change them in their copies, like those of any other
//! project; they go to the server, and from there into the copies of everybody else, which need not be made again.

use std::collections::BTreeSet;

use super::{Details, Project, away::Sum};
use crate::{
    Error, Language, Result, actions::Action, limits::Limits, queries::QuerySheet,
    screenshots::Screenshots, terms::Platform, workflow::Step,
};

/// The names of those that somebody has changed here, and the server does not have yet.
pub(super) const CHANGED: &str = "away_changed";

/// What goes along with every copy: what the work in the grid needs.
const FOR_ALL: [&str; 12] = [
    "created",
    "subject",
    "domain",
    "platforms",
    "qa",
    "limits",
    "lqa",
    "track",
    "open_to_earlier",
    "deadline",
    "queries",
    "screenshots",
];

/// What only managers know.
const FOR_MANAGERS: [&str; 3] = ["client", "description", "actions"];

/// The longest text of a setting.
const LONGEST: usize = 500_000;
/// The same of what somebody types into a field.
const LINE: usize = 10_000;

/// What is ignored by QA in a language.
fn kinds_of(language: &Language) -> String {
    format!("qa.kinds.{language}")
}

/// A setting by its name in the project file, and what it says there.
pub type Setting = (String, String);

/// A number that stands for all of these settings.
fn number(all: &[Setting]) -> i64 {
    let mut sum = Sum::new();
    for (key, value) in all {
        sum.text(Some(key));
        sum.text(Some(value));
    }
    // 0 is what a server says that knows nothing of this
    sum.done().max(1)
}

fn odd(key: &str) -> Error {
    Error::new("server.odd_setting", &[&key])
}

/// `None`: nothing was said about it.
fn json<T: serde::de::DeserializeOwned>(key: &str, value: &str) -> Result<Option<T>> {
    if value.is_empty() {
        return Ok(None);
    }
    serde_json::from_str(value).map(Some).map_err(|_| odd(key))
}

impl Project {
    /// The settings that a copy in a language has, with those for managers or without.
    ///
    /// # Errors
    /// When the file cannot be read.
    pub fn settings(&self, language: &Language, manager: bool) -> Result<Vec<Setting>> {
        let mut keys: Vec<String> = FOR_ALL.map(str::to_owned).to_vec();
        if manager {
            keys.extend(FOR_MANAGERS.map(str::to_owned));
        }
        keys.push(kinds_of(language));
        let mut out = Vec::with_capacity(keys.len());
        for key in keys {
            if let Some(value) = self.value(&key)? {
                out.push((key, value));
            }
        }
        Ok(out)
    }

    /// Another one if any of them is.
    ///
    /// # Errors
    /// When the file cannot be read.
    pub fn settings_number(&self, language: &Language, manager: bool) -> Result<i64> {
        Ok(number(&self.settings(language, manager)?))
    }

    /// Takes a setting that a manager has changed in a copy.
    ///
    /// # Errors
    /// When there is no such setting, it is not understood, or the file cannot be written.
    pub fn change_setting(&mut self, key: &str, value: &str) -> Result<()> {
        if value.len() > LONGEST {
            return Err(odd(key));
        }
        let line = |value: &str| value.trim().chars().take(LINE).collect::<String>();
        match key {
            "client" | "subject" | "domain" | "description" => {
                let mut details = self.details()?;
                let Details {
                    client,
                    subject,
                    domain,
                    description,
                } = &mut details;
                let place = match key {
                    "client" => client,
                    "subject" => subject,
                    "domain" => domain,
                    _ => description,
                };
                *place = line(value);
                self.set_details(&details)
            }
            "deadline" => {
                let at = (!value.is_empty()).then(|| value.parse().map_err(|_| odd(key)));
                self.set_deadline(at.transpose()?)
            }
            "platforms" => {
                let all: Option<Vec<Platform>> = json(key, value)?;
                self.set_platforms(&all.unwrap_or_default())
            }
            "qa" => {
                let all: crate::qa::Profiles = json(key, value)?.unwrap_or_default();
                all.languages
                    .values()
                    .chain([&all.all])
                    .try_for_each(|p| p.check())?;
                self.set_profiles(&all)
            }
            "limits" => {
                let all: Limits = json(key, value)?.unwrap_or_default();
                all.check()?;
                self.set_limits(&all)
            }
            "lqa" => {
                let lqa = json(key, value)?.unwrap_or_default();
                self.set_lqa(&lqa)
            }
            "track" => {
                let names: Vec<&str> = value.split(',').collect();
                Step::ALL.into_iter().try_for_each(|step| {
                    let on = names.contains(&super::track::name(step));
                    self.set_tracks(step, on)
                })
            }
            "open_to_earlier" => self.set_open_to_earlier(value == "1"),
            "queries" => {
                let sheet: Option<QuerySheet> = json(key, value)?;
                self.set_query_sheet(sheet.as_ref())
            }
            "screenshots" => {
                let all: Option<Screenshots> = json(key, value)?;
                self.set_screenshots(all.as_ref())
            }
            "actions" => {
                let all: Option<Vec<Action>> = json(key, value)?;
                self.set_actions(&all.unwrap_or_default())
            }
            _ => {
                let own = self.targets().find(|l| kinds_of(l) == key).cloned();
                let own = own.ok_or_else(|| odd(key))?;
                let all: Option<BTreeSet<String>> = json(key, value)?;
                self.set_ignored_kinds(&own, all.unwrap_or_default())
            }
        }
    }

    // ------------------------------------------------------------------ in the copy

    /// Whether the person manages the project of this copy, and may change its settings here. It is known only until the
    /// copy is closed.
    pub fn manage(&mut self, manages: bool) {
        self.manages = manages;
    }

    /// Whether a setting may be changed in this copy.
    pub(super) fn may_manage(&self, key: &str) -> bool {
        let known = FOR_ALL.contains(&key) || FOR_MANAGERS.contains(&key);
        self.manages && key != "created" && (known || key.starts_with("qa.kinds."))
    }

    fn changed_keys(&self) -> Result<BTreeSet<String>> {
        let kept = self.value(CHANGED)?;
        let read = kept.and_then(|v| serde_json::from_str(&v).ok());
        Ok(read.unwrap_or_default())
    }

    fn keep_changed(&mut self, all: &BTreeSet<String>) -> Result<()> {
        let written = serde_json::to_string(all).unwrap_or_default();
        self.write_value(CHANGED, &written)
    }

    /// Remembers that the server does not have this one yet.
    pub(super) fn note_changed(&mut self, key: &str) -> Result<()> {
        let mut all = self.changed_keys()?;
        if all.insert(key.to_owned()) {
            self.keep_changed(&all)?;
        }
        Ok(())
    }

    /// The settings that somebody has changed here, and the server does not have yet.
    ///
    /// # Errors
    /// When the file cannot be read.
    pub fn unsent_settings(&self) -> Result<Vec<Setting>> {
        let mut out = Vec::new();
        if self.away.is_some() {
            for key in self.changed_keys()? {
                let value = self.value(&key)?.unwrap_or_default();
                out.push((key, value));
            }
        }
        Ok(out)
    }

    /// The server has got these, or does not take them. What was changed again since then is sent the next time.
    ///
    /// # Errors
    /// When the file cannot be written.
    pub fn settings_sent(&mut self, sent: &[Setting]) -> Result<()> {
        let mut all = self.changed_keys()?;
        for (key, value) in sent {
            if self.value(key)?.unwrap_or_default() == *value {
                all.remove(key);
            }
        }
        self.keep_changed(&all)
    }

    /// Whether the settings here are not those of the server: that has this number for them. What somebody has changed
    /// here goes there first.
    ///
    /// # Errors
    /// When the file cannot be read.
    pub fn has_other_settings(&self, there: i64) -> Result<bool> {
        if there == 0 || !self.changed_keys()?.is_empty() {
            return Ok(false);
        }
        let (_, language) = self.only_language()?;
        Ok(self.settings_number(&language, true)? != there)
    }

    /// Takes the settings as they are on the server. Gives the names of those that are other ones now.
    ///
    /// # Errors
    /// When the file cannot be written.
    pub fn take_settings(&mut self, there: &[Setting]) -> Result<Vec<String>> {
        let (_, language) = self.only_language()?;
        let mine = self.changed_keys()?;
        let here = self.settings(&language, true)?;
        let known: Vec<String> = (FOR_ALL.into_iter().chain(FOR_MANAGERS))
            .map(str::to_owned)
            .chain([kinds_of(&language)])
            .collect();
        let mut changed = Vec::new();
        for (key, value) in there {
            let same = here.iter().any(|(k, v)| k == key && v == value);
            if !same && known.contains(key) && !mine.contains(key) {
                self.write_value(key, value)?;
                changed.push(key.clone());
            }
        }
        for (key, _) in here {
            if !mine.contains(&key) && !there.iter().any(|(k, _)| *k == key) {
                self.db
                    .execute("DELETE FROM project WHERE key = ?", [&key])?;
                changed.push(key);
            }
        }
        if !changed.is_empty() {
            self.read_settings()?;
        }
        Ok(changed)
    }

    /// Takes the settings that somebody has changed in an older copy, and the server does not have yet.
    pub(super) fn carry_settings(&mut self, old: &Self) -> Result<()> {
        for (key, value) in old.unsent_settings()? {
            self.write_value(&key, &value)?;
            self.note_changed(&key)?;
        }
        self.read_settings()
    }

    /// Those that are looked at all the time.
    pub(super) fn read_settings(&mut self) -> Result<()> {
        self.finder = self.limits()?.finder();
        self.tracks = self.read_tracks()?;
        self.lqa = self.read_lqa()?;
        self.open_to_earlier = self
            .value(super::OPEN_TO_EARLIER)?
            .is_some_and(|v| v == "1");
        Ok(())
    }
}
