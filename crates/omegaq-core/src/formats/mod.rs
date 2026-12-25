// SPDX-License-Identifier: GPL-3.0-or-later
//! Files to translate: what is read from them, and how a translation goes back in.
//!
//! A format reads a file into [`Unit`]s, and writes the changed ones into **the file's own bytes**. What nobody
//! translated stays as it was, to the last byte.

pub mod encoding;
pub mod marks;
pub mod po;
pub mod xliff;
pub(crate) mod xml;

use std::{collections::HashMap, ops::Range, path::Path};

use serde::{Deserialize, Serialize};
use unicode_normalization::{UnicodeNormalization, is_nfc};

pub use marks::Mark;

use crate::{Error, Language, Result, Text, segmentation::Pattern};

/// The formats this version reads.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Format {
    /// GNU gettext.
    Po,
    /// XLIFF 1.0 to 1.2.
    Xliff,
}

/// How a document is read. Kept with it, since writing it back needs the same reading.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Options {
    /// PO: the header (project, dates, plural forms) is a segment, as in the Java version.
    pub po_header: bool,
    /// PO: the ids are names ("menu.open") and the translations are the texts to translate.
    pub po_names: bool,
    /// What stays as it is in the texts, whatever the format says.
    pub marks: Vec<Mark>,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            po_header: true,
            po_names: false,
            marks: Vec::new(),
        }
    }
}

/// What a note is, for its label and for hiding some kinds.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum NoteKind {
    /// From the people who made the file.
    Developer,
    /// From an earlier translator.
    Translator,
    /// Where the text is in the program.
    Reference,
    /// The singular's plural.
    Plural,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Note {
    pub kind: NoteKind,
    pub text: String,
}

/// A segment the file already cut.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Part {
    /// Where it is in [`Unit::source`].
    pub source: Range<usize>,
    pub target: Option<Text>,
}

/// A piece of a file that is translated as one: a paragraph, an entry, a cell.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Unit {
    /// Tells it from every other one of the file, and is the same each time the file is read.
    pub key: String,
    /// The name the file gives it, if any.
    pub id: String,
    /// What tells equal texts apart, if the file says something: the screen, the menu.
    pub context: String,
    /// Which plural form this is; [`None`] when the text has no plural.
    pub form: Option<u8>,
    pub source: Text,
    pub target: Option<Text>,
    /// The file marks its translation as a guess.
    pub fuzzy: bool,
    /// The source the translation was made for, when the file says that it has changed since.
    pub previous: Option<String>,
    pub notes: Vec<Note>,
    /// The most characters the translation may have.
    pub max_length: Option<u32>,
    /// Always one segment, whatever the sentence rules say.
    pub whole: bool,
    /// Segments the file already cut; they are not cut again.
    pub parts: Vec<Part>,
}

impl Unit {
    fn mark(&mut self, rules: &[Pattern]) {
        let ends = self
            .parts
            .iter()
            .flat_map(|p| [p.source.start, p.source.end]);
        let (source, places) = self.source.marked(rules, &ends.collect::<Vec<_>>());
        self.source = source;
        for (part, &[from, to]) in self.parts.iter_mut().zip(places.as_chunks().0) {
            part.source = from..to;
        }
        let source = &self.source;
        let targets = self.parts.iter_mut().filter_map(|p| p.target.as_mut());
        for target in targets.chain(&mut self.target) {
            *target = target.marked(rules, &[]).0.marks_like(source);
        }
    }
}

/// What a file holds.
#[derive(Clone, Debug, Default)]
pub struct Contents {
    pub units: Vec<Unit>,
    pub source_language: Option<Language>,
    /// The language of the translations in it, if it says one.
    pub target_language: Option<Language>,
}

/// A translation to write.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Change {
    /// One text; or one for each of [`Unit::parts`], `None` where there is no translation.
    pub parts: Vec<Option<Text>>,
    /// Every sentence of the unit is translated.
    pub complete: bool,
    /// How far it is confirmed: 0 nobody, 1 the translator, 2 and 3 the reviewers.
    pub level: u8,
}

/// The changed units, by [`Unit::key`].
pub type Changes = HashMap<String, Change>;

/// The bytes of a file.
///
/// # Errors
/// When it cannot be read; the message names it.
pub fn read_file(path: &Path) -> Result<Vec<u8>> {
    std::fs::read(path).map_err(|e| Error::new("file.not_read", &[&path.display(), &e]))
}

/// Whether a unit is a file's header, whose translation says how many plural forms there are.
#[must_use]
pub fn is_header(key: &str) -> bool {
    key == po::HEADER
}

