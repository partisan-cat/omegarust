// SPDX-License-Identifier: GPL-3.0-or-later
//! What the columns of a table hold: the source, a language, names, comments, length limits. A guess for the person who
//! imports it, from the headings and from what is in the cells.
//!
//! The rules come from OmegaQ's Java version (`ColumnGuesser` and `TextLanguage` of its Multilingual filter).

use std::{
    collections::{HashMap, HashSet},
    sync::LazyLock,
};

use super::{
    headers::{among, matches, said, same, tidy},
    table::Role,
};

const COMMENTS: &str = "comment comments note notes description desc instruction instructions remark remarks \
                        explanation hint info dev developer comentario comentarios nota notas observaciones observación \
                        descripción descripcion instrucciones commentaire commentaires remarque remarques kommentar \
                        kommentare anmerkung anmerkungen hinweis hinweise bemerkung bemerkungen beschreibung notiz \
                        notizen commento commenti descrizione istruzioni comentário comentários observação observações \
                        descrição descricao";
const IDS: &str = "id ids key keys identifier stringid string_id context ctx resname token clave identificador contexto \
                   clé cle identifiant contexte schlüssel kennung kontext chiave identificativo contesto chave";
const LIMITS: &str = "max limit length len chars maxlength maxlen maxchars charlimit máx máximo maximo longitud límite \
                      limite longueur länge maximallänge zeichen zeichenlimit zeichenbegrenzung lunghezza massimo massima \
                      comprimento máxima";
/// Of a limit: it is one in pixels.
const PIXELS: &str = "px pixel pixels píxel píxeles width ancho largeur breite larghezza largura";
const NOTHING: &str = "characters screenshot screenshots image img link url path file audio sound voice status date \
                       version required priority count size width platform row no number num index speaker character \
                       labels tags estado fecha versión imagen captura archivo ruta enlace prioridad personaje statut \
                       fichier lien chemin priorité datei pfad datum bild priorität stato immagine percorso priorità \
                       arquivo caminho imagem prioridade";
const SOURCES: &str = "source original src text string master origen fuente texto texte quelle quelltext ausgangstext \
                       originaltext originale testo sorgente origem";
const TARGETS: &str = "target translation translated trans tgt localized localised localization localisation loc \
                       language lang traducción traduccion traducido traducida destino idioma traduction traduit \
                       traduite cible langue übersetzung übersetzt ziel zieltext zielsprache sprache traduzione tradotto \
                       lingua tradução traducao traduzido alvo";

/// What a column seems to be.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Guess {
    pub role: Role,
    /// Of a translation; empty if it is not clear.
    pub language: String,
    /// The heading says it, not only what is in the cells.
    pub heading: bool,
}

#[derive(Debug, Default)]
pub(crate) struct Guesses {
    /// The first row has headings.
    pub first_row: bool,
    pub columns: Vec<Guess>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Empty,
    Number,
    YesNo,
    Link,
    Id,
    Text,
}

fn kind(cell: &str) -> Kind {
    let s = cell.trim();
    if s.is_empty() {
        return Kind::Empty;
    }
    let lower = s.to_lowercase();
    if is_number(s) {
        Kind::Number
    } else if "yes no true false y n x ✓ ✔ si sí"
        .split(' ')
        .any(|w| w == lower)
    {
        Kind::YesNo
    } else if is_link(&lower) {
        Kind::Link
    } else if is_id(s) {
        Kind::Id
    } else {
        Kind::Text
    }
}

fn is_number(s: &str) -> bool {
    let s = s.strip_prefix(['-', '+']).unwrap_or(s);
    let s = s.strip_suffix('%').unwrap_or(s);
    s.ends_with(|c: char| c.is_ascii_digit())
        && s.chars()
            .all(|c| c.is_ascii_digit() || " \t\n\u{B}\u{C}\r.,".contains(c))
}

