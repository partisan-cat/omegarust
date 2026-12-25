// SPDX-License-Identifier: GPL-3.0-or-later
//! The words by which two texts are compared: without capitals, and in English and Spanish also without the smallest
//! words and the endings, so that "Opening the files" is near "Open file".
//!
//! It gives the same words as the Java version, which uses Apache Lucene 8 (Apache-2.0). The English endings are cut
//! by Martin Porter's algorithm (1980), the Spanish ones by Jacques Savoy's light one (BSD), each written here anew.
//! In other languages every word counts as it is written; Lucene has rules for more of them, which are not here yet.

use std::{collections::HashSet, ops::Range, sync::LazyLock};

use regex::Regex;
use unicode_normalization::{UnicodeNormalization, is_nfc};
use unicode_segmentation::UnicodeSegmentation;

use crate::Language;

/// Goes up when the same text gives other words than before; TMs made with an older number are counted again.
pub const RULES: u32 = 1;

const ENGLISH: [&str; 33] = [
    "a", "an", "and", "are", "as", "at", "be", "but", "by", "for", "if", "in", "into", "is", "it",
    "no", "not", "of", "on", "or", "such", "that", "the", "their", "then", "there", "these",
    "they", "this", "to", "was", "will", "with",
];
static SPANISH: LazyLock<HashSet<&str>> = LazyLock::new(|| {
    include_str!("../../data/stop-es.txt")
        .lines()
        .filter(|l| !l.starts_with('#'))
        .collect()
});
static EMOJI: LazyLock<Option<Regex>> =
    LazyLock::new(|| Regex::new(r"\p{Emoji_Presentation}").ok());
static DIGIT: LazyLock<Option<Regex>> = LazyLock::new(|| Regex::new(r"\p{Nd}").ok());
/// Scripts that write no space between words: each character counts as one.
static UNSPACED: LazyLock<Option<Regex>> = LazyLock::new(|| {
    Regex::new(r"^[\p{Han}\p{Hiragana}\p{Katakana}\p{Thai}\p{Lao}\p{Khmer}\p{Myanmar}\p{Tibetan}]")
        .ok()
});

#[must_use]
pub fn is_unspaced(c: char) -> bool {
    // the first of them is Thai
    c >= '\u{0E00}'
        && UNSPACED
            .as_ref()
            .is_some_and(|r| r.is_match(c.encode_utf8(&mut [0; 4])))
}

/// How the words of a language are compared.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Words {
    English,
    Spanish,
    Other,
}

/// A word of a text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Word {
    pub range: Range<usize>,
    /// What it is compared by.
    pub stem: String,
}

impl Words {
    #[must_use]
    pub fn of(language: &Language) -> Self {
        match language.base() {
            "en" => Self::English,
            "es" => Self::Spanish,
            _ => Self::Other,
        }
    }

    /// Whether other endings of a word are known as the same word.
    #[must_use]
    pub fn cuts_endings(self) -> bool {
        self != Self::Other
    }

    /// The words that count: no numbers, no signs.
    #[must_use]
    pub fn find(self, text: &str) -> Vec<Word> {
        let mut out = Vec::new();
        for (at, word) in text.split_word_bound_indices() {
            let first = word.chars().next().unwrap_or_default();
            let counts = word.contains(char::is_alphanumeric)
                || (!first.is_ascii() && EMOJI.as_ref().is_some_and(|e| e.is_match(word)));
            if !counts {
                continue;
            }
            if is_unspaced(first) {
                for (i, c) in word.char_indices().filter(|(_, c)| c.is_alphabetic()) {
                    out.push(Word {
                        range: at + i..at + i + c.len_utf8(),
                        stem: c.to_string(),
                    });
                }
                continue;
            }
            let digit = if word.is_ascii() {
                word.contains(|c: char| c.is_ascii_digit())
            } else {
                DIGIT.as_ref().is_some_and(|d| d.is_match(word))
            };
            if digit {
                continue;
            }
            if let Some(stem) = self.stem(word) {
                out.push(Word {
                    range: at..at + word.len(),
                    stem,
                });
            }
        }
        out
    }

    /// What a word is compared by; `None` when it is too common to count.
    fn stem(self, word: &str) -> Option<String> {
        let word = if self == Self::English {
            [
                "'s",
                "'S",
                "\u{2019}s",
                "\u{2019}S",
                "\u{FF07}s",
                "\u{FF07}S",
            ]
            .iter()
            .find_map(|end| word.strip_suffix(end))
            .unwrap_or(word)
        } else {
            word
        };
        let lower = word.to_lowercase();
        match self {
            Self::English => (!ENGLISH.contains(&lower.as_str())).then(|| porter(&lower)),
            Self::Spanish => (!SPANISH.contains(lower.as_str())).then(|| light_spanish(&lower)),
            Self::Other => Some(lower),
        }
    }

