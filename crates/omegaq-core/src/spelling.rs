// SPDX-License-Identifier: GPL-3.0-or-later
//! Spelling: which words of a translation are in no dictionary, and what they may have been meant to be. The
//! dictionaries are Hunspell's; some come with the program (`data/dictionaries`), others can be added as files.

use std::{
    collections::{HashMap, HashSet},
    io::{Read as _, Write as _},
    ops::Range,
    path::{Path, PathBuf},
    sync::{LazyLock, Mutex, PoisonError, RwLock},
};

use regex::Regex;
use spellbook::Dictionary;

use crate::{Error, Language, Result, Text, formats::read_file, terms::Glossary, text::PLACE};

/// A dictionary that comes with the program: its language, its rules and its words.
type Packed = (&'static str, &'static [u8], &'static [u8]);

macro_rules! packed {
    ($($code:literal)*) => {
        [$((
            $code,
            include_bytes!(concat!("../data/dictionaries/", $code, ".aff.gz")),
            include_bytes!(concat!("../data/dictionaries/", $code, ".dic.gz")),
        ),)*]
    };
}

static PACKED: [Packed; 10] =
    packed!["en" "en-GB" "es" "es-AR" "es-MX" "fr" "de" "it" "pt" "pt-PT"];

/// Words that they lack.
const MORE: &str = include_str!("../data/dictionaries/more.txt");

/// So many guesses for a word at most.
const GUESSES: usize = 7;

/// Letters, with an apostrophe or a hyphen inside.
static WORD: LazyLock<Option<Regex>> =
    LazyLock::new(|| Regex::new(r"[\p{L}\p{M}\p{Nd}_]+(?:['’\-‑][\p{L}\p{M}\p{Nd}_]+)*").ok());
/// What is no language: addresses, names of files, and codes that nobody has marked as tags.
static CODE: LazyLock<Option<Regex>> = LazyLock::new(|| {
    Regex::new(
        r#"(?x) (?:https?|ftp)://[^\s<>"']+ | www\.[^\s<>"']+ | [\w.+-]+@[\w-]+(?:\.[\w-]+)+
        | [\w-]+(?:\.[\w-]+)*\.(?:[a-z][a-z0-9]{1,4})\b | </?[A-Za-z][^<>]*> | &[A-Za-z]+;
        | \{[^{}\s]*\} | %(?:[0-9]+\$)?[a-zA-Z@] | \\[nrt]"#,
    )
    .ok()
});

/// The dictionary that suits a language best, of these codes: that of the region, or one of the language.
fn best<'a>(language: &Language, all: impl Iterator<Item = &'a str>) -> Option<&'a str> {
    let all: Vec<&str> = all.collect();
    let same = |code: &str| all.iter().copied().find(|c| c.eq_ignore_ascii_case(code));
    let base = language.base();
    // the others of a region are nearer to one of these than to the first
    let region = language.code().split('-').next_back().unwrap_or_default();
    let near = match (base, region) {
        ("es", r) if r != "es" && r != "ES" => "es-MX",
        ("en", "AU" | "NZ" | "IE" | "ZA" | "IN") => "en-GB",
        ("pt", "AO" | "MZ" | "CV") => "pt-PT",
        _ => base,
    };
    same(language.code())
        .or_else(|| same(near))
        .or_else(|| same(base))
        .or_else(|| {
            let of_base = |c: &&str| c.split('-').next() == Some(base);
            all.iter().copied().find(of_base)
        })
}

fn unpacked(bytes: &[u8]) -> Result<String> {
    let mut out = String::new();
    flate2::read::GzDecoder::new(bytes).read_to_string(&mut out)?;
    Ok(out)
}

/// A file of a dictionary, in the encoding that its rules name.
fn decoded(bytes: &[u8], encoding: &'static encoding_rs::Encoding) -> String {
    encoding.decode(bytes).0.into_owned()
}

