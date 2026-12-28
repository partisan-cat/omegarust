// SPDX-License-Identifier: GPL-3.0-or-later
//! Term lists of other programs: a CSV, TSV or Excel file whose columns are in any order. What each column is, is
//! guessed from its heading and its cells, and a person can say otherwise. Then the entries go into a term base: new
//! ones, and changes to those that are there.
//!
//! From OmegaQ's Java version (`TermColumnGuesser`, `TermImport`). Here a column can also be a subject, a domain, a
//! client, a project or the definition of one language, and rows with the same ID are one entry.

use std::{
    collections::{HashMap, HashSet},
    path::Path,
    sync::LazyLock,
};

use regex::Regex;

use super::{
    Base, By, Entry, Term,
    entry::{column, key},
    place,
};
use crate::{
    Error, Language, Result,
    formats::{
        Format, Options,
        columns::{fits_better, guess as guess_columns, words},
        headers::{matches, said},
        read_file,
        table::{Grid, Role, Sheet},
    },
};

/// What a column of a term list is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Field {
    Source,
    Target,
    Note,
    SourceDefinition,
    TargetDefinition,
    Id,
    /// For which segments the term is, by their ID.
    OnlyFor,
    Domain,
    Subject,
    Client,
    Project,
    MadeBy,
    MadeOn,
    ChangedBy,
    ChangedOn,
    #[default]
    Ignore,
}

impl Field {
    pub const ALL: [Self; 16] = [
        Self::Source,
        Self::Target,
        Self::Note,
        Self::SourceDefinition,
        Self::TargetDefinition,
        Self::Id,
        Self::OnlyFor,
        Self::Domain,
        Self::Subject,
        Self::Client,
        Self::Project,
        Self::MadeBy,
        Self::MadeOn,
        Self::ChangedBy,
        Self::ChangedOn,
        Self::Ignore,
    ];

    /// Its name among the texts.
    #[must_use]
    pub fn key(self) -> &'static str {
        match self {
            Self::Source => "termlist.source",
            Self::Target => "termlist.target",
            Self::Note => "termlist.note",
            Self::SourceDefinition => "termlist.source_definition",
            Self::TargetDefinition => "termlist.target_definition",
            Self::Id => "termlist.id",
            Self::OnlyFor => "termlist.only_for",
            Self::Domain => "termlist.domain",
            Self::Subject => "termlist.subject",
            Self::Client => "termlist.client",
            Self::Project => "termlist.project",
            Self::MadeBy => "termlist.made_by",
            Self::MadeOn => "termlist.made_on",
            Self::ChangedBy => "termlist.changed_by",
            Self::ChangedOn => "termlist.changed_on",
            Self::Ignore => "termlist.ignore",
        }
    }
}

/// How a sheet is read.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Columns {
    /// The first row has headings.
    pub first_row: bool,
    pub fields: Vec<Field>,
    /// The languages of the terms, where the file says them or they can be told.
    pub languages: [Option<String>; 2],
}

/// What is done when the term base has something like it already.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Rules {
    /// The source term is there with another translation: it is replaced. Otherwise there are two.
    pub replace: bool,
    /// An entry that is there stays as it is. Otherwise it gets the notes and the other data of the file.
    pub keep: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum What {
    New,
    /// It gets notes, dates and the like, or other terms if the ID is the same.
    Updated,
    /// Its translation is another one now.
    Replaced,
    Same,
}

/// What happens to an entry of the file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Change {
    pub what: What,
    /// The place of the entry of the term base that it is for.
    pub at: Option<usize>,
    /// The entry as it will be.
    pub entry: Entry,
}

static DATE: LazyLock<Option<Regex>> = LazyLock::new(|| {
    Regex::new(concat!(
        r"^(?:\d{4}[-./]\d{1,2}[-./]\d{1,2}(?:[ T]\d{1,2}:\d{2}(?::\d{2})?(?:\.\d+)?Z?)?",
        r"|\d{1,2}[-./]\d{1,2}[-./]\d{2,4}(?: \d{1,2}:\d{2}(?::\d{2})?)?|\d{8}T\d{6}Z?)$"
    ))
    .ok()
});

