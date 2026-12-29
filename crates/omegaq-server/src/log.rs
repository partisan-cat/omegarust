// SPDX-License-Identifier: GPL-3.0-or-later
//! The server's log: a file for each day in "logs", for whoever runs the server. It says what the server did and what
//! went wrong, with the numbers of projects and people and never their names or texts: it can be sent to somebody who
//! helps. Who did what is in the server's book, which only administrators read.

use std::{
    fs::{self, File, OpenOptions},
    io::Write as _,
    path::{Path, PathBuf},
    sync::{Mutex, PoisonError},
};

use omegaq_core::{
    tm::tmx::{date, time},
    wire::Happened,
};

use crate::store::now;

const DAYS: i64 = 30;
const DAY: i64 = 24 * 60 * 60 * 1000;
/// The most bytes of a day: something that goes wrong all the time does not fill the disk.
const SIZE: u64 = 20 * 1024 * 1024;
/// So many of what went wrong are shown.
const SHOWN: usize = 100;
/// Before the text, if something went wrong.
const WRONG: &str = "! ";
const ENDING: &str = "log";

struct Today {
    day: String,
    file: File,
    size: u64,
}

pub struct Log {
    folder: PathBuf,
    today: Mutex<Option<Today>>,
}

/// "2026-12-28", "21:47:06", in UTC.
fn stamp(ms: i64) -> (String, String) {
    let (y, m, d, s) = date(ms);
    (
        format!("{y:04}-{m:02}-{d:02}"),
        format!("{:02}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60),
    )
}

/// A line as it was written: "2026-12-28 21:47:06 ! text".
fn read(line: &str) -> Option<Happened> {
    let (day, rest) = line.split_once(' ')?;
    let (at, text) = rest.split_once(' ')?;
    let at = format!("{}T{}Z", day.replace('-', ""), at.replace(':', ""));
    Some(Happened {
        at: time(&at)?,
        text: text.strip_prefix(WRONG)?.to_owned(),
    })
}

impl Log {
    #[must_use]
    pub fn new(folder: PathBuf) -> Self {
        Self {
            folder,
            today: Mutex::default(),
        }
    }

    fn write(&self, mark: &str, text: &str) {
        let (day, at) = stamp(now());
        let mut today = self.today.lock().unwrap_or_else(PoisonError::into_inner);
        if today.as_ref().is_none_or(|t| t.day != day) {
            *today = self.begin(&day);
        }
        let Some(today) = today.as_mut().filter(|t| t.size < SIZE) else {
            return;
        };
        // one line for each, whatever is in it
        let text = text.replace(['\r', '\n'], " ");
        let line = format!("{day} {at} {mark}{text}\n");
        if today.file.write_all(line.as_bytes()).is_ok() {
            today.size += line.len() as u64;
        }
    }

    fn begin(&self, day: &str) -> Option<Today> {
        crate::folder(&self.folder).ok()?;
        let path = self.folder.join(format!("{day}.{ENDING}"));
        let file = OpenOptions::new().create(true).append(true).open(path);
        let file = file.ok()?;
        let size = file.metadata().map(|m| m.len()).unwrap_or_default();
        let oldest = stamp(now() - DAYS * DAY).0;
        for (name, path) in self.days() {
            if name < oldest {
                let _ = fs::remove_file(path);
            }
        }
        Some(Today {
            day: day.to_owned(),
            file,
            size,
        })
    }

    /// The files, the first day first.
    fn days(&self) -> Vec<(String, PathBuf)> {
        let all = fs::read_dir(&self.folder).into_iter().flatten().flatten();
        let mut all: Vec<_> = all
            .map(|e| e.path())
            .filter(|p| p.extension().is_some_and(|e| e == ENDING))
            .filter_map(|p| Some((p.file_stem()?.to_str()?.to_owned(), p)))
            .collect();
        all.sort();
        all
    }

    /// Something that the server did.
    pub fn did(&self, text: &str) {
        self.write("", text);
    }

    /// Something that went wrong. It is also told where the server was started.
    pub fn wrong(&self, text: &str) {
        eprintln!("{text}");
        self.write(WRONG, text);
    }

    /// The last things that went wrong, the newest first.
    #[must_use]
    pub fn last_wrong(&self) -> Vec<Happened> {
        let mut out = Vec::new();
        for (_, path) in self.days().into_iter().rev() {
            let text = fs::read(&path).unwrap_or_default();
            let text = String::from_utf8_lossy(&text);
            out.extend(text.lines().rev().filter_map(read).take(SHOWN - out.len()));
            if out.len() == SHOWN {
                break;
            }
        }
        out
    }
}

/// Where the logs of a server are.
#[must_use]
pub fn folder(data: &Path) -> PathBuf {
    data.join("logs")
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn what_went_wrong_is_found_again() {
        let folder = std::env::temp_dir().join(format!("omegaq-log-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        fs::write(folder.join("2020-01-01.log"), "old").unwrap();
        fs::write(folder.join("2020-01-01.txt"), "somebody's own").unwrap();
        let log = Log::new(folder.clone());
        log.did("begins");
        log.wrong("first\nof two lines");
        log.wrong("second");
        // another start on the same day goes on in the same file
        Log::new(folder.clone()).wrong("third");
        let all = log.last_wrong();
        let texts: Vec<_> = all.iter().map(|h| h.text.as_str()).collect();
        assert_eq!(texts, ["third", "second", "first of two lines"]);
        assert!((now() - all[0].at).abs() < 60_000);
        assert!(!folder.join("2020-01-01.log").exists());
        assert!(folder.join("2020-01-01.txt").exists());
        fs::remove_dir_all(&folder).unwrap();
    }
}
