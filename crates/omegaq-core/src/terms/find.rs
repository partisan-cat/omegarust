// SPDX-License-Identifier: GPL-3.0-or-later
//! Finds a term in a text, word by word or by its pattern. The same rules serve the source (which terms a segment has)
//! and the translation (whether they were used). They come from OmegaQ's Java version (`TermMatcher`).

use std::{collections::HashMap, ops::Range, sync::LazyLock};

use regex::Regex;
use unicode_normalization::{UnicodeNormalization, is_nfc};

use super::matching::{Case, Matching, Way, expression, without_wildcards};
use crate::{Language, segmentation::Pattern, tm::words::Words};

static WORD: LazyLock<Option<Regex>> =
    LazyLock::new(|| Regex::new(r"[\p{L}\p{M}\p{N}]+(?:['\x{2019}\-][\p{L}\p{M}\p{N}]+)*").ok());

/// A word of a text, and how it is compared.
#[derive(Clone, Debug)]
pub(super) struct Word {
    pub range: Range<usize>,
    pub text: String,
    pub lower: String,
    /// What the language's rules make of it; not for words so common that they do not count.
    pub stem: Option<String>,
}

/// A text cut into words, to look for many terms in it.
#[derive(Clone, Debug, Default)]
pub struct Cut {
    pub(super) text: String,
    lower: String,
    pub(super) words: Vec<Word>,
    /// Where the characters of the text were before they were composed, if they were not.
    places: Option<Vec<usize>>,
}

/// A term, ready to be looked for.
#[derive(Debug)]
pub struct Sought {
    term: String,
    pub(super) words: Vec<Word>,
    matching: Matching,
    pattern: Option<Pattern>,
    /// The forms written out.
    forms: Vec<Sought>,
}

/// Finds terms in texts of one language.
#[derive(Clone, Copy, Debug)]
pub struct Finder {
    words: Words,
}

/// Whether it is written without spaces between its words: then it is found anywhere, as written.
pub(super) fn is_unspaced(term: &str) -> bool {
    term.chars().any(crate::tm::words::is_unspaced)
}

impl Finder {
    #[must_use]
    pub fn new(language: &Language) -> Self {
        Self {
            words: Words::of(language),
        }
    }

    fn cut_words(self, text: &str) -> Vec<Word> {
        let Some(word) = WORD.as_ref() else {
            return Vec::new();
        };
        word.find_iter(text)
            .map(|m| {
                let lower = m.as_str().to_lowercase();
                let stem = self.words.cuts_endings().then(|| {
                    let mut found = self.words.find(&lower);
                    (found.len() == 1).then(|| found.remove(0).stem)
                });
                Word {
                    range: m.range(),
                    text: m.as_str().to_owned(),
                    lower,
                    stem: stem.flatten(),
                }
            })
            .collect()
    }

    /// Cuts a text into words. A tag, `U+FFFC` in [`crate::Text::chars`], is no letter, so it ends a word.
    #[must_use]
    pub fn cut(self, text: &str) -> Cut {
        let (text, places) = if is_nfc(text) {
            (text.to_owned(), None)
        } else {
            let mut out = String::new();
            let mut places = Vec::new();
            // a letter and its marks together
            let mut from = 0;
            let mut starts: Vec<usize> = text
                .char_indices()
                .filter(|(_, c)| unicode_normalization::char::canonical_combining_class(*c) == 0)
                .map(|(i, _)| i)
                .skip_while(|&i| i == 0)
                .collect();
            starts.push(text.len());
            for to in starts {
                let before = out.len();
                out.extend(text[from..to].nfc());
                places.extend((before..out.len()).map(|_| from));
                from = to;
            }
            places.push(text.len());
            (out, Some(places))
        };
        Cut {
            words: self.cut_words(&text),
            lower: text.to_lowercase(),
            text,
            places,
        }
    }

    /// Makes a term ready to be looked for.
    #[must_use]
    pub fn sought(self, term: &str, matching: &Matching) -> Sought {
        let term: String = term.trim().nfc().collect();
        let pattern = (matching.way == Way::Custom && !matching.pattern.trim().is_empty())
            .then(|| {
                let mut e = expression(&matching.pattern);
                if matching.case != Case::Exact {
                    e.insert_str(0, "(?i)");
                }
                // a wrong one finds nothing
                Pattern::new(&e).ok()
            })
            .flatten();
        let forms = matching.forms.iter().map(|f| {
            let exact = Matching {
                way: Way::Exact,
                forms: Vec::new(),
                ..matching.clone()
            };
            self.sought(f, &exact)
        });
        Sought {
            words: self.cut_words(&term),
            forms: forms.collect(),
            matching: matching.clone(),
            pattern,
            term,
        }
    }
}

impl Sought {
    /// Whether it can only be where a word starts with its first word, or has the same stem.
    pub(super) fn by_first_word(&self) -> bool {
        matches!(self.matching.way, Way::Forms | Way::Exact | Way::Prefix)
            && self.forms.is_empty()
            && !self.words.is_empty()
            && !is_unspaced(&self.term)
    }

