// SPDX-License-Identifier: GPL-3.0-or-later
//! The projects, TMs and people of a run: from a folder with a `manifest.json`, or made here. The same numbers always
//! give the same files.

use std::{
    fmt::Write as _,
    fs::{self, File},
    io::{BufWriter, Write as _},
    path::{Path, PathBuf},
};

use serde::Deserialize;

use crate::Result;

/// As the Java version's `tools/make-load-data.py` writes it.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Data {
    pub source_language: String,
    pub languages: Vec<String>,
    pub projects: Vec<Planned>,
    pub master_tm: Master,
    #[serde(skip)]
    pub folder: PathBuf,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Master {
    pub files: std::collections::BTreeMap<String, String>,
    pub entries_per_language: usize,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Planned {
    pub id: String,
    pub document: String,
    pub file: String,
    pub strings: usize,
    pub slices_per_language: usize,
    pub update: Update,
    pub people: Vec<Somebody>,
}

#[derive(Debug, Deserialize)]
pub struct Update {
    pub file: String,
}

/// Somebody who translates or reviews.
#[derive(Clone, Debug, Deserialize)]
pub struct Somebody {
    pub account: String,
    pub language: String,
    pub role: String,
    pub slice: Option<String>,
    #[serde(default)]
    pub slices: Vec<String>,
}

impl Somebody {
    pub fn reviews(&self) -> bool {
        self.role != "TRANSLATOR"
    }

    /// The names of the slices that they work in.
    pub fn slices(&self) -> impl Iterator<Item = &String> {
        self.slice.iter().chain(&self.slices)
    }
}

impl Planned {
    /// "large", for the tables.
    pub fn short(&self) -> &str {
        self.id.strip_prefix("game-").unwrap_or(&self.id)
    }
}

impl Data {
    pub fn read(folder: &Path) -> Result<Self> {
        let text = fs::read_to_string(folder.join("manifest.json"))?;
        let mut data: Self = serde_json::from_str(&text)?;
        folder.clone_into(&mut data.folder);
        Ok(data)
    }

    /// Where a file of the manifest is, which says it from the folder that the data was made in.
    pub fn file(&self, named: &str) -> PathBuf {
        let named = named.replace('\\', "/");
        let rest = ["projects/", "tm/"].iter().find_map(|f| {
            let at = named.find(f)?;
            named.get(at..)
        });
        self.folder.join(rest.unwrap_or(&named))
    }

    /// The people, without the managers.
    pub fn people(&self) -> usize {
        self.projects.iter().map(|p| p.people.len()).sum()
    }
}

/// Numbers that look like chance, and are the same every time (`SplitMix64`).
pub struct Dice(u64);

impl Dice {
    pub const fn new(seed: u64) -> Self {
        Self(seed)
    }

    pub const fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// Below `n`.
    pub fn below(&mut self, n: usize) -> usize {
        let n = u64::try_from(n.max(1)).unwrap_or(1);
        usize::try_from(self.next() % n).unwrap_or_default()
    }

    pub fn one<'a, T>(&mut self, of: &'a [T]) -> Option<&'a T> {
        of.get(self.below(of.len()))
    }

    /// 0.5 to 1.5: nobody is a clock.
    pub fn about_one(&mut self) -> f64 {
        #[allow(clippy::cast_precision_loss)]
        let part = self.below(1000) as f64 / 1000.;
        0.5 + part
    }
}

/// How large the data is that is made here.
#[derive(Clone, Copy, Debug)]
pub struct Shape {
    /// Name, strings, translators and reviewers for each language.
    pub projects: &'static [(&'static str, usize, usize, usize)],
    pub languages: &'static [&'static str],
    pub entries: usize,
}

/// 69 people, with the managers: as in the Java version's runs.
pub const FULL: Shape = Shape {
    projects: &[
        ("game-large", 50_000, 10, 2),
        ("game-medium", 10_000, 4, 1),
        ("game-small", 3_000, 4, 1),
    ],
    languages: &["es-AR", "fr-FR", "de-DE"],
    entries: 300_000,
};

/// For the tests: seven people and the managers.
pub const SMALL: Shape = Shape {
    projects: &[("game-one", 240, 3, 1), ("game-two", 60, 2, 1)],
    languages: &["es-AR"],
    entries: 400,
};

const WHO: [&str; 16] = [
    "The knight",
    "Your guild",
    "The merchant",
    "A stranger",
    "The old lighthouse",
    "Each village",
    "The captain",
    "Your companion",
    "The night watch",
    "The map",
    "Every quest",
    "The blacksmith",
    "The harbour",
    "A frozen river",
    "The last tower",
    "Your inventory",
];
const DOES: [&str; 14] = [
    "guards",
    "opens",
    "hides",
    "repairs",
    "sells",
    "remembers",
    "loses",
    "protects",
    "unlocks",
    "follows",
    "burns",
    "crosses",
    "rebuilds",
    "forgets",
];
const WHAT: [&str; 16] = [
    "the northern gate",
    "every silver key",
    "the hidden cellar",
    "your worn armour",
    "the queen's letter",
    "all saved games",
    "the silent forest",
    "a broken compass",
    "the daily reward",
    "the crew's supplies",
    "the final chapter",
    "the settings page",
    "an ancient song",
    "the bridge of ropes",
    "the winter market",
    "your second weapon",
];
const WHEN: [&str; 12] = [
    "before sunrise",
    "after the update",
    "when nobody is looking",
    "during the storm",
    "in a few seconds",
    "at the end of the season",
    "for the first time",
    "without a word",
    "until the bell rings",
    "on the way home",
    "every other week",
    "if you ask twice",
];