fn is_link(lower: &str) -> bool {
    if ["http://", "https://", "www.", "ftp://", "mailto:"]
        .iter()
        .any(|p| lower.starts_with(p))
    {
        return !lower.contains([' ', '\t', '\n', '\u{B}', '\u{C}', '\r']);
    }
    let ends = "png jpg jpeg gif svg webp mp3 wav ogg mp4 pdf txt json xml htm html";
    lower.rsplit_once('.').is_some_and(|(name, end)| {
        ends.split(' ').any(|e| e == end)
            && !name.is_empty()
            && name
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || "_.-/\\".contains(c))
    })
}

/// `menu.open`, `menuOpen`, `item12`.
fn is_id(s: &str) -> bool {
    if !s
        .chars()
        .all(|c| c.is_alphanumeric() || "_.-:/#[]".contains(c))
    {
        return false;
    }
    let chars: Vec<char> = s.chars().collect();
    let joined = chars
        .windows(3)
        .any(|w| w[0].is_alphanumeric() && "_.:/#".contains(w[1]) && w[2].is_alphanumeric());
    let camel = chars
        .windows(2)
        .any(|w| w[0].is_lowercase() && w[1].is_uppercase());
    let mixed = chars.iter().any(|c| c.is_alphabetic()) && chars.iter().any(|c| c.is_numeric());
    joined || camel || mixed
}

fn kind_of(cells: &[&str]) -> Kind {
    let kinds: Vec<Kind> = cells
        .iter()
        .map(|c| kind(c))
        .filter(|k| *k != Kind::Empty)
        .collect();
    if kinds.is_empty() {
        return Kind::Empty;
    }
    [Kind::Number, Kind::YesNo, Kind::Link, Kind::Id]
        .into_iter()
        .find(|k| kinds.iter().filter(|x| *x == k).count() * 10 >= kinds.len() * 7)
        .unwrap_or(Kind::Text)
}

fn mostly_different(cells: &[&str]) -> bool {
    let full: Vec<&str> = cells
        .iter()
        .map(|c| c.trim())
        .filter(|c| !c.is_empty())
        .collect();
    let different = full.iter().collect::<HashSet<_>>().len();
    !full.is_empty() && different * 10 >= full.len() * 9
}

/// The words of a heading, and all of it joined by `_`.
pub(crate) fn words(heading: &str) -> HashSet<String> {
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
    let mut out: HashSet<String> = lower
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(str::to_owned)
        .collect();
    out.insert(lower.split_whitespace().collect::<Vec<_>>().join("_"));
    out
}

fn any(words: &HashSet<String>, list: &str) -> bool {
    list.split_whitespace().any(|w| words.contains(w))
}

fn cell<'a>(rows: &[Vec<&'a str>], row: usize, column: usize) -> &'a str {
    rows[row].get(column).map_or("", |c| c.trim())
}

