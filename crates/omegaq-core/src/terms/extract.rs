// SPDX-License-Identifier: GPL-3.0-or-later
//! Term extraction: the words, and the words in a row, that come back often in the sources of a project, as candidates
//! for its term base. How they are found is taken from the Java version (`TermExtraction`). New here: what a candidate
//! is probably called in the other language, by the translations that there are.

use std::{
    collections::{BTreeSet, HashMap, HashSet},
    path::Path,
    sync::LazyLock,
};

use regex::Regex;
use unicode_normalization::UnicodeNormalization as _;
use unicode_script::{Script, UnicodeScript as _};

use crate::{
    Language, Result,
    files::csv_cell,
    message::text,
    project::{DocumentId, Project, SegmentId},
    text::PLACE,
    tm::concordance::light_cut,
};

use super::{Base, Entry, Term, bases_of};

const REJECTED: &str = "terms_rejected";
/// So many segments are shown for a candidate.
const EXAMPLES: usize = 3;
/// At most so many candidates: the most frequent ones.
const MOST: usize = 2000;
/// By so many translations it is guessed what a candidate is called, and against so many others.
const HITS: usize = 30;
const OTHERS: usize = 60;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Options {
    /// It is there at least so many times.
    pub times: usize,
    /// At most so many words, 1 to 8.
    pub words: usize,
    /// So many letters; an abbreviation, as "UI", may be shorter.
    pub letters: usize,
    /// Also those that the term bases have.
    pub known: bool,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            times: 3,
            words: 4,
            letters: 3,
            known: false,
        }
    }
}

/// A segment as it is looked at.
#[derive(Clone, Debug, Default)]
pub struct Text {
    pub segment: SegmentId,
    pub document: String,
    /// Tags are [`crate::text::PLACE`] in it.
    pub source: String,
    pub target: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Candidate {
    /// As it is written most often.
    pub term: String,
    /// In small letters, as it is compared.
    pub key: String,
    pub words: usize,
    pub times: usize,
    pub segments: usize,
    pub documents: Vec<String>,
    pub examples: Vec<(SegmentId, String)>,
    /// A term base has it.
    pub known: bool,
    /// What it is probably called, by the translations of the project.
    pub guess: Option<String>,
}

#[derive(Clone, Debug, Default)]
pub struct Found {
    /// The most frequent first.
    pub candidates: Vec<Candidate>,
    /// Left out, as somebody said that they are no terms, or as the term bases have them.
    pub rejected: usize,
    pub known: usize,
}

static STOPS: LazyLock<HashMap<&'static str, HashSet<&'static str>>> = LazyLock::new(|| {
    let mut out: HashMap<&str, HashSet<&str>> = HashMap::new();
    let mut now = "";
    for line in include_str!("../../data/term-stops.txt").lines() {
        if let Some(code) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
            now = code;
        } else if !line.starts_with('#') {
            out.entry(now).or_default().extend(line.split(' '));
        }
    }
    out
});

#[allow(clippy::expect_used)] // a test makes them
static PLACEHOLDER: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"\$\{[^}]*\}|\{[^{}\s]*\}|%[0-9]*\$?[-+ #0]*[0-9.]*[sdfiuxXeEgGc@]|%[A-Za-z_][A-Za-z0-9_]*%|\\[nrt]",
    )
    .expect("a good expression")
});
#[allow(clippy::expect_used)]
static WORD: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"[\p{L}\p{M}\p{N}]+(?:['’\-][\p{L}\p{M}\p{N}]+)*").expect("a good expression")
});

struct Word {
    text: String,
    lower: String,
    /// Of a writing without spaces.
    unspaced: bool,
    /// The first one of the segment: its capital says nothing.
    first: bool,
}

fn unspaced(c: char) -> bool {
    matches!(
        c.script(),
        Script::Han
            | Script::Hiragana
            | Script::Katakana
            | Script::Thai
            | Script::Lao
            | Script::Khmer
            | Script::Myanmar
            | Script::Tibetan
    )
}