const DEFINITIONS: &str =
    "definition definitions def definición definicion définition definizione definição";
const NOTES: &str = "comment comments note notes description desc remark remarks explanation context info usage example \
                     examples comentario comentarios nota notas descripción descripcion ejemplo";
const IDS: &str = "id ids key identifier entryid conceptid termid";
const MADE_BY: &str = "creator author createdby";
const MADE_ON: &str = "created creation createdon datecreated";
const CHANGED_BY: &str = "modifier editor modifiedby editedby changedby lastmodifiedby";
const CHANGED_ON: &str = "modified lastmodified edited changed updated modification";
const ONLY_FOR: &str =
    "onlyfor platform platforms plataforma plataformas plateforme plattform piattaforma";
/// Data that a term base of ours has no place for, or whose place is another one.
const NOTHING: &str =
    "status image url link forbidden approved gender pos partofspeech case matching number no row";

fn has(words: &HashSet<String>, list: &str) -> bool {
    list.split_whitespace().any(|w| words.contains(w))
}

/// The words of a heading, and each two that are beside each other as one: "Last modified", "Entry_ID".
fn words_of(heading: &str) -> HashSet<String> {
    let mut out = words(heading);
    let mut spaced = String::new();
    let mut before = ' ';
    for c in heading.chars() {
        if before.is_lowercase() && c.is_uppercase() {
            spaced.push(' ');
        }
        spaced.push(c);
        before = c;
    }
    let lower = spaced.to_lowercase();
    let parts: Vec<&str> = lower
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .collect();
    out.extend(parts.windows(2).map(<[&str]>::concat));
    out
}

/// What a heading says, but for the terms themselves. `None`: nothing about these.
fn by_heading(heading: &str, languages: [&str; 2]) -> Option<Field> {
    let words = words_of(heading);
    let by = words.contains("by");
    Some(if has(&words, DEFINITIONS) {
        let rest = heading.split(|c: char| !c.is_alphanumeric());
        let is_one = |w: &str| DEFINITIONS.split_whitespace().any(|d| d == w);
        let rest: Vec<&str> = rest.filter(|w| !is_one(&w.to_lowercase())).collect();
        let rest = rest.join(" ");
        let of = |language: &str| {
            let code = said(&rest, &[language.to_owned()]);
            !language.is_empty() && !code.is_empty() && matches(&code, language)
        };
        if of(languages[0]) {
            Field::SourceDefinition
        } else if of(languages[1]) {
            Field::TargetDefinition
        } else {
            Field::Note
        }
    } else if has(&words, NOTES) {
        Field::Note
    } else if has(&words, ONLY_FOR) {
        Field::OnlyFor
    } else if ["client", "customer", "cliente"]
        .iter()
        .any(|w| words.contains(*w))
    {
        Field::Client
    } else if ["project", "proyecto"].iter().any(|w| words.contains(*w)) {
        Field::Project
    } else if ["domain", "dominio"].iter().any(|w| words.contains(*w)) {
        Field::Domain
    } else if ["subject", "topic", "tema"]
        .iter()
        .any(|w| words.contains(*w))
    {
        Field::Subject
    } else if has(&words, IDS) {
        Field::Id
    } else if has(&words, CHANGED_BY) || (by && has(&words, CHANGED_ON)) {
        Field::ChangedBy
    } else if has(&words, MADE_BY) || (by && has(&words, MADE_ON)) {
        Field::MadeBy
    } else if has(&words, CHANGED_ON) {
        Field::ChangedOn
    } else if has(&words, MADE_ON) {
        Field::MadeOn
    } else if has(&words, NOTHING) {
        Field::Ignore
    } else {
        return None;
    })
}

