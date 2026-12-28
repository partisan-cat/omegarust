// SPDX-License-Identifier: GPL-3.0-or-later
//! Concordance: words looked for in TMs, in the source or the translation, and what they are probably called on the
//! other side.
//!
//! After the Java version (`Concordance`, `TranslationGuess`); the numbers in the guess are its own.

use std::{
    collections::{HashMap, HashSet},
    ops::Range,
    sync::LazyLock,
};

use regex::Regex;
use unicode_normalization::UnicodeNormalization as _;

use super::{
    Entry, EntryId,
    words::{Words, is_unspaced},
};
use crate::{Error, Result};

/// A search has at least and at most so many characters.
pub const SHORTEST: usize = 2;
pub const LONGEST: usize = 200;
/// At most so many words.
pub const MOST_WORDS: usize = 20;
/// At most so many hits are given.
pub const MOST: usize = 500;
/// With so many found, the search stops: any order has enough.
const ENOUGH: usize = 4 * MOST;
/// So many entries without the words are looked at, to tell a translation from a common word.
const BACKGROUND: usize = 2000;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Side {
    Source,
    Target,
    #[default]
    Both,
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[allow(clippy::struct_excessive_bools)]
pub struct Options {
    /// Words, in any order; those in "quotes" as they stand; `*` for any letters.
    pub query: String,
    pub side: Side,
    /// Not inside longer words.
    pub whole_words: bool,
    /// "button" finds "buttons".
    pub endings: bool,
    pub match_case: bool,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            query: String::new(),
            side: Side::Both,
            whole_words: true,
            endings: false,
            match_case: false,
        }
    }
}

/// An entry with the words in it. The places are in the texts with their tags spelled out.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hit {
    /// Which of the TMs it is from, by the number given to [`Search::look`].
    pub from: usize,
    pub id: EntryId,
    pub source: String,
    pub target: String,
    /// They were found in the translation.
    pub in_target: bool,
    pub found: Vec<Range<usize>>,
    /// What they are probably called on the other side.
    pub guess: Option<Range<usize>>,
    pub changed_by: String,
    pub changed_at: i64,
    pub document: String,
}

impl Hit {
    fn searched(&self) -> &str {
        if self.in_target {
            &self.target
        } else {
            &self.source
        }
    }

    fn other(&self) -> &str {
        if self.in_target {
            &self.source
        } else {
            &self.target
        }
    }

    #[must_use]
    pub fn guessed(&self) -> Option<&str> {
        self.other().get(self.guess.clone()?)
    }
}

/// What a search gave.
#[derive(Clone, Debug, Default)]
pub struct Found {
    /// The newest first.
    pub hits: Vec<Hit>,
    /// There are more than these.
    pub more: bool,
    /// The translations guessed, the most used first, and how often each is there.
    pub translations: Vec<(String, usize)>,
}

fn is_letter(c: char) -> bool {
    static LETTER: LazyLock<Option<Regex>> =
        LazyLock::new(|| Regex::new(r"[\p{L}\p{M}\p{N}_]").ok());
    if c.is_ascii() {
        return c.is_ascii_alphanumeric() || c == '_';
    }
    LETTER
        .as_ref()
        .is_some_and(|l| l.is_match(c.encode_utf8(&mut [0; 4])))
}

/// A word or a phrase of the query.
struct Term {
    pattern: Regex,
    /// Must not be inside a longer word.
    whole: bool,
    /// Also words with this stem.
    stem: Option<String>,
    upper: bool,
}

impl Term {
    fn new(term: &str, o: &Options, words: Words) -> Option<Self> {
        let term: String = term.nfc().collect();
        let all: Vec<&str> = term.split_whitespace().collect();
        let first = *all.first()?;
        let letters = |w: &str| {
            w.chars()
                .all(|c| is_letter(c) && !c.is_numeric() && c != '_')
        };
        let stem = if all.len() == 1 && o.endings && words.cuts_endings() && letters(first) {
            match words.find(first).as_slice() {
                [w] => Some(w.stem.clone()),
                _ => None,
            }
        } else {
            None
        };
        let mut pattern = String::from(if o.match_case { "" } else { "(?i)" });
        let mut whole = o.whole_words;
        for (i, w) in all.iter().enumerate() {
            if i > 0 {
                pattern.push_str(r"[\s\x{A0}\-]+");
            }
            let (one, any) = word(w, o.endings && stem.is_none() && letters(w));
            whole |= any;
            pattern.push_str(&one);
        }
        Some(Self {
            pattern: Regex::new(&pattern).ok()?,
            whole,
            stem,
            upper: first.starts_with(char::is_uppercase),
        })
    }

