// SPDX-License-Identifier: GPL-3.0-or-later
//! The checks themselves. Those on the text do not see the tags: they are taken out first.

use std::{
    collections::{HashMap, HashSet},
    sync::LazyLock,
};

use regex::Regex;

use super::{Check, Profile, Rule, Severity};
use crate::{
    Language, Tag, TagProblem, Text,
    formats::forms,
    limits::{Measured, Measurer, Room},
    message::text,
    project::{Segment, SegmentId},
    segmentation::Pattern,
    spelling::Speller,
    terms::{Glossary, Hit},
    text::{PLACE, Piece},
};

/// How many words of the source in a row, as they are, make "source text left in the translation".
const LEFT: usize = 4;

fn regex(pattern: &str) -> Option<Regex> {
    Regex::new(pattern).ok()
}

static NUMBER: LazyLock<Option<Regex>> =
    LazyLock::new(|| regex(r"\p{Nd}+(?:[.,\x{A0}\x{202F}' ]\p{Nd}+)*"));
static CORRUPTED: LazyLock<Option<Regex>> = LazyLock::new(|| {
    // UTF-8 read as something else, the sign for "not a character", and control characters
    regex(
        r"\x{FFFD}|\x{C3}[\x{80}-\x{BF}]|\x{E2}\x{20AC}|\x{C2}[\x{A0}-\x{BF}]|[\x{80}-\x{9F}]|[\x{00}-\x{08}\x{0B}\x{0C}\x{0E}-\x{1F}]",
    )
});
static PLACEHOLDER: LazyLock<Option<Regex>> = LazyLock::new(|| {
    regex(
        r"%(?:[0-9]+\$)?[-+#0]*[0-9]*(?:\.[0-9]+)?[sdifuxXeEgGcp@]|%[A-Za-z_][A-Za-z0-9_]*%|\$\{[^{}\s]+\}|\{\{[^{}\s]+\}\}|\{[^{}\s]+\}",
    )
});
static ADDRESS: LazyLock<Option<Regex>> = LazyLock::new(|| {
    regex(r#"(?:https?|ftp)://[^\s<>"']+|www\.[^\s<>"']+|[\w.+-]+@[\w-]+(?:\.[\w-]+)+"#)
});
static WORD: LazyLock<Option<Regex>> =
    LazyLock::new(|| regex(r"[\p{L}\p{M}\p{N}]+(?:['\x{2019}][\p{L}\p{M}]+)*"));
/// For words written twice: a mark is no letter here.
static LETTERS: LazyLock<Option<Regex>> = LazyLock::new(|| regex(r"[\p{L}\p{N}]+"));

/// A segment to be checked, on its own: it can go to another thread.
#[derive(Clone, Debug, Default)]
pub struct Item {
    pub segment: SegmentId,
    pub document: usize,
    /// Its place in the document.
    pub row: usize,
    pub source: Text,
    pub target: Option<Text>,
    /// The segment's name and its context, for the terms that are only for some.
    pub ids: [String; 2],
    /// Which plural or gender form it is.
    pub form: Option<u8>,
    pub max_length: Option<u32>,
    /// Where it is shown, for its length in pixels.
    pub room: Room,
    /// The source and the translation that it had before a new version of the document came.
    pub earlier: Option<Box<(Text, Text)>>,
    /// The question of a query about it that nobody has answered.
    pub open_query: Option<String>,
    /// The format has bold and the like, which a translation may use where the source does not.
    pub faces: bool,
}

impl Item {
    #[must_use]
    pub fn of(segment: &Segment, document: usize, row: usize, faces: bool) -> Self {
        Self {
            segment: segment.id,
            document,
            row,
            source: segment.source.clone(),
            target: segment.target().cloned(),
            ids: [segment.name.clone(), segment.context.clone()],
            form: segment.form,
            max_length: segment.max_length,
            room: segment.room.clone(),
            earlier: segment
                .earlier
                .as_ref()
                .map(|e| Box::new((e.source.clone(), e.target.clone()))),
            open_query: None,
            faces,
        }
    }
}

/// Something that may be wrong.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Finding {
    pub segment: SegmentId,
    pub document: usize,
    pub row: usize,
    pub check: Check,
    pub severity: Severity,
    pub message: String,
    /// What tells it from others of the same check in the segment: the tag, the term, the name of the rule.
    pub detail: String,
}

impl Finding {
    /// What people call its kind; a check of one's own has its own name.
    #[must_use]
    pub fn label(&self) -> String {
        if self.check == Check::Custom {
            self.detail.clone()
        } else {
            self.check.label()
        }
    }

    /// Its kind, to ignore all of them. Only warnings are ignored that way.
    #[must_use]
    pub fn kind(&self) -> String {
        if matches!(self.check, Check::Custom | Check::Spelling | Check::Grammar) {
            format!("{}:{}", self.check.name(), self.detail)
        } else {
            self.check.name().to_owned()
        }
    }
}

