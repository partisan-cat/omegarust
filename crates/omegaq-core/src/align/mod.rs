// SPDX-License-Identifier: GPL-3.0-or-later
//! Alignment: an old document and its translation, two files, become pairs of segments for a TM.
//!
//! The pairs are found by the lengths of the sentences (W. Gale and K. Church, 1993), helped by the numbers in them
//! as in the Java version, and then by their words ([`pairs`]). New here besides: sentences of different paragraphs are
//! seldom joined, and texts that have a name in both files, as in string files, are paired by their names.

mod pairs;

use std::{
    collections::{HashMap, HashSet},
    ops::Range,
    path::Path,
};

use pairs::align;

use crate::{
    Error, Language, Result, Text,
    files::csv_cell,
    formats::{self, Format, Options, Unit, is_header},
    project::cut_source,
    segmentation::{RulesFile, srx},
    tm::memory::{Context, Entry, Memory, Put},
};

/// Pairs with a lower confidence, and those that are not one with one, are to be looked at.
const SURE: u8 = 40;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Source,
    Target,
}

/// A sentence of one of the files.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Piece {
    pub text: Text,
    /// Which paragraph it is of, from 0.
    pub paragraph: usize,
    /// The name the file gives it, if any.
    pub name: String,
    /// What tells it from every other one of the file; empty in a document without names.
    key: String,
}

/// Some sentences of the source, and those that translate them; one side can have none.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    pub source: Range<usize>,
    pub target: Range<usize>,
    /// 0 to 100.
    pub confidence: u8,
    /// To be looked at.
    pub doubtful: bool,
    /// It goes to the TM.
    pub take: bool,
    /// The translation as somebody changed it here.
    pub written: Option<Text>,
}

/// Two files, paired. Each row has the sentences that come after those of the row before.
#[derive(Clone, Debug)]
pub struct Alignment {
    pub languages: [Language; 2],
    /// The names of the files.
    pub names: [String; 2],
    sources: Vec<Piece>,
    targets: Vec<Piece>,
    pub rows: Vec<Row>,
    /// Paired by the names of the texts, not by their lengths.
    pub by_name: bool,
}

/// What went to a TM.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Written {
    pub added: usize,
    pub replaced: usize,
    /// The TM had them already, or something newer.
    pub same: usize,
}

/// The sentences of a file. A file with both languages gives those of the side that is asked.
///
/// # Errors
/// When the file cannot be read, or it is of no kind that is known.
pub fn read(
    path: &Path,
    languages: [&Language; 2],
    side: Side,
    sentences: bool,
) -> Result<Vec<Piece>> {
    let bytes = formats::read_file(path)?;
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let format = Format::of(path, &bytes).ok_or_else(|| Error::new("document.format", &[&name]))?;
    let [source, target] = languages;
    let language = if side == Side::Source { source } else { target };
    let options = format.settled(
        &bytes,
        &Options::default(),
        source,
        std::slice::from_ref(target),
    )?;
    let contents = format.read(&bytes, &options)?;
    let rules = sentences
        .then(|| RulesFile::read(srx::DEFAULT)?.for_language(language))
        .transpose()?;
    let named = !matches!(
        format,
        Format::Word | Format::PowerPoint | Format::Html | Format::Text
    ) && !(format == Format::Excel && options.table.is_none());
    let units = contents.units.iter().filter(|u| !is_header(&u.key));
    let both = units.clone().any(|u| translation(u, target).is_some());
    let mut out = Vec::new();
    for (paragraph, unit) in units.enumerate() {
        let of_side = match side {
            Side::Target if both => match translation(unit, target) {
                Some(text) => Unit {
                    source: text.clone(),
                    whole: unit.whole,
                    ..Unit::default()
                },
                None => continue,
            },
            _ => unit.clone(),
        };
        let name = if unit.id.is_empty() {
            &unit.context
        } else {
            &unit.id
        };
        for range in cut_source(&of_side, rules.as_ref()) {
            out.push(Piece {
                text: of_side.source.slice(range),
                paragraph,
                name: name.clone(),
                key: if named {
                    unit.key.clone()
                } else {
                    String::new()
                },
            });
        }
    }
    Ok(out)
}