impl Format {
    /// The format of a file, by its name and what it starts with.
    #[must_use]
    pub fn of(path: &Path, bytes: &[u8]) -> Option<Self> {
        let ext = path.extension()?.to_str()?.to_ascii_lowercase();
        match ext.as_str() {
            "po" | "pot" => Some(Self::Po),
            "xlf" | "xliff" => Some(Self::Xliff),
            // also the name of many other things
            "xml" if xliff::looks_like(bytes) => Some(Self::Xliff),
            _ => None,
        }
    }

    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Po => "po",
            Self::Xliff => "xliff",
        }
    }

    /// # Errors
    /// When the name is not one that [`Self::name`] gives.
    pub fn from_name(name: &str) -> Result<Self> {
        [Self::Po, Self::Xliff]
            .into_iter()
            .find(|f| f.name() == name)
            .ok_or_else(|| Error::new("format.unknown", &[&name]))
    }

    /// Reads a file.
    ///
    /// # Errors
    /// When the file is not what its name says.
    pub fn read(self, bytes: &[u8], options: &Options) -> Result<Contents> {
        let rules = marks::compile(&options.marks)?;
        let mut contents = match self {
            Self::Po => po::read(bytes, options),
            Self::Xliff => xliff::read(bytes),
        }?;
        if !rules.is_empty() {
            let units = contents.units.iter_mut();
            units
                .filter(|u| !is_header(&u.key))
                .for_each(|u| u.mark(&rules));
        }
        Ok(contents)
    }

    /// The options that a file seems to want.
    #[must_use]
    pub fn suggested(self, bytes: &[u8]) -> Options {
        Options {
            po_names: self == Self::Po && po::has_names(bytes),
            ..Options::default()
        }
    }

    /// How many plural forms the file has once translated into a language; `None` when it has no such thing.
    /// `header` is the translation of the file's header, if it has one.
    ///
    /// # Errors
    /// As [`Self::read`].
    pub fn plural_forms(
        self,
        bytes: &[u8],
        header: Option<&str>,
        target: &Language,
    ) -> Result<Option<u8>> {
        match self {
            Self::Po => po::plural_forms(bytes, header, target).map(Some),
            Self::Xliff => Ok(None),
        }
    }

    /// The file with the changed units in it. With no changes, the same bytes.
    ///
    /// # Errors
    /// As [`Self::read`]; and when the file's encoding has no room for a character of the translation.
    pub fn write(
        self,
        bytes: &[u8],
        options: &Options,
        target: &Language,
        changes: &Changes,
    ) -> Result<Vec<u8>> {
        if changes.is_empty() {
            return Ok(bytes.to_vec());
        }
        match self {
            Self::Po => po::write(bytes, options, target, changes),
            Self::Xliff => xliff::write(bytes, target, changes),
        }
    }
}

/// Makes the keys different: the second "a" becomes "a" + U+0001 + "2".
fn unique_keys<'a>(keys: impl Iterator<Item = &'a mut String>) {
    let mut seen: HashMap<String, u32> = HashMap::new();
    for key in keys {
        let n = seen.entry(key.clone()).or_default();
        *n += 1;
        if *n > 1 {
            let n = n.to_string();
            key.push('\u{1}');
            key.push_str(&n);
        }
    }
}

/// Characters as the program keeps them: one line end, and one way to write "é".
pub(crate) fn normal(s: &str) -> String {
    let s = if s.contains('\r') {
        s.replace("\r\n", "\n").replace('\r', "\n")
    } else {
        s.to_owned()
    };
    composed(s)
}

/// "e" and an accent as one "é".
fn composed(s: String) -> String {
    if is_nfc(&s) { s } else { s.nfc().collect() }
}

/// Puts new pieces in a text. The ranges must not overlap; those that do are left out.
fn edited(text: &str, mut edits: Vec<(Range<usize>, String)>) -> String {
    edits.sort_by_key(|(r, _)| (r.start, r.end));
    let mut out = String::with_capacity(text.len());
    let mut at = 0;
    for (range, new) in edits {
        if range.start < at {
            debug_assert!(false, "edits overlap at {}", range.start);
            continue;
        }
        out.push_str(&text[at..range.start]);
        out.push_str(&new);
        at = range.end;
    }
    out.push_str(&text[at..]);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_by_name_and_contents() {
        let of = |name: &str, bytes: &[u8]| Format::of(Path::new(name), bytes);
        assert_eq!(of("a/ES.PO", b""), Some(Format::Po));
        assert_eq!(of("a.xliff", b""), Some(Format::Xliff));
        assert_eq!(
            of("a.xml", b"<?xml version='1.0'?>\n<xliff version='1.2'>"),
            Some(Format::Xliff)
        );
        assert_eq!(of("a.xml", b"<resources/>"), None);
        assert_eq!(of("po", b""), None);
        for f in [Format::Po, Format::Xliff] {
            assert_eq!(Format::from_name(f.name()), Ok(f));
        }
    }

    #[test]
    fn equal_keys_become_different() {
        let mut keys = ["a", "b", "a", "a"].map(String::from);
        unique_keys(keys.iter_mut());
        assert_eq!(keys, ["a", "b", "a\u{1}2", "a\u{1}3"]);
    }

    #[test]
    fn one_way_to_write_a_character() {
        assert_eq!(normal("e\u{301}\r\nb\rc"), "é\nb\nc");
    }
}