/// The words of a text, cut at tags, placeholders and punctuation.
fn runs(text: &str) -> Vec<Vec<Word>> {
    let text: String = text.nfc().collect();
    let text = PLACEHOLDER.replace_all(&text, "\u{1}");
    let mut out = Vec::new();
    let mut now: Vec<Word> = Vec::new();
    let mut last = 0;
    let mut first = true;
    let mut flush = |now: &mut Vec<Word>| {
        if !now.is_empty() {
            out.push(std::mem::take(now));
        }
    };
    for found in WORD.find_iter(&text) {
        let between = &text[last..found.start()];
        if (between.chars()).any(|c| !c.is_whitespace() && !matches!(c, '-' | '\u{2013}')) {
            flush(&mut now);
        }
        let word = found.as_str();
        if word.chars().next().is_some_and(unspaced) {
            flush(&mut now);
            now.extend(word.chars().map(|c| Word {
                text: c.to_string(),
                lower: c.to_lowercase().collect(),
                unspaced: true,
                first: false,
            }));
            flush(&mut now);
        } else {
            now.push(Word {
                text: word.to_owned(),
                lower: word.to_lowercase(),
                unspaced: false,
                first,
            });
        }
        first = false;
        last = found.end();
    }
    flush(&mut now);
    out
}

/// Whether these words in a row can be a term.
fn can_be(words: &[Word], stops: Option<&HashSet<&str>>) -> bool {
    let (Some(first), Some(last)) = (words.first(), words.last()) else {
        return false;
    };
    if first.unspaced {
        return words.iter().all(|w| w.unspaced);
    }
    let stops = |w: &Word| stops.is_some_and(|s| s.contains(w.lower.replace('’', "'").as_str()));
    !words.iter().any(|w| w.unspaced)
        && !stops(first)
        && !stops(last)
        && words
            .iter()
            .any(|w| w.text.chars().any(char::is_alphabetic))
}

fn joined(words: &[Word], of: fn(&Word) -> &str) -> String {
    let mut out = String::new();
    for w in words {
        if !out.is_empty() && !w.unspaced {
            out.push(' ');
        }
        out.push_str(of(w));
    }
    out
}

#[derive(Default)]
struct Count {
    times: usize,
    words: usize,
    /// How often it is written in each way; at the beginning of a segment it counts half.
    forms: HashMap<String, usize>,
    segments: BTreeSet<usize>,
}

impl Count {
    fn form(&self) -> &str {
        let all = self.forms.iter();
        let best = all.max_by(|a, b| (a.1, a.0).cmp(&(b.1, b.0)));
        best.map_or("", |(form, _)| form)
    }
}

/// The shorter candidates inside of one.
fn inside(key: &str) -> Vec<String> {
    let mut out = Vec::new();
    if key.contains(' ') {
        let words: Vec<&str> = key.split(' ').collect();
        for n in 1..words.len() {
            out.extend(words.windows(n).map(|w| w.join(" ")));
        }
    } else if key.chars().next().is_some_and(unspaced) {
        let all: Vec<char> = key.chars().collect();
        for n in 2..all.len() {
            out.extend(all.windows(n).map(|w| w.iter().collect::<String>()));
        }
    }
    out
}

fn long_enough(key: &str, form: &str, letters: usize) -> bool {
    let length = key.chars().count();
    let abbreviation = |form: &str| {
        form.chars().count() >= 2
            && form.chars().all(|c| c.is_uppercase() || c.is_ascii_digit())
            && form.chars().any(char::is_alphabetic)
    };
    length >= letters
        || length >= 2 && key.chars().next().is_some_and(unspaced)
        || abbreviation(form)
}

fn compared(term: &str) -> String {
    let term: String = term.trim().nfc().collect();
    term.to_lowercase()
}