/// The translation that a file has itself.
fn translation<'a>(unit: &'a Unit, language: &Language) -> Option<&'a Text> {
    let of = |l: &Option<Language>| l.as_ref().is_none_or(|l| l.same_base(language));
    let more = unit.targets.iter().find(|(l, _)| of(l)).map(|(_, t)| t);
    more.or(unit.target.as_ref()).filter(|t| !t.is_blank())
}

impl Alignment {
    #[must_use]
    pub fn new(
        languages: [Language; 2],
        names: [String; 2],
        sources: Vec<Piece>,
        targets: Vec<Piece>,
    ) -> Self {
        let mut out = Self {
            languages,
            names,
            sources,
            targets,
            rows: Vec::new(),
            by_name: false,
        };
        out.by_name = out.pair_names();
        if !out.by_name {
            out.rows = align(&out.sources, &out.targets);
        }
        out
    }

    /// Reads two files and pairs them.
    ///
    /// # Errors
    /// As [`read`], and when one of them has no text.
    pub fn of(files: [&Path; 2], languages: [&Language; 2], sentences: bool) -> Result<Self> {
        let sources = read(files[0], languages, Side::Source, sentences)?;
        let targets = read(files[1], languages, Side::Target, sentences)?;
        let name = |p: &Path| {
            p.file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned()
        };
        for (path, pieces) in files.iter().zip([&sources, &targets]) {
            if pieces.is_empty() {
                return Err(Error::new("align.no_text", &[&name(path)]));
            }
        }
        Ok(Self::new(
            languages.map(Clone::clone),
            files.map(name),
            sources,
            targets,
        ))
    }

    /// Pairs the texts that have the same name in both files, if most of them do. The translations are put in the
    /// order of the source; those with no partner go to the end.
    fn pair_names(&mut self) -> bool {
        let keys = |pieces: &[Piece]| -> HashSet<String> {
            let all = pieces.iter().filter(|p| !p.key.is_empty());
            all.map(|p| p.key.clone()).collect()
        };
        let (s, t) = (keys(&self.sources), keys(&self.targets));
        let shared = s.intersection(&t).count();
        if shared == 0 || shared * 2 < s.len().min(t.len()) {
            return false;
        }
        let mut of: HashMap<String, Vec<Piece>> = HashMap::new();
        let mut order: Vec<String> = Vec::new();
        for p in std::mem::take(&mut self.targets) {
            if !of.contains_key(&p.key) {
                order.push(p.key.clone());
            }
            of.entry(p.key.clone()).or_default().push(p);
        }
        let mut from = 0;
        while from < self.sources.len() {
            let key = self.sources[from].key.clone();
            let same = self.sources[from..].iter().take_while(|p| p.key == key);
            let to = from + same.count();
            let targets = of.remove(&key).unwrap_or_default();
            let at = self.targets.len();
            for mut row in align(&self.sources[from..to], &targets) {
                row.source = row.source.start + from..row.source.end + from;
                row.target = row.target.start + at..row.target.end + at;
                if to - from == 1 && targets.len() == 1 {
                    row.confidence = 100;
                    row.doubtful = false;
                    row.take = true;
                }
                self.rows.push(row);
            }
            self.targets.extend(targets);
            from = to;
        }
        for key in order {
            for p in of.remove(&key).unwrap_or_default() {
                let at = self.targets.len();
                self.targets.push(p);
                self.rows.push(Row::of(from..from, at..at + 1, 0, true));
            }
        }
        true
    }

    #[must_use]
    pub fn pieces(&self, side: Side) -> &[Piece] {
        match side {
            Side::Source => &self.sources,
            Side::Target => &self.targets,
        }
    }

