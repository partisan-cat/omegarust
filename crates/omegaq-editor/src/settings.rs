// SPDX-License-Identifier: GPL-3.0-or-later
//! What each person chose, kept on their computer.

use std::{collections::BTreeMap, path::PathBuf};

use omegaq_core::{files::person_folder, project::Unconfirmed};
use serde::{Deserialize, Serialize};

use crate::faces::Show;

/// How Left and Right move in Hebrew or Arabic that has English words or numbers in it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Arrows {
    /// In the order of reading, as Windows and Chrome do.
    #[default]
    Read,
    /// Always where the arrow points, as macOS and Firefox do.
    Seen,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TabKey {
    /// Between source and translation, as memoQ.
    #[default]
    Side,
    /// To the next segment, and with Shift to the one before.
    Segment,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// Who works. Empty: the computer's user.
    pub name: String,
    pub dark: bool,
    pub text_size: f32,
    pub short_tags: bool,
    /// Bold, italics and the like as they look, and not as tags.
    pub faces: bool,
    pub arrows: Arrows,
    pub tab: TabKey,
    /// Ctrl+Enter goes to the next segment that is not confirmed, not just to the next.
    pub to_unconfirmed: bool,
    /// What nobody confirmed is not in the exported files.
    pub only_confirmed: bool,
    pub ribbon: bool,
    pub side: bool,
    /// Each row shows the rate of its best match.
    pub match_column: bool,
    /// The filter above the segments.
    pub filter: bool,
    /// Lines under words that no dictionary has.
    pub spelling: bool,
    /// QA asks LanguageTool.
    pub grammar: bool,
    /// Where it is: its `languagetool-server.jar`, or the address of a server.
    pub languagetool: String,
    /// Keys that are not the usual ones: the command, and its key (empty: none).
    pub keys: BTreeMap<String, String>,
    /// The languages of the last new project: the next one often has the same.
    pub source: String,
    pub targets: String,
    /// The projects opened last, the newest first.
    pub recent: Vec<PathBuf>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            name: String::new(),
            dark: true,
            text_size: 14.,
            short_tags: true,
            faces: true,
            arrows: Arrows::default(),
            tab: TabKey::default(),
            to_unconfirmed: false,
            only_confirmed: false,
            ribbon: true,
            side: true,
            match_column: true,
            filter: true,
            spelling: true,
            grammar: false,
            languagetool: String::new(),
            keys: BTreeMap::new(),
            source: "en".to_owned(),
            targets: String::new(),
            recent: Vec::new(),
        }
    }
}

/// The sizes of the text of the segments.
pub const SIZES: std::ops::RangeInclusive<u8> = 11..=24;
const RECENT: usize = 10;

impl Settings {
    /// The file: not beside the Java version's settings, which stay as they are.
    fn path() -> Option<PathBuf> {
        if let Some(path) = std::env::var_os("OMEGAQ_SETTINGS") {
            return Some(path.into());
        }
        Some(person_folder()?.join("editor.json"))
    }

    /// The saved ones; what is missing or unreadable is as at first.
    pub fn load() -> Self {
        let read = || serde_json::from_slice(&std::fs::read(Self::path()?).ok()?).ok();
        read().unwrap_or_else(Self::default).checked()
    }

    /// A file somebody edited by hand must not make the text disappear.
    fn checked(mut self) -> Self {
        let sizes = f32::from(*SIZES.start())..=f32::from(*SIZES.end());
        if !sizes.contains(&self.text_size) {
            self.text_size = Self::default().text_size;
        }
        self.recent.truncate(RECENT);
        self
    }

    /// Whether they were saved.
    pub fn save(&self) -> bool {
        let write = || {
            let path = Self::path()?;
            std::fs::create_dir_all(path.parent()?).ok()?;
            let new = path.with_extension("new");
            std::fs::write(&new, serde_json::to_vec_pretty(self).ok()?).ok()?;
            std::fs::rename(new, path).ok()
        };
        write().is_some()
    }

    pub fn opened(&mut self, path: PathBuf) {
        self.recent.retain(|p| *p != path);
        self.recent.insert(0, path);
        self.recent.truncate(RECENT);
    }

    pub fn show(&self) -> Show {
        Show {
            short: self.short_tags,
            faces: self.faces,
        }
    }

    pub fn unconfirmed(&self) -> Unconfirmed {
        if self.only_confirmed {
            Unconfirmed::Source
        } else {
            Unconfirmed::Translation
        }
    }

    pub fn person(&self) -> String {
        if !self.name.trim().is_empty() {
            return self.name.trim().to_owned();
        }
        std::env::var("USERNAME")
            .or_else(|_| std::env::var("USER"))
            .unwrap_or_else(|_| "?".to_owned())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn old_and_odd_files_are_read() {
        let s: Settings =
            serde_json::from_str(r#"{"dark":false,"text_size":900,"unknown":1}"#).unwrap();
        let s = s.checked();
        assert!(!s.dark && s.short_tags);
        assert!((s.text_size - 14.).abs() < f32::EPSILON);
        let back: Settings = serde_json::from_str(&serde_json::to_string(&s).unwrap()).unwrap();
        assert_eq!(back, s);
    }

    #[test]
    fn recent_projects() {
        let mut s = Settings::default();
        for i in 0..12 {
            s.opened(format!("{i}").into());
        }
        s.opened("5".into());
        assert_eq!(s.recent.len(), RECENT);
        let five = PathBuf::from("5");
        assert_eq!(s.recent[0], five);
        assert_eq!(s.recent.iter().filter(|p| **p == five).count(), 1);
    }
}