impl Columns {
    /// What the columns seem to be, for a term base with these languages; empty ones are not known yet.
    #[must_use]
    pub fn guess(sheet: &Sheet, source: &str, target: &str) -> Self {
        let rows = rows_of(sheet, 300);
        let targets: Vec<String> = [target.to_owned()]
            .into_iter()
            .filter(|t| !t.is_empty())
            .collect();
        let texts = guess_columns(&rows, source, &targets);
        let width = texts.columns.len();
        let headings: Vec<Option<Field>> = (0..width)
            .map(|c| {
                let cell = rows.first().and_then(|r| r.get(c)).map_or("", |c| c.trim());
                by_heading(cell, [source, target])
            })
            .collect();
        let full = rows
            .first()
            .map_or(0, |r| r.iter().filter(|c| !c.trim().is_empty()).count());
        let known = (0..width)
            .filter(|&c| headings[c].is_some() || texts.columns[c].heading)
            .count();
        let first_row = rows.len() > 1 && (texts.first_row || known * 2 >= full.max(1));
        let from = usize::from(first_row);
        let cells = |c: usize| -> Vec<&str> {
            let all = rows[from.min(rows.len())..].iter();
            all.filter_map(|r| r.get(c))
                .map(|s| s.trim())
                .filter(|s| !s.is_empty())
                .collect()
        };
        let mut fields = vec![Field::Ignore; width];
        let mut languages: Vec<String> = vec![String::new(); width];
        let mut dates = 0;
        for c in 0..width {
            if let Some(f) = headings[c].filter(|_| first_row) {
                fields[c] = f;
                continue;
            }
            let cells = cells(c);
            let is_date = |s: &&&str| DATE.as_ref().is_some_and(|d| d.is_match(s));
            let g = &texts.columns[c];
            languages[c].clone_from(&g.language);
            if !g.heading
                && !cells.is_empty()
                && cells.iter().filter(is_date).count() * 10 >= cells.len() * 7
            {
                fields[c] = if dates == 0 {
                    Field::MadeOn
                } else {
                    Field::ChangedOn
                };
                dates += 1;
                continue;
            }
            let words: usize = cells.iter().map(|s| s.split_whitespace().count()).sum();
            let long = !g.heading && words > cells.len() * 6;
            fields[c] = match g.role {
                Role::Source | Role::Target | Role::Comment if long => Field::Note,
                Role::Source | Role::Replace => Field::Source,
                Role::Target => Field::Target,
                Role::Id => Field::Id,
                Role::Comment => Field::Note,
                _ => Field::Ignore,
            };
        }
        // one column each; of the others, those that no heading explains may be notes
        let of = |f: Field, fields: &[Field]| fields.iter().position(|x| *x == f);
        if of(Field::Source, &fields).is_none()
            && let Some(c) = of(Field::Target, &fields)
        {
            let others = fields.iter().filter(|f| **f == Field::Target).count();
            if others > 1 {
                fields[c] = Field::Source;
            }
        }
        for one in [Field::Source, Field::Target, Field::Id] {
            let first = of(one, &fields);
            for c in 0..width {
                if fields[c] == one && Some(c) != first {
                    let said = first_row && texts.columns[c].heading;
                    fields[c] = if said || one == Field::Id {
                        Field::Ignore
                    } else {
                        Field::Note
                    };
                }
            }
        }
        // two columns that nothing explains: the texts themselves say which one is in which language
        if let (Some(s), Some(t)) = (of(Field::Source, &fields), of(Field::Target, &fields))
            && !(first_row && (texts.columns[s].heading || texts.columns[t].heading))
            && let Some(a) = fits_better(&cells(s), source, target)
            && let Some(b) = fits_better(&cells(t), source, target)
            && b - a > 0.2
        {
            fields.swap(s, t);
            languages.swap(s, t);
        }
        let language = |f| {
            of(f, &fields)
                .map(|c| languages[c].clone())
                .filter(|l| !l.is_empty())
        };
        let languages = [language(Field::Source), language(Field::Target)];
        Self {
            first_row,
            fields,
            languages,
        }
    }

    /// Whether there are terms of both languages.
    #[must_use]
    pub fn is_enough(&self) -> bool {
        [Field::Source, Field::Target]
            .iter()
            .all(|f| self.fields.contains(f))
    }