    fn joined(&self, side: Side, range: &Range<usize>) -> Text {
        let language = &self.languages[usize::from(side == Side::Target)];
        let mut out = Text::default();
        for p in self.pieces(side).get(range.clone()).unwrap_or_default() {
            if !out.is_empty() && language.spaced() {
                out.push_str(" ");
            }
            let before = out.tags().iter().map(|t| t.number).max().unwrap_or(0);
            out.push_text(&p.text.clone().numbered_from(before));
        }
        out.renumbered()
    }

    #[must_use]
    pub fn source(&self, row: usize) -> Text {
        let row = self.rows.get(row);
        row.map(|r| self.joined(Side::Source, &r.source))
            .unwrap_or_default()
    }

    /// The translation, with the tags of the source where it has the same ones.
    #[must_use]
    pub fn target(&self, row: usize) -> Text {
        let Some(r) = self.rows.get(row) else {
            return Text::default();
        };
        r.written.clone().unwrap_or_else(|| {
            let source = self.joined(Side::Source, &r.source);
            self.joined(Side::Target, &r.target).numbered_like(&source)
        })
    }

    /// Changes the translation of a row, which is then taken.
    pub fn write(&mut self, row: usize, text: &str) {
        let mut known = self.source(row);
        known.push_text(&self.target(row));
        let new = Text::from_spelled(text, &known);
        if new == self.target(row) {
            return;
        }
        if let Some(r) = self.rows.get_mut(row) {
            r.take = !new.is_blank() && !r.source.is_empty();
            r.doubtful = false;
            r.written = Some(new);
        }
    }

    /// Whether a row can go to a TM: it has both sides.
    #[must_use]
    pub fn is_whole(&self, row: usize) -> bool {
        self.rows.get(row).is_some_and(|r| {
            !r.source.is_empty()
                && match &r.written {
                    Some(t) => !t.is_blank(),
                    None => !r.target.is_empty(),
                }
        })
    }

    /// Takes a row, or not. It has been looked at then.
    pub fn take(&mut self, row: usize, take: bool) {
        let whole = self.is_whole(row);
        if let Some(r) = self.rows.get_mut(row) {
            r.take = take && whole;
            r.doubtful = false;
        }
    }

    /// Moves the last sentence of a side to the beginning of the next row, or the first one to the end of the row
    /// before. `false` when there is nothing to move.
    pub fn shift(&mut self, row: usize, side: Side, down: bool) -> bool {
        let Some(r) = self.rows.get(row) else {
            return false;
        };
        if range_of(r, side).is_empty() || !down && row == 0 {
            return false;
        }
        if down && row + 1 == self.rows.len() {
            return self.apart(row, side);
        }
        let other = if down { row + 1 } else { row - 1 };
        for (at, by) in [(row, false), (other, true)] {
            let r = &mut self.rows[at];
            let range = range_mut(r, side);
            match (down, by) {
                (true, false) => range.end -= 1,
                (true, true) => range.start -= 1,
                (false, false) => range.start += 1,
                (false, true) => range.end += 1,
            }
            changed(r);
        }
        if self.rows[row].source.is_empty() && self.rows[row].target.is_empty() {
            self.rows.remove(row);
        }
        true
    }

    /// Puts the last sentence of a side in a row of its own, after this one. `false` when there is nothing to move.
    pub fn apart(&mut self, row: usize, side: Side) -> bool {
        let Some(r) = self.rows.get_mut(row) else {
            return false;
        };
        let range = range_of(r, side).clone();
        if range.is_empty() || range.len() == 1 && range_of(r, side.other()).is_empty() {
            return false;
        }
        range_mut(r, side).end -= 1;
        changed(r);
        let empty = |all: &Range<usize>| all.end..all.end;
        let new = match side {
            Side::Source => Row::of(range.end - 1..range.end, empty(&r.target), 0, true),
            Side::Target => Row::of(empty(&r.source), range.end - 1..range.end, 0, true),
        };
        self.rows.insert(row + 1, new);
        true
    }