    fn find(&self, text: &str, words: Words, match_case: bool, out: &mut Vec<Range<usize>>) {
        let mut at = 0;
        while let Some(m) = self.pattern.find_at(text, at) {
            let step = |from: usize| text[from..].chars().next().map_or(1, char::len_utf8);
            if m.is_empty() {
                at = m.end() + step(m.end());
            } else if self.whole
                && (text[..m.start()].ends_with(is_letter)
                    || text[m.end()..].starts_with(is_letter))
            {
                at = m.start() + step(m.start());
            } else {
                out.push(m.range());
                at = m.end();
            }
            if at > text.len() {
                break;
            }
        }
        if let Some(stem) = &self.stem {
            for w in words.find(text) {
                let upper = text[w.range.clone()].starts_with(char::is_uppercase);
                if w.stem == *stem && (!match_case || upper == self.upper) {
                    out.push(w.range);
                }
            }
        }
    }
}

/// A word as a pattern, and whether that already says where the word ends.
fn word(w: &str, cut: bool) -> (String, bool) {
    const LETTER: &str = r"[\p{L}\p{M}\p{N}_]";
    let (mut before, mut after) = (String::new(), String::new());
    let mut w = w;
    for (sign, many) in [('*', "*"), ('+', "+")] {
        if let Some(rest) = w.strip_prefix(sign).filter(|_| before.is_empty()) {
            before = format!("{LETTER}{many}");
            w = rest;
        }
        if let Some(rest) = w.strip_suffix(sign).filter(|_| after.is_empty()) {
            after = format!("{LETTER}{many}");
            w = rest;
        }
    }
    let n = w.chars().count();
    let mut core = w.to_owned();
    if cut && after.is_empty() && n >= 4 {
        // for this language no endings are known: a light cut ("rojo" finds "roja")
        let less = if n >= 6 { 2 } else { 1 };
        core = w.chars().take(n - less).collect();
        after = format!(r"[\p{{L}}\p{{M}}]{{0,{}}}", less + 3);
    }
    if core.is_empty() {
        return (format!("{LETTER}+"), true);
    }
    let any = !before.is_empty() || !after.is_empty();
    (format!("{before}{}{after}", regex::escape(&core)), any)
}

/// The words of a query, and its phrases in quotes.
fn terms(query: &str) -> Vec<String> {
    let mut out = Vec::new();
    for (i, part) in query.split('"').enumerate() {
        // a quotation mark without its other one is nothing
        let quoted = i % 2 == 1 && query.split('"').count() > i + 1;
        if quoted {
            out.push(part.trim().to_owned());
        } else {
            out.extend(part.split_whitespace().map(str::to_owned));
        }
    }
    out.retain(|t| !t.is_empty());
    out
}

/// A search going on.
pub struct Search {
    side: Side,
    match_case: bool,
    words: [Words; 2],
    in_source: Vec<Term>,
    in_target: Vec<Term>,
    hits: Vec<Hit>,
    more: bool,
    /// Entries without the words: one of `step`.
    background: Vec<(String, String)>,
    step: usize,
    without: usize,
}

impl Search {
    /// `source` and `target` are the languages' words.
    ///
    /// # Errors
    /// When the query is too short or too long.
    pub fn new(options: &Options, source: Words, target: Words) -> Result<Self> {
        let query = options.query.trim();
        let length = query.chars().count();
        if length < SHORTEST {
            return Err(Error::new("concordance.short", &[&SHORTEST]));
        }
        let terms = terms(query);
        if length > LONGEST || terms.len() > MOST_WORDS {
            return Err(Error::new("concordance.long", &[&LONGEST, &MOST_WORDS]));
        }
        let of = |words| {
            terms
                .iter()
                .filter_map(|t| Term::new(t, options, words))
                .collect()
        };
        Ok(Self {
            side: options.side,
            match_case: options.match_case,
            words: [source, target],
            in_source: of(source),
            in_target: of(target),
            hits: Vec::new(),
            more: false,
            background: Vec::new(),
            step: 1,
            without: 0,
        })
    }

