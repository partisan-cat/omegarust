// SPDX-License-Identifier: GPL-3.0-or-later
//! The folder with the screenshots of a project, and which string IDs the names of its files have.

use std::{collections::HashMap, path::Path};

use crate::{Error, Result, files::file_name};

/// More than this is no folder of screenshots.
const MOST: usize = 200_000;
/// How many folders inside of each other are looked at: a cloud may have links that go round in circles.
const DEEP: usize = 12;
const ENDINGS: [&str; 8] = ["png", "jpg", "jpeg", "webp", "gif", "bmp", "tif", "tiff"];

/// Whether a file is a picture that this program can show, by its name.
#[must_use]
pub fn is_picture(name: &str) -> bool {
    let ending = name.rsplit_once('.').map(|(_, e)| e.trim().to_lowercase());
    ending.is_some_and(|e| ENDINGS.contains(&e.as_str()))
}

/// Whether a name is of something in the folder, and not of a place anywhere else.
#[must_use]
pub fn is_inside(name: &str) -> bool {
    let part = |p: &str| !p.is_empty() && p != "." && p != "..";
    !name.contains(['\\', ':', '\0']) && name.split('/').all(part)
}

/// The pictures of a folder and of those in it.
#[derive(Clone, Debug, Default)]
pub struct Folder {
    /// Their places in it, with `/`, in order.
    files: Vec<String>,
    /// By their whole places, their names, and their names without the ending; in small letters.
    names: HashMap<String, Vec<usize>>,
}

/// The words of a name: `Menu.start_2` has three.
fn words(name: &str) -> Vec<String> {
    let all = name.split(|c: char| !c.is_alphanumeric());
    let all = all.filter(|w| !w.is_empty());
    all.map(str::to_lowercase).collect()
}

fn stem(file: &str) -> &str {
    let name = file.rsplit('/').next().unwrap_or_default();
    name.rsplit_once('.').map_or(name, |(stem, _)| stem)
}

fn is_number(word: &str) -> bool {
    word.bytes().all(|b| b.is_ascii_digit())
}

impl Folder {
    #[must_use]
    pub fn new(mut files: Vec<String>) -> Self {
        files.sort_unstable();
        let mut names: HashMap<String, Vec<usize>> = HashMap::new();
        for (i, file) in files.iter().enumerate() {
            let whole = file.to_lowercase();
            let name = whole.rsplit('/').next().unwrap_or_default();
            let mut all = vec![whole.as_str(), name, stem(&whole)];
            all.dedup();
            for name in all {
                names.entry(name.to_owned()).or_default().push(i);
            }
        }
        Self { files, names }
    }

    /// Looks through a folder.
    ///
    /// # Errors
    /// When it is not there, or cannot be read. A folder in it that cannot be read is passed over.
    pub fn read(at: &Path) -> Result<Self> {
        let wrong =
            |e: &dyn std::fmt::Display| Error::new("screenshots.folder", &[&at.display(), e]);
        let mut out = Vec::new();
        let mut seen = 0;
        let mut waiting = vec![(at.to_owned(), String::new(), 0)];
        while let Some((folder, place, deep)) = waiting.pop() {
            let all = match std::fs::read_dir(&folder) {
                Ok(all) => all,
                Err(e) if deep == 0 => return Err(wrong(&e)),
                Err(_) => continue,
            };
            for entry in all.flatten() {
                let name = entry.file_name().to_string_lossy().into_owned();
                seen += 1;
                if name.starts_with('.') || seen > MOST {
                    continue;
                }
                let place = format!("{place}{name}");
                if is_picture(&name) {
                    out.push(place);
                    continue;
                }
                // a link to a folder is one too
                let is_folder = entry.file_type().is_ok_and(|t| t.is_dir())
                    || (entry.file_type().is_ok_and(|t| t.is_symlink()) && entry.path().is_dir());
                if is_folder && deep < DEEP {
                    waiting.push((entry.path(), format!("{place}/"), deep + 1));
                }
            }
        }
        Ok(Self::new(out))
    }