    /// The entries of a sheet, and how many of its rows are none: they have no term in one of the languages. Rows with
    /// the same ID are one entry.
    #[must_use]
    pub fn entries(&self, sheet: &Sheet, languages: [&Language; 2]) -> (Vec<Entry>, usize) {
        let mut out: Vec<Entry> = Vec::new();
        let mut by_id: HashMap<String, usize> = HashMap::new();
        let mut none = 0;
        for row in rows_of(sheet, usize::MAX)
            .iter()
            .skip(usize::from(self.first_row))
        {
            let entry = self.entry(row, languages);
            if entry.source.is_empty() || entry.target.is_empty() {
                none += 1;
                continue;
            }
            match by_id.get(&entry.id).filter(|_| !entry.id.is_empty()) {
                Some(&at) => put_in(&mut out[at], &entry),
                None => {
                    by_id.insert(entry.id.clone(), out.len());
                    out.push(entry);
                }
            }
        }
        (out, none)
    }

    fn entry(&self, row: &[&str], languages: [&Language; 2]) -> Entry {
        let mut out = Entry::default();
        let mut notes: Vec<&str> = Vec::new();
        for (field, cell) in self.fields.iter().zip(row) {
            let cell = cell.trim();
            if cell.is_empty() {
                continue;
            }
            let set = |to: &mut String| cell.clone_into(to);
            match field {
                Field::Source => out.source.push(Term::typed(cell)),
                Field::Target => out.target.push(Term::typed(cell)),
                Field::Note => notes.push(cell),
                Field::SourceDefinition => {
                    out.definitions
                        .insert(languages[0].base().to_owned(), cell.to_owned());
                }
                Field::TargetDefinition => {
                    out.definitions
                        .insert(languages[1].base().to_owned(), cell.to_owned());
                }
                Field::Id => set(&mut out.id),
                Field::OnlyFor => set(&mut out.only_for),
                Field::Domain => set(&mut out.domain),
                Field::Subject => set(&mut out.subject),
                Field::Client => set(&mut out.client),
                Field::Project => set(&mut out.project),
                Field::MadeBy => set(&mut out.made_by),
                Field::MadeOn => set(&mut out.made_on),
                Field::ChangedBy => set(&mut out.changed_by),
                Field::ChangedOn => set(&mut out.changed_on),
                Field::Ignore => {}
            }
        }
        // a note may have the rule for the segments in it
        let note = notes.join("; ");
        let rule = place::rule(&note);
        if rule.is_empty() {
            out.note = note;
        } else {
            out.note = place::without_rule(&note);
            if out.only_for.is_empty() {
                out.only_for = rule;
            }
        }
        out
    }
}

/// The rows that have something in them, but for comments ("# ...").
fn rows_of(sheet: &Sheet, most: usize) -> Vec<Vec<&str>> {
    let mut rows = sheet.first_rows(most.saturating_add(20));
    rows.retain(|r| !r.first().is_some_and(|c| c.starts_with("# ")));
    rows.truncate(most);
    rows
}

/// Gives an entry the terms and data that only the other one has.
fn put_in(entry: &mut Entry, other: &Entry) {
    for (own, new) in [
        (&mut entry.source, &other.source),
        (&mut entry.target, &other.target),
    ] {
        for t in new {
            if !own.iter().any(|o| key(&o.text) == key(&t.text)) {
                own.push(t.clone());
            }
        }
    }
    if entry.note.is_empty() {
        entry.note.clone_from(&other.note);
    }
    for (language, text) in &other.definitions {
        let to = entry.definitions.entry(language.clone()).or_default();
        if to.is_empty() {
            to.clone_from(text);
        }
    }
}