/// The candidates of some texts. `known` are the source terms of the term bases, `rejected` what somebody said is no
/// term. `go_on` is asked now and then.
#[must_use]
pub fn extract(
    texts: &[Text],
    [source, target]: [&Language; 2],
    options: &Options,
    known: &[String],
    rejected: &HashSet<String>,
    go_on: &dyn Fn() -> bool,
) -> Option<Found> {
    let most = options.words.clamp(1, 8);
    let base = |l: &Language| l.code().split('-').next().unwrap_or_default().to_owned();
    let stops = STOPS.get(base(source).as_str());
    let known: HashSet<String> = known.iter().map(|k| compared(k)).collect();
    let mut counts: HashMap<String, Count> = HashMap::new();
    for (i, text) in texts.iter().enumerate() {
        if i % 256 == 0 && !go_on() {
            return None;
        }
        for run in runs(&text.source) {
            for from in 0..run.len() {
                let (least, longest) = if run[from].unspaced {
                    (2, most + 2)
                } else {
                    (1, most)
                };
                for n in least..=longest.min(run.len() - from) {
                    let words = &run[from..from + n];
                    if !can_be(words, stops) {
                        continue;
                    }
                    let count = counts.entry(joined(words, |w| &w.lower)).or_default();
                    count.times += 1;
                    count.words = if words[0].unspaced { 1 } else { n };
                    count.segments.insert(i);
                    let form = joined(words, |w| &w.text);
                    *count.forms.entry(form).or_default() += if words[0].first { 1 } else { 2 };
                }
            }
        }
    }
    counts.retain(|key, c| c.times >= options.times && long_enough(key, c.form(), options.letters));
    // one that is never there outside of a longer one is a part of it
    let mut parts: HashSet<String> = HashSet::new();
    for (key, count) in &counts {
        for part in inside(key) {
            if counts.get(&part).is_some_and(|c| c.times <= count.times) {
                parts.insert(part);
            }
        }
    }
    let mut out = Found::default();
    for (key, count) in counts {
        if parts.contains(&key) {
            continue;
        }
        if rejected.contains(&key) {
            out.rejected += 1;
            continue;
        }
        let is_known = known.contains(&key);
        if is_known {
            out.known += 1;
            if !options.known {
                continue;
            }
        }
        let mut documents: Vec<String> = Vec::new();
        for &i in &count.segments {
            if !documents.contains(&texts[i].document) {
                documents.push(texts[i].document.clone());
            }
        }
        let examples = count.segments.iter().take(EXAMPLES);
        out.candidates.push(Candidate {
            term: count.form().to_owned(),
            words: count.words,
            times: count.times,
            segments: count.segments.len(),
            documents,
            examples: examples
                .map(|&i| (texts[i].segment, texts[i].source.clone()))
                .collect(),
            known: is_known,
            guess: guess(texts, &count, STOPS.get(base(target).as_str())),
            key,
        });
    }
    out.candidates.sort_by(|a, b| {
        (b.times, b.words)
            .cmp(&(a.times, a.words))
            .then_with(|| a.key.cmp(&b.key))
    });
    out.candidates.truncate(MOST);
    Some(out)
}