/// Makes the checks of a profile in one target language.
#[derive(Debug)]
pub struct Checker<'a> {
    profile: &'a Profile,
    base: String,
    language: Language,
    words: Vec<(String, Option<Pattern>)>,
    rules: Vec<(&'a Rule, Option<Pattern>, Option<Pattern>)>,
    speller: Option<&'a Speller>,
    measurer: Option<&'a Measurer>,
}

/// White space, but not the kinds that keep two words together.
fn is_space(c: char) -> bool {
    c.is_whitespace() && !matches!(c, '\u{85}' | '\u{A0}' | '\u{2007}' | '\u{202F}')
}

fn trim(s: &str) -> &str {
    s.trim_matches(|c| c <= ' ')
}

/// The text without its tags and the marks of direction.
fn plain(text: &Text) -> String {
    text.chars()
        .chars()
        .filter(|c| *c != PLACE && !crate::text::is_direction(*c))
        .collect()
}

/// The same, with a [`PLACE`] for each tag that is read as a word: `{name}`.
fn with_words(text: &Text) -> String {
    let mut out = String::new();
    for piece in text.pieces() {
        match piece {
            Piece::Tag(t) if t.kind.is_text() && !t.is_break() => out.push(PLACE),
            Piece::Tag(_) => {}
            Piece::Chars(s) => out.extend(s.chars().filter(|c| !crate::text::is_direction(*c))),
        }
    }
    out
}

fn quoted<S: AsRef<str>>(all: &[S]) -> String {
    let all: Vec<String> = all.iter().map(|s| format!("\"{}\"", s.as_ref())).collect();
    all.join(", ")
}

/// The digits of a number, whatever the script they are written in.
fn digits(number: &str) -> String {
    const ZEROS: &str = "0٠۰߀०০੦૦୦௦౦೦൦෦๐໐༠၀០᠐０";
    number
        .chars()
        .filter(|c| c.is_numeric())
        .map(|c| {
            let digit = ZEROS.chars().find_map(|zero| {
                u32::from(c)
                    .checked_sub(u32::from(zero))
                    .filter(|d| *d < 10)
            });
            digit.and_then(|d| char::from_digit(d, 10)).unwrap_or(c)
        })
        .collect()
}

/// What the first list has and the second does not, and the other way round.
fn compared<T: Clone + PartialEq>(a: &[T], b: &[T]) -> (Vec<T>, Vec<T>) {
    let mut missing = a.to_vec();
    let mut extra = Vec::new();
    for x in b {
        match missing.iter().position(|m| m == x) {
            Some(at) => {
                missing.remove(at);
            }
            None => extra.push(x.clone()),
        }
    }
    (missing, extra)
}

fn found<'t>(what: Option<&Regex>, text: &'t str) -> Vec<&'t str> {
    what.map(|r| r.find_iter(text).map(|m| m.as_str()).collect())
        .unwrap_or_default()
}

fn without(what: Option<&Regex>, text: &str) -> String {
    what.map_or_else(
        || text.to_owned(),
        |r| r.replace_all(text, " ").into_owned(),
    )
}

fn once(all: &mut Vec<String>, new: String) {
    if !all.contains(&new) {
        all.push(new);
    }
}

/// What a text ends with, seen through quotation marks and brackets.
fn end(text: &str) -> &'static str {
    let mut x = trim(text);
    while let Some(shorter) =
        x.strip_suffix(['"', '\'', '”', '’', '»', ')', ']', '}', '」', '』', '）'])
    {
        x = trim(shorter);
    }
    if x.ends_with("...") || x.ends_with('…') {
        return "...";
    }
    match x.chars().next_back() {
        Some('.' | '。' | '．') => ".",
        Some('!' | '！') => "!",
        Some('?' | '？') => "?",
        Some(':' | '：') => ":",
        Some(';' | '；') => ";",
        _ => "",
    }
}

/// How a tag is told to people.
fn tag_name(tag: &Tag) -> String {
    let code: String = tag.code.replace('\n', r"\n");
    if code.chars().count() > 40 {
        code.chars().take(40).chain(['…']).collect()
    } else {
        code
    }
}

impl<'a> Checker<'a> {
    #[must_use]
    pub fn new(profile: &'a Profile, target: &Language) -> Self {
        let words = profile
            .forbidden_words
            .iter()
            .map(|w| w.trim())
            .filter(|w| !w.is_empty())
            .map(|w| {
                let pattern = format!(
                    r"(?i)(?<![\p{{L}}\p{{N}}]){}(?![\p{{L}}\p{{N}}])",
                    regex::escape(w)
                );
                (w.to_owned(), Pattern::new(&pattern).ok())
            });
        let rules = profile.custom_rules.iter().map(|r| {
            let own = |p: &str| (!p.is_empty()).then(|| Pattern::new(p).ok()).flatten();
            (r, own(&r.source), own(&r.target))
        });
        Self {
            base: target.base().to_owned(),
            language: target.clone(),
            words: words.collect(),
            rules: rules.collect(),
            profile,
            speller: None,
            measurer: None,
        }
    }

