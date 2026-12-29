// SPDX-License-Identifier: GPL-3.0-or-later
//! What is measured: how long each request took, and what the server's process needs.

use std::{
    collections::BTreeMap,
    fmt::Display,
    process::Command,
    sync::{Mutex, MutexGuard, PoisonError},
    time::Instant,
};

pub fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The requests of a kind.
#[derive(Clone, Debug, Default)]
pub struct Kind {
    /// Milliseconds.
    pub took: Vec<f64>,
    pub errors: usize,
    pub first_error: Option<String>,
}

impl Kind {
    /// The one under which so many of a hundred are.
    pub fn under(&self, percent: usize) -> f64 {
        let mut all = self.took.clone();
        all.sort_by(f64::total_cmp);
        let at = (all.len() * percent).div_ceil(100).max(1) - 1;
        all.get(at).copied().unwrap_or_default()
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Sample {
    pub second: f64,
    pub megabytes: f64,
    /// Of all processors together, since the last sample.
    pub percent: f64,
}

pub struct Stats {
    began: Instant,
    pub kinds: Mutex<BTreeMap<String, Kind>>,
    pub counts: Mutex<BTreeMap<String, usize>>,
    pub notes: Mutex<Vec<String>>,
    pub samples: Mutex<Vec<Sample>>,
}

impl Default for Stats {
    fn default() -> Self {
        Self {
            began: Instant::now(),
            kinds: Mutex::default(),
            counts: Mutex::default(),
            notes: Mutex::default(),
            samples: Mutex::default(),
        }
    }
}

impl Stats {
    /// Seconds since the beginning.
    pub fn seconds(&self) -> f64 {
        self.began.elapsed().as_secs_f64()
    }

    pub fn time<T, E: Display>(
        &self,
        kind: &str,
        what: impl FnOnce() -> Result<T, E>,
    ) -> Result<T, E> {
        let begun = Instant::now();
        let done = what();
        let took = begun.elapsed().as_secs_f64() * 1000.;
        let at = self.seconds();
        let mut kinds = lock(&self.kinds);
        let one = kinds.entry(kind.to_owned()).or_default();
        match &done {
            Ok(_) => one.took.push(took),
            Err(e) => {
                one.errors += 1;
                one.first_error
                    .get_or_insert_with(|| format!("{at:.0} s: {e}"));
            }
        }
        done
    }

    pub fn count(&self, what: &str, n: usize) {
        if n > 0 {
            *lock(&self.counts).entry(what.to_owned()).or_default() += n;
        }
    }

    pub fn note(&self, what: String) {
        lock(&self.notes).push(format!("{:.0} s: {what}", self.seconds()));
    }
}

/// What a process has now: megabytes of memory that are its own at the moment, and seconds of processor since its start.
pub fn process(id: u32) -> Option<(f64, f64)> {
    if cfg!(windows) {
        let asked = format!(
            "$p=Get-Process -Id {id};[string]::Format([cultureinfo]::InvariantCulture,'{{0}} {{1}}',$p.WorkingSet64,$p.TotalProcessorTime.TotalSeconds)"
        );
        let said = Command::new("powershell")
            .args(["-NoProfile", "-Command", &asked])
            .output()
            .ok()?;
        let said = String::from_utf8_lossy(&said.stdout).into_owned();
        let (bytes, seconds) = said.trim().split_once(' ')?;
        let bytes: f64 = bytes.parse().ok()?;
        return Some((bytes / 1_048_576., seconds.parse().ok()?));
    }
    let status = std::fs::read_to_string(format!("/proc/{id}/status")).ok()?;
    let line = status.lines().find_map(|l| l.strip_prefix("VmRSS:"))?;
    let kilobytes: f64 = line.trim().trim_end_matches(" kB").parse().ok()?;
    let stat = std::fs::read_to_string(format!("/proc/{id}/stat")).ok()?;
    // the name before it can have spaces
    let (_, rest) = stat.rsplit_once(')')?;
    let mut parts = rest.split_whitespace().skip(11);
    let user: f64 = parts.next()?.parse().ok()?;
    let system: f64 = parts.next()?.parse().ok()?;
    // a hundredth of a second each, on every Linux of today
    Some((kilobytes / 1024., (user + system) / 100.))
}
