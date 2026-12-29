// SPDX-License-Identifier: GPL-3.0-or-later
//! A term base is a file: tab-separated (`.tsv`, `.txt`, `.tab`, `.utf8`), CSV, or TBX (`tbx.rs`). Each change reads the file again and puts in only its own lines, so what others wrote meanwhile
//! stays, and so do the file's encoding, its line ends and its comments.

use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    time::SystemTime,
};

use super::{
    entry::{Entry, Line, Term, column as c, key},
    list::merged,
    tbx,
};
use crate::{
    Error, Language, Result,
    files::write_whole,
    forget::Forgotten,
    formats::{encoding::Decoded, xml},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Tabs,
    Commas,
    Tbx,
}

/// The names that a term base can end with.
pub const ENDINGS: [&str; 6] = ["tsv", "txt", "tab", "utf8", "csv", "tbx"];

/// An open term base.
#[derive(Debug)]
pub struct Base {
    pub path: PathBuf,
    kind: Kind,
    pub entries: Vec<Entry>,
    /// The two languages: a TBX may have more.
    languages: [Language; 2],
    stamp: Option<(SystemTime, u64)>,
}

fn stamp(path: &Path) -> Option<(SystemTime, u64)> {
    let m = std::fs::metadata(path).ok()?;
    Some((m.modified().ok()?, m.len()))
}

/// The columns of a line of a CSV, as the Java version cuts them: a quotation mark in quotation marks is written twice.
fn commas(line: &str) -> Vec<String> {
    let mut out = vec![String::new()];
    let mut quoted = false;
    let mut chars = line.chars().peekable();
    while let Some(ch) = chars.next() {
        let last = out.len() - 1;
        match ch {
            '"' if quoted && chars.peek() == Some(&'"') => {
                chars.next();
                out[last].push('"');
            }
            '"' => quoted = !quoted,
            ',' if !quoted => out.push(String::new()),
            ch => out[last].push(ch),
        }
    }
    out
}

/// A line of the file: a term, or something else that stays as it is. The line end is part of it.
struct Read {
    decoded: Decoded,
    lines: Vec<(String, Option<Line>)>,
}

impl Kind {
    fn of(path: &Path) -> Result<Self> {
        let ending = path
            .extension()
            .map(|e| e.to_string_lossy().to_lowercase())
            .unwrap_or_default();
        match ending.as_str() {
            "tsv" | "txt" | "tab" | "utf8" => Ok(Self::Tabs),
            "csv" => Ok(Self::Commas),
            "tbx" => Ok(Self::Tbx),
            _ => Err(Error::new("terms.format", &[&path.display()])),
        }
    }

    fn line(self, text: &str) -> Option<Line> {
        if text.starts_with('#') {
            return None;
        }
        match self {
            Self::Commas => Line::new(commas(text).into_iter()),
            _ => Line::new(text.split('\t').map(str::to_owned)),
        }
    }

    fn written(self, line: &Line) -> String {
        let columns = line.columns();
        if self == Self::Tabs {
            return columns.join("\t");
        }
        let quoted: Vec<String> = columns
            .into_iter()
            .enumerate()
            .map(|(i, s)| {
                if s.contains([',', '"']) || (i == 0 && s.starts_with('#')) {
                    format!("\"{}\"", s.replace('"', "\"\""))
                } else {
                    s
                }
            })
            .collect();
        quoted.join(",")
    }

    fn read(self, path: &Path) -> Result<Read> {
        let bytes =
            std::fs::read(path).map_err(|e| Error::new("file.not_read", &[&path.display(), &e]))?;
        // files of older programs do not say what they are written in
        let decoded = Decoded::new(&bytes, None)
            .or_else(|e| Decoded::new(&bytes, Some("windows-1252")).map_err(|_| e))?;
        let lines = decoded
            .text
            .split_inclusive('\n')
            .map(|l| (l.to_owned(), self.line(l.trim_end_matches(['\r', '\n']))))
            .collect();
        Ok(Read { decoded, lines })
    }
}