    /// Looks at the spelling too.
    #[must_use]
    pub fn with_speller(mut self, speller: Option<&'a Speller>) -> Self {
        self.speller = speller;
        self
    }

    /// Measures the translations that have a place, in pixels.
    #[must_use]
    pub fn with_measurer(mut self, measurer: Option<&'a Measurer>) -> Self {
        self.measurer = measurer;
        self
    }

    fn add(
        &self,
        out: &mut Vec<Finding>,
        item: &Item,
        check: Check,
        message: String,
        detail: &str,
    ) {
        if self.profile.is_on(check) {
            out.push(Finding {
                segment: item.segment,
                document: item.document,
                row: item.row,
                check,
                severity: self.profile.severity(check),
                message,
                detail: detail.to_owned(),
            });
        }
    }

    /// What is wrong with one segment, looked at on its own.
    #[must_use]
    pub fn one(&self, item: &Item, glossary: &Glossary) -> Vec<Finding> {
        let hits = if !self.checks_terms() {
            Vec::new()
        } else {
            glossary.terms_of(item.source.chars(), &[&item.ids[0], &item.ids[1]])
        };
        let mut terms = Vec::with_capacity(hits.len());
        if let Some(target) = item.target.as_ref().filter(|_| !hits.is_empty()) {
            let cut = glossary.cut(target);
            for hit in &hits {
                let own = |forbidden| {
                    let used = glossary.used(hit, &cut, forbidden).into_iter();
                    used.map(str::to_owned).collect::<Vec<_>>()
                };
                terms.push((hit, !own(false).is_empty(), own(true)));
            }
        }
        let mut out = self.with_terms(item, &terms);
        if let Some(target) = &item.target
            && self.profile.is_on(Check::OtherPlatform)
        {
            let ids = [item.ids[0].as_str(), &item.ids[1]];
            let own = glossary.platforms_of(&ids).join(", ");
            if !own.is_empty() {
                for (term, of) in glossary.of_other_platforms(&ids, &glossary.cut(target)) {
                    let message = text("qa.platform", &[term, &of, &own]);
                    self.add(&mut out, item, Check::OtherPlatform, message, term);
                }
            }
        }
        out
    }

    fn checks_terms(&self) -> bool {
        self.profile.is_on(Check::TermNotUsed) || self.profile.is_on(Check::ForbiddenTerm)
    }

    /// The same, with the terms of the segment: whether each was used, and its forbidden translations that were.
    #[must_use]
    pub fn with_terms(&self, item: &Item, terms: &[(&Hit, bool, Vec<String>)]) -> Vec<Finding> {
        let mut out = Vec::new();
        let out = &mut out;
        let Some(target) = &item.target else {
            self.add(out, item, Check::Empty, text("qa.empty", &[]), "");
            return std::mem::take(out);
        };
        if target.is_empty() {
            self.add(out, item, Check::Empty, text("qa.empty.text", &[]), "");
            return std::mem::take(out);
        }
        let (src, trg) = (plain(&item.source), plain(target));
        let (src, trg) = (src.as_str(), trg.as_str());
        if src == trg && src.contains(char::is_alphabetic) {
            self.add(out, item, Check::SameAsSource, text("qa.same", &[]), "");
        }
        if let Some(question) = &item.open_query {
            let message = text("qa.open_query", &[question]);
            self.add(out, item, Check::OpenQuery, message, question);
        }
        if let Some((source, before)) = item.earlier.as_deref()
            && before == target
            && source != &item.source
        {
            let message = text("qa.source_changed", &[&source.spelled()]);
            self.add(out, item, Check::SourceChanged, message, "");
        }
        let outer = |t: &Text| {
            let s = with_words(t);
            let rest = s.trim_start_matches(is_space);
            let lead = s[..s.len() - rest.len()].to_owned();
            (lead, s[s.trim_end_matches(is_space).len()..].to_owned())
        };
        if outer(&item.source) != outer(target) {
            self.add(
                out,
                item,
                Check::OuterSpaces,
                text("qa.outer_spaces", &[]),
                "",
            );
        }
        // a tag that is read as a word has a space on both sides
        let doubled = |t: &Text| with_words(t).matches("  ").count();
        if item.target.as_ref().map_or(0, doubled) > doubled(&item.source) {
            self.add(
                out,
                item,
                Check::DoubleSpaces,
                text("qa.double_spaces", &[]),
                "",
            );
        }
        self.spelling(item, target, out);
        self.characters(item, src, trg, out);
        self.words(item, src, trg, out);
        self.codes(item, src, trg, out);
        self.punctuation(item, src, trg, out);
        self.tags(item, target, out);
        self.terms(item, terms, out);
        self.length(item, target, src, trg, out);
        self.custom(item, src, trg, out);
        std::mem::take(out)
    }