    #[must_use]
    pub fn files(&self) -> &[String] {
        &self.files
    }

    /// The files that a cell names: one, or several with commas or on lines of their own.
    #[must_use]
    pub fn named(&self, cell: &str) -> Vec<&str> {
        let one = |name: &str| -> Option<&str> {
            let name = name.trim().replace('\\', "/").to_lowercase();
            let name = name.trim_start_matches("./").trim_start_matches('/');
            if name.is_empty() {
                return None;
            }
            let last = name.rsplit('/').next().unwrap_or_default();
            // the folder of the one who wrote it may have been another one
            let found = [name, last].into_iter().find_map(|n| self.names.get(n))?;
            self.files.get(*found.first()?).map(String::as_str)
        };
        if let Some(whole) = one(cell) {
            return vec![whole];
        }
        let mut out: Vec<&str> = Vec::new();
        for name in cell.split(['\n', '\r', ',', ';', '|']) {
            if let Some(file) = one(name)
                && !out.contains(&file)
            {
                out.push(file);
            }
        }
        out
    }

    /// The files whose names have one of these string IDs, with the places of the IDs. The longest ID in a name counts:
    /// `menu.start.title.png` is not of `menu.start` when there is a `menu.start.title`.
    #[must_use]
    pub fn by_ids<'a>(&self, ids: impl IntoIterator<Item = &'a str>) -> Vec<(usize, Vec<usize>)> {
        let mut known: HashMap<String, Vec<usize>> = HashMap::new();
        // without anything between the words: `MenuStart.png`
        let mut packed: HashMap<String, Vec<usize>> = HashMap::new();
        let mut longest = 0;
        for (i, id) in ids.into_iter().enumerate() {
            let words = words(id);
            if words.is_empty() {
                continue;
            }
            longest = longest.max(words.len());
            packed.entry(words.concat()).or_default().push(i);
            known.entry(words.join(" ")).or_default().push(i);
        }
        let mut out = Vec::new();
        for (at, file) in self.files.iter().enumerate() {
            let words = words(stem(file));
            let mut found: Vec<usize> = Vec::new();
            // one word says too little, unless it is all of the name or a long number
            let named = words
                .iter()
                .rposition(|w| !is_number(w))
                .map_or(0, |p| p + 1);
            let whole = [&words[..], &words[..named]];
            let mut free = vec![true; words.len()];
            for length in (1..=longest.min(words.len())).rev() {
                for start in 0..=words.len() - length {
                    let these = &words[start..start + length];
                    if !free[start..start + length].iter().all(|f| *f) {
                        continue;
                    }
                    let says = length > 1
                        || whole.contains(&these)
                        || (is_number(&these[0]) && these[0].len() > 3);
                    if let Some(ids) = known.get(&these.join(" ")).filter(|_| says) {
                        found.extend(ids);
                        free[start..start + length].fill(false);
                    }
                }
            }
            if found.is_empty() {
                let same = |words: &[String]| packed.get(&words.concat());
                let ids = same(&words).or_else(|| same(&words[..named]));
                found.extend(ids.into_iter().flatten());
            }
            // a folder for each string
            if found.is_empty()
                && let Some((folder, _)) = file.rsplit_once('/')
            {
                let name = folder.rsplit('/').next().unwrap_or_default();
                let name = self::words(name).join(" ");
                found.extend(known.get(&name).into_iter().flatten());
            }
            if !found.is_empty() {
                out.push((at, found));
            }
        }
        out
    }
}

/// A name for a new screenshot that says what it is of, and that no file of the folder has.
#[must_use]
pub fn name_for(id: &str, ending: &str, is_taken: impl Fn(&str) -> bool) -> String {
    let short: String = id.trim().chars().take(100).collect();
    let base = if short.is_empty() {
        "screenshot".to_owned()
    } else {
        file_name(&short)
    };
    let mut n = 1_u32;
    loop {
        let name = if n == 1 {
            format!("{base}.{ending}")
        } else {
            format!("{base}_{n}.{ending}")
        };
        if !is_taken(&name) {
            return name;
        }
        n += 1;
    }
}
