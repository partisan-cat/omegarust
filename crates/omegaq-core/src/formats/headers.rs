// SPDX-License-Identifier: GPL-3.0-or-later
//! Which language the heading of a column says: `EN`, `es_latam`, `Text_ES`, `Spanish (Argentina)`, `Francés`.
//!
//! The rules come from OmegaQ's Java version (`HeaderLanguage`, `LanguageNames` and `FilterSettings` of its Multilingual
//! filter).

use std::{
    collections::{HashMap, HashSet},
    sync::LazyLock,
};

use unicode_normalization::{UnicodeNormalization, char::is_combining_mark};

type Map = HashMap<&'static str, &'static str>;
type Set = HashSet<&'static str>;

/// The languages, their codes and names.
struct Names {
    old: Map,
    windows: Map,
    country_for_language: Map,
    ambiguous: Map,
    /// `es-latam` is 419.
    variants: Map,
    three: Map,
    languages: Map,
    countries: Map,
    scripts: Set,
    /// Codes that are also English words.
    words: Set,
    two: Set,
    regions: Set,
    locales: Set,
    /// Three letters that are a language nobody would expect.
    known: Set,
}

static NAMES: LazyLock<Names> = LazyLock::new(|| {
    let mut maps: HashMap<&str, Map> = HashMap::new();
    let mut sets: HashMap<&str, Set> = HashMap::new();
    let mut section = "";
    for line in include_str!("../../data/language-names.txt").lines() {
        if line.starts_with('#') {
            continue;
        }
        if let Some(name) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
            section = name;
        } else if let Some((k, v)) = line.split_once('=') {
            maps.entry(section).or_default().entry(k).or_insert(v);
        } else {
            sets.entry(section).or_default().extend(line.split(' '));
        }
    }
    let mut map = |n: &str| maps.remove(n).unwrap_or_default();
    let mut set = |n: &str| sets.remove(n).unwrap_or_default();
    Names {
        old: map("old"),
        windows: map("windows"),
        country_for_language: map("country-for-language"),
        ambiguous: map("ambiguous"),
        variants: map("variants"),
        three: map("three"),
        languages: map("languages"),
        countries: map("countries"),
        scripts: set("scripts"),
        words: set("words"),
        two: set("two"),
        regions: set("regions"),
        locales: set("locales"),
        known: set("known"),
    }
});

/// Codes that are words of a heading too: "Text to translate", "No".
const WORDS: [&str; 26] = [
    "to", "is", "an", "or", "no", "my", "be", "as", "am", "on", "so", "he", "in", "at", "by", "of",
    "if", "do", "go", "up", "us", "we", "id", "ok", "hi", "it",
];

/// A code found in a heading.
#[derive(Debug, Clone)]
struct Found {
    code: String,
    /// It says the country or the writing too.
    variant: bool,
}

fn letters(s: &str) -> bool {
    s.chars().all(char::is_alphabetic)
}

fn title(s: &str) -> String {
    let lower = s.to_lowercase();
    let mut chars = lower.chars();
    chars
        .next()
        .map(|c| c.to_uppercase().chain(chars).collect())
        .unwrap_or_default()
}

fn is_script(s: &str) -> bool {
    NAMES.scripts.contains(s.to_lowercase().as_str())
}

/// `ES_ar` as `es-AR`.
pub(super) fn tidy(code: &str) -> String {
    let code = code.trim().replace('_', "-");
    let mut parts = code.split('-');
    let mut out = parts.next().unwrap_or_default().to_lowercase();
    for p in parts {
        out.push('-');
        out.push_str(&match p.len() {
            2 => p.to_uppercase(),
            4 if letters(p) => title(p),
            _ => p.to_owned(),
        });
    }
    out
}

fn region(language: &str, part: &str) -> Option<String> {
    let p = part.to_lowercase();
    let of = |l: &str| NAMES.variants.get(format!("{l}-{p}").as_str());
    if let Some(v) = of(language).or_else(|| of("*")) {
        return Some((*v).to_owned());
    }
    if p.len() == 3 && p.bytes().all(|b| b.is_ascii_digit()) {
        return Some(p);
    }
    let upper = p.to_uppercase();
    NAMES.regions.contains(upper.as_str()).then_some(upper)
}