/// An entry with what the file says about it. With `terms`, its terms become those of the file.
fn updated(now: &Entry, new: &Entry, terms: bool) -> Entry {
    let mut out = now.clone();
    if terms {
        for (own, new) in [
            (&mut out.source, &new.source),
            (&mut out.target, &new.target),
        ] {
            let was = std::mem::take(own);
            // how a term is found stays, when it is the same term
            let same = |t: &Term| was.iter().find(|w| w.text == t.text).cloned();
            own.extend(new.iter().map(|t| same(t).unwrap_or_else(|| t.clone())));
            // forbidden ones are not in a list of terms
            let gone = was.into_iter().filter(|w| w.matching.is_forbidden());
            let gone: Vec<Term> = gone
                .filter(|w| !own.iter().any(|t| key(&t.text) == key(&w.text)))
                .collect();
            own.extend(gone);
        }
    } else {
        put_in(&mut out, new);
    }
    for (own, new) in [
        (&mut out.id, &new.id),
        (&mut out.note, &new.note),
        (&mut out.only_for, &new.only_for),
        (&mut out.domain, &new.domain),
        (&mut out.subject, &new.subject),
        (&mut out.client, &new.client),
        (&mut out.project, &new.project),
        (&mut out.made_by, &new.made_by),
        (&mut out.made_on, &new.made_on),
    ] {
        if !new.is_empty() {
            own.clone_from(new);
        }
    }
    for (language, text) in &new.definitions {
        out.definitions.insert(language.clone(), text.clone());
    }
    out
}

/// What the entries of a file would do to a term base. Nothing is changed.
#[must_use]
pub fn plan(base: &Base, new: &[Entry], rules: Rules) -> Vec<Change> {
    let mut ids: HashMap<&str, usize> = HashMap::new();
    let mut pairs: HashMap<(String, String, String), usize> = HashMap::new();
    let mut sources: HashMap<(String, String), usize> = HashMap::new();
    let place = |e: &Entry| key(&e.only_for);
    for (i, e) in base.entries.iter().enumerate() {
        if !e.id.is_empty() {
            ids.entry(&e.id).or_insert(i);
        }
        for s in &e.source {
            sources.entry((key(&s.text), place(e))).or_insert(i);
            for t in &e.target {
                let pair = (key(&s.text), key(&t.text), place(e));
                pairs.entry(pair).or_insert(i);
            }
        }
    }
    let mut in_file: HashSet<(String, String, String)> = HashSet::new();
    // each entry of the term base changes once
    let mut changed: HashSet<usize> = HashSet::new();
    let mut out = Vec::new();
    for e in new {
        let of = || {
            let pairs = e
                .source
                .iter()
                .flat_map(|s| e.target.iter().map(move |t| (s, t)));
            pairs.map(|(s, t)| (key(&s.text), key(&t.text), place(e)))
        };
        let by_id = ids.get(e.id.as_str()).copied();
        let at = by_id.or_else(|| of().find_map(|p| pairs.get(&p).copied()));
        let source = || {
            let mut all = e.source.iter();
            all.find_map(|s| sources.get(&(key(&s.text), place(e))).copied())
        };
        let mut twice = true;
        for p in of() {
            twice &= !in_file.insert(p);
        }
        let mut say = |what, at, entry| out.push(Change { what, at, entry });
        if let Some(i) = at {
            let now = &base.entries[i];
            let then = updated(now, e, by_id.is_some());
            if rules.keep || then == *now || !changed.insert(i) {
                say(What::Same, Some(i), now.clone());
            } else {
                say(What::Updated, Some(i), then);
            }
        } else if twice {
            say(What::Same, None, e.clone());
        } else if let Some(i) = source().filter(|i| rules.replace && changed.insert(*i)) {
            let mut then = updated(&base.entries[i], e, false);
            let forbidden = |t: &Term| t.matching.is_forbidden();
            then.target.retain(forbidden);
            then.target.splice(0..0, e.target.iter().cloned());
            say(What::Replaced, Some(i), then);
        } else {
            say(What::New, None, e.clone());
        }
    }
    out
}

/// How many changes there are of each kind: new, updated, with another translation, the same.
#[must_use]
pub fn counts(plan: &[Change]) -> [usize; 4] {
    [What::New, What::Updated, What::Replaced, What::Same]
        .map(|w| plan.iter().filter(|c| c.what == w).count())
}