/// The encoding that a file of rules names.
fn encoding(rules: &[u8]) -> &'static encoding_rs::Encoding {
    let start = String::from_utf8_lossy(rules);
    let named = start.lines().find_map(|l| {
        let name = l.trim_start_matches('\u{FEFF}').strip_prefix("SET")?;
        // Hunspell writes "ISO8859-1"
        let name = name.trim().replace("ISO8859", "ISO-8859");
        encoding_rs::Encoding::for_label(name.replace("microsoft-cp", "windows-").as_bytes())
    });
    named.unwrap_or(encoding_rs::WINDOWS_1252)
}

fn read(name: &str, rules: &str, words: &str) -> Result<Dictionary> {
    Dictionary::new(rules, words).map_err(|e| Error::new("spelling.damaged", &[&name, &e]))
}

/// The dictionaries that were added, by the codes of their languages.
#[must_use]
pub fn added(folder: &Path) -> Vec<(String, PathBuf)> {
    let files = std::fs::read_dir(folder).into_iter().flatten().flatten();
    let mut out: Vec<(String, PathBuf)> = files
        .map(|f| f.path())
        .filter(|p| p.extension().is_some_and(|e| e == "dic") && p.with_extension("aff").is_file())
        .filter_map(|p| Some((p.file_stem()?.to_str()?.to_owned(), p)))
        .collect();
    out.sort();
    out
}

/// The languages of the dictionaries that come with the program.
#[must_use]
pub fn included() -> Vec<&'static str> {
    PACKED.iter().map(|p| p.0).collect()
}

/// The language in a name such as `es_AR` or `de_DE_frami`.
fn language_in(name: &str) -> Option<Language> {
    let mut parts = name.split(['_', '-', '.']);
    let base = parts.next().filter(|b| (2..=3).contains(&b.len()))?;
    let region = parts.next().filter(|r| r.len() == 2 || r.len() == 4);
    let code = region.map_or_else(|| base.to_owned(), |r| format!("{base}-{r}"));
    code.parse().ok()
}

/// Adds a dictionary to a folder: a `.dic` or `.aff` file, whose other half is beside it, or an extension of
/// LibreOffice (`.oxt`), which may have several. The languages that it is for.
///
/// # Errors
/// When it is no dictionary, its name does not say its language, or it cannot be written.
pub fn add(file: &Path, folder: &Path) -> Result<Vec<Language>> {
    let name = file.file_name().unwrap_or_default().to_string_lossy();
    let ending = file.extension().unwrap_or_default().to_string_lossy();
    let mut pairs: Vec<(String, Vec<u8>, Vec<u8>)> = Vec::new();
    match ending.to_ascii_lowercase().as_str() {
        "dic" | "aff" => {
            let stem = file.file_stem().unwrap_or_default().to_string_lossy();
            let half = |e: &str| read_file(&file.with_extension(e));
            pairs.push((stem.into_owned(), half("aff")?, half("dic")?));
        }
        "oxt" | "zip" => {
            let wrong = |e: &dyn std::fmt::Display| Error::new("spelling.none", &[&name, &e]);
            let bytes = read_file(file)?;
            let mut zip =
                zip::ZipArchive::new(std::io::Cursor::new(bytes)).map_err(|e| wrong(&e))?;
            let names: Vec<String> = zip.file_names().flatten().map(|n| n.into_owned()).collect();
            let mut part = |n: &str| -> Result<Vec<u8>> {
                let mut out = Vec::new();
                let part = zip.by_name(n).map_err(|e| wrong(&e))?;
                // no dictionary is so long
                part.take(100_000_000).read_to_end(&mut out)?;
                Ok(out)
            };
            for rules in names.iter().filter(|n| n.ends_with(".aff")) {
                let words = format!("{}.dic", rules.trim_end_matches(".aff"));
                if names.contains(&words) {
                    let stem = rules.rsplit('/').next().unwrap_or_default();
                    let stem = stem.trim_end_matches(".aff").to_owned();
                    pairs.push((stem, part(rules)?, part(&words)?));
                }
            }
        }
        _ => {}
    }
    let mut out = Vec::new();
    for (stem, rules, words) in pairs {
        let Some(language) = language_in(&stem) else {
            continue;
        };
        let encoding = encoding(&rules);
        let (rules, words) = (decoded(&rules, encoding), decoded(&words, encoding));
        read(&stem, &rules, &words)?;
        std::fs::create_dir_all(folder)?;
        let to = folder.join(language.code());
        // in UTF-8, so its rules must say so
        let lines = rules.lines().filter(|l| !l.starts_with("SET"));
        let rules: Vec<&str> = ["SET UTF-8"].into_iter().chain(lines).collect();
        crate::files::write_whole(&to.with_extension("aff"), rules.join("\n").as_bytes())?;
        crate::files::write_whole(&to.with_extension("dic"), words.as_bytes())?;
        out.push(language);
    }
    if out.is_empty() {
        return Err(Error::new("spelling.none", &[&name, &""]));
    }
    Ok(out)
}