/// A language, a writing and a country, each in its own form.
fn parts(code: &str) -> (String, String, String) {
    let code = code.trim().replace('_', "-");
    let mut all = code.split('-');
    let mut language = all.next().unwrap_or_default().to_lowercase();
    if let Some(l) = NAMES.old.get(language.as_str()) {
        language = (*l).to_owned();
    }
    if let Some(l) = NAMES.three.get(language.as_str()) {
        language = (*l).to_owned();
    }
    match language.as_str() {
        "no" => language = "nb".to_owned(),
        "tl" => language = "fil".to_owned(),
        _ => {}
    }
    let (mut script, mut country) = (String::new(), String::new());
    for p in all.filter(|p| !p.is_empty()) {
        if is_script(p) {
            script = p.to_lowercase();
        } else if country.is_empty() {
            match region(&language, p) {
                Some(r) if r.len() == 4 => script = r.to_lowercase(),
                Some(r) => country = r,
                None => country = p.to_uppercase(),
            }
        }
    }
    (language, script, country)
}

/// Whether what a column holds can go to a project's language: `es` and `es-AR` do, `es-ES` and `es-AR` do not.
pub(super) fn matches(column: &str, language: &str) -> bool {
    if column.trim().is_empty() {
        return true;
    }
    if language.trim().is_empty() {
        return false;
    }
    let ((l1, s1, c1), (l2, s2, c2)) = (parts(column), parts(language));
    if l1 != l2 {
        return false;
    }
    if (s1.is_empty() && c1.is_empty()) || (s2.is_empty() && c2.is_empty()) {
        return true;
    }
    if !c1.is_empty() && !c2.is_empty() {
        return c1 == c2 && (s1.is_empty() || s2.is_empty() || s1 == s2);
    }
    if !s1.is_empty() && !s2.is_empty() {
        return s1 == s2;
    }
    if l1 != "zh" {
        return true;
    }
    let script = if s1.is_empty() { s2 } else { s1 };
    let country = if c1.is_empty() { c2 } else { c1 };
    match script.as_str() {
        "hans" => matches!(country.as_str(), "CN" | "SG" | "MY"),
        "hant" => matches!(country.as_str(), "TW" | "HK" | "MO"),
        _ => true,
    }
}

pub(super) fn same(a: &str, b: &str) -> bool {
    parts(a).0 == parts(b).0
}

fn has_variant(code: &str) -> bool {
    let (_, script, country) = parts(code);
    !script.is_empty() || !country.is_empty()
}

fn same_variant(a: &str, b: &str) -> bool {
    has_variant(a) && has_variant(b) && matches(a, b)
}

pub(super) fn among(code: &str, languages: &[String]) -> bool {
    languages.iter().any(|l| matches(code, l))
}

/// The first part of a code, as it is written today.
fn base(code: &str) -> String {
    let code = code.trim().replace('_', "-").to_lowercase();
    let first = code.split('-').next().unwrap_or_default();
    NAMES.old.get(first).map_or(first, |c| c).to_owned()
}

fn in_project(code: &str, languages: &[String]) -> bool {
    let of = base(code);
    languages.iter().any(|l| base(l) == of)
}

/// The language of two or three letters. `any` takes also those that few people know.
fn language(part: &str, project: &[String], any: bool) -> Option<String> {
    let p = part.to_lowercase();
    let p = p.as_str();
    let owned = |s: &&str| (*s).to_owned();
    match p.len() {
        2 => {
            if let Some(country) = NAMES.ambiguous.get(p) {
                let is = |code: &str| project.iter().any(|l| base(l) == code);
                return Some(if !is(p) && is(&base(country)) {
                    (*country).to_owned()
                } else {
                    p.to_owned()
                });
            }
            NAMES
                .old
                .get(p)
                .map(owned)
                .or_else(|| NAMES.two.contains(p).then(|| p.to_owned()))
                .or_else(|| NAMES.country_for_language.get(p).map(owned))
        }
        3 => NAMES
            .windows
            .get(p)
            .or_else(|| NAMES.old.get(p))
            .or_else(|| NAMES.three.get(p))
            .map(owned)
            .or_else(|| (any && NAMES.known.contains(p)).then(|| p.to_owned())),
        _ => None,
    }
}

/// `enUS`, `ptBR`, `zhHant`.
fn joined(part: &str, project: &[String]) -> Option<Found> {
    if !part.is_ascii() {
        return None;
    }
    let small = part.bytes().take_while(u8::is_ascii_lowercase).count();
    let rest = &part[small..];
    let b = rest.as_bytes();
    let is_end = |b: &[u8]| {
        b.len() == 2 && b.iter().all(u8::is_ascii_uppercase)
            || b.len() == 3 && b.iter().all(u8::is_ascii_digit)
            || b.len() == 4
                && b[0].is_ascii_uppercase()
                && b[1..].iter().all(u8::is_ascii_lowercase)
    };
    let one_case = part.len() == 4
        && letters(part)
        && (part == part.to_uppercase() || part == part.to_lowercase());
    let (first, end) = if (2..=3).contains(&small) && is_end(b) {
        (&part[..small], rest)
    } else if one_case {
        part.split_at(2)
    } else {
        return None;
    };
    let code = language(first, project, false).filter(|c| !c.contains('-'))?;
    let found = |code: String| {
        Some(Found {
            code,
            variant: true,
        })
    };
    let capital = end.starts_with(|c: char| c.is_ascii_uppercase()) && end != end.to_uppercase();
    if is_script(end) && capital {
        return found(format!("{code}-{}", title(end)));
    }
    let locale = format!("{code}-{}", end.to_uppercase());
    NAMES
        .locales
        .contains(locale.as_str())
        .then_some(locale)
        .and_then(found)
}