    fn characters(&self, item: &Item, src: &str, trg: &str, out: &mut Vec<Finding>) {
        let mut forbidden = String::new();
        for c in self.profile.forbidden_characters.chars() {
            if !is_space(c) && trg.contains(c) && !forbidden.contains(c) {
                forbidden.push(c);
            }
        }
        if !forbidden.is_empty() {
            let message = text("qa.characters", &[&forbidden]);
            self.add(out, item, Check::ForbiddenCharacters, message, "");
        }
        let mut corrupted = Vec::new();
        for m in found(CORRUPTED.as_ref(), trg) {
            if !src.contains(m) {
                let shown = m.chars().map(|c| {
                    if c.is_control() || c == '\u{FFFD}' {
                        format!("U+{:04X}", u32::from(c))
                    } else {
                        c.to_string()
                    }
                });
                once(&mut corrupted, shown.collect());
            }
        }
        if !corrupted.is_empty() {
            let message = text("qa.corrupted", &[&corrupted.join(" ")]);
            self.add(out, item, Check::Corrupted, message, "");
        }
    }

    fn words(&self, item: &Item, src: &str, trg: &str, out: &mut Vec<Finding>) {
        // a word written twice, unless the source does it too
        let twice = |text: &str| -> Vec<(String, String)> {
            let words: Vec<_> = LETTERS
                .as_ref()
                .map(|r| r.find_iter(text).collect())
                .unwrap_or_default();
            let mut all = Vec::new();
            let mut i = 1;
            while i < words.len() {
                let (a, b) = (words[i - 1], words[i]);
                let between = &text[a.end()..b.start()];
                let same = a.as_str().chars().all(char::is_alphabetic)
                    && !between.is_empty()
                    && between.chars().all(|c| c.is_ascii_whitespace())
                    && a.as_str().to_lowercase() == b.as_str().to_lowercase();
                if same {
                    all.push((
                        a.as_str().to_lowercase(),
                        format!("{} {}", a.as_str(), b.as_str()),
                    ));
                    i += 1;
                }
                i += 1;
            }
            all
        };
        let in_source: HashSet<String> = twice(&with_words(&item.source))
            .into_iter()
            .map(|(w, _)| w)
            .collect();
        let mut repeated = Vec::new();
        let there = item.target.as_ref().map(with_words).unwrap_or_default();
        for (word, shown) in twice(&there) {
            if !in_source.contains(&word) {
                once(&mut repeated, shown);
            }
        }
        if !repeated.is_empty() {
            let message = text("qa.repeated", &[&quoted(&repeated)]);
            self.add(out, item, Check::RepeatedWords, message, "");
        }
        if trim(src) != trim(trg)
            && let Some(left) = left(src, trg)
        {
            let message = text("qa.untranslated", &[&left]);
            self.add(out, item, Check::Untranslated, message, "");
        }
    }

    fn codes(&self, item: &Item, src: &str, trg: &str, out: &mut Vec<Finding>) {
        let said = |missing: &[String], extra: &[String], between: &str| {
            let mut parts = Vec::new();
            if !missing.is_empty() {
                parts.push(text("qa.missing", &[&missing.join(between)]));
            }
            if !extra.is_empty() {
                parts.push(text("qa.extra", &[&extra.join(between)]));
            }
            parts.join("; ")
        };
        // the digits of placeholders and addresses are not numbers of the text
        let bare = |t: &str| without(ADDRESS.as_ref(), &without(PLACEHOLDER.as_ref(), t));
        let (a, b) = (bare(src), bare(trg));
        let numbers = |t| -> Vec<Number<'_>> {
            found(NUMBER.as_ref(), t)
                .into_iter()
                .map(|shown| Number {
                    digits: digits(shown),
                    shown,
                })
                .collect()
        };
        let (missing, extra) = compared(&numbers(&a), &numbers(&b));
        if !missing.is_empty() || !extra.is_empty() {
            let shown =
                |all: &[Number<'_>]| all.iter().map(|n| n.shown.to_owned()).collect::<Vec<_>>();
            let (missing, extra) = (shown(&missing), shown(&extra));
            self.add(out, item, Check::Numbers, said(&missing, &extra, ", "), "");
        }
        let in_text = |t| {
            let all = found(PLACEHOLDER.as_ref(), t).into_iter();
            all.map(str::to_owned).collect::<Vec<_>>()
        };
        let (missing, extra) = compared(&in_text(src), &in_text(trg));
        if !missing.is_empty() || !extra.is_empty() {
            self.add(
                out,
                item,
                Check::Placeholders,
                said(&missing, &extra, " "),
                "",
            );
        }
        let mut missing = Vec::new();
        for a in found(ADDRESS.as_ref(), src) {
            let a = a.trim_end_matches(['.', ',', ';', ':', '!', '?', ')', ']']);
            if !trg.contains(a) {
                once(&mut missing, a.to_owned());
            }
        }
        if !missing.is_empty() {
            let message = text("qa.missing", &[&missing.join(" ")]);
            self.add(out, item, Check::Addresses, message, "");
        }
    }