/// Looks up words in one language.
pub struct Speller {
    dictionary: Dictionary,
    /// The language of the dictionary, which may be of another region.
    pub code: String,
    /// The words that the person added, and where they are kept.
    own: RwLock<HashSet<String>>,
    file: Option<PathBuf>,
    /// Words of the terms in use, and those of [`MORE`]; in small letters.
    terms: RwLock<HashSet<String>>,
    more: HashSet<String>,
    /// What was looked up already.
    known: Mutex<HashMap<String, bool>>,
}

impl std::fmt::Debug for Speller {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Speller")
            .field("code", &self.code)
            .finish_non_exhaustive()
    }
}

/// The apostrophe of dictionaries, and no soft hyphens.
fn written(word: &str) -> String {
    word.replace('’', "'")
        .replace('‑', "-")
        .replace('\u{AD}', "")
}

impl Speller {
    /// The dictionary for a language, `None` if there is none. `folder` is the person's: `dictionaries` in it has the
    /// ones that were added, and `words` the words that were.
    ///
    /// # Errors
    /// When a dictionary or the words cannot be read.
    pub fn open(language: &Language, folder: Option<&Path>) -> Result<Option<Self>> {
        let added = folder.map(|f| added(&f.join("dictionaries")));
        let added = added.unwrap_or_default();
        let mine = best(language, added.iter().map(|(code, _)| code.as_str()));
        let theirs = best(language, PACKED.iter().map(|p| p.0));
        // one that somebody added goes first, unless only the other one is of the region
        let exact = |c: Option<&str>| c.is_some_and(|c| c.eq_ignore_ascii_case(language.code()));
        let mine = mine.filter(|m| exact(Some(m)) || !exact(theirs));
        let (code, dictionary) =
            if let Some((code, path)) = added.iter().find(|(c, _)| mine == Some(c.as_str())) {
                let rules = read_file(&path.with_extension("aff"))?;
                let encoding = encoding(&rules);
                let words = decoded(&read_file(path)?, encoding);
                (
                    code.clone(),
                    read(code, &decoded(&rules, encoding), &words)?,
                )
            } else if let Some((code, rules, words)) = PACKED.iter().find(|p| Some(p.0) == theirs) {
                let (rules, words) = (unpacked(rules)?, unpacked(words)?);
                ((*code).to_owned(), read(code, &rules, &words)?)
            } else {
                return Ok(None);
            };
        // the words of a language are for all of its regions
        let file = folder.map(|f| f.join("words").join(format!("{}.txt", language.base())));
        let own = match &file {
            Some(f) if f.is_file() => String::from_utf8_lossy(&read_file(f)?)
                .trim_start_matches('\u{FEFF}')
                .lines()
                .map(|l| l.trim().to_owned())
                .filter(|l| !l.is_empty())
                .collect(),
            _ => HashSet::new(),
        };
        Ok(Some(Self {
            dictionary,
            code,
            own: RwLock::new(own),
            file,
            terms: RwLock::default(),
            more: more(language).collect(),
            known: Mutex::default(),
        }))
    }