/// What the columns of these rows seem to be, for a project from `source` into `targets`.
pub(crate) fn guess(rows: &[Vec<&str>], source: &str, targets: &[String]) -> Guesses {
    let width = rows.iter().map(Vec::len).max().unwrap_or(0);
    let source = source.trim();
    let mut all: Vec<String> = Vec::new();
    if !source.is_empty() {
        all.push(source.to_owned());
    }
    all.extend(targets.iter().cloned());
    let first_row = has_headings(rows, width, &all);
    let from = usize::from(first_row);
    let mut out = Guesses {
        first_row,
        columns: vec![Guess::default(); width],
    };
    let of = |column: usize| -> Vec<&str> {
        (from..rows.len()).map(|r| cell(rows, r, column)).collect()
    };
    let mut texts: Vec<usize> = Vec::new();
    let mut numbers: Vec<usize> = Vec::new();
    for (column, guess) in out.columns.iter_mut().enumerate() {
        let heading = if first_row { cell(rows, 0, column) } else { "" };
        if let Some(g) = by_heading(heading, source, &all, targets) {
            *guess = Guess { heading: true, ..g };
            continue;
        }
        let cells = of(column);
        match kind_of(&cells) {
            Kind::Number => numbers.push(column),
            Kind::Id if mostly_different(&cells) => guess.role = Role::Id,
            Kind::Text => texts.push(column),
            _ => {}
        }
    }
    let script = script_of_language(source);
    // whether each Latin language of the project is one that a text can be told to be in
    let told = !all.is_empty()
        && all
            .iter()
            .all(|l| script_of_language(l) != Some("Latin") || SAMPLES.knows(l));
    let read: Vec<(Option<String>, Option<&str>)> = texts
        .iter()
        .map(|&c| {
            let cells = of(c);
            let script = script_of(&cells);
            let language = if told && script.as_deref() == Some("Latin") {
                SAMPLES.detect(&cells)
            } else {
                None
            };
            (script, language)
        })
        .collect();
    if !out.columns.iter().any(|g| g.role == Role::Source) {
        let fits = |i: &usize| script.is_none() || script == read[*i].0.as_deref();
        let all_texts = 0..texts.len();
        let found = all_texts
            .clone()
            .find(|&i| !source.is_empty() && read[i].1.is_some_and(|l| same(l, source)))
            .or_else(|| {
                all_texts.clone().filter(fits).find(|&i| match read[i].1 {
                    // a language that is not the source's
                    Some(l) => source.is_empty() && !among(l, targets),
                    None => true,
                })
            })
            .or_else(|| all_texts.clone().find(fits));
        if let Some(i) = found {
            out.columns[texts[i]].role = Role::Source;
        }
    }
    for (&column, (script, language)) in texts.iter().zip(&read) {
        if out.columns[column].role == Role::Source {
            continue;
        }
        if !targets.is_empty()
            && let Some(s) = script
            && !all
                .iter()
                .any(|l| script_of_language(l) == Some(s.as_str()))
        {
            continue;
        }
        if let Some(l) = language {
            out.columns[column] = by_language(l, source, targets);
            continue;
        }
        let mut same_script = targets
            .iter()
            .filter(|t| script.is_some() && script_of_language(t) == script.as_deref());
        let one = same_script.next().filter(|_| same_script.next().is_none());
        out.columns[column] = Guess {
            role: Role::Target,
            language: one
                .filter(|_| script.as_deref() != Some("Latin"))
                .map(|l| tidy(l))
                .unwrap_or_default(),
            heading: false,
        };
    }
    let source = out.columns.iter().position(|g| g.role == Role::Source);
    if let Some(source) = source
        && !out.columns.iter().any(|g| g.role == Role::MaxLength)
    {
        let limits = numbers
            .into_iter()
            .find(|&n| look_like_limits(rows, from, n, source));
        if let Some(n) = limits {
            out.columns[n].role = Role::MaxLength;
        }
    }
    out
}

fn by_language(language: &str, source: &str, targets: &[String]) -> Guess {
    let of: Vec<&String> = targets.iter().filter(|t| same(t, language)).collect();
    let guess = |role, language: &str| Guess {
        role,
        language: language.to_owned(),
        heading: false,
    };
    match of.as_slice() {
        [one] => guess(Role::Target, &tidy(one)),
        [_, _, ..] => guess(Role::Target, ""),
        // the same language twice: somebody explains the text
        [] if !source.is_empty() && same(language, source) => guess(Role::Comment, ""),
        [] if !targets.is_empty() => Guess::default(),
        [] => guess(Role::Target, ""),
    }
}

fn by_heading(heading: &str, source: &str, all: &[String], targets: &[String]) -> Option<Guess> {
    if heading.is_empty() {
        return None;
    }
    let words = words(heading);
    let role = |role| {
        Some(Guess {
            role,
            ..Guess::default()
        })
    };
    if any(&words, COMMENTS) {
        return role(Role::Comment);
    }
    if any(&words, LIMITS) {
        return role(if any(&words, PIXELS) {
            Role::MaxWidth
        } else {
            Role::MaxLength
        });
    }
    if ["text style", "textstyle", "font style"].contains(&heading.trim().to_lowercase().as_str()) {
        return role(Role::Style);
    }
    if any(&words, IDS) {
        return role(Role::Id);
    }
    if any(&words, NOTHING) {
        return role(Role::Ignore);
    }
    let language = said(heading, all);
    let is_target = any(&words, TARGETS);
    if !language.is_empty() {
        let is_source = !source.is_empty() && !is_target;
        if is_source && matches(&language, source) && matches(source, &language) {
            return role(Role::Source);
        }
        if targets.is_empty() || among(&language, targets) {
            return Some(Guess {
                role: Role::Target,
                language: tidy(&language),
                heading: true,
            });
        }
        return role(if is_source && same(&language, source) {
            Role::Source
        } else {
            Role::Ignore
        });
    }
    if is_target {
        return role(Role::Target);
    }
    if any(&words, SOURCES) {
        return role(Role::Source);
    }
    None
}