    /// Each word that is not right, once.
    fn spelling(&self, item: &Item, target: &Text, out: &mut Vec<Finding>) {
        let Some(speller) = self.speller.filter(|_| self.profile.is_on(Check::Spelling)) else {
            return;
        };
        for word in speller.wrong_words(target, &item.source) {
            let message = text("qa.spelling", &[&word]);
            self.add(out, item, Check::Spelling, message, &word);
        }
    }

    fn punctuation(&self, item: &Item, src: &str, trg: &str, out: &mut Vec<Finding>) {
        let (a, b) = (end(src), end(trg));
        if a != b {
            let told = |e: &str| match e {
                "" => text("qa.end.none", &[]),
                e => format!("\"{e}\""),
            };
            let message = text("qa.end", &[&told(a), &told(b)]);
            self.add(out, item, Check::End, message, "");
        }
        let count = |t: &str, what: char| t.matches(what).count();
        let mut wrong = Vec::new();
        for (open, close) in [('(', ')'), ('[', ']'), ('{', '}')] {
            if count(src, open) == count(src, close) && count(trg, open) != count(trg, close) {
                wrong.push(format!("{open}{close}"));
            }
        }
        if !wrong.is_empty() {
            let message = text("qa.brackets", &[&wrong.join(" ")]);
            self.add(out, item, Check::Brackets, message, "");
        }
        let even = |t: &str, what: &[char]| t.matches(what).count().is_multiple_of(2);
        let curly = ['“', '”', '„'];
        if (even(src, &curly) && !even(trg, &curly))
            || (even(src, &['"']) && !even(trg, &['"']))
            || (count(src, '«') == count(src, '»') && count(trg, '«') != count(trg, '»'))
        {
            self.add(out, item, Check::Quotes, text("qa.quotes", &[]), "");
        }
        let (message, signs) = if self.base == "fr" {
            ("qa.spacing.french", french(trg))
        } else if ["ja", "zh", "ko", "th"].contains(&self.base.as_str()) {
            ("qa.spacing", Vec::new())
        } else {
            // "{name}." has no space before the "."; Java, which only leaves the tag out, says so
            let words = item.target.as_ref().map(with_words).unwrap_or_default();
            ("qa.spacing", space_before(&words))
        };
        if !signs.is_empty() {
            let message = text(message, &[&signs.join(" ")]);
            self.add(out, item, Check::Spacing, message, "");
        }
        self.capital(item, src, trg, out);
    }

    /// Whether both start with a capital. Scripts without capitals are not looked at.
    fn capital(&self, item: &Item, src: &str, trg: &str, out: &mut Vec<Finding>) {
        let first = |t: &str| {
            let c = t.chars().find(|c| c.is_alphabetic() || c.is_numeric())?;
            (c.is_uppercase() || c.is_lowercase()).then(|| c.is_uppercase())
        };
        let (Some(a), Some(b)) = (first(src), first(trg)) else {
            return;
        };
        // German writes its nouns with a capital
        if a == b || (!a && ["de", "lb"].contains(&self.base.as_str())) {
            return;
        }
        let key = if a {
            "qa.capital.lost"
        } else {
            "qa.capital.new"
        };
        self.add(out, item, Check::Capital, text(key, &[]), "");
    }

    fn tags(&self, item: &Item, target: &Text, out: &mut Vec<Finding>) {
        if target.tags().is_empty() && item.source.tags().is_empty() {
            return;
        }
        let check = target.check_tags_in(&item.source, item.faces);
        // "one file" need not say the number, if the form is for that number only
        let one = item
            .form
            .is_some_and(|f| forms::is_one_number(f, &item.ids[1], &self.language));
        let is_number = |code: &str| code == "#" || code.ends_with(", number}");
        for tag in &check.missing {
            if one && is_number(&tag.code) {
                continue;
            }
            let name = tag_name(tag);
            let message = text("qa.tag.missing", &[&name]);
            self.add(out, item, Check::MissingTags, message, &name);
        }
        let mut order = false;
        for (at, problem) in &check.wrong {
            let Some(tag) = target.tags().get(*at) else {
                continue;
            };
            let name = tag_name(tag);
            match problem {
                TagProblem::NotInSource | TagProblem::TooMany => {
                    let message = text("qa.tag.extra", &[&name]);
                    self.add(out, item, Check::ExtraTags, message, &name);
                }
                _ => order = true,
            }
        }
        for (at, own) in &check.changed {
            let Some(tag) = target.tags().get(*at) else {
                continue;
            };
            let message = text("qa.tag.changed", &[&tag.code, &own.code]);
            self.add(out, item, Check::ChangedTags, message, &tag.code);
        }
        // in the same order, but for bold and the like, which go where their words go
        let own = |t: &Text| -> Vec<(String, u32)> {
            t.tags()
                .iter()
                .filter(|t| !item.faces || t.turn().is_none_or(|turn| !turn.whole))
                .map(|t| (t.code.clone(), if t.kind.is_text() { 0 } else { t.number }))
                .collect()
        };
        if check.is_fine() {
            order = own(&item.source) != own(target) && {
                let (missing, extra) = compared(&own(&item.source), &own(target));
                missing.is_empty() && extra.is_empty()
            };
        }
        if order {
            self.add(out, item, Check::TagOrder, text("qa.tag.order", &[]), "");
        }
    }