    /// Takes the words of the terms in use as right.
    pub fn set_terms(&self, glossary: &Glossary) {
        *self.terms.write().unwrap_or_else(PoisonError::into_inner) = words_of_terms(glossary);
        self.forget();
    }

    /// Looks everything up again.
    fn forget(&self) {
        let mut known = self.known.lock().unwrap_or_else(PoisonError::into_inner);
        known.clear();
    }

    fn is_term(&self, word: &str) -> bool {
        let word = word.to_lowercase();
        let terms = self.terms.read().unwrap_or_else(PoisonError::into_inner);
        terms.contains(&word) || self.more.contains(&word)
    }

    fn is_own(&self, word: &str) -> bool {
        let own = self.own.read().unwrap_or_else(PoisonError::into_inner);
        // a word with a small letter may start a sentence
        own.contains(word) || own.contains(&word.to_lowercase())
    }

    /// Whether a word is right, as far as anybody can tell.
    #[must_use]
    pub fn knows(&self, word: &str) -> bool {
        let word = written(word);
        let known = || self.known.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(right) = known().get(&word) {
            return *right;
        }
        let one = |w: &str| self.dictionary.check(w) || self.is_term(w) || self.is_own(w);
        let right = one(&word) || word.contains('-') && word.split('-').all(one);
        known().insert(word, right);
        right
    }

    /// The words of a translation that are not right. `source` is what it is the translation of: names in it are.
    #[must_use]
    pub fn wrong(&self, text: &str, source: &str) -> Vec<Range<usize>> {
        let (Some(words), Some(codes)) = (WORD.as_ref(), CODE.as_ref()) else {
            return Vec::new();
        };
        let mut codes = codes.find_iter(text).map(|m| m.range()).peekable();
        let mut out = Vec::new();
        for word in words.find_iter(text) {
            while codes.next_if(|c| c.end <= word.start()).is_some() {}
            if codes.peek().is_some_and(|c| c.start < word.end()) {
                continue;
            }
            let w = word.as_str();
            if is_language(w) && !self.knows(w) && !is_name(w, source) {
                out.push(word.range());
            }
        }
        out
    }

    /// The same for a text with tags: the words, as they are written in it.
    #[must_use]
    pub fn wrong_words(&self, text: &Text, source: &Text) -> Vec<String> {
        let chars = text.chars();
        let (mut out, mut at) = (Vec::new(), 0);
        // a tag that stands for text ends a word, bold does not
        let mut plain = String::with_capacity(chars.len());
        let mut tags = text.tags().iter();
        for (i, _) in chars.match_indices(PLACE) {
            plain.push_str(&chars[at..i]);
            at = i + PLACE.len_utf8();
            if tags.next().is_none_or(|t| t.turn().is_none()) {
                plain.push(PLACE);
            }
        }
        plain.push_str(&chars[at..]);
        for r in self.wrong(&plain, source.chars()) {
            let word = plain[r].to_owned();
            if !out.contains(&word) {
                out.push(word);
            }
        }
        out
    }

    /// What a word may have been meant to be, the likeliest first.
    #[must_use]
    pub fn guesses(&self, word: &str) -> Vec<String> {
        let mut out = Vec::new();
        self.dictionary.suggest(&written(word), &mut out);
        // "arvoles" is two mistakes away from "árboles", but "arboles" is a word too
        let mut with = Vec::with_capacity(out.len());
        for (i, guess) in out.into_iter().enumerate() {
            let others = if i < 3 { accented(&guess) } else { Vec::new() };
            with.push(guess);
            for other in others {
                if self.dictionary.check(&other) && !with.contains(&other) {
                    with.push(other);
                }
            }
        }
        with.truncate(GUESSES);
        with
    }