    /// Where the term is in a text; places that overlap count once.
    #[must_use]
    pub fn find(&self, text: &Cut) -> Vec<Range<usize>> {
        let mut out = Vec::new();
        self.add(text, &mut out);
        for form in &self.forms {
            form.add(text, &mut out);
        }
        out.sort_by_key(|r| (r.start, std::cmp::Reverse(r.end)));
        let mut end = 0;
        out.retain(|r| {
            let keep = r.start >= end;
            if keep {
                end = r.end;
            }
            keep
        });
        if let Some(places) = &text.places {
            for r in &mut out {
                let at = |i: usize| places.get(i).copied().unwrap_or(0);
                *r = at(r.start)..at(r.end);
            }
        }
        out
    }

    fn add(&self, text: &Cut, out: &mut Vec<Range<usize>>) {
        if self.term.is_empty() {
            return;
        }
        if self.matching.way == Way::Custom && !self.matching.pattern.trim().is_empty() {
            self.by_pattern(text, out);
        } else if is_unspaced(&self.term) {
            self.as_written(text, out);
        } else {
            self.by_words(text, out);
        }
    }

    fn by_words(&self, text: &Cut, out: &mut Vec<Range<usize>>) {
        let Some((first, others)) = self.words.split_first() else {
            return;
        };
        'words: for (i, word) in text.words.iter().enumerate() {
            if !self.is_word(first, word) {
                continue;
            }
            let mut last = i;
            for wanted in others {
                let found = (last + 1..text.words.len())
                    .take(1 + usize::from(self.matching.gap))
                    .take_while(|&j| {
                        let between = text.words[j - 1].range.end..text.words[j].range.start;
                        !text.text[between]
                            .contains(['.', '!', '?', ';', ':', '\u{3002}', '\u{ff01}', '\u{ff1f}'])
                    })
                    .find(|&j| self.is_word(wanted, &text.words[j]));
                let Some(j) = found else {
                    continue 'words;
                };
                last = j;
            }
            out.push(word.range.start..text.words[last].range.end);
        }
    }

    fn is_word(&self, term: &Word, word: &Word) -> bool {
        if !case_fits(&term.text, &word.text, self.matching.case) {
            return false;
        }
        let (a, b) = (term.lower.as_str(), word.lower.as_str());
        a == b
            || match self.matching.way {
                Way::Exact => false,
                Way::Prefix => is_prefix(a, b),
                Way::Fuzzy => {
                    is_prefix(a, b)
                        || (a.chars().count() >= 4 && b.contains(a))
                        || likeness(a, b) >= u32::from(self.matching.fuzzy)
                }
                Way::Forms | Way::Custom => {
                    is_prefix(a, b) || (term.stem.is_some() && term.stem == word.stem)
                }
            }
    }

    fn as_written(&self, text: &Cut, out: &mut Vec<Range<usize>>) {
        let lower = self.term.to_lowercase();
        // the places are only the same if every letter is as long as its small one
        let (within, term) =
            if text.lower.len() == text.text.len() && lower.len() == self.term.len() {
                (&text.lower, &lower)
            } else {
                (&text.text, &self.term)
            };
        for (at, _) in within.match_indices(term.as_str()) {
            let range = at..at + term.len();
            if text
                .text
                .get(range.clone())
                .is_some_and(|found| case_fits(&self.term, found, self.matching.case))
            {
                out.push(range);
            }
        }
    }

    fn by_pattern(&self, text: &Cut, out: &mut Vec<Range<usize>>) {
        let Some(pattern) = &self.pattern else {
            return;
        };
        let own = &self.matching.pattern;
        // the letters that the pattern itself has
        let mut letters = String::new();
        let mut inside = false;
        for c in own.chars() {
            match c {
                '{' => inside = true,
                '}' => inside = false,
                '?' => {}
                c if !inside => letters.push(c),
                _ => {}
            }
        }
        let letters = without_wildcards(&letters);
        for (start, end) in pattern.find_all(&text.text) {
            let fits = self.matching.case != Case::Permissive
                || own.starts_with('/')
                || case_fits(&letters, &text.text[start..end], Case::Permissive);
            if end > start && fits {
                out.push(start..end);
            }
        }
    }
}

/// The word starts with the term, and what follows is at most half of it.
fn is_prefix(term: &str, word: &str) -> bool {
    word.starts_with(term) && {
        let n = word.chars().count();
        n - term.chars().count() <= n / 2
    }
}

