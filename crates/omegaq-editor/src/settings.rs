// SPDX-License-Identifier: GPL-3.0-or-later
//! What each person chose, kept on their computer.

use std::{collections::BTreeMap, path::PathBuf};

use omegaq_core::{
    customer::customer,
    files::person_folder,
    library::{Making, Template},
    project::Unconfirmed,
    screenshots::Moved,
    segmentation::OwnRules,
    tm::analysis::Weights,
};
use serde::{Deserialize, Serialize};

use crate::{commands::Command, faces::Show, layout::Layout};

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
    /// What the titles of the windows begin with, for whoever has several editors open as several people.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub window_name: String,
    pub dark: bool,
    pub text_size: f32,
    pub short_tags: bool,
    /// Bold, italics and the like as they look, and not as tags.
    pub faces: bool,
    pub arrows: Arrows,
    pub tab: TabKey,
    /// Ctrl+Enter goes to the next segment that is not confirmed, not just to the next.
    pub to_unconfirmed: bool,
    /// Known terms go into matches that are not quite the same.
    pub terms_in_matches: bool,
    /// What nobody confirmed is not in the exported files.
    pub only_confirmed: bool,
    pub ribbon: bool,
    /// The panes about the open segment are seen.
    pub side: bool,
    /// Where they are.
    pub layout: Layout,
    /// The layouts that were kept, by name.
    pub layouts: BTreeMap<String, Layout>,
    /// Each row shows the rate of its best match.
    pub match_column: bool,
    /// The pane with the queries was opened, by the person or for them; `None`: never.
    pub queries: Option<bool>,
    /// The same of the one with the screenshots.
    pub screenshots: Option<bool>,
    /// Pictures of the web may be fetched. `None`: nobody has been asked yet.
    pub web_pictures: Option<bool>,
    /// Copies of them stay on this computer.
    pub keep_pictures: bool,
    /// Places that others say, and what they are on this computer.
    pub moved: Vec<Moved>,
    /// The filter above the segments.
    pub filter: bool,
    /// Lines under words that no dictionary has.
    pub spelling: bool,
    /// QA asks LanguageTool.
    pub grammar: bool,
    /// Where it is: its `languagetool-server.jar`, or the address of a server.
    pub languagetool: String,
    /// Tracked changes are seen in the texts.
    pub changes: bool,
    /// How much the words of each band of the analysis count.
    pub weights: Weights,
    /// OmegaQ's server, and who signed in there last.
    pub server: omegaq_net::Place,
    pub server_user: String,
    /// Where the library is, if it is not in its usual place.
    pub library: Option<PathBuf>,
    /// The new TMs and term bases of the last new project.
    pub new_tms: Making,
    pub new_terms: Making,
    /// Rules for cutting documents into segments that were kept, by name.
    pub cuts: BTreeMap<String, OwnRules>,
    /// Where the window was, when it was closed: left, top, width, height.
    pub window: Option<[f32; 4]>,
    pub maximized: bool,
    /// Keys that are not the usual ones: the command, and its key (empty: none).
    pub keys: BTreeMap<String, String>,
    /// The languages of the last new project: the next one often has the same.
    pub source: String,
    pub targets: String,
    /// The projects opened last, the newest first.
    pub recent: Vec<PathBuf>,
    /// All projects that were opened, the newest first: the library looks in them for who uses a TM.
    pub known: Vec<PathBuf>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            name: String::new(),
            window_name: String::new(),
            dark: true,
            text_size: 14.,
            short_tags: true,
            faces: true,
            arrows: Arrows::default(),
            tab: TabKey::default(),
            to_unconfirmed: false,
            terms_in_matches: true,
            only_confirmed: false,
            ribbon: true,
            side: true,
            layout: Layout::default(),
            layouts: BTreeMap::new(),
            queries: None,
            screenshots: None,
            web_pictures: None,
            keep_pictures: true,
            moved: Vec::new(),
            match_column: true,
            filter: true,
            spelling: true,
            grammar: false,
            languagetool: String::new(),
            changes: true,
            weights: Weights::default(),
            server: omegaq_net::Place::default(),
            server_user: String::new(),
            library: None,
            new_tms: Template::default().tms,
            new_terms: Template::default().terms,
            cuts: BTreeMap::new(),
            window: None,
            maximized: false,
            keys: BTreeMap::new(),
            source: "en".to_owned(),
            targets: String::new(),
            recent: Vec::new(),
            known: Vec::new(),
        }
    }
}

/// The sizes of the text of the segments.
pub const SIZES: std::ops::RangeInclusive<u8> = 11..=24;
const RECENT: usize = 10;
const KNOWN: usize = 300;

impl Settings {
    /// The title of a window.
    pub fn title(&self, text: String) -> String {
        if self.window_name.is_empty() {
            return text;
        }
        format!("{}: {text}", self.window_name)
    }

    /// The file: not beside the Java version's settings, which stay as they are.
    pub fn path() -> Option<PathBuf> {
        if let Some(path) = std::env::var_os("OMEGAQ_SETTINGS") {
            return Some(path.into());
        }
        Some(person_folder()?.join("editor.json"))
    }

    /// The saved ones; what is missing or unreadable is as at first.
    pub fn load() -> Self {
        let file = Self::path().and_then(|path| std::fs::read(path).ok());
        let read = |file: &[u8]| serde_json::from_slice(file).ok();
        let own = customer().and_then(|c| {
            let chosen = file.as_deref().and_then(|f| serde_json::from_slice(f).ok());
            c.settings(&Self::default(), chosen)
        });
        own.or_else(|| read(file.as_deref()?))
            .unwrap_or_default()
            .checked()
    }

    /// A file somebody edited by hand must not make the text disappear.
    fn checked(mut self) -> Self {
        let sizes = f32::from(*SIZES.start())..=f32::from(*SIZES.end());
        if !sizes.contains(&self.text_size) {
            self.text_size = Self::default().text_size;
        }
        self.recent.truncate(RECENT);
        self.layout = self.layout.checked();
        let kept = std::mem::take(&mut self.layouts).into_iter();
        self.layouts = kept.map(|(name, l)| (name, l.checked())).collect();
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
        self.recent.insert(0, path.clone());
        self.recent.truncate(RECENT);
        self.known.retain(|p| *p != path);
        self.known.insert(0, path);
        self.known.truncate(KNOWN);
    }

    /// Gives a command another key, or none.
    pub fn give_key(&mut self, command: Command, key: String) {
        if key == command.usual_key() {
            self.keys.remove(command.name());
        } else {
            self.keys.insert(command.name().to_owned(), key);
        }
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

    /// Those that a customer can choose are settings that there are.
    #[test]
    fn a_customer_chooses_settings_that_there_are() {
        let queries = Settings {
            queries: Some(true),
            screenshots: Some(true),
            ..Settings::default()
        };
        let all = serde_json::to_value(queries).unwrap();
        for name in omegaq_core::customer::SETTINGS {
            assert!(all.get(name).is_some(), "{name}");
        }
    }
}