    fn terms(&self, item: &Item, terms: &[(&Hit, bool, Vec<String>)], out: &mut Vec<Finding>) {
        let mut seen = HashSet::new();
        for (hit, used, forbidden) in terms {
            let mut good: Vec<&str> = Vec::new();
            for t in hit.good() {
                if !good.contains(&t.text.as_str()) {
                    good.push(&t.text);
                }
            }
            if !used && !good.is_empty() && seen.insert(hit.term.to_lowercase()) {
                let message = text("qa.term", &[&hit.term, &quoted(&good)]);
                self.add(out, item, Check::TermNotUsed, message, &hit.term);
            }
            for f in forbidden {
                if seen.insert(format!("\0{}", f.to_lowercase())) {
                    let mut message = text("qa.term.forbidden", &[f, &hit.term]);
                    if !good.is_empty() {
                        message += &text("qa.term.use", &[&quoted(&good)]);
                    }
                    self.add(out, item, Check::ForbiddenTerm, message, f);
                }
            }
        }
    }

    fn length(&self, item: &Item, target: &Text, src: &str, trg: &str, out: &mut Vec<Finding>) {
        if let Some(limit) = item.max_length {
            let n = target.length();
            let limit = limit as usize;
            if n > limit {
                let with = [n, limit, n - limit].map(|n| n.to_string());
                let message = text("qa.too_long", &[&with[0], &with[1], &with[2]]);
                self.add(out, item, Check::TooLong, message, "");
            }
        }
        self.pixels(item, target, out);
        let (a, b) = (trim(src).chars().count(), trim(trg).chars().count());
        if a > 0 && a >= self.profile.length_ratio_from as usize {
            let percent = (200 * b + a) / (2 * a);
            let (min, max) = (
                self.profile.length_ratio_min as usize,
                self.profile.length_ratio_max as usize,
            );
            if !(min..=max).contains(&percent) {
                let with = [percent, min, max].map(|n| n.to_string());
                let message = text("qa.ratio", &[&with[0], &with[1], &with[2]]);
                self.add(out, item, Check::Ratio, message, "");
            }
        }
    }

    fn pixels(&self, item: &Item, target: &Text, out: &mut Vec<Finding>) {
        let measured = self.measurer.and_then(|m| m.measure(target, &item.room));
        let Some(Measured::Known(m)) = measured else {
            return;
        };
        if m.over_by() > 0 {
            let with = [m.width, m.max_width.unwrap_or_default(), m.over_by()];
            let with = with.map(|n| n.to_string());
            let message = text("qa.too_wide", &[&with[0], &with[1], &with[2]]);
            self.add(out, item, Check::TooWide, message, "");
        }
        if m.over_lines() > 0 {
            let with = [m.lines, m.max_lines.unwrap_or_default()].map(|n| n.to_string());
            let message = text("qa.too_many_lines", &[&with[0], &with[1]]);
            self.add(out, item, Check::TooManyLines, message, "");
        }
        if !m.lacks.is_empty() {
            let letters: Vec<String> = m.lacks.iter().map(char::to_string).collect();
            let letters = letters.join(" ");
            let message = text("qa.letters", &[&letters]);
            self.add(out, item, Check::LettersMissing, message, &letters);
        }
    }

    /// The styles that nothing can be measured with, each at the first segment that has it.
    fn styles(&self, items: &[Item]) -> Vec<Finding> {
        let Some(measurer) = self.measurer else {
            return Vec::new();
        };
        let (mut out, mut told) = (Vec::new(), HashSet::new());
        for item in items {
            if !told.insert(item.room.style.as_deref()) {
                continue;
            }
            match measurer.measure(&Text::default(), &item.room) {
                Some(Measured::NoStyle(style)) => {
                    let message = text("qa.style", &[&style]);
                    self.add(&mut out, item, Check::StyleMissing, message, &style);
                }
                Some(Measured::NoFont(style, font)) => {
                    let message = text("qa.font", &[&font, &style]);
                    self.add(&mut out, item, Check::FontMissing, message, &style);
                }
                _ => {}
            }
        }
        out
    }

