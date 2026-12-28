// SPDX-License-Identifier: GPL-3.0-or-later
//! Files to translate: what is read from them, and how a translation goes back in.
//!
//! A format reads a file into [`Unit`]s, and writes the changed ones into **the file's own bytes**. What nobody
//! translated stays as it was, to the last byte.

mod android;
mod charts;
pub(crate) mod columns;
pub mod detect;
pub mod encoding;
pub mod fields;
pub mod foreign;
pub mod forms;
pub(crate) mod headers;
mod html;
pub mod icu;
mod inline;
mod inside;
mod json;
pub mod marks;
mod memoq;
pub mod moved;
mod office;
pub(crate) mod package;
mod phrase;
pub mod pictures;
mod plain;
pub mod po;
mod properties;
mod ready;
mod records;
mod resx;
mod runs;
pub(crate) mod sheets;
mod styles;
pub mod table;
pub(crate) mod tree;
pub mod xliff;
mod xliff2;
pub(crate) mod xml;
mod yaml;

use std::{collections::HashMap, ops::Range, path::Path};

use fields::{Field, Fields, Walk};
use table::{Grid, Table};

use serde::{Deserialize, Serialize};
use unicode_normalization::{UnicodeNormalization, is_nfc};

pub use marks::{Mark, MarkKind, Rule};

use encoding::Decoded;

use crate::{Error, Face, Language, Result, Text, limits::Room, segmentation::Pattern};

/// The formats this version reads.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Format {
    /// GNU gettext.
    Po,
    /// XLIFF 1.0 to 2.2.
    Xliff,
    /// memoQ's bilingual files.
    Memoq,
    /// Those of Phrase TMS (Memsource).
    Phrase,
    /// JSON, also with comments, and Flutter's ARB.
    Json,
    /// XML made of records.
    Xml,
    /// Android's `strings.xml`.
    Android,
    /// The resources of .NET.
    Resx,
    /// Java properties.
    Properties,
    Yaml,
    /// Plain text.
    Text,
    /// Web pages.
    Html,
    /// Word documents.
    Word,
    /// PowerPoint presentations.
    PowerPoint,
    /// Excel: a table with a column for each language, or a document.
    Excel,
    /// Tables in plain text: CSV and TSV.
    Csv,
}

/// How a document is read. Kept with it, since writing it back needs the same reading.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Options {
    /// PO: the header (project, dates, plural forms) is a segment, as in the Java version.
    pub po_header: bool,
    /// PO: the ids are names ("menu.open") and the translations are the texts to translate. Nothing sets it by itself:
    /// a `msgid` is the source text unless a person says otherwise.
    pub po_names: bool,
    /// What stays as it is in the texts, whatever the format says.
    pub marks: Vec<Mark>,
    /// The encoding of a file that does not say it: plain text, properties.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub encoding: Option<String>,
    /// JSON and XML: what each field is. Guessed if it is not here.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fields: Option<Fields>,
    /// Excel and CSV: what each column is. Without it, an Excel file is a document.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub table: Option<Table>,
    /// Excel: a document, also if it looks like a table with a column for each language.
    pub whole_file: bool,
    /// Plain text: every line is a paragraph; without it, an empty line ends one.
    pub each_line: bool,
    /// A line break in a text is a tag, and does not start a new segment.
    pub breaks_as_tags: bool,
    /// Each plural or gender form of a message in ICU's way is a text of its own. A document that came in before this
    /// was possible does not have it.
    pub forms: bool,
}

/// The fields of a file, to choose what each one is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FieldList {
    /// What can be a record, the most frequent first.
    pub records: Vec<String>,
    pub record: Option<String>,
    pub fields: Vec<Field>,
    /// Texts of the file that are in no record.
    pub left_out: Vec<Field>,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            po_header: true,
            po_names: false,
            marks: Vec::new(),
            encoding: None,
            fields: None,
            table: None,
            whole_file: false,
            each_line: false,
            breaks_as_tags: false,
            forms: false,
        }
    }
}