/// Puts another name in the place of a person's in a term base, where it says who added and changed the terms. A TBX of
/// somebody else is left as it is: the program makes none.
pub fn forget(path: &Path, of: &Forgotten) -> Result<()> {
    let kind = Kind::of(path)?;
    if kind == Kind::Tbx {
        return Ok(());
    }
    let read = kind.read(path)?;
    let (mut text, mut changed) = (String::new(), false);
    for (line, columns) in read.lines {
        let mut columns =
            columns.filter(|l| [c::MADE_BY, c::CHANGED_BY].iter().any(|i| of.is(&l.0[*i])));
        let Some(columns) = &mut columns else {
            text += &line;
            continue;
        };
        for i in [c::MADE_BY, c::CHANGED_BY] {
            if of.is(&columns.0[i]) {
                columns.0[i].clone_from(&of.instead);
            }
        }
        changed = true;
        text += &kind.written(columns);
        text += &line[line.trim_end_matches(['\r', '\n']).len()..];
    }
    if changed {
        write_whole(path, &read.decoded.encode(&text)?)?;
    }
    Ok(())
}

/// A new ID: the short name of the file and the next number.
fn new_id(path: &Path, lines: &[(String, Option<Line>)]) -> String {
    let name = path.file_stem().unwrap_or_default().to_string_lossy();
    let mut short = String::new();
    for ch in name.to_lowercase().chars() {
        if ch.is_ascii_alphanumeric() {
            short.push(ch);
        } else if !short.is_empty() && !short.ends_with('-') {
            short.push('-');
        }
    }
    let short: String = short.chars().take(8).collect();
    let short = match short.trim_end_matches('-') {
        "" => "tb",
        s => s,
    };
    let highest = lines
        .iter()
        .filter_map(|(_, l)| l.as_ref())
        .filter_map(|l| {
            let n = l.0[c::ID].strip_prefix(short)?.strip_prefix('-')?;
            n.parse::<u32>().ok()
        })
        .max();
    format!("{short}-{}", u64::from(highest.unwrap_or(0)) + 1)
}

/// Who changes a term base, and when, as it is written there.
#[derive(Clone, Copy, Debug)]
pub struct By<'a> {
    pub person: &'a str,
    /// `2026-12-26 14:05`
    pub at: &'a str,
}

impl Base {
    /// Reads a term base. From a TBX come the terms of the two languages.
    ///
    /// # Errors
    /// When it is not a term base or cannot be read.
    pub fn open(path: &Path, source: &Language, target: &Language) -> Result<Self> {
        let kind = Kind::of(path)?;
        let stamp = stamp(path);
        let entries = if kind == Kind::Tbx {
            tbx::read(&xml_file(path)?, source, target)?
        } else {
            let lines: Vec<Line> = kind
                .read(path)?
                .lines
                .into_iter()
                .filter_map(|(_, l)| l)
                .collect();
            Entry::group(&lines).into_iter().map(|(e, _)| e).collect()
        };
        Ok(Self {
            path: path.to_owned(),
            kind,
            entries,
            languages: [source.clone(), target.clone()],
            stamp,
        })
    }

    /// One that is not there yet, with nothing in it. [`Self::create`] makes the file.
    ///
    /// # Errors
    /// When the name is not that of a term base.
    pub fn unwritten(path: &Path, source: &Language, target: &Language) -> Result<Self> {
        Ok(Self {
            path: path.to_owned(),
            kind: Kind::of(path)?,
            entries: Vec::new(),
            languages: [source.clone(), target.clone()],
            stamp: None,
        })
    }

    /// Makes a new, empty one.
    ///
    /// # Errors
    /// When there is such a file already or it cannot be written.
    pub fn create(path: &Path) -> Result<()> {
        let empty = if Kind::of(path)? == Kind::Tbx {
            tbx::EMPTY
        } else {
            "# Glossary in tab-separated format -*- coding: utf-8 -*-\n"
        };
        if path.exists() {
            return Err(Error::new("project.exists", &[&path.display()]));
        }
        write_whole(path, empty.as_bytes())
    }

    /// Whether a file of this name can be a term base.
    #[must_use]
    pub fn is_one(path: &Path) -> bool {
        Kind::of(path).is_ok()
    }

    /// Writes all entries to another file, in the format that its name says. What is in that file now is gone.
    ///
    /// # Errors
    /// When the name is not that of a term base, or the file cannot be written.
    pub fn save_as(&self, path: &Path) -> Result<()> {
        let [source, target] = &self.languages;
        let text = Self::written(&self.entries, [source, target], path)?;
        write_whole(path, text.as_bytes())
    }