/// What a candidate is probably called: the words in a row that are in most translations of the segments that have it,
/// and seldom in others.
#[allow(clippy::cast_precision_loss)]
fn guess(texts: &[Text], count: &Count, stops: Option<&HashSet<&str>>) -> Option<String> {
    let has = count.segments.iter();
    let with: BTreeSet<&str> = has
        .filter_map(|&i| texts[i].target.as_deref())
        .take(HITS)
        .collect();
    // of one translation nobody can tell
    if with.len() < 2 {
        return None;
    }
    let mut here: HashMap<String, (usize, usize, HashMap<String, usize>)> = HashMap::new();
    for text in &with {
        let mut seen = HashSet::new();
        for (key, form, words) in sequences(text, count.words + 2, stops) {
            let one = here.entry(key.clone()).or_default();
            one.1 = words;
            *one.2.entry(form).or_default() += 1;
            if seen.insert(key) {
                one.0 += 1;
            }
        }
    }
    here.retain(|_, one| one.0 > 1 && one.0 * 2 >= with.len());
    if here.is_empty() {
        return None;
    }
    let step = (texts.len() / OTHERS).max(1);
    let others = texts.iter().enumerate().step_by(step);
    let others = others.filter(|(i, _)| !count.segments.contains(i));
    let mut elsewhere: HashMap<String, usize> = HashMap::new();
    let mut all = 0;
    for text in others.filter_map(|(_, t)| t.target.as_deref()) {
        all += 1;
        let once: HashSet<String> = sequences(text, count.words + 2, stops)
            .into_iter()
            .map(|(key, ..)| key)
            .collect();
        for key in once.into_iter().filter(|k| here.contains_key(k)) {
            *elsewhere.entry(key).or_default() += 1;
        }
    }
    let parts: HashSet<String> = here
        .iter()
        .flat_map(|(key, one)| {
            let parts = inside(key).into_iter();
            parts.filter(|p| here.get(p).is_some_and(|o| o.0 <= one.0))
        })
        .collect();
    let score = |key: &str, one: &(usize, usize, HashMap<String, usize>)| {
        let share = one.0 as f64 / with.len() as f64;
        let common = elsewhere.get(key).copied().unwrap_or_default() as f64 / all.max(1) as f64;
        (share - common) / (1.0 + 0.15 * one.1.abs_diff(count.words) as f64)
    };
    let (_, (_, _, forms)) = here
        .iter()
        .filter(|(key, _)| !parts.contains(*key))
        .map(|(key, one)| (score(key, one), one, key))
        .filter(|(score, ..)| *score > 0.25)
        .max_by(|a, b| a.0.total_cmp(&b.0).then_with(|| b.2.cmp(a.2)))
        .map(|(score, one, _)| (score, one))?;
    let most = forms.iter().max_by(|a, b| (a.1, a.0).cmp(&(b.1, b.0)))?;
    Some(most.0.clone())
}

/// The words in a row of a translation that can be a term: as they are compared, as they are written, and how many.
fn sequences(
    text: &str,
    most: usize,
    stops: Option<&HashSet<&str>>,
) -> Vec<(String, String, usize)> {
    let mut out = Vec::new();
    for mut run in runs(text) {
        for w in &mut run {
            if w.first && !w.text.chars().skip(1).any(char::is_uppercase) {
                w.text.clone_from(&w.lower);
            }
        }
        for from in 0..run.len() {
            for n in 1..=(if run[from].unspaced { most + 3 } else { most }).min(run.len() - from) {
                let words = &run[from..from + n];
                if !can_be(words, stops) {
                    continue;
                }
                let mut key = String::new();
                for w in words {
                    if !key.is_empty() && !w.unspaced {
                        key.push(' ');
                    }
                    key.push_str(&light_cut(&w.lower));
                }
                // two characters are about a word
                let count = if words[0].unspaced { n.div_ceil(2) } else { n };
                out.push((key, joined(words, |w| &w.text), count));
            }
        }
    }
    out
}

/// The source terms of the term bases of a project; one that cannot be read has none.
///
/// # Errors
/// When the project cannot be read.
pub fn known(project: &Project, path: &Path, language: &Language) -> Result<Vec<String>> {
    let mut out = Vec::new();
    for (file, _) in bases_of(project, path, language)? {
        if let Ok(base) = Base::open(&file, project.source(), language) {
            let terms = base.entries.iter().flat_map(|e| &e.source);
            out.extend(terms.map(|t| t.text.clone()));
        }
    }
    Ok(out)
}

impl Candidate {
    /// An entry for a term base, with a sentence that has it as its example.
    #[must_use]
    pub fn entry(&self, target: &str, project: &str) -> Entry {
        let mut source = Term::typed(&self.term);
        if let Some((_, example)) = self.examples.first() {
            source.example = example.replace(PLACE, "").trim().to_owned();
        }
        Entry {
            project: project.to_owned(),
            source: vec![source],
            target: vec![Term::typed(target)],
            ..Entry::default()
        }
    }
}