    /// The words of a text as numbers, which is all that a comparison needs.
    #[must_use]
    pub fn numbers(self, text: &str) -> Vec<u32> {
        let words = if is_nfc(text) {
            self.find(text)
        } else {
            self.find(&text.nfc().collect::<String>())
        };
        words.iter().map(|w| number(&w.stem)).collect()
    }
}

/// FNV-1a. The numbers are kept in TM files, so this must stay as it is.
#[must_use]
pub fn number(word: &str) -> u32 {
    word.bytes().fold(0x811C_9DC5, |n, b| {
        (n ^ u32::from(b)).wrapping_mul(0x0100_0193)
    })
}

/// How near two texts are, in %, by their words. The most words that are looked at are 1,000.
#[must_use]
pub fn similarity(a: &[u32], b: &[u32]) -> u8 {
    let longest = a.len().max(b.len());
    if longest == 0 {
        return 0;
    }
    let same = longest.saturating_sub(distance(a, b));
    u8::try_from(100 * same / longest).unwrap_or(100)
}

/// How many words must be added, taken out or changed to get from one to the other.
fn distance(a: &[u32], b: &[u32]) -> usize {
    // an empty text is as far as the other one is long, however long that is
    if a.is_empty() || b.is_empty() {
        return a.len().max(b.len());
    }
    let (a, b) = (&a[..a.len().min(1000)], &b[..b.len().min(1000)]);
    let mut line: Vec<usize> = (0..=a.len()).collect();
    for (j, w) in b.iter().enumerate() {
        let mut before = std::mem::replace(&mut line[0], j + 1);
        for (i, v) in a.iter().enumerate() {
            let new = (before + usize::from(v != w))
                .min(line[i] + 1)
                .min(line[i + 1] + 1);
            before = std::mem::replace(&mut line[i + 1], new);
        }
    }
    line[a.len()]
}

/// Savoy's light stemmer for Spanish: the marks on the vowels, plurals and the last vowel go.
fn light_spanish(word: &str) -> String {
    let mut s: Vec<char> = word.chars().collect();
    if s.len() < 5 {
        return word.to_owned();
    }
    for c in &mut s {
        *c = match *c {
            'à' | 'á' | 'â' | 'ä' => 'a',
            'ò' | 'ó' | 'ô' | 'ö' => 'o',
            'è' | 'é' | 'ê' | 'ë' => 'e',
            'ù' | 'ú' | 'û' | 'ü' => 'u',
            'ì' | 'í' | 'î' | 'ï' => 'i',
            c => c,
        };
    }
    let n = s.len();
    let keep = match s.as_mut_slice() {
        [.., 'o' | 'a' | 'e'] => n - 1,
        [.., 'e', 's', 'e', 's'] => n - 2,
        [.., c @ 'c', 'e', 's'] => {
            *c = 'z';
            n - 2
        }
        [.., 'o' | 'a' | 'e', 's'] => n - 2,
        _ => n,
    };
    s.truncate(keep);
    s.into_iter().collect()
}

/// Porter's stemmer for English, with the small changes of its author's later versions.
fn porter(word: &str) -> String {
    let b: Vec<char> = word.chars().collect();
    if b.len() < 3 {
        return word.to_owned();
    }
    let j = b.len();
    let mut p = Porter { b, j };
    p.plurals();
    if p.ends("y") && p.has_vowel() {
        p.set("i");
    }
    p.replace(&[
        ("ational", "ate"),
        ("tional", "tion"),
        ("enci", "ence"),
        ("anci", "ance"),
        ("izer", "ize"),
        ("bli", "ble"),
        ("alli", "al"),
        ("entli", "ent"),
        ("eli", "e"),
        ("ousli", "ous"),
        ("ization", "ize"),
        ("ation", "ate"),
        ("ator", "ate"),
        ("alism", "al"),
        ("iveness", "ive"),
        ("fulness", "ful"),
        ("ousness", "ous"),
        ("aliti", "al"),
        ("iviti", "ive"),
        ("biliti", "ble"),
        ("logi", "log"),
    ]);
    p.replace(&[
        ("icate", "ic"),
        ("ative", ""),
        ("alize", "al"),
        ("iciti", "ic"),
        ("ical", "ic"),
        ("ful", ""),
        ("ness", ""),
    ]);
    p.endings();
    p.last_letters();
    p.b.into_iter().collect()
}

struct Porter {
    b: Vec<char>,
    /// Where the ending starts that was found last.
    j: usize,
}

impl Porter {
    fn consonant(&self, i: usize) -> bool {
        match self.b[i] {
            'a' | 'e' | 'i' | 'o' | 'u' => false,
            'y' => i == 0 || !self.consonant(i - 1),
            _ => true,
        }
    }

    /// How many times a vowel is followed by a consonant before the ending.
    fn measure(&self) -> usize {
        let kinds: Vec<bool> = (0..self.j).map(|i| self.consonant(i)).collect();
        kinds.windows(2).filter(|w| !w[0] && w[1]).count()
    }