fn has_headings(rows: &[Vec<&str>], width: usize, languages: &[String]) -> bool {
    if rows.len() < 2 {
        return false;
    }
    let (mut known, mut other, mut all) = (0, 0, 0);
    for column in 0..width {
        let heading = cell(rows, 0, column);
        if heading.is_empty() {
            continue;
        }
        all += 1;
        let words = words(heading);
        if !said(heading, languages).is_empty()
            || [COMMENTS, IDS, LIMITS, NOTHING, SOURCES, TARGETS]
                .iter()
                .any(|l| any(&words, l))
        {
            known += 1;
        }
        let cells: Vec<&str> = (1..rows.len()).map(|r| cell(rows, r, column)).collect();
        let below = kind_of(&cells);
        if !matches!(below, Kind::Empty | Kind::Text) && kind_of(&[heading]) != below {
            other += 1;
        }
    }
    all > 0 && (known * 2 >= all || other > 0)
}

/// Whole numbers, most of them round, that are no less than the length of the text and do not only go up.
fn look_like_limits(rows: &[Vec<&str>], from: usize, column: usize, source: usize) -> bool {
    let (mut all, mut enough, mut round) = (0, 0, 0);
    let mut only_up = true;
    let mut last = -1_i64;
    for r in from..rows.len() {
        let (n, text) = (cell(rows, r, column), cell(rows, r, source));
        if n.is_empty() || text.is_empty() {
            continue;
        }
        let (whole, rest) = n.split_once('.').unwrap_or((n, "0"));
        let is_whole = (1..=5).contains(&whole.len())
            && whole.bytes().all(|b| b.is_ascii_digit())
            && !rest.is_empty()
            && rest.bytes().all(|b| b == b'0');
        let Some(n) = whole.parse::<i64>().ok().filter(|n| is_whole && *n > 0) else {
            return false;
        };
        all += 1;
        enough += usize::from(usize::try_from(n).is_ok_and(|n| n >= text.chars().count()));
        round += usize::from(n % 5 == 0);
        only_up &= n > last;
        last = n;
    }
    all >= 5 && enough * 10 >= all * 9 && round * 10 >= all * 6 && !only_up
}

/// The writing that most letters are in.
fn script_of(cells: &[&str]) -> Option<String> {
    let mut counts: Vec<(&str, usize)> = Vec::new();
    for c in cells
        .iter()
        .flat_map(|c| c.chars())
        .filter(|c| c.is_alphabetic())
    {
        let script = script_of_char(c);
        match counts.iter_mut().find(|(s, _)| *s == script) {
            Some((_, n)) => *n += 1,
            None => counts.push((script, 1)),
        }
    }
    let mut best: Option<(&str, usize)> = None;
    for (s, n) in counts {
        if best.is_none_or(|(_, m)| n > m) {
            best = Some((s, n));
        }
    }
    best.map(|(s, _)| s.to_owned())
}