impl Options {
    /// The rules of what becomes a tag.
    pub(crate) fn rules(&self) -> Result<Vec<Rule>> {
        let mut rules = marks::compile(&self.marks)?;
        if self.breaks_as_tags {
            // after the others: a placeholder may have line breaks in it
            rules.push(Rule {
                pattern: Pattern::new("\\n")?,
                kind: MarkKind::Alone,
            });
        }
        Ok(rules)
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
    /// A file with several languages has a translation into each; `None` is the only one of the project.
    pub targets: Vec<(Option<Language>, Text)>,
    /// The file marks its translation as a guess.
    pub fuzzy: bool,
    /// The source the translation was made for, when the file says that it has changed since.
    pub previous: Option<String>,
    pub notes: Vec<Note>,
    /// The most characters the translation may have.
    pub max_length: Option<u32>,
    /// Its text style and its width in pixels, if the file says them.
    pub room: Room,
    /// Always one segment, whatever the sentence rules say.
    pub whole: bool,
    /// Segments the file already cut; they are not cut again.
    pub parts: Vec<Part>,
    /// How far the file says that its translation is confirmed: 0 nobody, 1 the translator, 2 and 3 the reviewers.
    pub level: u8,
    /// Who confirmed it, as the file says.
    pub by: String,
    /// How all of its text looks: a heading may be bold. What looks different has tags.
    pub face: Face,
    /// Its parts are forms of one message, and only one of them is ever shown: XLIFF 2.2 says so.
    pub cases: Option<Cases>,
}

/// What decides which of a unit's parts is shown.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Cases {
    /// `plural`, `ordinal`, `gender` or `select`, and what it asks for: `file_count`.
    pub switch: Vec<(String, String)>,
    /// For each part, the value of each switch.
    pub parts: Vec<Vec<String>>,
}

impl Unit {
    fn mark(&mut self, rules: &[Rule]) {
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
        let others = self.targets.iter_mut().map(|(_, t)| t);
        for target in targets.chain(&mut self.target).chain(others) {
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
    /// Who confirmed it last.
    pub by: String,
    /// Forms that the unit does not have, by the values of its switches ([`Unit::cases`]).
    pub more: Vec<(Vec<String>, Text)>,
}

impl Change {
    /// A whole translation that nobody has confirmed.
    #[must_use]
    pub fn of(text: Text) -> Self {
        Self {
            parts: vec![Some(text)],
            complete: true,
            level: 0,
            by: String::new(),
            more: Vec::new(),
        }
    }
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
    pub const ALL: [Self; 16] = [
        Self::Po,
        Self::Xliff,
        Self::Memoq,
        Self::Phrase,
        Self::Json,
        Self::Xml,
        Self::Android,
        Self::Resx,
        Self::Properties,
        Self::Yaml,
        Self::Text,
        Self::Html,
        Self::Word,
        Self::PowerPoint,
        Self::Excel,
        Self::Csv,
    ];

    /// The format of a file, by its name and what it starts with.
    #[must_use]
    pub fn of(path: &Path, bytes: &[u8]) -> Option<Self> {
        let ext = path.extension()?.to_str()?.to_ascii_lowercase();
        let start = || {
            let start = &bytes[..bytes.len().min(16384)];
            String::from_utf8_lossy(start).replace('\0', "")
        };
        let xliff = |start: &str| {
            if memoq::looks_like(start) {
                Self::Memoq
            } else if phrase::looks_like(start) {
                Self::Phrase
            } else {
                Self::Xliff
            }
        };
        Some(match ext.as_str() {
            "po" | "pot" => Self::Po,
            "xlf" | "xliff" => xliff(&start()),
            "mqxliff" | "mqxlz" => Self::Memoq,
            "mxliff" => Self::Phrase,
            // the name of many things
            "xml" => {
                let start = start();
                match xml::first_element(&start)? {
                    "xliff" => xliff(&start),
                    first if android::looks_like(first) => Self::Android,
                    _ => Self::Xml,
                }
            }
            "json" | "arb" | "json5" | "jsonc" => Self::Json,
            "resx" | "resw" => Self::Resx,
            "properties" => Self::Properties,
            "yml" | "yaml" => Self::Yaml,
            "txt" | "text" => Self::Text,
            "html" | "htm" | "xhtml" | "xht" => Self::Html,
            "docx" | "docm" | "dotx" => Self::Word,
            "pptx" | "pptm" | "potx" | "ppsx" => Self::PowerPoint,
            "xlsx" | "xlsm" | "xltx" => Self::Excel,
            "csv" | "tsv" => Self::Csv,
            _ => return None,
        })
    }

    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Po => "po",
            Self::Xliff => "xliff",
            Self::Memoq => "memoq",
            Self::Phrase => "phrase",
            Self::Json => "json",
            Self::Xml => "xml",
            Self::Android => "android",
            Self::Resx => "resx",
            Self::Properties => "properties",
            Self::Yaml => "yaml",
            Self::Text => "text",
            Self::Html => "html",
            Self::Word => "word",
            Self::PowerPoint => "powerpoint",
            Self::Excel => "excel",
            Self::Csv => "csv",
        }
    }