    /// What a file with these entries has in it; the name says the format.
    ///
    /// # Errors
    /// When the name is not that of a term base.
    pub fn written(entries: &[Entry], languages: [&Language; 2], path: &Path) -> Result<String> {
        let kind = Kind::of(path)?;
        if kind == Kind::Tbx {
            let empty = Decoded::new(tbx::EMPTY.as_bytes(), None)?;
            return tbx::with_new(&empty, entries, languages, "c");
        }
        let lines = entries.iter().flat_map(Entry::lines);
        let lines = lines.map(|l| kind.written(&l) + "\n");
        let head = "# Glossary in tab-separated format -*- coding: utf-8 -*-\n";
        let head = if kind == Kind::Tabs { head } else { "" };
        Ok(std::iter::once(head.to_owned()).chain(lines).collect())
    }

    /// Whether somebody changed the file since it was read.
    #[must_use]
    pub fn is_old(&self) -> bool {
        stamp(&self.path) != self.stamp
    }

    /// Replaces the lines of entries by those of others; `None` for a new one or for none. All of it, or nothing.
    pub(super) fn put(&mut self, changes: &[(Option<&Entry>, Option<&Entry>)]) -> Result<()> {
        for new in changes.iter().filter_map(|(_, new)| *new) {
            new.check()?;
        }
        if self.kind == Kind::Tbx {
            return self.put_tbx(changes);
        }
        let mut read = self.kind.read(&self.path)?;
        let places: Vec<usize> = (0..read.lines.len())
            .filter(|&i| read.lines[i].1.is_some())
            .collect();
        let terms: Vec<Line> = read.lines.iter().filter_map(|(_, l)| l.clone()).collect();
        let groups = Entry::group(&terms);
        // by their first term, as there can be many
        let mut there: HashMap<&str, Vec<usize>> = HashMap::new();
        for (i, (e, _)) in groups.iter().enumerate().rev() {
            let first = e.source.first().map_or("", |t| t.text.as_str());
            there.entry(first).or_default().push(i);
        }
        let end = if read.lines.iter().any(|(l, _)| l.ends_with("\r\n")) {
            "\r\n"
        } else {
            "\n"
        };
        let id = new_id(&self.path, &read.lines);
        let (letters, number) = id.rsplit_once('-').unwrap_or((&id, "1"));
        let mut number: u64 = number.parse().unwrap_or(1);
        // what comes in the place of a line; nothing: the line goes
        let mut instead: HashMap<usize, String> = HashMap::new();
        let mut added = String::new();
        for (was, new) in changes {
            let mut new_text = String::new();
            if let Some(new) = new {
                let mut new = (*new).clone();
                if new.id.is_empty() {
                    new.id = format!("{letters}-{number}");
                    number += 1;
                }
                for line in new.lines() {
                    new_text += &self.kind.written(&line);
                    new_text += end;
                }
            }
            let Some(was) = was else {
                added += &new_text;
                continue;
            };
            let changed = || Error::new("term.changed", &[]);
            let first = was.source.first().map_or("", |t| t.text.as_str());
            let like = there.get_mut(first).ok_or_else(changed)?;
            let at = like
                .iter()
                .rposition(|&i| groups[i].0 == **was)
                .ok_or_else(changed)?;
            for &line in &groups[like.remove(at)].1 {
                instead.insert(places[line], std::mem::take(&mut new_text));
            }
        }
        let last_goes_on = !added.is_empty() || {
            let last = read.lines.len().checked_sub(1);
            last.is_some_and(|l| instead.contains_key(&l))
        };
        if let Some((last, _)) = read.lines.last_mut()
            && !last.ends_with('\n')
            && last_goes_on
        {
            last.push_str(end);
        }
        let mut text = String::new();
        for (i, (line, _)) in read.lines.iter().enumerate() {
            text += instead.get(&i).unwrap_or(line);
        }
        text += &added;
        write_whole(&self.path, &read.decoded.encode(&text)?)?;
        self.stamp = stamp(&self.path);
        let lines: Vec<Line> = text.lines().filter_map(|l| self.kind.line(l)).collect();
        self.entries = Entry::group(&lines).into_iter().map(|(e, _)| e).collect();
        Ok(())
    }