    fn custom(&self, item: &Item, src: &str, trg: &str, out: &mut Vec<Finding>) {
        for (word, pattern) in &self.words {
            if let Some(&(a, b)) = pattern
                .as_ref()
                .and_then(|p| p.find_all(trg).first().copied())
                .as_ref()
            {
                let message = text("qa.word", &[&trg[a..b]]);
                self.add(out, item, Check::ForbiddenWords, message, word);
            }
        }
        if !self.profile.is_on(Check::Custom) {
            return;
        }
        for (rule, when, what) in &self.rules {
            let Some(what) = what else {
                continue;
            };
            if !rule.source.is_empty() && when.as_ref().is_none_or(|w| w.find_all(src).is_empty()) {
                continue;
            }
            if what.find_all(trg).is_empty() == rule.must_match {
                let name = if rule.name.is_empty() {
                    &rule.target
                } else {
                    &rule.name
                };
                let key = if rule.must_match {
                    "qa.rule.missing"
                } else {
                    "qa.rule.found"
                };
                out.push(Finding {
                    severity: rule.severity,
                    segment: item.segment,
                    document: item.document,
                    row: item.row,
                    check: Check::Custom,
                    message: text(key, &[name]),
                    detail: name.clone(),
                });
            }
        }
    }

    /// Looks for the same source with other translations, and the other way round.
    #[must_use]
    pub fn between(&self, items: &[Item]) -> Vec<Finding> {
        let mut out = Vec::new();
        for (check, key) in [
            (Check::SameSource, "qa.same_source"),
            (Check::SameTarget, "qa.same_target"),
        ] {
            if !self.profile.is_on(check) {
                continue;
            }
            let mut order: Vec<Vec<(usize, String)>> = Vec::new();
            let mut groups: HashMap<String, usize> = HashMap::new();
            for (i, item) in items.iter().enumerate() {
                let Some(target) = item.target.as_ref().filter(|t| !t.is_blank()) else {
                    continue;
                };
                let (source, target) = (item.source.spelled(), target.spelled());
                let (by, other) = if check == Check::SameSource {
                    (source, target)
                } else {
                    (target, source)
                };
                // each form of a message has a translation of its own
                let by = match item.form.filter(|f| forms::is_cut(Some(*f))) {
                    Some(_) => format!("{}\0{}", trim(&by), forms::choices(&item.ids[1])),
                    None => by,
                };
                let at = *groups.entry(trim(&by).to_owned()).or_insert_with(|| {
                    order.push(Vec::new());
                    order.len() - 1
                });
                order[at].push((i, trim(&other).to_owned()));
            }
            for group in order {
                let mut others: Vec<&str> = Vec::new();
                for (_, o) in &group {
                    if others.last() != Some(&o.as_str()) && !others.contains(&o.as_str()) {
                        others.push(o);
                    }
                }
                if others.len() < 2 {
                    continue;
                }
                for (i, own) in &group {
                    // the first ones say enough
                    let rest: Vec<&str> = others
                        .iter()
                        .copied()
                        .filter(|o| o != own)
                        .take(5)
                        .collect();
                    let more = others.len() - 1 - rest.len();
                    let mut message = text(key, &[&quoted(&rest)]);
                    if more > 0 {
                        message.push(' ');
                        message += &text("qa.more", &[&more.to_string()]);
                    }
                    self.add(&mut out, &items[*i], check, message, "");
                }
            }
        }
        out
    }

    /// Everything, in the order of the segments. `go_on` is asked now and then; if it says no, nothing comes back.
    #[must_use]
    pub fn all(
        &self,
        items: &[Item],
        glossary: &Glossary,
        mut go_on: impl FnMut(usize) -> bool,
    ) -> Option<Vec<Finding>> {
        let mut out = Vec::new();
        for (i, item) in items.iter().enumerate() {
            if i % 256 == 0 && !go_on(i) {
                return None;
            }
            out.extend(self.one(item, glossary));
        }
        out.extend(self.between(items));
        out.extend(self.styles(items));
        out.sort_by_key(|f| (f.document, f.row));
        Some(out)
    }
}

/// A number, which is the same as another one with the same digits.
#[derive(Clone)]
struct Number<'t> {
    digits: String,
    shown: &'t str,
}

impl PartialEq for Number<'_> {
    fn eq(&self, other: &Self) -> bool {
        self.digits == other.digits
    }
}

/// The first run of words of the source that is in the translation as it is.
fn left(src: &str, trg: &str) -> Option<String> {
    let (src, trg) = (
        without(ADDRESS.as_ref(), src),
        without(ADDRESS.as_ref(), trg),
    );
    let (a, b) = (found(WORD.as_ref(), &src), found(WORD.as_ref(), &trg));
    let runs: HashSet<&[&str]> = b.windows(LEFT).collect();
    let start = a
        .windows(LEFT)
        .position(|w| runs.contains(w) && w.iter().any(|w| w.contains(char::is_alphabetic)))?;
    let mut end = start + LEFT;
    while end < a.len() && runs.contains(&a[end + 1 - LEFT..=end]) {
        end += 1;
    }
    Some(a[start..end].join(" "))
}