/// How much alike two words are, in %.
fn likeness(a: &str, b: &str) -> u32 {
    let (a, b): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
    let longest = a.len().max(b.len());
    if a.is_empty() || b.is_empty() {
        return 0;
    }
    let mut line: Vec<usize> = (0..=b.len()).collect();
    for (i, x) in a.iter().enumerate() {
        let mut before = std::mem::replace(&mut line[0], i + 1);
        for (j, y) in b.iter().enumerate() {
            let new = (before + usize::from(x != y))
                .min(line[j] + 1)
                .min(line[j + 1] + 1);
            before = std::mem::replace(&mut line[j + 1], new);
        }
    }
    let same = longest.saturating_sub(line[b.len()]);
    // rounded
    u32::try_from((200 * same + longest) / (2 * longest)).unwrap_or(100)
}

/// The rule about capitals, letter by letter as far as both go: endings are free.
fn case_fits(term: &str, found: &str, case: Case) -> bool {
    case == Case::Ignore
        || term
            .chars()
            .zip(found.chars())
            .filter(|(a, _)| a.is_alphabetic())
            .all(|(a, b)| {
                (!a.is_uppercase() || b.is_uppercase())
                    && (case != Case::Exact || !a.is_lowercase() || b.is_lowercase())
            })
}

/// Which of many terms can be in a text, without trying them all.
#[derive(Debug, Default)]
pub(super) struct Index {
    /// By the first word in small letters.
    first: HashMap<String, Vec<usize>>,
    stems: HashMap<String, Vec<usize>>,
    /// Those that must always be tried.
    others: Vec<usize>,
}

impl Index {
    pub fn add(&mut self, number: usize, sought: &Sought) {
        if !sought.by_first_word() {
            self.others.push(number);
            return;
        }
        let word = &sought.words[0];
        self.first
            .entry(word.lower.clone())
            .or_default()
            .push(number);
        if let (Way::Forms, Some(stem)) = (sought.matching.way, &word.stem) {
            self.stems.entry(stem.clone()).or_default().push(number);
        }
    }

    /// In order, each once.
    pub fn candidates(&self, text: &Cut) -> Vec<usize> {
        let mut out = self.others.clone();
        for word in &text.words {
            for (at, c) in word.lower.char_indices() {
                if let Some(all) = self.first.get(&word.lower[..at + c.len_utf8()]) {
                    out.extend(all);
                }
            }
            if let Some(all) = word.stem.as_ref().and_then(|s| self.stems.get(s)) {
                out.extend(all);
            }
        }
        out.sort_unstable();
        out.dedup();
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn found<'a>(language: &str, term: &str, cell: &str, text: &'a str) -> Vec<&'a str> {
        let finder = Finder::new(&language.parse().unwrap());
        let sought = finder.sought(term, &Matching::read(cell));
        let ranges = sought.find(&finder.cut(text));
        ranges.into_iter().map(|r| &text[r]).collect()
    }

    #[test]
    fn endings() {
        assert_eq!(found("en", "bookmark", "", "My bookmarks"), ["bookmarks"]);
        assert_eq!(found("es", "botón", "", "Los botones."), ["botones"]);
        assert_eq!(found("en", "save", "", "a saved file"), ["saved"]);
        assert!(found("en", "save", "match=exact", "a saved file").is_empty());
        // more than half would follow
        assert!(found("en", "art", "match=prefix", "articulate").is_empty());
        assert_eq!(found("en", "art", "match=prefix", "arts"), ["arts"]);
    }

    #[test]
    fn capitals() {
        assert_eq!(found("en", "IT", "", "IT is it"), ["IT"]);
        assert_eq!(found("en", "save", "", "SAVE Save"), ["SAVE", "Save"]);
        assert_eq!(found("en", "Save", "case=exact", "SAVE Save"), ["Save"]);
        assert_eq!(found("en", "IT", "case=ignore", "IT is it"), ["IT", "it"]);
    }

    #[test]
    fn several_words() {
        assert_eq!(
            found("en", "search engine", "", "Search engines, search. Engine"),
            ["Search engines"]
        );
        assert!(found("en", "turn off", "", "turn it off").is_empty());
        assert_eq!(
            found("en", "turn off", "gap=1", "turn it off"),
            ["turn it off"]
        );
    }

    #[test]
    fn patterns_forms_and_fuzzy() {
        let text = "glorifies glorify glorif anleitung Gebrauchsanleitung";
        assert_eq!(
            found("en", "glorify", "pattern=glorif|y", text),
            ["glorifies", "glorify"]
        );
        assert_eq!(
            found("de", "anleitung", "match=fuzzy", text),
            ["anleitung", "Gebrauchsanleitung"]
        );
        assert_eq!(found("en", "go", "forms=went", "He went"), ["went"]);
        assert_eq!(found("en", "x", "pattern=/lv\\d+/", "lv12 xlv1"), ["lv12"]);
    }

    #[test]
    fn without_spaces_and_not_composed() {
        assert_eq!(found("ja", "剣", "", "炎の剣を持つ"), ["剣"]);
        // the n and its tilde are two characters here
        let text = "Una man\u{303}ana clara";
        assert_eq!(found("es", "mañana", "", text), ["man\u{303}ana"]);
        assert_eq!(found("es", "clara", "", text), ["clara"]);
    }
}