impl Found {
    /// A table for Excel.
    #[must_use]
    pub fn csv(&self) -> String {
        let heads = [
            text("extract.term", &[]),
            text("extract.guess", &[]),
            text("extract.times", &[]),
            text("extract.segments", &[]),
            text("extract.documents", &[]),
            text("extract.example", &[]),
        ];
        let row = |cells: &[String]| {
            let cells: Vec<String> = cells.iter().map(|c| csv_cell(c)).collect();
            cells.join(",") + "\r\n"
        };
        let mut out = format!("\u{FEFF}{}", row(&heads));
        for c in &self.candidates {
            let example = c.examples.first();
            out += &row(&[
                c.term.clone(),
                c.guess.clone().unwrap_or_default(),
                c.times.to_string(),
                c.segments.to_string(),
                c.documents.join("; "),
                example
                    .map(|(_, e)| e.replace(PLACE, ""))
                    .unwrap_or_default(),
            ]);
        }
        out
    }
}

impl Project {
    /// The texts to look at in some documents, with their translations into a language.
    ///
    /// # Errors
    /// When the language is not of the project, or the file cannot be read.
    pub fn for_extraction(
        &self,
        documents: &[DocumentId],
        language: &Language,
    ) -> Result<Vec<Text>> {
        let mut out = Vec::new();
        for d in self.documents()? {
            if !documents.contains(&d.id) {
                continue;
            }
            for s in self.segments(d.id, language)? {
                if s.header {
                    continue;
                }
                out.push(Text {
                    segment: s.id,
                    document: d.name.clone(),
                    source: s.source.chars().to_owned(),
                    target: s
                        .translation
                        .as_ref()
                        .filter(|t| !t.is_blank())
                        .map(|t| t.chars().to_owned()),
                });
            }
        }
        Ok(out)
    }

    /// The candidates that somebody said are no terms.
    ///
    /// # Errors
    /// When the file cannot be read.
    pub fn rejected_terms(&self) -> Result<HashSet<String>> {
        let kept = self.value(REJECTED)?;
        let read = kept.and_then(|v| serde_json::from_str(&v).ok());
        Ok(read.unwrap_or_default())
    }