    /// # Errors
    /// When the name is not one that [`Self::name`] gives.
    pub fn from_name(name: &str) -> Result<Self> {
        Self::ALL
            .into_iter()
            .find(|f| f.name() == name)
            .ok_or_else(|| Error::new("format.unknown", &[&name]))
    }

    /// Whether the file says how far each translation is confirmed.
    #[must_use]
    pub fn has_levels(self) -> bool {
        matches!(self, Self::Memoq | Self::Phrase)
    }

    /// Whether a translation can have bold and the like where the source has none.
    #[must_use]
    pub fn has_faces(self, options: &Options) -> bool {
        matches!(
            self,
            Self::Word | Self::PowerPoint | Self::Excel | Self::Html
        ) && options.table.is_none()
    }

    /// Reads a file.
    ///
    /// # Errors
    /// When the file is not what its name says.
    pub fn read(self, bytes: &[u8], options: &Options) -> Result<Contents> {
        let rules = options.rules()?;
        let mut contents = self.read_whole(bytes, options)?;
        if options.forms {
            let plain = self.has_plain_apostrophes(bytes, &contents.units);
            contents.units = forms::cut(contents.units, plain);
        }
        if !rules.is_empty() {
            let units = contents.units.iter_mut();
            units
                .filter(|u| !is_header(&u.key))
                .for_each(|u| u.mark(&rules));
        }
        Ok(contents)
    }

    /// Whether these are the texts of Flutter's ARB, where an apostrophe is a character like others.
    fn has_plain_apostrophes(self, bytes: &[u8], units: &[Unit]) -> bool {
        let metadata = || bytes.windows(2).any(|w| w == b"\"@");
        forms::are_plain(units, self == Self::Json && metadata())
    }

    /// The file with its messages whole and nothing marked.
    fn read_whole(self, bytes: &[u8], options: &Options) -> Result<Contents> {
        let one_language = |units| {
            Ok(Contents {
                units,
                ..Contents::default()
            })
        };
        match self {
            Self::Po => po::read(bytes, options),
            Self::Xliff => xliff::read(bytes),
            Self::Memoq => memoq::read(bytes),
            Self::Phrase => phrase::read(bytes),
            Self::Json | Self::Xml => {
                let (_, walk) = self.walk(bytes)?;
                let fields = options.fields.clone();
                let fields = fields.unwrap_or_else(|| fields::guess(&walk));
                let units = fields::units(&walk, &fields).into_iter();
                one_language(units.map(|(u, _)| u).collect())
            }
            Self::Android => android::read(bytes).and_then(one_language),
            Self::Resx => resx::read(bytes).and_then(one_language),
            Self::Properties => properties::read(bytes, options).and_then(one_language),
            Self::Yaml => yaml::read(bytes, options).and_then(one_language),
            Self::Text => plain::read(bytes, options).and_then(one_language),
            Self::Html => html::read(bytes, options).map(|(units, source_language)| Contents {
                units,
                source_language,
                target_language: None,
            }),
            Self::Csv | Self::Excel if options.table.is_some() => {
                let table = options.table.clone().unwrap_or_default();
                Ok(table::read(&table::grid(self, bytes, options)?, &table))
            }
            Self::Word | Self::PowerPoint | Self::Excel => {
                office::read(bytes, self).and_then(one_language)
            }
            Self::Csv => Err(Error::new("table.none", &[])),
        }
    }

    fn walk(self, bytes: &[u8]) -> Result<(Decoded, Walk)> {
        if self == Self::Json {
            let file = Decoded::new(bytes, None)?;
            let walk = json::walk(&file.text)?;
            Ok((file, walk))
        } else {
            let file = xml::decode(bytes)?;
            let walk = records::walk(&file.text)?;
            Ok((file, walk))
        }
    }