    /// Adds a word to the person's own, for every project.
    ///
    /// # Errors
    /// When they cannot be written.
    pub fn learn(&self, word: &str) -> Result<()> {
        let word = written(word);
        let new = {
            let mut own = self.own.write().unwrap_or_else(PoisonError::into_inner);
            own.insert(word.clone())
        };
        // others of the same word are right now too
        self.forget();
        if let Some(file) = self.file.as_ref().filter(|_| new) {
            if let Some(folder) = file.parent() {
                std::fs::create_dir_all(folder)?;
            }
            let mut file = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(file)?;
            writeln!(file, "{word}")?;
        }
        Ok(())
    }
}

/// The word with an accent on one of its vowels, if it has none.
fn accented(word: &str) -> Vec<String> {
    const VOWELS: [(char, char); 5] = [('a', 'á'), ('e', 'é'), ('i', 'í'), ('o', 'ó'), ('u', 'ú')];
    if !word.is_ascii() {
        return Vec::new();
    }
    let vowels = word.char_indices().filter_map(|(i, c)| {
        let (_, with) = VOWELS.iter().find(|(plain, _)| *plain == c)?;
        Some(format!("{}{with}{}", &word[..i], &word[i + 1..]))
    });
    vowels.collect()
}

/// The words of [`MORE`] for a language.
fn more(language: &Language) -> impl Iterator<Item = String> {
    let lines = MORE.lines().filter_map(|l| l.split_once(": "));
    let mine = lines.filter(|(code, _)| *code == language.base() || *code == language.code());
    mine.flat_map(|(_, words)| words.split(' '))
        .map(str::to_owned)
}

/// Whether this is a word of a language, and no number, code or abbreviation: `HTML`, `x86`, `fileName`.
fn is_language(word: &str) -> bool {
    let mut letters = word.chars();
    letters.next();
    // no dictionary here has words of scripts without spaces: they are another language in the text
    let other = |c: char| {
        use unicode_script::{Script, UnicodeScript as _};
        matches!(
            c.script(),
            Script::Han | Script::Hiragana | Script::Katakana | Script::Thai
        )
    };
    !word.contains(other)
        && word.chars().nth(1).is_some()
        && !word.contains(|c: char| c == '_' || c.is_numeric())
        // a capital inside; "D'Artagnan" and "Jean-Luc" have one after a sign
        && !word
            .chars()
            .zip(letters)
            .any(|(a, b)| a.is_alphabetic() && b.is_uppercase())
}

/// Whether the source has the word too, with a capital: a name.
fn is_name(word: &str, source: &str) -> bool {
    word.starts_with(char::is_uppercase)
        && WORD
            .as_ref()
            .is_some_and(|w| w.find_iter(source).any(|m| m.as_str() == word))
}