/// The writings that [`script_of_language`] knows; all others are one.
fn script_of_char(c: char) -> &'static str {
    match u32::from(c) {
        0x41..=0x24F | 0x1E00..=0x1EFF | 0x2C60..=0x2C7F | 0xA720..=0xA7FF | 0xFF21..=0xFF5A => {
            "Latin"
        }
        0x370..=0x3FF | 0x1F00..=0x1FFF => "Greek",
        0x400..=0x52F | 0x1C80..=0x1C8F | 0x2DE0..=0x2DFF | 0xA640..=0xA69F => "Cyrillic",
        0x530..=0x58F => "Armenian",
        0x590..=0x5FF | 0xFB1D..=0xFB4F => "Hebrew",
        0x600..=0x6FF | 0x750..=0x77F | 0x8A0..=0x8FF | 0xFB50..=0xFDFF | 0xFE70..=0xFEFF => {
            "Arabic"
        }
        0x900..=0x97F | 0xA8E0..=0xA8FF => "Devanagari",
        0xE00..=0xE7F => "Thai",
        0x10A0..=0x10FF | 0x1C90..=0x1CBF | 0x2D00..=0x2D2F => "Georgian",
        0x1100..=0x11FF | 0x3130..=0x318F | 0xAC00..=0xD7FF => "Korean",
        0x3005..=0x30FF
        | 0x31F0..=0x31FF
        | 0x3400..=0x9FFF
        | 0xF900..=0xFAFF
        | 0xFF66..=0xFF9F
        | 0x20000..=0x3FFFF => "Japanese/Chinese",
        _ => "other",
    }
}

fn script_of_language(code: &str) -> Option<&'static str> {
    let code = code.trim().to_lowercase();
    if code.is_empty() {
        return None;
    }
    Some(match code.split(['-', '_']).next().unwrap_or_default() {
        "ja" | "zh" => "Japanese/Chinese",
        "ko" => "Korean",
        "ru" | "uk" | "be" | "bg" | "sr" | "mk" | "kk" | "ky" | "mn" => "Cyrillic",
        "el" => "Greek",
        "ar" | "fa" | "ur" | "ps" => "Arabic",
        "he" | "yi" => "Hebrew",
        "th" => "Thai",
        "hi" | "mr" | "ne" => "Devanagari",
        "hy" => "Armenian",
        "ka" => "Georgian",
        _ => "Latin",
    })
}

/// How often each three letters come in some languages.
struct Samples {
    languages: Vec<(&'static str, HashMap<String, u32>, usize)>,
    vocabulary: usize,
}

static SAMPLES: LazyLock<Samples> = LazyLock::new(|| {
    let mut all = HashSet::new();
    let mut languages = Vec::new();
    for line in include_str!("../../data/language-samples.txt").lines() {
        let Some((code, text)) = line.split_once('=').filter(|_| !line.starts_with('#')) else {
            continue;
        };
        let triples = triples(&[text]);
        let total = triples.len();
        let mut counts: HashMap<String, u32> = HashMap::new();
        for t in triples {
            all.insert(t.clone());
            *counts.entry(t).or_default() += 1;
        }
        languages.push((code, counts, total));
    }
    Samples {
        languages,
        vocabulary: all.len(),
    }
});

fn triples(texts: &[&str]) -> Vec<String> {
    let mut out = Vec::new();
    for text in texts {
        for word in text.to_lowercase().split(|c: char| !c.is_alphabetic()) {
            if word.is_empty() {
                continue;
            }
            let spaced: Vec<char> = format!(" {word} ").chars().collect();
            out.extend(spaced.windows(3).map(|w| w.iter().collect::<String>()));
        }
    }
    out
}

/// How well some letters fit a language: the average of the logarithms of how probable each three are.
fn score(triples: &[String], counts: &HashMap<String, u32>, all: f64) -> f64 {
    let of = |t: &String| (f64::from(counts.get(t).copied().unwrap_or(0) + 1) / all).ln();
    let sum: f64 = triples.iter().map(of).sum();
    #[expect(clippy::cast_precision_loss, reason = "numbers of letters")]
    let n = triples.len().max(1) as f64;
    sum / n
}

/// How much better these texts fit the first language than the second one; `None` if one of them is not known.
pub(crate) fn fits_better(texts: &[&str], first: &str, second: &str) -> Option<f64> {
    let triples = triples(texts);
    let of = |language: &str| {
        let code = language.trim().to_lowercase();
        let base = code.split(['-', '_']).next().unwrap_or_default().to_owned();
        let mut all = SAMPLES.languages.iter();
        let (_, counts, total) = all.find(|(l, ..)| *l == base)?;
        #[expect(clippy::cast_precision_loss, reason = "numbers of letters")]
        let all = (total + SAMPLES.vocabulary) as f64;
        Some(score(&triples, counts, all))
    };
    Some(of(first)? - of(second)?)
}

impl Samples {
    fn knows(&self, language: &str) -> bool {
        let code = language.trim().to_lowercase();
        let base = code.split(['-', '_']).next().unwrap_or_default();
        self.languages.iter().any(|(l, ..)| *l == base)
    }