    fn put_tbx(&mut self, changes: &[(Option<&Entry>, Option<&Entry>)]) -> Result<()> {
        let mut decoded = xml_file(&self.path)?;
        let [source, target] = &self.languages;
        let languages = [source, target];
        let new: Vec<Entry> = changes
            .iter()
            .filter(|(was, _)| was.is_none())
            .filter_map(|(_, new)| new.cloned())
            .collect();
        if !new.is_empty() {
            let letters = new_id(&self.path, &[]);
            let letters = letters.trim_end_matches('1');
            decoded.text = tbx::with_new(&decoded, &new, languages, letters)?;
        }
        for (was, new) in changes {
            if let Some(was) = was {
                decoded.text = tbx::with_changed(&decoded, was, *new, languages)?;
            }
        }
        let bytes = decoded.encode(&decoded.text)?;
        // it must be what is read again next time
        self.entries = tbx::read(&xml::decode(&bytes)?, source, target)?;
        write_whole(&self.path, &bytes)?;
        self.stamp = stamp(&self.path);
        Ok(())
    }

    /// Adds an entry.
    ///
    /// # Errors
    /// When the entry is not complete or the file cannot be written.
    pub fn add(&mut self, entry: &Entry, by: By<'_>) -> Result<()> {
        let new = Entry {
            id: String::new(),
            made_by: by.person.to_owned(),
            made_on: by.at.to_owned(),
            changed_by: String::new(),
            changed_on: String::new(),
            ..entry.clone()
        };
        self.put(&[(None, Some(&new))])
    }

    /// Adds several entries in one go, but for those whose terms it has as a pair already. How many it added.
    ///
    /// # Errors
    /// As [`Self::add`].
    pub fn add_new(&mut self, entries: &[Entry], by: By<'_>) -> Result<usize> {
        let first = |t: &[Term]| t.first().map(|t| t.text.clone()).unwrap_or_default();
        let mut new: Vec<Entry> = Vec::new();
        for entry in entries {
            let (source, target) = (first(&entry.source), first(&entry.target));
            let twice = new.iter().any(|n| {
                key(&first(&n.source)) == key(&source) && key(&first(&n.target)) == key(&target)
            });
            if twice || self.has(&source, &target) {
                continue;
            }
            new.push(Entry {
                id: String::new(),
                made_by: by.person.to_owned(),
                made_on: by.at.to_owned(),
                ..entry.clone()
            });
        }
        if !new.is_empty() {
            let changes: Vec<_> = new.iter().map(|e| (None, Some(e))).collect();
            self.put(&changes)?;
        }
        Ok(new.len())
    }

    /// Changes an entry, if it is still as it was.
    ///
    /// # Errors
    /// When somebody else changed it, the entry is not complete, or the file cannot be written.
    pub fn change(&mut self, was: &Entry, new: &Entry, by: By<'_>) -> Result<()> {
        let new = Entry {
            id: was.id.clone(),
            made_by: was.made_by.clone(),
            made_on: was.made_on.clone(),
            changed_by: by.person.to_owned(),
            changed_on: by.at.to_owned(),
            ..new.clone()
        };
        self.put(&[(Some(was), Some(&new))])
    }

    /// Takes an entry out, if it is still as it was.
    ///
    /// # Errors
    /// When somebody else changed it, or the file cannot be written.
    pub fn remove(&mut self, was: &Entry) -> Result<()> {
        self.put(&[(Some(was), None)])
    }

    /// Takes several entries out, if all are still as they were.
    ///
    /// # Errors
    /// As [`Self::remove`]; then all of them stay.
    pub fn remove_all(&mut self, all: &[Entry]) -> Result<()> {
        let changes: Vec<_> = all.iter().map(|e| (Some(e), None)).collect();
        self.put(&changes)
    }

    /// Adds the entries of another term base that this one does not have: for each, one of its pairs of terms is new.
    /// Who made them, and when, stays. Gives how many.
    ///
    /// # Errors
    /// When an entry is not complete or the file cannot be written.
    pub fn take_in(&mut self, others: &[Entry]) -> Result<usize> {
        let pair = |s: &Term, t: &Term, e: &Entry| (key(&s.text), key(&t.text), key(&e.only_for));
        let mut known: HashSet<(String, String, String)> = HashSet::new();
        let mut is_new = |e: &Entry| {
            let mut new = false;
            for s in &e.source {
                for t in &e.target {
                    new |= known.insert(pair(s, t, e));
                }
            }
            new
        };
        for e in &self.entries {
            is_new(e);
        }
        let new: Vec<Entry> = others
            .iter()
            .filter(|e| e.check().is_ok() && is_new(e))
            .map(|e| Entry {
                id: String::new(),
                ..e.clone()
            })
            .collect();
        if !new.is_empty() {
            let changes: Vec<_> = new.iter().map(|e| (None, Some(e))).collect();
            self.put(&changes)?;
        }
        Ok(new.len())
    }