/// Signs that must not have a space before them, but have one.
fn space_before(text: &str) -> Vec<String> {
    let chars: Vec<char> = text.chars().collect();
    let mut out = Vec::new();
    for w in chars.windows(2).enumerate() {
        let (i, [' ', sign @ (',' | '.' | ';' | ':' | '!' | '?')]) = w else {
            continue;
        };
        if chars
            .get(i + 2)
            .is_none_or(|c| *c != '.' && !c.is_ascii_digit())
        {
            once(&mut out, sign.to_string());
        }
    }
    out
}

/// Signs that French writes with a space, but do not have it.
fn french(text: &str) -> Vec<String> {
    let chars: Vec<char> = text.chars().collect();
    let word = |i: Option<usize>| {
        i.and_then(|i| chars.get(i))
            .is_some_and(|c| !c.is_whitespace())
    };
    let digit = |i: Option<usize>| {
        i.and_then(|i| chars.get(i))
            .is_some_and(|c| c.is_ascii_digit())
    };
    let mut out = Vec::new();
    for (i, &c) in chars.iter().enumerate() {
        let (before, after) = (i.checked_sub(1), Some(i + 1));
        let wrong = match c {
            ':' if (digit(before) && digit(after)) || chars[i + 1..].starts_with(&['/', '/']) => {
                false
            }
            ';' | ':' | '!' | '?' | '»' => word(before),
            '«' => word(after),
            _ => false,
        };
        if wrong {
            once(&mut out, c.to_string());
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::{super::Group, *};
    use crate::TagKind;

    #[test]
    fn a_placeholder_is_a_word_among_spaces() {
        let text = |parts: &[&str], kind| {
            let mut t = Text::default();
            for p in parts {
                if p.starts_with('{') {
                    t.push_tag(kind, p);
                } else {
                    t.push_str(p);
                }
            }
            t
        };
        assert!(
            space_before(&with_words(&text(&["Hola ", "{n}", "."], TagKind::Marked))).is_empty()
        );
        let wrong = with_words(&text(&["Hola ", "{n}", " ."], TagKind::Literal));
        assert_eq!(space_before(&wrong), ["."]);
        // but bold has no width
        let bold = with_words(&text(&["Hola ", "{b}", "."], TagKind::Open));
        assert_eq!(space_before(&bold), ["."]);

        // a translation that ends with one has no space at its end, and "a {n} a" is no word written twice
        let item = Item {
            source: text(&["From ", "{n}", " on"], TagKind::Marked),
            target: Some(text(&["De a ", "{m}", " a ", "{n}"], TagKind::Marked)),
            ..Item::default()
        };
        let language = "es".parse().unwrap();
        let profile = Profile::default();
        let (none, _) = Glossary::open(&"en".parse().unwrap(), &language, &[]);
        let found = Checker::new(&profile, &language).one(&item, &none);
        let is = |check| found.iter().any(|f| f.check == check);
        assert!(!is(Check::OuterSpaces) && !is(Check::RepeatedWords));
        assert!(is(Check::ExtraTags));
    }

    #[test]
    fn what_does_not_fit_in_its_box() {
        use crate::limits::{Limits, Style};
        let style = |name: &str, font: &str| Style {
            name: name.into(),
            font: font.into(),
            size: 20,
            width: Some(50),
            lines: Some(1),
            ..Style::default()
        };
        let limits = Limits {
            styles: vec![style("Test", "test.ttf"), style("Other", "none.ttf")],
            rules: Vec::new(),
        };
        let language = "es".parse().unwrap();
        let folder = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data");
        let measurer = Measurer::open(&limits, &language, &[folder]);
        let item = |segment, target: &str, style: &str| Item {
            segment,
            source: "ab".into(),
            target: Some(target.into()),
            room: Room {
                style: Some(style.into()),
                width: None,
            },
            ..Item::default()
        };
        let items = [
            item(1, "a mm", "Test"),
            item(2, "a\nb", "Test"),
            item(3, "añ", "Test"),
            item(4, "a", "Test"),
            item(5, "a", "Other"),
            item(6, "b", "Other"),
            item(7, "b", "X"),
        ];
        let (none, _) = Glossary::open(&"en".parse().unwrap(), &language, &[]);
        let profile = Profile::default();
        let checker = Checker::new(&profile, &language).with_measurer(Some(&measurer));
        let found = checker.all(&items, &none, |_| true).unwrap();
        let mut found: Vec<_> = found
            .iter()
            .filter(|f| f.check.group() == Group::Length && f.check != Check::Ratio)
            .map(|f| (f.segment, f.check))
            .collect();
        found.sort_by_key(|f| f.0);
        let expected = [
            (1, Check::TooWide),
            (2, Check::TooManyLines),
            (3, Check::LettersMissing),
            (5, Check::FontMissing),
            (7, Check::StyleMissing),
        ];
        assert_eq!(found, expected);
    }
}