    /// The options with everything in them that is guessed from the file, so that it is always read the same way.
    ///
    /// # Errors
    /// As [`Self::read`].
    pub fn settled(
        self,
        bytes: &[u8],
        options: &Options,
        source: &Language,
        targets: &[Language],
    ) -> Result<Options> {
        let mut options = options.clone();
        if matches!(self, Self::Text | Self::Csv)
            && options.encoding.is_none()
            && Decoded::new(bytes, None).is_err()
        {
            // what Windows writes when nobody says otherwise
            options.encoding = Some("windows-1252".into());
        }
        if matches!(self, Self::Excel | Self::Csv) && options.table.is_none() && !options.whole_file
        {
            let (table, likely) = Table::guess(&self.grid(bytes, &options)?, source, targets);
            options.table = (self == Self::Csv || likely).then_some(table);
        }
        if matches!(self, Self::Json | Self::Xml) && options.fields.is_none() {
            options.fields = Some(fields::guess(&self.walk(bytes)?.1));
        }
        Ok(options)
    }

    /// The fields of a JSON or XML file, with what they are in these options or are guessed to be; `None` for other
    /// formats.
    ///
    /// # Errors
    /// As [`Self::read`].
    pub fn fields(self, bytes: &[u8], options: &Options) -> Result<Option<FieldList>> {
        if !matches!(self, Self::Json | Self::Xml) {
            return Ok(None);
        }
        let (_, walk) = self.walk(bytes)?;
        let fields = options.fields.clone();
        let fields = fields.unwrap_or_else(|| fields::guess(&walk));
        Ok(Some(FieldList {
            records: fields::records(&walk),
            fields: fields::list(&walk, &fields),
            left_out: fields::left_out(&walk, &fields),
            record: fields.record,
        }))
    }

    /// What the columns of a table seem to be, also if it looks like a document.
    ///
    /// # Errors
    /// As [`Self::read`].
    pub fn table(
        self,
        bytes: &[u8],
        options: &Options,
        source: &Language,
        targets: &[Language],
    ) -> Result<Table> {
        Ok(Table::guess(&self.grid(bytes, options)?, source, targets).0)
    }

    /// Whether a file read like this has a place for each language, so that one file can hold all of them.
    #[must_use]
    pub fn holds_all(self, options: &Options) -> bool {
        let replaces = |t: &Table| {
            let mut columns = t
                .sheets
                .iter()
                .filter(|s| s.translate)
                .flat_map(|s| &s.columns);
            columns.any(|c| c.role == table::Role::Replace)
        };
        matches!(self, Self::Excel | Self::Csv)
            && options.table.as_ref().is_some_and(|t| !replaces(t))
    }

    /// The cells of a table, to choose what each column is.
    ///
    /// # Errors
    /// As [`Self::read`].
    pub fn grid(self, bytes: &[u8], options: &Options) -> Result<Grid> {
        table::grid(self, bytes, options)
    }

    /// How a new version of a table is read, when the old one was read by these options: its columns and sheets may be
    /// somewhere else now. And what is different.
    ///
    /// # Errors
    /// As [`Self::read`].
    pub fn follow(
        self,
        old: &[u8],
        new: &[u8],
        options: &Options,
    ) -> Result<(Options, Vec<moved::Finding>)> {
        let mut options = options.clone();
        let Some(table) = &options.table else {
            return Ok((options, Vec::new()));
        };
        let old = self.grid(old, &options)?;
        // the separator may be another one
        let loose = Options {
            table: Some(Table {
                separator: None,
                ..table.clone()
            }),
            ..options.clone()
        };
        let read = if self == Self::Csv { &loose } else { &options };
        let (table, said) = moved::follow(table, &old, &self.grid(new, read)?);
        options.table = Some(Table {
            separator: None,
            ..table
        });
        Ok((options, said))
    }

    /// What the fields seem to be when a person says what a record is.
    ///
    /// # Errors
    /// As [`Self::read`].
    pub fn fields_for(self, bytes: &[u8], record: Option<&str>) -> Result<Fields> {
        Ok(fields::guess_for(&self.walk(bytes)?.1, record))
    }