    /// Makes one entry of each group: the first gets the terms that only the others have (see [`merged`]).
    ///
    /// # Errors
    /// When one of them changed meanwhile, or the file cannot be written; then all stay as they are.
    pub fn merge(&mut self, groups: &[Vec<Entry>], by: By<'_>) -> Result<()> {
        let mut new = Vec::new();
        for group in groups {
            let all: Vec<&Entry> = group.iter().collect();
            let mut one = merged(&all);
            if group.first() != Some(&one) {
                by.person.clone_into(&mut one.changed_by);
                by.at.clone_into(&mut one.changed_on);
            }
            new.push(one);
        }
        let mut changes = Vec::new();
        for (group, new) in groups.iter().zip(&new) {
            for (i, was) in group.iter().enumerate() {
                changes.push((Some(was), (i == 0).then_some(new)));
            }
        }
        self.put(&changes)
    }

    /// The two languages that it was opened for.
    #[must_use]
    pub fn languages(&self) -> [&Language; 2] {
        let [source, target] = &self.languages;
        [source, target]
    }

    /// The entries that have one of the terms of another entry.
    pub fn like<'a>(&'a self, entry: &'a Entry) -> impl Iterator<Item = &'a Entry> {
        self.entries.iter().filter(|e| e.shares(entry))
    }

    /// Whether it has this pair of terms.
    #[must_use]
    pub fn has(&self, source: &str, target: &str) -> bool {
        let (source, target) = (key(source), key(target));
        self.entries.iter().any(|e| {
            e.source.iter().any(|t| key(&t.text) == source)
                && e.target.iter().any(|t| key(&t.text) == target)
        })
    }
}

fn xml_file(path: &Path) -> Result<Decoded> {
    let bytes =
        std::fs::read(path).map_err(|e| Error::new("file.not_read", &[&path.display(), &e]))?;
    xml::decode(&bytes)
}

#[cfg(test)]
mod tests {
    use super::{
        super::list::{Filter, Show},
        *,
    };