    /// Says of candidates, by their key, that they are no terms, or takes that back.
    ///
    /// # Errors
    /// When the file cannot be written.
    pub fn reject_terms(&mut self, keys: &[String], reject: bool) -> Result<()> {
        let mut all = self.rejected_terms()?;
        for key in keys {
            if reject {
                all.insert(key.clone());
            } else {
                all.remove(key);
            }
        }
        let mut all: Vec<&String> = all.iter().collect();
        all.sort();
        let written = serde_json::to_string(&all).unwrap_or_default();
        self.set_value(REJECTED, &written)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const GAME: [&str; 9] = [
        "Open the inventory screen.",
        "The inventory screen shows your items.",
        "Close the \u{FFFC}inventory screen\u{FFFC} to go back.",
        "Save the game before you quit.",
        "Your health potion heals you.",
        "Drink a health potion now.",
        "The game saves your health potion count.",
        "Save often.",
        "Load a saved game or save the game.",
    ];

    fn texts(all: &[&str]) -> Vec<Text> {
        let all = all.iter().enumerate();
        all.map(|(i, source)| Text {
            document: if i % 2 == 0 { "menu.txt" } else { "help.txt" }.to_owned(),
            source: (*source).to_owned(),
            ..Text::default()
        })
        .collect()
    }

    fn found(
        texts: &[Text],
        source: &str,
        options: Options,
        known: &[&str],
        rejected: &[&str],
    ) -> Found {
        let known: Vec<String> = known.iter().map(|k| (*k).to_owned()).collect();
        let rejected = rejected.iter().map(|k| (*k).to_owned()).collect();
        let (source, es) = (source.parse().unwrap(), "es".parse().unwrap());
        extract(texts, [&source, &es], &options, &known, &rejected, &|| true).unwrap()
    }

    fn names(found: &Found) -> Vec<String> {
        let all = found.candidates.iter();
        all.map(|c| format!("{} {}", c.term, c.times)).collect()
    }

    fn of(times: usize, words: usize) -> Options {
        Options {
            times,
            words,
            ..Options::default()
        }
    }

    // these are the tests of the Java version
    #[test]
    fn frequent_words_and_words_in_a_row() {
        let f = found(&texts(&GAME), "en-US", of(3, 4), &[], &[]);
        assert_eq!(
            names(&f),
            ["game 4", "health potion 3", "inventory screen 3", "save 3"]
        );
        let c = &f.candidates[2];
        assert_eq!(c.documents, ["menu.txt", "help.txt"]);
        assert_eq!((c.examples.len(), c.words), (3, 2));
        let f = found(&texts(&GAME), "en", of(3, 4), &["Health Potion"], &["game"]);
        assert_eq!(names(&f), ["inventory screen 3", "save 3"]);
        assert_eq!((f.known, f.rejected), (1, 1));
        let shown = Options {
            known: true,
            ..Options::default()
        };
        let f = found(&texts(&GAME), "en", shown, &["health potion"], &[]);
        assert!(f.candidates[1].known && !f.candidates[0].known);
    }

    #[test]
    fn what_cuts_words_in_a_row() {
        let all = [
            "Press \u{FFFC}Start\u{FFFC} key.",
            "Press Start, key.",
            "Press {0} Start key",
            "Press %s Start key",
        ];
        let f = names(&found(&texts(&all), "en", of(2, 3), &[], &[]));
        for one in ["Press 4", "Start 4", "Start key 2"] {
            assert!(f.iter().any(|n| n == one), "{f:?}");
        }
        assert!(
            !f.iter()
                .any(|n| n.starts_with("Press Start") || n.contains('0') || n == "s 2")
        );
        let all = [
            "Version 2 of the UI",
            "Version 2 of the UI",
            "the UI of version 2",
        ];
        let f = names(&found(&texts(&all), "en", of(3, 4), &[], &[]));
        assert_eq!(f, ["version 2 3", "UI 3"]);
    }

    #[test]
    fn other_languages() {
        let all = [
            "Abre el inventario del personaje.",
            "El inventario del personaje está lleno.",
            "Cierra el inventario del personaje.",
        ];
        let f = names(&found(&texts(&all), "es-AR", of(3, 4), &[], &[]));
        assert_eq!(f, ["inventario del personaje 3"]);
        let all = ["打开道具箱。", "道具箱已满。", "关闭道具箱。"];
        let f = names(&found(&texts(&all), "zh-CN", of(3, 4), &[], &[]));
        assert_eq!(f, ["道具箱 3"]);
    }

    #[test]
    fn what_it_is_probably_called() {
        let mut all = texts(&GAME);
        let targets = [
            "Abre la pantalla de inventario.",
            "La pantalla de inventario muestra tus objetos.",
            "Cierra la pantalla de inventario para volver.",
            "Guarda la partida antes de salir.",
            "Tu poción de salud te cura.",
            "Bebe una poción de salud ahora.",
            "La partida guarda tus pociones.",
        ];
        for (text, target) in all.iter_mut().zip(targets) {
            text.target = Some(target.to_owned());
        }
        let f = found(&all, "en", of(3, 4), &[], &[]);
        let screen = f.candidates.iter().find(|c| c.key == "inventory screen");
        let guess = screen.unwrap().guess.clone().unwrap();
        assert_eq!(guess, "pantalla de inventario");
        assert_eq!(f.candidates[1].guess.as_deref(), Some("poción de salud"));
    }

    #[test]
    fn the_words_are_there() {
        assert_eq!(STOPS.len(), 7);
        assert!(STOPS["en"].contains("the") && STOPS["es"].contains("él"));
        let en: Language = "en".parse().unwrap();
        assert!(
            extract(
                &texts(&GAME),
                [&en, &en],
                &Options::default(),
                &[],
                &HashSet::new(),
                &|| false
            )
            .is_none()
        );
    }
}