    /// Joins a row with the next one.
    pub fn join(&mut self, row: usize) -> bool {
        if row + 1 >= self.rows.len() {
            return false;
        }
        let texts = [row, row + 1].map(|r| self.rows[r].written.is_some().then(|| self.target(r)));
        let whole = [self.target(row), self.target(row + 1)];
        let next = self.rows.remove(row + 1);
        let r = &mut self.rows[row];
        r.source.end = next.source.end;
        r.target.end = next.target.end;
        changed(r);
        if texts.iter().any(Option::is_some) {
            // what somebody wrote stays
            let [mut a, b] = whole;
            if !a.is_empty() && !b.is_empty() && self.languages[1].spaced() {
                a.push_str(" ");
            }
            let before = a.tags().iter().map(|t| t.number).max().unwrap_or(0);
            a.push_text(&b.numbered_from(before));
            self.rows[row].written = Some(a.renumbered());
        }
        true
    }

    /// Pairs everything after a row anew: somebody has put that one right.
    pub fn again_after(&mut self, row: usize) {
        let Some(r) = self.rows.get(row) else { return };
        let (s, t) = (r.source.end, r.target.end);
        self.rows.truncate(row + 1);
        for mut new in align(&self.sources[s..], &self.targets[t..]) {
            new.source = new.source.start + s..new.source.end + s;
            new.target = new.target.start + t..new.target.end + t;
            self.rows.push(new);
        }
    }

    /// The rows that are taken, as entries of a TM.
    #[must_use]
    pub fn entries(&self, by: &str, at: i64) -> Vec<Entry> {
        let sources: Vec<Text> = (0..self.rows.len()).map(|i| self.source(i)).collect();
        let with_text: Vec<usize> = (0..sources.len())
            .filter(|&i| !sources[i].is_blank())
            .collect();
        let near = |i: Option<usize>| {
            let row = i.and_then(|i| with_text.get(i));
            row.map(|&r| sources[r].spelled()).unwrap_or_default()
        };
        let mut out = Vec::new();
        for (n, &row) in with_text.iter().enumerate() {
            if !self.rows[row].take || !self.is_whole(row) {
                continue;
            }
            let name = self.rows[row].source.clone().next();
            out.push(Entry {
                source: sources[row].clone(),
                target: self.target(row),
                context: Context {
                    name: name
                        .map(|i| self.sources[i].name.clone())
                        .unwrap_or_default(),
                    before: Some(near(n.checked_sub(1))),
                    after: Some(near(n.checked_add(1))),
                },
                document: if self.names[0] == self.names[1] {
                    self.names[0].clone()
                } else {
                    self.names.join(" / ")
                },
                created_by: by.to_owned(),
                created_at: at,
                changed_by: by.to_owned(),
                changed_at: at,
                more: Vec::new(),
            });
        }
        out
    }

    /// Puts the rows that are taken in a TM.
    ///
    /// # Errors
    /// When the TM is for other languages, or cannot be written.
    pub fn put(&self, tm: &mut Memory, by: &str, at: i64) -> Result<Written> {
        tm.is_for(&self.languages[0], &self.languages[1])?;
        let mut out = Written::default();
        tm.together(|m| {
            for entry in self.entries(by, at) {
                match m.put(&entry)? {
                    Put::Added => out.added += 1,
                    Put::Replaced => out.replaced += 1,
                    Put::Same | Put::Older => out.same += 1,
                }
            }
            Ok(())
        })?;
        Ok(out)
    }

    /// The rows as a table (CSV): number, source, translation, how sure, whether it is taken.
    #[must_use]
    pub fn csv(&self) -> String {
        let [source, target] = &self.languages;
        let mut out = format!("\u{FEFF}#,{source},{target},%,TM\r\n");
        for (i, row) in self.rows.iter().enumerate() {
            let cells = [self.source(i).spelled(), self.target(i).spelled()];
            let [a, b] = cells.map(|c| csv_cell(&c));
            let take = if row.take { "x" } else { "" };
            out.push_str(&format!("{},{a},{b},{},{take}\r\n", i + 1, row.confidence));
        }
        out
    }
}