    const BY: By<'_> = By {
        person: "Ana",
        at: "2026-12-26 10:00",
    };

    fn open(path: &Path) -> Base {
        Base::open(path, &"en".parse().unwrap(), &"es-AR".parse().unwrap()).unwrap()
    }

    fn file(name: &str, bytes: &[u8]) -> PathBuf {
        let folder = std::env::temp_dir().join(format!("omegaq-terms-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let path = folder.join(name);
        std::fs::write(&path, bytes).unwrap();
        path
    }

    #[test]
    fn only_its_own_lines_change() {
        let was = "\u{FEFF}# mine\r\nsword\tespada\r\n\r\nbow\tarco\tnot a tie\tBob\r\nx\r\nshield\tescudo";
        let path = file("a.tsv", was.as_bytes());
        let mut base = open(&path);
        assert_eq!(base.entries.len(), 3);
        let bow = base.entries[1].clone();
        assert_eq!(
            (bow.note.as_str(), bow.made_by.as_str()),
            ("not a tie", "Bob")
        );
        let mut new = bow.clone();
        new.target.push(Term::typed("lazo"));
        base.change(&bow, &new, BY).unwrap();
        let mut entry = Entry::default();
        entry.source.push(Term::typed("helmet"));
        assert_eq!(base.add(&entry, BY).unwrap_err().key, "term.both_sides");
        entry.target.push(Term::typed("casco"));
        base.add(&entry, BY).unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        assert_eq!(
            text,
            "\u{FEFF}# mine\r\nsword\tespada\r\n\r\n\
             bow\tarco\tnot a tie\tBob\t\tAna\t2026-12-26 10:00\t\t\ta-1\r\n\
             bow\tlazo\tnot a tie\tBob\t\tAna\t2026-12-26 10:00\t\tmatch=prefix\ta-1\r\n\
             x\r\nshield\tescudo\r\n\
             helmet\tcasco\t\tAna\t2026-12-26 10:00\t\t\tmatch=prefix\tmatch=prefix\ta-2\r\n"
        );
        // it is not as it was any more
        assert_eq!(base.change(&bow, &new, BY).unwrap_err().key, "term.changed");
        let now = base.entries[1].clone();
        assert_eq!(base.like(&now).count(), 1);
        base.remove(&now).unwrap();
        assert!(!std::fs::read_to_string(&path).unwrap().contains("bow"));
        assert!(base.has("Sword", "ESPADA") && !base.is_old());
        std::fs::write(&path, "a\tb\nc\td\n").unwrap();
        assert!(base.is_old());
    }

    #[test]
    fn many_at_once() {
        let was =
            "# mine\nbow\tarco\nsword\tespada\n\nbow\tarco\tof wood\nbow\tlazo\nshield\tescudo";
        let path = file("many.tsv", was.as_bytes());
        let mut base = open(&path);
        let list = |base: &Base, show: Show| {
            let f = Filter {
                show,
                ..Filter::default()
            };
            f.list(&base.entries)
        };
        let twice = list(&base, Show::Duplicates);
        assert_eq!(twice.len(), 2);
        assert!(!twice[0].with_above && twice[1].with_above);
        assert_eq!(list(&base, Show::Different).len(), 3);
        // the lines of others stay where they are
        let group = vec![base.entries[0].clone(), base.entries[2].clone()];
        base.merge(&[group], BY).unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.starts_with("# mine\nbow\tarco\tof wood\t\t\tAna\t"));
        assert_eq!(text.matches("bow").count(), 2);
        assert!(text.contains("\nsword\tespada\n\nbow\tlazo\nshield\tescudo"));
        let gone = [base.entries[3].clone(), base.entries[1].clone()];
        // one that is not there: nothing happens
        let odd = Entry::default();
        assert!(base.remove_all(&[gone[0].clone(), odd]).is_err() && base.has("shield", "escudo"));
        base.remove_all(&gone).unwrap();
        assert_eq!(base.entries.len(), 2);
        let from = file("more.csv", b"Bow,Arco\nhelmet,casco\nhelmet,casco,again\n");
        let more = open(&from);
        assert_eq!(base.take_in(&more.entries).unwrap(), 1);
        assert!(base.has("helmet", "casco"));

        let tbx = file("many.tbx", tbx::EMPTY.as_bytes());
        let mut base = open(&tbx);
        assert_eq!(base.take_in(&more.entries).unwrap(), 2);
        let all = base.entries.clone();
        base.remove_all(&all[..1]).unwrap();
        assert!(!base.has("bow", "arco") && base.has("helmet", "casco"));
        assert_eq!(merged(&[]), Entry::default());
    }

    #[test]
    fn commas_and_old_encodings() {
        let path = file("b.csv", b"\"a, b\",\"dice \"\"s\xED\"\"\",note\n");
        let mut base = open(&path);
        assert_eq!(base.entries[0].source[0].text, "a, b");
        assert_eq!(base.entries[0].target[0].text, "dice \"sí\"");
        let was = base.entries[0].clone();
        base.change(&was, &was.clone(), BY).unwrap();
        let bytes = std::fs::read(&path).unwrap();
        assert!(bytes.starts_with(b"\"a, b\",\"dice \"\"s\xED\"\"\",note,,,Ana,"));
        // it cannot be written in this file
        let mut odd = was.clone();
        odd.target[0].text = "剣".into();
        assert!(base.change(&base.entries[0].clone(), &odd, BY).is_err());
        assert_eq!(std::fs::read(&path).unwrap(), bytes);
    }

    #[test]
    fn tbx_of_both_versions() {
        let old = "<?xml version='1.0'?><martif><text><body><termEntry id='c1'><descrip type='definition'>A weapon</descrip>\
            <langSet xml:lang='en-US'><tig><term>sword</term></tig></langSet>\
            <langSet xml:lang='es'><ntig><termGrp><term>espada</term></termGrp></ntig><tig><term>sable</term>\
            <termNote type='administrativeStatus'>deprecatedTerm-admn-sts</termNote></tig></langSet></termEntry>\
            <termEntry><langSet xml:lang='de'><tig><term>Haus</term></tig></langSet></termEntry></body></text></martif>";
        let base = open(&file("c.tbx", old.as_bytes()));
        assert_eq!(base.entries.len(), 1);
        let e = &base.entries[0];
        assert_eq!(e.target[0].text, "espada");
        assert!(e.target[1].matching.is_forbidden() && !e.target[0].matching.is_forbidden());
        assert_eq!(e.definitions["en"], "A weapon");
        let new = "<tbx><text><body><conceptEntry id='1'><langSec xml:lang='en'><termSec><term>bow</term></termSec></langSec>\
            <langSec xml:lang='es-AR'><termSec><term>arco</term></termSec></langSec></conceptEntry></body></text></tbx>";
        let base = open(&file("d.tbx", new.as_bytes()));
        assert!(base.has("bow", "arco"));
    }
}