    /// The language of some texts, if there is enough of them and it is clear.
    fn detect(&self, texts: &[&str]) -> Option<&'static str> {
        let triples = triples(texts);
        if triples.len() < 20 {
            return None;
        }
        #[expect(clippy::cast_precision_loss, reason = "numbers of letters")]
        let float = |n: usize| n as f64;
        let (mut best, mut second) = ((f64::NEG_INFINITY, None), f64::NEG_INFINITY);
        for (code, counts, total) in &self.languages {
            let all = float(total + self.vocabulary);
            let score = score(&triples, counts, all);
            if score > best.0 {
                second = best.0;
                best = (score, Some(*code));
            } else if score > second {
                second = score;
            }
        }
        best.1.filter(|_| best.0 - second >= 0.15)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kinds_of_cells() {
        for (cell, is) in [
            ("", Kind::Empty),
            ("1 200,5 %", Kind::Text),
            ("-1.200%", Kind::Number),
            ("Sí", Kind::YesNo),
            ("https://x.y/z", Kind::Link),
            ("img/a.PNG", Kind::Link),
            ("menu.open", Kind::Id),
            ("menuOpen", Kind::Id),
            ("Open", Kind::Text),
            ("Open it", Kind::Text),
        ] {
            assert_eq!(kind(cell), is, "{cell}");
        }
    }

    /// What Java's guesser says of 1500 tables and 2620 headings. Needs `samples/answer-key`.
    #[test]
    fn as_in_java() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../samples/answer-key/columns/columns.jsonl");
        let Ok(key) = std::fs::read_to_string(path) else {
            return;
        };
        let (mut all, mut wrong) = (0, 0);
        for line in key.lines() {
            let v: serde_json::Value = serde_json::from_str(line).unwrap();
            let strings = |v: &serde_json::Value| -> Vec<String> {
                let list = v.as_array().into_iter().flatten();
                list.map(|s| s.as_str().unwrap().to_owned()).collect()
            };
            let targets = strings(&v["targets"]);
            let (mine, java) = if let Some(heading) = v["header"].as_str() {
                (
                    said(heading, &targets),
                    v["language"].as_str().unwrap().to_owned(),
                )
            } else {
                let rows: Vec<Vec<String>> =
                    v["rows"].as_array().unwrap().iter().map(&strings).collect();
                let rows: Vec<Vec<&str>> = rows
                    .iter()
                    .map(|r| r.iter().map(String::as_str).collect())
                    .collect();
                let g = guess(&rows, v["source"].as_str().unwrap(), &targets);
                let columns = g.columns.iter().map(|c| {
                    let role = match c.role {
                        Role::MaxLength => "maxlen",
                        Role::Id => "context",
                        r => r.name(),
                    };
                    if c.language.is_empty() {
                        role.to_owned()
                    } else {
                        format!("{role}:{}", c.language)
                    }
                });
                let columns: Vec<String> = columns.collect();
                (
                    format!("{} {columns:?}", g.first_row),
                    format!("{} {:?}", v["first"], strings(&v["columns"])),
                )
            };
            all += 1;
            if mine != java {
                wrong += 1;
                if wrong < 25 {
                    eprintln!("{line}\n  java {java}\n  rust {mine}");
                }
            }
        }
        eprintln!("{all} looked at, {wrong} different");
        assert_eq!(wrong, 0);
    }
}