impl Base {
    /// Does what [`plan`] says. Entries that say nothing about who made them are of the person.
    ///
    /// # Errors
    /// When an entry changed meanwhile or the file cannot be written; then all stay as they are.
    pub fn apply(&mut self, plan: &[Change], by: By<'_>) -> Result<()> {
        let was = self.entries.clone();
        let mut new: Vec<(Option<&Entry>, Entry)> = Vec::new();
        for c in plan {
            let mut e = c.entry.clone();
            match c.what {
                What::Same => continue,
                What::New => {
                    if e.made_by.is_empty() {
                        by.person.clone_into(&mut e.made_by);
                    }
                    if e.made_on.is_empty() {
                        by.at.clone_into(&mut e.made_on);
                    }
                    new.push((None, e));
                }
                What::Updated | What::Replaced => {
                    by.person.clone_into(&mut e.changed_by);
                    by.at.clone_into(&mut e.changed_on);
                    new.push((c.at.and_then(|i| was.get(i)), e));
                }
            }
        }
        let changes: Vec<_> = new.iter().map(|(was, e)| (*was, Some(e))).collect();
        if changes.is_empty() {
            return Ok(());
        }
        self.put(&changes)
    }
}

/// Whether this can be a term list whose columns have to be told: Excel, or a CSV or TSV that is not one of OmegaQ's or
/// OmegaT's own.
///
/// # Errors
/// When the file cannot be read.
pub fn is_list(path: &Path) -> Result<bool> {
    let ending = path.extension().unwrap_or_default().to_string_lossy();
    match ending.to_lowercase().as_str() {
        "xlsx" | "xlsm" => return Ok(true),
        "csv" | "tsv" | "txt" | "tab" | "utf8" => {}
        _ => return Ok(false),
    }
    if read_file(path)?.starts_with(b"# Glossary in tab-separated") {
        return Ok(false);
    }
    let grid = open_list(path)?;
    let Some(sheet) = grid.sheets.first() else {
        return Ok(false);
    };
    let rows = rows_of(sheet, 200);
    // ours say how the terms are matched in columns of their own
    let own = |r: &Vec<&str>| {
        let cell = |i: usize| r.get(i).copied().unwrap_or_default();
        [column::SOURCE_MATCHING, column::TARGET_MATCHING]
            .iter()
            .any(|&c| cell(c).contains('='))
    };
    if rows.iter().any(own) {
        return Ok(false);
    }
    let guessed = Columns::guess(sheet, "", "");
    let plain = [Field::Source, Field::Target, Field::Note];
    let usual = guessed.fields.len() <= 3 && !guessed.first_row;
    Ok(!(usual && guessed.fields.iter().zip(plain).all(|(a, b)| *a == b)))
}