    /// Looks at an entry. `false`: there are enough hits, and no need to go on.
    pub fn look(&mut self, from: usize, id: EntryId, entry: &Entry) -> bool {
        let source: String = entry.source.spelled().nfc().collect();
        let target: String = entry.target.spelled().nfc().collect();
        let find = |terms: &[Term], text: &str, words| {
            let mut out = Vec::new();
            for term in terms {
                let before = out.len();
                term.find(text, words, self.match_case, &mut out);
                if out.len() == before {
                    return None;
                }
            }
            (!out.is_empty()).then(|| joined(out))
        };
        let mut found = None;
        if self.side != Side::Target {
            found = find(&self.in_source, &source, self.words[0]).map(|f| (false, f));
        }
        if found.is_none() && self.side != Side::Source {
            found = find(&self.in_target, &target, self.words[1]).map(|f| (true, f));
        }
        let Some((in_target, found)) = found else {
            if self.without.is_multiple_of(self.step) {
                self.background.push((source, target));
                if self.background.len() == 2 * BACKGROUND {
                    let mut i = 0;
                    self.background.retain(|_| {
                        i += 1;
                        i % 2 == 1
                    });
                    self.step *= 2;
                }
            }
            self.without += 1;
            return true;
        };
        self.hits.push(Hit {
            from,
            id,
            source,
            target,
            in_target,
            found,
            guess: None,
            changed_by: entry.changed_by.clone(),
            changed_at: entry.changed_at,
            document: entry.document.clone(),
        });
        self.more = self.hits.len() >= ENOUGH;
        !self.more
    }

    /// The hits, the newest first and then the shortest.
    #[must_use]
    pub fn finish(mut self) -> Found {
        let mut counted: Vec<(String, HashMap<String, usize>)> = Vec::new();
        for in_target in [false, true] {
            let mut group: Vec<&mut Hit> = self
                .hits
                .iter_mut()
                .filter(|h| h.in_target == in_target)
                .collect();
            if group.is_empty() {
                continue;
            }
            let background: Vec<&str> = self
                .background
                .iter()
                .take(BACKGROUND)
                .map(|(s, t)| if in_target { s.as_str() } else { t.as_str() })
                .collect();
            let words = self.words[usize::from(!in_target)];
            let guessed = guesses(&group_of(&group), &background, words);
            for (hit, guess) in group.iter_mut().zip(guessed) {
                let Some((range, key)) = guess else { continue };
                let form = hit.other()[range.clone()].to_owned();
                hit.guess = Some(range);
                let at = counted
                    .iter()
                    .position(|(k, _)| *k == key)
                    .unwrap_or_else(|| {
                        counted.push((key, HashMap::new()));
                        counted.len() - 1
                    });
                if let Some((_, forms)) = counted.get_mut(at) {
                    *forms.entry(form).or_default() += 1;
                }
            }
        }
        let mut translations: Vec<(String, usize)> = counted
            .into_iter()
            .filter_map(|(_, forms)| {
                let all = forms.values().sum();
                let most = forms
                    .into_iter()
                    .max_by(|a, b| (a.1, &a.0).cmp(&(b.1, &b.0)))?;
                Some((most.0, all))
            })
            .collect();
        translations.sort_by_key(|(_, n)| std::cmp::Reverse(*n));
        self.hits.sort_by_key(|h| {
            (
                std::cmp::Reverse(h.changed_at),
                h.searched().encode_utf16().count(),
            )
        });
        let more = self.more || self.hits.len() > MOST;
        self.hits.truncate(MOST);
        Found {
            hits: self.hits,
            more,
            translations,
        }
    }
}

/// The other sides of hits, and the words found in each.
fn group_of(hits: &[&mut Hit]) -> Vec<(String, String)> {
    hits.iter()
        .map(|h| {
            let words: Vec<&str> = h
                .found
                .iter()
                .filter_map(|r| h.searched().get(r.clone()))
                .collect();
            (h.other().to_owned(), words.join(" "))
        })
        .collect()
}

/// Places that touch as one.
fn joined(mut all: Vec<Range<usize>>) -> Vec<Range<usize>> {
    all.sort_by_key(|r| r.start);
    let mut out: Vec<Range<usize>> = Vec::with_capacity(all.len());
    for r in all {
        match out.last_mut() {
            Some(last) if r.start <= last.end => last.end = last.end.max(r.end),
            _ => out.push(r),
        }
    }
    out
}