    fn has_vowel(&self) -> bool {
        (0..self.j).any(|i| !self.consonant(i))
    }

    fn double(&self) -> bool {
        let n = self.b.len();
        n > 1 && self.b[n - 1] == self.b[n - 2] && self.consonant(n - 1)
    }

    /// The first `n` letters end in consonant, vowel, consonant, and the last one is not w, x or y: "hop", not "snow".
    fn short(&self, n: usize) -> bool {
        n > 2
            && self.consonant(n - 1)
            && !self.consonant(n - 2)
            && self.consonant(n - 3)
            && !matches!(self.b[n - 1], 'w' | 'x' | 'y')
    }

    fn ends(&mut self, end: &str) -> bool {
        let n = end.chars().count();
        let found = n <= self.b.len() && self.b[self.b.len() - n..].iter().copied().eq(end.chars());
        if found {
            self.j = self.b.len() - n;
        }
        found
    }

    fn set(&mut self, new: &str) {
        self.b.truncate(self.j);
        self.b.extend(new.chars());
    }

    fn plurals(&mut self) {
        if self.ends("sses") || self.ends("ies") {
            self.b.truncate(self.b.len() - 2);
        } else if self.ends("s") && !self.ends("ss") {
            self.b.pop();
        }
        if self.ends("eed") {
            if self.measure() > 0 {
                self.b.pop();
            }
        } else if (self.ends("ed") || self.ends("ing")) && self.has_vowel() {
            self.b.truncate(self.j);
            if self.ends("at") || self.ends("bl") || self.ends("iz") {
                self.b.push('e');
            } else if self.double() {
                if !matches!(self.b.last(), Some('l' | 's' | 'z')) {
                    self.b.pop();
                }
            } else if self.measure() == 1 && self.short(self.b.len()) {
                // the ending is still the one cut off before
                self.set("e");
            }
        }
    }

    /// The first of the endings that is there gives way to another one, if enough is left before it.
    fn replace(&mut self, endings: &[(&str, &str)]) {
        for (old, new) in endings {
            if self.ends(old) {
                if self.measure() > 0 {
                    self.set(new);
                }
                return;
            }
        }
    }

    fn endings(&mut self) {
        let found = [
            "al", "ance", "ence", "er", "ic", "able", "ible", "ant", "ement", "ment", "ent",
        ]
        .iter()
        .any(|e| self.ends(e))
            || (self.ends("ion") && self.j > 0 && matches!(self.b[self.j - 1], 's' | 't'))
            || ["ou", "ism", "ate", "iti", "ous", "ive", "ize"]
                .iter()
                .any(|e| self.ends(e));
        if found && self.measure() > 1 {
            self.b.truncate(self.j);
        }
    }

    fn last_letters(&mut self) {
        // measured on the whole word, as its author does
        self.j = self.b.len();
        if self.b.last() == Some(&'e') {
            let n = self.measure();
            if n > 1 || (n == 1 && !self.short(self.b.len() - 1)) {
                self.b.pop();
                self.j -= 1;
            }
        }
        if self.b.last() == Some(&'l') && self.double() && self.measure() > 1 {
            self.b.pop();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_that_count() {
        let stems = |w: Words, s: &str| {
            w.find(s)
                .into_iter()
                .map(|w| w.stem)
                .collect::<Vec<_>>()
                .join(" ")
        };
        assert_eq!(
            stems(
                Words::English,
                "The player's 2 files are Opening; v2 hopping"
            ),
            "player file open hop"
        );
        assert_eq!(
            stems(Words::Spanish, "Las acciones de los jóvenes veces"),
            "accion joven vez"
        );
        assert_eq!(stems(Words::Other, "Die Häuser 3"), "die häuser");
        assert_eq!(
            stems(Words::Other, "これはカタ。ไทย"),
            "こ れ は カ タ ไ ท ย"
        );
        assert_eq!(
            Words::English.numbers("Cafe\u{301}s"),
            Words::English.numbers("cafés")
        );
    }

    #[test]
    fn any_letters_are_a_word() {
        // endings on endings, on words of any length
        let parts = [
            "", "e", "l", "ll", "s", "y", "a", "ed", "ing", "ion", "ation", "ble", "ize", "ies",
            "é",
        ];
        for a in parts {
            for b in parts {
                for c in parts {
                    for d in parts {
                        let word = [a, b, c, d].concat();
                        assert!(porter(&word).len() <= word.len() + 1);
                        light_spanish(&word);
                    }
                }
            }
        }
        assert_eq!(porter("vanille"), "vanil");
    }

    #[test]
    fn nearness() {
        let near =
            |a: &str, b: &str| similarity(&Words::English.numbers(a), &Words::English.numbers(b));
        assert_eq!(near("Open the file", "opening files"), 100);
        assert_eq!(near("Open the red file now", "Open the blue file"), 50);
        assert_eq!(near("", "1 2"), 0);
        assert_eq!(near("One", ""), 0);
    }
}