impl Side {
    #[must_use]
    pub fn other(self) -> Self {
        match self {
            Self::Source => Self::Target,
            Self::Target => Self::Source,
        }
    }
}

fn range_of(row: &Row, side: Side) -> &Range<usize> {
    match side {
        Side::Source => &row.source,
        Side::Target => &row.target,
    }
}

fn range_mut(row: &mut Row, side: Side) -> &mut Range<usize> {
    match side {
        Side::Source => &mut row.source,
        Side::Target => &mut row.target,
    }
}

/// Somebody put other sentences in a row. One with one is right then; anything else may be on its way to something
/// else, and is to be looked at.
fn changed(row: &mut Row) {
    let one = row.source.len() == 1 && row.target.len() == 1;
    row.written = None;
    row.doubtful = !one;
    row.confidence = 100;
    row.take = one;
}

impl Row {
    fn of(source: Range<usize>, target: Range<usize>, confidence: u8, doubtful: bool) -> Self {
        let whole = !source.is_empty() && !target.is_empty();
        Self {
            source,
            target,
            confidence,
            doubtful,
            take: whole && !doubtful,
            written: None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pieces(all: &[&str]) -> Vec<Piece> {
        let all = all.iter().enumerate();
        all.map(|(i, t)| Piece {
            text: Text::from(*t),
            paragraph: i,
            ..Piece::default()
        })
        .collect()
    }

    fn pair(a: &[&str], b: &[&str]) -> Alignment {
        let languages = ["en", "es"].map(|l| l.parse().unwrap());
        let names = ["old.docx", "old_es.docx"].map(str::to_owned);
        Alignment::new(languages, names, pieces(a), pieces(b))
    }

    fn shape(a: &Alignment) -> Vec<String> {
        let rows = a.rows.iter();
        rows.map(|r| format!("{}:{}", r.source.len(), r.target.len()))
            .collect()
    }

    const EN: [&str; 4] = [
        "Welcome to the game.",
        "Press the start button to begin your adventure in the forest.",
        "Save often.",
        "The dragon sleeps in the cave behind the waterfall and wakes up at night.",
    ];
    const ES: [&str; 4] = [
        "Te damos la bienvenida.",
        "Pulsa el botón de inicio para comenzar tu aventura en el bosque.",
        "Guarda a menudo.",
        "El dragón duerme en la cueva detrás de la cascada y despierta de noche.",
    ];

    // these are the tests of the Java version
    #[test]
    fn one_with_one() {
        let a = pair(&EN, &ES);
        assert_eq!(shape(&a), ["1:1"; 4]);
        assert!(a.rows.iter().all(|r| r.take && !r.doubtful), "{:?}", a.rows);
        assert_eq!(a.target(2).chars(), "Guarda a menudo.");
    }

    #[test]
    fn a_sentence_in_two() {
        let en = [
            "Welcome to the game of the lost island.",
            "Press the start button to begin your adventure in the forest and look for the hidden key before it gets dark.",
            "You can save the game at any campfire.",
            "The dragon sleeps in the cave.",
            "Do not wake it up without your sword and shield.",
        ];
        let es = [
            "Te damos la bienvenida al juego de la isla.",
            "Pulsa el botón de inicio para comenzar tu aventura en el bosque.",
            "Busca la llave escondida antes de que anochezca.",
            "Puedes guardar la partida en cualquier fogata.",
            "El dragón duerme en la cueva.",
            "No lo despiertes sin tu espada y tu escudo.",
        ];
        let mut a = pair(&en, &[]);
        assert_eq!(shape(&a), ["1:0"; 5]);
        a.targets = pieces(&es);
        // the two sentences are of one paragraph
        for (i, p) in a.targets.iter_mut().enumerate() {
            p.paragraph = if i < 2 { i } else { i - 1 };
        }
        a.rows = align(&a.sources, &a.targets);
        assert_eq!(shape(&a), ["1:1", "1:2", "1:1", "1:1", "1:1"]);
        assert!(a.rows[1].doubtful && !a.rows[1].take);
        assert_eq!(
            a.target(1).chars(),
            "Pulsa el botón de inicio para comenzar tu aventura en el bosque. Busca la llave escondida antes de que \
             anochezca."
        );
    }

    #[test]
    fn numbers_show_what_is_missing() {
        let en = ["Level 12 done.", "Level 13 done.", "Level 14 done."];
        let a = pair(&en, &["Nivel 13 listo.", "Nivel 14 listo."]);
        assert_eq!(shape(&a), ["1:0", "1:1", "1:1"]);
        assert!(pair(&[], &[]).rows.is_empty());
        assert_eq!(shape(&pair(&[], &["a", "b"])), ["0:1"; 2]);
    }

    #[test]
    fn the_words_tell() {
        let en = [
            "Save the game now.",
            "Meet Captain Harlow.",
            "Load the last game.",
            "Ask Miranda about it.",
        ];
        let es = [
            "Conoce al capitán Harlow.",
            "Carga la última partida.",
            "Pregúntale a Miranda.",
        ];
        assert_eq!(shape(&pair(&en, &es)), ["1:0", "1:1", "1:1", "1:1"]);
    }

    #[test]
    fn many_sentences() {
        let en: Vec<String> = (0..3000).map(|i| EN[i % 4].repeat(1 + i % 3)).collect();
        let es: Vec<String> = (0..3000)
            .filter(|i| i % 500 != 499)
            .map(|i| ES[i % 4].repeat(1 + i % 3))
            .collect();
        fn all(t: &[String]) -> Vec<&str> {
            t.iter().map(String::as_str).collect()
        }
        let a = pair(&all(&en), &all(&es));
        let one = a
            .rows
            .iter()
            .filter(|r| r.source.len() == 1 && r.target.len() == 1);
        assert!(one.count() > 2900);
        assert_eq!(a.rows.last().unwrap().source.end, 3000);
        assert_eq!(a.rows.last().unwrap().target.end, 2994);
    }

    #[test]
    fn put_right_by_hand() {
        let mut a = pair(&EN, &ES);
        assert!(!a.shift(0, Side::Target, false));
        assert!(a.shift(1, Side::Target, false));
        assert_eq!(shape(&a), ["1:2", "1:0", "1:1", "1:1"]);
        assert!(a.rows[..2].iter().all(|r| !r.take && r.doubtful));
        // nothing left in the row: it goes
        assert!(a.shift(1, Side::Source, true));
        assert_eq!(shape(&a), ["1:2", "2:1", "1:1"]);
        assert!(a.apart(0, Side::Target));
        assert_eq!(shape(&a), ["1:1", "0:1", "2:1", "1:1"]);
        assert!(a.shift(2, Side::Source, false));
        assert_eq!(shape(&a), ["1:1", "1:1", "1:1", "1:1"]);
        assert!(a.join(2));
        assert_eq!(a.source(2).chars().len(), EN[2].len() + EN[3].len() + 1);
        assert!(!a.apart(9, Side::Source) && !a.join(2));
        a.again_after(0);
        assert_eq!(shape(&a), ["1:1"; 4]);
        a.write(1, "Pulsa Inicio.");
        assert_eq!(a.target(1).chars(), "Pulsa Inicio.");
        a.write(2, " ");
        assert!(!a.rows[2].take);
        a.take(2, true);
        assert!(!a.rows[2].take);
        a.join(0);
        assert!(a.rows[0].doubtful);
        a.take(0, true);
        assert_eq!(a.target(0).chars(), "Te damos la bienvenida. Pulsa Inicio.");
        let entries = a.entries("Ana", 5);
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0].document, "old.docx / old_es.docx");
        assert_eq!(entries[1].context.before.as_deref(), Some("Save often."));
        assert!(a.csv().contains("Pulsa Inicio."));
    }
}