/// The cells of a term list.
///
/// # Errors
/// When the file cannot be read.
pub fn open_list(path: &Path) -> Result<Grid> {
    let bytes = read_file(path)?;
    let ending = path.extension().unwrap_or_default().to_string_lossy();
    let format = match ending.to_lowercase().as_str() {
        "xlsx" | "xlsm" => Format::Excel,
        "csv" | "tsv" | "txt" | "tab" | "utf8" => Format::Csv,
        _ => return Err(Error::new("terms.list_format", &[&path.display()])),
    };
    // a CSV that Excel saved in the old way does not say how it is written
    format.grid(&bytes, &Options::default()).or_else(|e| {
        let old = Options {
            encoding: Some("windows-1252".into()),
            ..Options::default()
        };
        format.grid(&bytes, &old).map_err(|_| e)
    })
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;

    fn list(name: &str, bytes: &[u8]) -> (PathBuf, Sheet) {
        let file = std::env::temp_dir().join(format!("omegaq-list-{}-{name}", std::process::id()));
        std::fs::write(&file, bytes).unwrap();
        let sheet = open_list(&file).unwrap().sheets.remove(0);
        (file, sheet)
    }

    fn langs() -> [Language; 2] {
        ["en-US", "es-ES"].map(|l| l.parse().unwrap())
    }

    #[test]
    fn columns_by_their_headings() {
        use Field::{Id, MadeBy, Note, Source, Target};
        let (file, s) = list(
            "a.csv",
            b"ID;English;Spanish;Notes;Created by\r\n7;Queen;Reina;the ruler of the hive;ana\r\n8;Hive;\"Colmena; nido\";;ana\r\n",
        );
        assert!(is_list(&file).unwrap());
        let c = Columns::guess(&s, "en-US", "es-ES");
        assert!(c.first_row);
        assert_eq!(c.fields, [Id, Source, Target, Note, MadeBy]);
        let [en, es] = langs();
        let (all, none) = c.entries(&s, [&en, &es]);
        assert_eq!((all.len(), none), (2, 0));
        assert_eq!(
            (all[0].id.as_str(), all[0].note.as_str()),
            ("7", "the ruler of the hive")
        );
        assert_eq!(all[1].target[0].text, "Colmena; nido");
        // a new one: the file says the languages
        let c = Columns::guess(&s, "", "");
        assert_eq!(c.languages, [Some("en".to_owned()), Some("es".to_owned())]);
        std::fs::remove_file(&file).unwrap();
    }

    #[test]
    fn the_export_of_another_program() {
        use Field::{
            ChangedBy, ChangedOn, Domain, Id, Ignore, MadeBy, MadeOn, Note, Source,
            SourceDefinition, Subject, Target, TargetDefinition,
        };
        let text = "Entry_ID,Entry_Subject,Entry_Domain,Entry_Created,Entry_Creator,Entry_LastModified,\
                    Entry_Modifier,Entry_Note,English,English_Def,Spanish,Spanish_Def,German\n\
                    1,bees,,2026.05.11 17:24:16,amorales,2026.05.15 10:39:46,amorales,,Queen,ruler,Reina,,K\u{f6}nigin\n\
                    1,bees,,,,,,,,,Abeja reina,,\n\
                    1,bees,,,,,,,Queen,,Abeja reina,,\n";
        let (file, s) = list("b.csv", text.as_bytes());
        let c = Columns::guess(&s, "en-US", "es-ES");
        assert_eq!(
            c.fields,
            [
                Id,
                Subject,
                Domain,
                MadeOn,
                MadeBy,
                ChangedOn,
                ChangedBy,
                Note,
                Source,
                SourceDefinition,
                Target,
                TargetDefinition,
                Ignore
            ]
        );
        let [en, es] = langs();
        let (all, none) = c.entries(&s, [&en, &es]);
        assert_eq!((all.len(), none), (1, 1));
        let e = &all[0];
        assert_eq!(e.definitions["en"], "ruler");
        assert_eq!(
            (e.subject.as_str(), e.changed_by.as_str()),
            ("bees", "amorales")
        );
        let targets: Vec<&str> = e.target.iter().map(|t| t.text.as_str()).collect();
        assert_eq!((e.source.len(), targets), (1, vec!["Reina", "Abeja reina"]));
        std::fs::remove_file(&file).unwrap();
    }

    #[test]
    fn columns_by_their_cells() {
        let terms = [
            ("queen", "reina"),
            ("hive", "colmena"),
            ("drone", "z\u{e1}ngano"),
            ("worker bee", "abeja obrera"),
            ("royal jelly", "jalea real"),
            ("honeycomb", "panal de miel"),
            ("pollen basket", "cesta de polen"),
            ("beekeeper", "apicultor"),
            ("swarm", "enjambre"),
            ("nectar", "n\u{e9}ctar"),
            ("the bees", "las abejas de la colmena"),
        ];
        let mut text = String::new();
        for (i, (en, es)) in terms.iter().enumerate() {
            text += &format!(
                "T-{},{es},{en},2026-10-{},This term is used in the menus of the game and in the help\n",
                100 + i,
                10 + i
            );
        }
        let (file, s) = list("c.csv", text.as_bytes());
        let c = Columns::guess(&s, "en-US", "es-ES");
        assert!(!c.first_row);
        assert_eq!(
            c.fields,
            [
                Field::Id,
                Field::Target,
                Field::Source,
                Field::MadeOn,
                Field::Note
            ]
        );
        std::fs::remove_file(&file).unwrap();
    }

    #[test]
    fn no_headings_and_an_old_encoding() {
        let (file, s) = list(
            "d.csv",
            b"Queen;Reina;ruler\r\nDrone;Z\xe1ngano\r\n;Nada\r\n",
        );
        let mut c = Columns::guess(&s, "en-US", "es-ES");
        assert!(!c.first_row);
        assert_eq!(c.fields, [Field::Source, Field::Target, Field::Note]);
        // that is how a term base looks: nobody has to be asked
        assert!(!is_list(&file).unwrap());
        let [en, es] = langs();
        let (all, none) = c.entries(&s, [&en, &es]);
        assert_eq!((all.len(), none), (2, 1));
        assert_eq!(all[1].target[0].text, "Z\u{e1}ngano");
        c.first_row = true;
        c.fields[2] = Field::Ignore;
        assert_eq!(c.entries(&s, [&en, &es]).0.len(), 1);
        std::fs::remove_file(&file).unwrap();
    }

    #[test]
    fn into_a_term_base() {
        let whats = |p: &[Change]| p.iter().map(|c| c.what).collect::<Vec<_>>();
        use What::{New, Replaced, Same, Updated};
        let base =
            std::env::temp_dir().join(format!("omegaq-list-{}-base.tsv", std::process::id()));
        std::fs::write(
            &base,
            "Queen\tReina\t\tana\t2026-10-01 10:00\nHive\tColmena\nBee\tAbeja\t\t\t\t\t\t\t\t7\n",
        )
        .unwrap();
        let [en, es] = langs();
        let mut b = Base::open(&base, &en, &es).unwrap();
        let (file, s) = list(
            "e.csv",
            "Source,Target,Comment,ID\nQueen,Reina,the ruler,\nHive,Panal,,\nDrone,Z\u{e1}ngano,,\nDrone,Z\u{e1}ngano,,\nHoneybee,Abeja,,7\n"
                .as_bytes(),
        );
        let c = Columns::guess(&s, "en-US", "es-ES");
        let (all, _) = c.entries(&s, [&en, &es]);
        let mut rules = Rules::default();
        assert_eq!(
            whats(&plan(&b, &all, rules)),
            [Updated, New, New, Same, Updated]
        );
        assert_eq!(counts(&plan(&b, &all, rules)), [2, 2, 0, 1]);
        rules.replace = true;
        assert_eq!(
            whats(&plan(&b, &all, rules)),
            [Updated, Replaced, New, Same, Updated]
        );
        rules.keep = true;
        assert_eq!(
            whats(&plan(&b, &all, rules)),
            [Same, Replaced, New, Same, Same]
        );
        rules.keep = false;
        let by = By {
            person: "guido",
            at: "2026-10-19 13:00",
        };
        b.apply(&plan(&b, &all, rules), by).unwrap();
        let b = Base::open(&base, &en, &es).unwrap();
        let told: Vec<String> = b
            .entries
            .iter()
            .map(|e| {
                format!(
                    "{}={} {} {}/{}",
                    e.source[0].text, e.target[0].text, e.note, e.made_by, e.changed_by
                )
            })
            .collect();
        assert_eq!(
            told,
            [
                "Queen=Reina the ruler ana/guido",
                "Hive=Panal  /guido",
                "Honeybee=Abeja  /guido",
                "Drone=Z\u{e1}ngano  guido/"
            ]
        );
        assert_eq!(b.entries[2].id, "7");
        // the same file again changes nothing
        let again = plan(&b, &all, rules);
        assert!(again.iter().all(|c| c.what == Same), "{again:?}");
        for f in [file, base] {
            std::fs::remove_file(f).unwrap();
        }
    }
}