/// A word as the guess compares it.
struct Piece {
    range: Range<usize>,
    key: String,
    unspaced: bool,
}

/// Some words in a row.
struct Group {
    range: Range<usize>,
    key: String,
    words: usize,
    unspaced: bool,
}

fn pieces(text: &str, words: Words) -> Vec<Piece> {
    let stems: HashMap<(usize, usize), String> = if words.cuts_endings() {
        let all = words.find(text).into_iter();
        all.map(|w| ((w.range.start, w.range.end), w.stem))
            .collect()
    } else {
        HashMap::new()
    };
    let mut out = Vec::new();
    let mut at = 0;
    while let Some(c) = text[at..].chars().next() {
        if is_unspaced(c) && c.is_alphabetic() {
            let range = at..at + c.len_utf8();
            at = range.end;
            out.push(Piece {
                key: text[range.clone()].to_owned(),
                range,
                unspaced: true,
            });
            continue;
        }
        if !c.is_alphanumeric() {
            at += c.len_utf8();
            continue;
        }
        let mut end = at;
        let mut rest = text[at..].chars().peekable();
        while let Some(c) = rest.next() {
            let inside = !is_unspaced(c)
                && (c.is_alphanumeric()
                    || is_letter(c) && c != '_'
                    || (matches!(c, '\'' | '-' | '\u{2019}')
                        && rest.peek().is_some_and(|n| n.is_alphanumeric())));
            if !inside {
                break;
            }
            end += c.len_utf8();
        }
        let word = &text[at..end];
        let key = match stems.get(&(at, end)) {
            Some(stem) => format!("#{stem}"),
            None => light_cut(&word.to_lowercase()),
        };
        out.push(Piece {
            range: at..end,
            key,
            unspaced: false,
        });
        at = end;
    }
    out
}

/// "rojo", "roja" and "rojos" are one, where no endings are known.
pub(crate) fn light_cut(word: &str) -> String {
    let n = word.chars().count();
    if n < 4 || !word.chars().all(char::is_alphabetic) {
        return word.to_owned();
    }
    word.chars().take((n - 2).max(3)).collect()
}

/// Every group of words with only spaces between them.
fn groups(text: &str, most: usize, words: Words) -> Vec<Group> {
    let all = pieces(text, words);
    let mut out = Vec::new();
    for (i, first) in all.iter().enumerate() {
        let mut key = String::new();
        for (j, last) in all.iter().enumerate().skip(i).take(most) {
            if j > i {
                let before = &all[j - 1];
                let gap = &text[before.range.end..last.range.start];
                let near = if gap.is_empty() {
                    before.unspaced || last.unspaced
                } else {
                    gap.chars().count() <= 2 && gap.trim().is_empty()
                };
                if !near {
                    break;
                }
                key.push('\u{1}');
            }
            key.push_str(&last.key);
            out.push(Group {
                range: first.range.start..last.range.end,
                key: key.clone(),
                words: j - i + 1,
                unspaced: first.unspaced,
            });
        }
    }
    out
}