/// Where a piece of a heading stands.
struct Place<'a> {
    whole: bool,
    bracketed: bool,
    before: char,
    after: char,
    chunks: usize,
    parts: Vec<&'a str>,
}

impl Place<'_> {
    /// Whether some of its parts can be a code there, and not a word.
    fn stands(&self, at: usize, count: usize, part: &str, code: &str, project: &[String]) -> bool {
        let all = count == self.parts.len();
        if all && (self.whole || self.bracketed) {
            return true;
        }
        if WORDS.contains(&part.to_lowercase().as_str()) && !in_project(code, project) {
            return false;
        }
        let first = at == 0;
        let last = at + count == self.parts.len();
        if !all && (first || last) {
            let others = self.parts.iter().enumerate();
            let mut others = others.filter(|(i, _)| *i < at || *i >= at + count);
            if others.all(|(_, p)| p.chars().count() >= 3) {
                return true;
            }
        }
        if first && ":/|=>".contains(self.before) || last && ":/|=<".contains(self.after) {
            return true;
        }
        all && self.chunks > 1 && part == part.to_uppercase() && letters(part)
    }

    /// Reads a code that starts at a part; gives how many parts it took.
    fn read(&self, at: usize, project: &[String], out: &mut Vec<Found>) -> usize {
        let part = self.parts[at];
        if let Some(found) = joined(part, project) {
            if self.stands(at, 1, part, &found.code, project) {
                out.push(found);
            }
            return 1;
        }
        if !(2..=3).contains(&part.chars().count()) || !letters(part) {
            return 0;
        }
        let Some(code) = language(part, project, true) else {
            return 0;
        };
        if NAMES.words.contains(part.to_lowercase().as_str()) && !in_project(&code, project) {
            return 0;
        }
        let (first, mut country) = match code.split_once('-') {
            Some((l, c)) => (l.to_owned(), c.to_owned()),
            None => (code.clone(), String::new()),
        };
        let mut script = String::new();
        let mut count = 1;
        if let Some(s) = self.parts.get(at + count).filter(|s| is_script(s))
            && country.is_empty()
        {
            script = title(s);
            count += 1;
        }
        // a name of a region that is not its code: "latam"
        let mut other = false;
        if let Some(p) = self.parts.get(at + count)
            && country.is_empty()
        {
            // Android's "rAR"
            let android = p
                .strip_prefix('r')
                .filter(|r| r.len() == 2 && r.bytes().all(|b| b.is_ascii_uppercase()));
            let found = android.map(str::to_owned).or_else(|| region(&first, p));
            if let Some(r) = found {
                other = r != p.to_uppercase();
                if r.len() == 4 {
                    script = r;
                } else {
                    country = r;
                }
                count += 1;
            }
        }
        let mut whole = first.clone();
        for p in [&script, &country] {
            if !p.is_empty() {
                whole.push('-');
                whole.push_str(p);
            }
        }
        let whole = tidy(&whole);
        let variant = !script.is_empty() || !country.is_empty();
        let alone = count == self.parts.len() && (self.whole || self.bracketed);
        let usual = language(part, project, false).is_some();
        if count > 1 {
            let digits = country.len() == 3 && country.bytes().all(|b| b.is_ascii_digit());
            let fits = !script.is_empty()
                || other
                || digits
                || NAMES
                    .locales
                    .contains(format!("{first}-{country}").as_str())
                || in_project(&whole, project);
            if fits && (usual || alone) {
                out.push(Found {
                    code: whole,
                    variant,
                });
                return count;
            }
            if alone && usual && !WORDS.contains(&part.to_lowercase().as_str()) {
                out.push(Found {
                    code: first,
                    variant: false,
                });
                return count;
            }
            return 0;
        }
        if alone || usual && self.stands(at, count, part, &whole, project) {
            out.push(Found {
                code: whole,
                variant,
            });
        }
        count
    }
}