/// The words of the translations in term bases, but not of those that must not be used.
fn words_of_terms(glossary: &Glossary) -> HashSet<String> {
    let entries = glossary.bases().flat_map(|(b, _)| &b.entries);
    let good = entries
        .flat_map(|e| &e.target)
        .filter(|t| t.matching.status != crate::terms::Status::Forbidden);
    let words = good.flat_map(|t| WORD.as_ref().map(|w| w.find_iter(&t.text)));
    words
        .flatten()
        .map(|m| written(m.as_str()).to_lowercase())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn speller(code: &str) -> Speller {
        let language = code.parse().unwrap();
        Speller::open(&language, None).unwrap().unwrap()
    }

    fn wrong(s: &Speller, text: &str, source: &str) -> Vec<String> {
        let all = s.wrong(text, source).into_iter();
        all.map(|r| text[r].to_owned()).collect()
    }

    #[test]
    fn the_dictionary_of_the_region() {
        let of = |code: &str| best(&code.parse().unwrap(), PACKED.iter().map(|p| p.0));
        assert_eq!(of("es-AR"), Some("es-AR"));
        assert_eq!(of("es"), Some("es"));
        assert_eq!(of("es-ES"), Some("es"));
        assert_eq!(of("es-419"), Some("es-MX"));
        assert_eq!(of("es-CO"), Some("es-MX"));
        assert_eq!(of("en-AU"), Some("en-GB"));
        assert_eq!(of("pt-BR"), Some("pt"));
        assert_eq!(of("de-AT"), Some("de"));
        assert_eq!(of("ja"), None);
    }

    #[test]
    fn every_dictionary_can_be_used() {
        for (code, right, not) in [
            ("en", "colour", "color"),
            ("en-GB", "color", "colour"),
            ("es", "tenés", "tienes"),
            ("es-MX", "animasión", "animación"),
            ("fr", "francais", "français"),
            ("de", "Strase", "Straße"),
            ("it", "perche", "perché"),
            ("pt", "acção", "ação"),
            ("pt-PT", "coracao", "coração"),
        ] {
            let s = speller(code);
            assert_eq!(s.code, code);
            assert_eq!(wrong(&s, &format!("{right} {not}"), ""), [right], "{code}");
        }
    }

    #[test]
    fn words_of_a_translation() {
        let s = speller("es-AR");
        let bad = |t: &str| wrong(&s, t, "Open Godot and Firefox now");
        assert_eq!(
            bad("Abrí Godot y poné la animasión en el árvol."),
            ["animasión", "árvol"]
        );
        assert!(bad("Podés previsualizar").is_empty());
        // codes, numbers, abbreviations and addresses
        assert!(
            bad("HTML x86 fileName ITEM_1 %s {nombre} www.ejemplo.com a@b.com foto.png 12kg <br>")
                .is_empty()
        );
        assert!(bad("teórico-práctico").is_empty());
        assert!(s.guesses("animasión").contains(&"animación".to_owned()));
        assert!(s.guesses("arvoles")[..2].contains(&"árboles".to_owned()));
        let mut t = Text::from("ani");
        t.push_numbered(crate::TagKind::Open, "<b>", 1);
        t.push_str("masión de ");
        t.push_tag(crate::TagKind::Marked, "{x}");
        t.push_str("árvoles");
        assert_eq!(
            s.wrong_words(&t, &Text::default()),
            ["animasión", "árvoles"]
        );
    }

    #[test]
    fn words_of_ones_own_and_added_dictionaries() {
        let folder = std::env::temp_dir().join(format!("omegaq-spelling-{}", std::process::id()));
        let new = folder.join("new");
        std::fs::create_dir_all(&new).unwrap();
        let es: Language = "es-AR".parse().unwrap();
        let s = Speller::open(&es, Some(&folder)).unwrap().unwrap();
        assert!(!s.knows("Gedot") && !s.knows("frobar"));
        s.learn("Gedot").unwrap();
        s.learn("frobar").unwrap();
        assert!(s.knows("Gedot") && s.knows("Frobar") && !s.knows("gedot"));
        // for other regions, and the next time
        let mx = "es-MX".parse().unwrap();
        let s = Speller::open(&mx, Some(&folder)).unwrap().unwrap();
        assert!(s.knows("Gedot") && s.knows("frobar"));

        // Latin-1, as many are
        std::fs::write(new.join("nn_NO.aff"), b"SET ISO8859-1\nTRY e\n").unwrap();
        std::fs::write(new.join("nn_NO.dic"), b"2\nbl\xE5b\xE6r\nog\n").unwrap();
        let to = folder.join("dictionaries");
        let nn = add(&new.join("nn_NO.dic"), &to).unwrap();
        assert_eq!(nn[0].code(), "nn-NO");
        let s = Speller::open(&nn[0], Some(&folder)).unwrap().unwrap();
        assert!(s.knows("blåbær") && !s.knows("bla"));
        assert_eq!(added(&to).len(), 1);
        std::fs::write(new.join("words.dic"), b"1\na\n").unwrap();
        assert!(add(&new.join("words.dic"), &to).is_err());
        std::fs::remove_dir_all(folder).unwrap();
    }
}