/// For each text, the words in it that are probably the translation of the ones found: they are in most of the texts,
/// and seldom in those of the background.
#[allow(clippy::cast_precision_loss)]
fn guesses(
    group: &[(String, String)],
    background: &[&str],
    words: Words,
) -> Vec<Option<(Range<usize>, String)>> {
    let searched = group
        .iter()
        .map(|(_, found)| pieces(found, Words::Other).len())
        .max()
        .unwrap_or(1)
        .max(1);
    let most = (2 * searched + 2).min(8);
    let all: Vec<Vec<Group>> = group.iter().map(|(o, _)| groups(o, most, words)).collect();
    let mut here: HashMap<&str, usize> = HashMap::new();
    for of_text in &all {
        let once: HashSet<&str> = of_text.iter().map(|g| g.key.as_str()).collect();
        for key in once {
            *here.entry(key).or_default() += 1;
        }
    }
    let mut elsewhere: HashMap<&str, usize> = HashMap::new();
    for text in background {
        let once: HashSet<String> = groups(text, most, words)
            .into_iter()
            .map(|g| g.key)
            .collect();
        for key in once {
            if let Some((key, _)) = here.get_key_value(key.as_str()) {
                *elsewhere.entry(key).or_default() += 1;
            }
        }
    }
    // names and numbers are often the same on both sides
    let same: HashSet<String> = group
        .iter()
        .flat_map(|(_, found)| {
            let whole = 0..found.len();
            let all = groups(found, most, words).into_iter();
            all.filter(move |g| g.range == whole).map(|g| g.key)
        })
        .collect();
    let (n, b) = (group.len() as f64, background.len() as f64);
    let nearness = |g: &Group| -> f64 {
        let times = here.get(g.key.as_str()).copied().unwrap_or_default();
        let share = times as f64 / n;
        let others = elsewhere.get(g.key.as_str()).copied().unwrap_or_default() as f64;
        let rare = if background.is_empty() {
            1.0
        } else {
            ((b + 1.0) / (others + 1.0)).ln() / (b + 1.0).ln()
        };
        // about as many words as were searched; two characters for a word where there are no spaces
        let length = if g.unspaced {
            1.0 + 0.15 * g.words.abs_diff(2 * searched) as f64
        } else {
            1.0 + 0.35 * g.words.abs_diff(searched) as f64
        };
        let mut score = share * (0.2 + 0.8 * rare) / length;
        let itself = same.contains(&g.key);
        if itself {
            score = score.max(0.5 + 0.5 * share);
        } else if times < 2 {
            // seen once: nobody can tell
            return 0.0;
        }
        score
    };
    group
        .iter()
        .zip(&all)
        .map(|((text, _), of_text)| {
            let mut best: Option<(f64, &Group)> = None;
            for g in of_text {
                let mut score = nearness(g);
                let letters = text[g.range.clone()].encode_utf16().count();
                // "el", "de", "la"
                if g.words == 1 && letters <= 2 && !g.unspaced && !same.contains(&g.key) {
                    score *= 0.4;
                }
                let better = match best {
                    None => score > 0.0,
                    Some((top, old)) => {
                        score > top
                            || (score.total_cmp(&top).is_eq() && g.range.len() > old.range.len())
                    }
                };
                if better {
                    best = Some((score, g));
                }
            }
            best.filter(|(score, _)| *score >= 0.08)
                .map(|(_, g)| (g.range.clone(), g.key.clone()))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn search(options: &Options, pairs: &[(&str, &str)]) -> Found {
        let mut s = Search::new(options, Words::English, Words::Spanish).unwrap();
        for (i, (source, target)) in pairs.iter().enumerate() {
            let entry = Entry {
                source: (*source).into(),
                target: (*target).into(),
                ..Entry::default()
            };
            s.look(0, i64::try_from(i).unwrap(), &entry);
        }
        s.finish()
    }

    fn query(q: &str) -> Options {
        Options {
            query: q.into(),
            ..Options::default()
        }
    }

    #[test]
    fn words_are_found_and_their_translation_guessed() {
        let pairs = [
            ("Open the settings", "Abrir la configuración"),
            ("Settings were saved", "Se guardó la configuración"),
            ("Close the window", "Cerrar la ventana"),
            ("Subsettings", "Otros"),
        ];
        let f = search(&query("settings"), &pairs);
        assert_eq!(f.hits.len(), 2);
        assert_eq!(f.translations, [("configuración".to_owned(), 2)]);
        assert_eq!(f.hits[0].guessed(), Some("configuración"));
        assert_eq!(search(&query("configuración"), &pairs).hits.len(), 2);
        let parts = Options {
            whole_words: false,
            ..query("settings")
        };
        assert_eq!(search(&parts, &pairs).hits.len(), 3);
        assert_eq!(search(&query("*settings"), &pairs).hits.len(), 3);
        assert_eq!(search(&query("\"the window\""), &pairs).hits.len(), 1);
        assert_eq!(search(&query("window close"), &pairs).hits.len(), 1);
        assert_eq!(search(&query("\"window close"), &pairs).hits.len(), 1);
        let endings = Options {
            endings: true,
            ..query("window setting")
        };
        assert_eq!(search(&endings, &pairs).hits.len(), 0);
        let endings = Options {
            query: "opened".into(),
            ..endings
        };
        assert_eq!(search(&endings, &pairs).hits.len(), 1);
        let case = Options {
            match_case: true,
            ..query("Settings")
        };
        assert_eq!(search(&case, &pairs).hits.len(), 1);
    }

    #[test]
    fn a_query_has_its_limits() {
        for q in ["a", " ", &"x".repeat(201), &"ab ".repeat(21)] {
            assert!(
                Search::new(&query(q), Words::Other, Words::Other).is_err(),
                "{q}"
            );
        }
    }
}