/// The codes in a heading.
fn codes(heading: &str, project: &[String]) -> Vec<Found> {
    let heading = heading.trim();
    // words with "-", "_" or "+" inside
    let mut chunks: Vec<std::ops::Range<usize>> = Vec::new();
    let chars: Vec<(usize, char)> = heading.char_indices().collect();
    let word = |i: usize| chars.get(i).is_some_and(|c| c.1.is_alphanumeric());
    let mut i = 0;
    while i < chars.len() {
        if !word(i) {
            i += 1;
            continue;
        }
        let start = i;
        while word(i)
            || (i > start && matches!(chars.get(i), Some((_, '-' | '_' | '+'))) && word(i + 1))
        {
            i += 1;
        }
        let end = chars.get(i).map_or(heading.len(), |c| c.0);
        chunks.push(chars[start].0..end);
    }
    let mut out = Vec::new();
    for r in &chunks {
        let chunk = &heading[r.clone()];
        let mut parts: Vec<&str> = chunk.split(['-', '_', '+']).collect();
        if parts.len() > 1 && chunk.starts_with("b+") {
            parts.remove(0);
        }
        let mut before = heading[..r.start].trim_end().chars().rev();
        let before = match (before.next(), before.next()) {
            (Some('-'), Some('>')) => '>',
            (Some(c), _) => c,
            _ => '\0',
        };
        let after = heading[r.end..].trim_start().chars().next().unwrap_or('\0');
        let place = Place {
            whole: *r == (0..heading.len()),
            bracketed: "([{<".contains(before) && ")]}>".contains(after),
            before,
            after,
            chunks: chunks.len(),
            parts,
        };
        let mut i = 0;
        while i < place.parts.len() {
            i += place.read(i, project, &mut out).max(1);
        }
    }
    out
}

/// Without accents, capitals and signs.
fn plain(s: &str) -> String {
    let mut out = String::new();
    for c in s.nfd().filter(|c| !is_combining_mark(*c)) {
        if c.is_alphanumeric() {
            out.extend(c.to_lowercase());
        } else if !out.ends_with(' ') {
            out.push(' ');
        }
    }
    out.trim().to_owned()
}

/// The language that a heading says by its name.
fn name(heading: &str) -> String {
    let plain = plain(heading);
    if plain.is_empty() {
        return String::new();
    }
    let words: Vec<&str> = plain.split(' ').collect();
    for count in (1..=words.len().min(5)).rev() {
        for at in 0..=words.len() - count {
            if let Some(code) = NAMES
                .languages
                .get(words[at..at + count].join(" ").as_str())
            {
                if code.contains('-') {
                    return (*code).to_owned();
                }
                return with_country(code, &words, at, count, heading);
            }
        }
    }
    String::new()
}

/// "Spanish (Argentina)", "English US".
fn with_country(code: &str, words: &[&str], at: usize, count: usize, heading: &str) -> String {
    let capitals: HashSet<String> = heading
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| w.len() == 2 && w.bytes().all(|b| b.is_ascii_uppercase()))
        .map(str::to_lowercase)
        .collect();
    for n in (1..=words.len().min(3)).rev() {
        for i in 0..=words.len() - n {
            if i + n > at && i < at + count {
                continue;
            }
            let word = words[i..i + n].join(" ");
            let country = NAMES.countries.get(word.as_str()).map(|c| (*c).to_owned());
            let country = country.or_else(|| {
                let upper = word.to_uppercase();
                (n == 1 && capitals.contains(&word) && NAMES.regions.contains(upper.as_str()))
                    .then_some(upper)
            });
            if let Some(c) = country {
                let locale = format!("{code}-{c}");
                if NAMES.locales.contains(locale.as_str()) {
                    return locale;
                }
            }
        }
    }
    code.to_owned()
}

/// The language that a heading says, as the project calls it if it is one of the project's; empty if it says none, or
/// one of which the project has two.
pub(super) fn said(heading: &str, project: &[String]) -> String {
    let heading = heading.trim();
    if heading.is_empty() {
        return String::new();
    }
    let name = name(heading);
    let mut codes = codes(heading, project);
    if !name.is_empty() {
        codes.retain(|f| same(&f.code, &name));
    }
    for l in project {
        let variant = |f: &Found| f.variant && same_variant(&f.code, l);
        if codes.iter().any(variant) || !name.is_empty() && same_variant(&name, l) {
            return l.clone();
        }
    }
    let fits = |l: &&String| {
        !name.is_empty() && same(&name, l) && (!has_variant(&name) || matches(&name, l))
            || codes.iter().any(|f| !f.variant && same(&f.code, l))
    };
    let mut found = project.iter().filter(fits);
    if let Some(one) = found.next() {
        // the last one, as Java takes it, is the only one
        return if found.next().is_none() {
            one.clone()
        } else {
            String::new()
        };
    }
    let Some(first) = codes.first() else {
        return name;
    };
    if !has_variant(&first.code) && !name.is_empty() && has_variant(&name) {
        name
    } else {
        tidy(&first.code)
    }
}