    /// Which plural forms the file has once translated into a language, as [`forms::is_shown`] reads it; `None` when it
    /// has no such thing. `header` is the translation of the file's header, if it has one.
    ///
    /// # Errors
    /// As [`Self::read`].
    pub fn plural_forms(
        self,
        bytes: &[u8],
        options: &Options,
        header: Option<&str>,
        target: &Language,
    ) -> Result<Option<u32>> {
        let gettext = match self {
            Self::Po => Some(po::plural_forms(bytes, header, target)?),
            _ => None,
        };
        if !options.forms {
            return Ok(gettext.map(u32::from));
        }
        let units = self.read_whole(bytes, options)?.units;
        let plain = self.has_plain_apostrophes(bytes, &units);
        Ok(Some(forms::shown(&units, plain, target, gettext)))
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
        let whole;
        let changes = if options.forms {
            let units = self.read_whole(bytes, options)?.units;
            let plain = self.has_plain_apostrophes(bytes, &units);
            whole = forms::joined(&units, plain, target, changes)?;
            &*whole
        } else {
            changes
        };
        match self {
            Self::Po => po::write(bytes, options, target, changes),
            Self::Xliff => xliff::write(bytes, target, changes),
            Self::Memoq => memoq::write(bytes, changes),
            Self::Phrase => phrase::write(bytes, changes),
            Self::Json | Self::Xml => {
                let (file, walk) = self.walk(bytes)?;
                let fields = options.fields.clone();
                let fields = fields.unwrap_or_else(|| fields::guess(&walk));
                let put = if self == Self::Json {
                    json::put
                } else {
                    records::put
                };
                let text = fields::write(&file.text, &walk, &fields, changes, |v, new| {
                    put(&file, v, new)
                });
                file.encode(&text)
            }
            Self::Android => android::write(bytes, changes),
            Self::Resx => resx::write(bytes, changes),
            Self::Properties => properties::write(bytes, options, changes),
            Self::Yaml => yaml::write(bytes, changes),
            Self::Text => plain::write(bytes, options, changes),
            Self::Html => html::write(bytes, options, target, changes),
            Self::Csv | Self::Excel if options.table.is_some() => {
                table::write(self, bytes, options, target, changes)
            }
            Self::Csv => Err(Error::new("table.none", &[])),
            Self::Word | Self::PowerPoint | Self::Excel => {
                office::write(bytes, self, target, changes)
            }
        }
    }
}

/// The time as memoQ writes it: `2026-12-25T18:00:00Z`.
fn stamp() -> String {
    let seconds = crate::project::now() / 1000;
    let (days, rest) = (seconds.div_euclid(86400), seconds.rem_euclid(86400));
    // Howard Hinnant's days-to-civil
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    let (h, m, s) = (rest / 3600, rest / 60 % 60, rest % 60);
    format!("{year:04}-{month:02}-{day:02}T{h:02}:{m:02}:{s:02}Z")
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

    /// The file with these translations for its units, in order.
    pub fn fill(format: Format, bytes: &[u8], to: &[&str]) -> Vec<u8> {
        let options = Options::default();
        let units = format.read(bytes, &options).unwrap().units;
        assert_eq!(units.len(), to.len());
        let changes = units
            .iter()
            .zip(to)
            .map(|(u, t)| (u.key.clone(), Change::of(Text::from_spelled(t, &u.source))))
            .collect();
        format
            .write(bytes, &options, &"es".parse().unwrap(), &changes)
            .unwrap()
    }

    #[test]
    fn a_time_as_memoq_writes_it() {
        let now = stamp();
        assert!(
            now.starts_with("20") && now.len() == 20 && now.ends_with('Z'),
            "{now}"
        );
    }

    #[test]
    fn formats_by_name_and_contents() {
        let of = |name: &str, bytes: &[u8]| Format::of(Path::new(name), bytes);
        assert_eq!(of("a/ES.PO", b""), Some(Format::Po));
        assert_eq!(of("a.xliff", b""), Some(Format::Xliff));
        assert_eq!(
            of("a.xml", b"<?xml version='1.0'?>\n<xliff version='1.2'>"),
            Some(Format::Xliff)
        );
        assert_eq!(of("a.xml", b"<resources/>"), Some(Format::Android));
        assert_eq!(of("a.xml", b"<!-- x --><Texts/>"), Some(Format::Xml));
        assert_eq!(of("a.xml", b"nothing"), None);
        assert_eq!(of("a.exe", b"MZ"), None);
        assert_eq!(
            of("a.xlf", b"<xliff xmlns:mq=\"MQXliff\">"),
            Some(Format::Memoq)
        );
        assert_eq!(of("po", b""), None);
        for f in Format::ALL {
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