fn sentence(dice: &mut Dice) -> String {
    let mut one = |of: &[&'static str]| dice.one(of).copied().unwrap_or_default();
    format!(
        "{} {} {} {}.",
        one(&WHO),
        one(&DOES),
        one(&WHAT),
        one(&WHEN)
    )
}

fn strings(n: usize, dice: &mut Dice) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = Vec::with_capacity(n);
    for i in 0..n {
        let kind = dice.below(100);
        let mut text = sentence(dice);
        if kind < 5
            && let Some((_, before)) = dice.one(&out)
        {
            text.clone_from(before);
        } else if kind < 15 {
            text = format!("{text} {}", sentence(dice));
        } else if kind < 25 {
            text = format!("Press %s: {text}");
        } else if kind < 32 {
            text = format!("{} ({{0}} left).", text.trim_end_matches('.'));
        }
        out.push((format!("game.text.{}", i + 1), text));
    }
    out
}

/// 2 of 100 have another text, and there are some new ones.
fn next_version(before: &[(String, String)], dice: &mut Dice) -> Vec<(String, String)> {
    let mut out: Vec<_> = before.to_vec();
    for (_, text) in &mut out {
        if dice.below(100) < 2 {
            *text = format!("{} now.", text.trim_end_matches('.'));
        }
    }
    out.extend((0..before.len() / 60).map(|i| (format!("game.new.{}", i + 1), sentence(dice))));
    out
}

fn po(strings: &[(String, String)]) -> String {
    let mut out = String::from(
        "msgid \"\"\nmsgstr \"\"\n\"Content-Type: text/plain; charset=UTF-8\\n\"\n\"Content-Transfer-Encoding: 8bit\\n\"\n\n",
    );
    for (name, text) in strings {
        let _ = write!(out, "msgctxt \"{name}\"\nmsgid \"{text}\"\nmsgstr \"\"\n\n");
    }
    out
}

fn tmx(to: &Path, source: &str, target: &str, entries: usize) -> Result<()> {
    let mut out = BufWriter::new(File::create(to)?);
    writeln!(
        out,
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<tmx version=\"1.4\"><header creationtool=\"omegaq-load\" \
         creationtoolversion=\"1\" segtype=\"sentence\" o-tmf=\"OmegaQ\" adminlang=\"en-US\" srclang=\"{source}\" \
         datatype=\"plaintext\"/><body>"
    )?;
    // the same sources in each language
    let mut dice = Dice::new(300);
    for i in 0..entries {
        // most have nothing to do with the projects
        let text = if dice.below(10) < 3 {
            sentence(&mut dice)
        } else {
            let (a, b, c) = (dice.below(9000), dice.below(400), dice.below(90));
            format!("Invoice {a} of department {b} is due within {c} days of the delivery.")
        };
        writeln!(
            out,
            "<tu><tuv xml:lang=\"{source}\"><seg>{text}</seg></tuv><tuv xml:lang=\"{target}\" creationid=\"somebody\" \
             creationdate=\"20240201T113946Z\"><seg>[{target}] {i}: {text}</seg></tuv></tu>"
        )?;
    }
    writeln!(out, "</body></tmx>")?;
    out.flush()?;
    Ok(())
}

/// Makes data of a shape in a new folder.
pub fn make(folder: &Path, shape: Shape) -> Result<Data> {
    let mut projects = Vec::new();
    for (n, (id, count, translators, reviewers)) in shape.projects.iter().enumerate() {
        let to = folder.join("projects").join(id);
        fs::create_dir_all(&to)?;
        let mut dice = Dice::new(u64::try_from(n)? + 1);
        let first = strings(*count, &mut dice);
        fs::write(to.join("strings.po"), po(&first))?;
        fs::write(
            to.join("strings-update.po"),
            po(&next_version(&first, &mut dice)),
        )?;
        let mut people = Vec::new();
        for language in shape.languages {
            let small = language.to_lowercase();
            let short = id.trim_start_matches("game-");
            for t in 1..=*translators {
                people.push(serde_json::json!({
                    "account": format!("{short}-t{t}-{small}"), "language": language, "role": "TRANSLATOR",
                    "slice": t.to_string(),
                }));
            }
            for r in 1..=*reviewers {
                let own = (1..=*translators).filter(|t| (t - 1) % reviewers + 1 == r);
                let own: Vec<String> = own.map(|t| t.to_string()).collect();
                people.push(serde_json::json!({
                    "account": format!("{short}-r{r}-{small}"), "language": language, "role": "REVIEWER_1",
                    "slices": own,
                }));
            }
        }
        projects.push(serde_json::json!({
            "id": id, "document": "strings.po", "file": format!("projects/{id}/strings.po"), "strings": count,
            "slicesPerLanguage": translators, "people": people,
            "update": {"file": format!("projects/{id}/strings-update.po")},
        }));
    }
    fs::create_dir_all(folder.join("tm"))?;
    let mut files = serde_json::Map::new();
    for language in shape.languages {
        let name = format!("tm/master-{language}.tmx");
        tmx(&folder.join(&name), "en-US", language, shape.entries)?;
        files.insert((*language).to_owned(), name.into());
    }
    let manifest = serde_json::json!({
        "sourceLanguage": "en-US", "languages": shape.languages, "projects": projects,
        "masterTm": {"files": files, "entriesPerLanguage": shape.entries},
    });
    fs::write(
        folder.join("manifest.json"),
        serde_json::to_vec_pretty(&manifest)?,
    )?;
    Data::read(folder)
}

/// Words to look for in the TMs.
pub const SEARCHES: [&str; 8] = [
    "the settings page",
    "saved games",
    "quest",
    "after the update",
    "inventory",
    "the map",
    "every reward",
    "guild",
];
