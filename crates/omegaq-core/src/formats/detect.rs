// SPDX-License-Identifier: GPL-3.0-or-later
//! Looks for what may be tags in the texts of a document, and suggests rules for it: ready-made ones that find
//! something, and new ones for codes of the document's own (`[icon:sword]`, `{c:red}`, `~r~`, `@PLAYER`).
//!
//! From OmegaQ's Java version (`TagDetector`).

use std::{
    cmp::Reverse,
    collections::{BTreeMap, BTreeSet, HashMap, HashSet},
    ops::Range,
};

use super::marks::{Found, Mark, MarkKind, Placed, READY, add_among, count};
use crate::{Result, Text, message::text, segmentation::Pattern, text::PLACE};

/// So many texts are looked at, from all over the document.
const MOST: usize = 20_000;

/// Why a rule may also find text to translate.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Doubt {
    /// It finds words.
    Words,
    /// It finds what looks like a number or a name after a sign: `#1`, `@ana`.
    Signs,
}

impl Doubt {
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Words => "words",
            Self::Signs => "signs",
        }
    }
}

/// A rule that would find something.
#[derive(Clone, Debug)]
pub struct Suggestion {
    pub mark: Mark,
    /// It is a ready-made one.
    pub known: bool,
    /// What it finds is hardly ever text to translate.
    pub sure: bool,
    pub found: Found,
    pub doubt: Option<Doubt>,
}

struct Candidate {
    mark: Mark,
    doubt: Option<Doubt>,
    /// What it finds is hardly ever text to translate.
    sure: bool,
    /// Its place among the ready-made rules.
    ready: Option<usize>,
    /// How many it found, and the characters of all of them.
    seen: usize,
    length: usize,
}

impl Candidate {
    fn new<'a>(
        name: String,
        pattern: String,
        kind: MarkKind,
        seen: impl IntoIterator<Item = &'a String>,
    ) -> Self {
        let (seen, length) = seen
            .into_iter()
            .fold((0, 0), |(n, l), s| (n + 1, l + s.chars().count()));
        Self {
            mark: Mark {
                name,
                pattern,
                kind,
                on: true,
            },
            doubt: None,
            sure: false,
            ready: None,
            seen,
            length,
        }
    }

    /// The longest first: `{{name}}` before `{name}`.
    fn order(&self) -> impl Ord + use<> {
        let average = (self.length * 1000).checked_div(self.seen).unwrap_or(0);
        let ready = self.ready.unwrap_or(usize::MAX);
        (
            Reverse(average),
            ready,
            Reverse(letters(&self.mark.pattern)),
        )
    }
}

/// Rules for what looks like tags in these texts, in the order in which they should go.
#[must_use]
pub fn detect<'a>(texts: impl IntoIterator<Item = &'a Text>) -> Vec<Suggestion> {
    let texts: Vec<Text> = texts.into_iter().map(Text::unmarked).collect();
    let step = texts.len().div_ceil(MOST).max(1);
    let texts: Vec<&Text> = texts.iter().step_by(step).collect();
    let mut left: Vec<String> = texts.iter().map(|t| t.chars().to_owned()).collect();
    let mut all: Vec<Candidate> = Vec::new();
    let mut taken = Vec::new();
    let mut closed = HashSet::new();
    let mut pairs = HashSet::new();
    for (i, ready) in READY.iter().enumerate() {
        let Ok(rule) = Mark::from(ready).compiled() else {
            continue;
        };
        let mut one = Candidate::new(String::new(), String::new(), ready.kind, []);
        // "<empty>" and "<Unnamed>" may be words that people see
        let mut only_words = ready.name == "html";
        // tags of both halves are hardly ever text
        let (mut opens, mut closes) = (HashSet::new(), HashSet::new());
        for t in &texts {
            let chars = t.chars();
            for (from, to) in rule.pattern.find_all(chars) {
                let code = &chars[from..to];
                if !code.is_empty() && !code.contains(PLACE) {
                    one.seen += 1;
                    only_words &= !is_markup(code);
                    one.length += code.chars().count();
                    let name = code.trim_matches(|c: char| !c.is_alphanumeric());
                    match ready.kind.of(code) {
                        MarkKind::Closing => {
                            closes.insert(name.to_owned());
                            if !closed.contains(code) {
                                closed.insert(code.to_owned());
                            }
                        }
                        MarkKind::Opening => {
                            let end = name.find(|c: char| !c.is_alphanumeric() && c != '_');
                            opens.insert(name[..end.unwrap_or(name.len())].to_owned());
                        }
                        _ => {}
                    }
                }
            }
        }
        let paired = !opens.is_disjoint(&closes);
        if paired {
            pairs.insert(ready.name);
        }
        one.sure = (ready.sure || paired) && !only_words;
        if only_words {
            one.doubt = Some(Doubt::Words);
        }
        if one.seen >= least(one.sure) {
            one.mark = Mark::from(ready);
            one.ready = Some(i);
            all.push(one);
            taken.push(rule.pattern);
        }
    }
    for t in &mut left {
        for pattern in &taken {
            cover(t, pattern.find_all(t).into_iter().map(|(a, b)| a..b));
        }
    }
    // most texts have nothing more
    left.retain(|t| t.contains(['[', '<', '{', '~', '^', '|', '#', '@', '_']));
    if let Ok(more) = new_ones(&left, &closed) {
        all.extend(more);
    }
    all.sort_by_cached_key(Candidate::order);
    let mut all = in_order(all);
    pairs_first(&mut all, &pairs);
    let rules: Vec<Mark> = all.iter().map(|c| c.mark.clone()).collect();
    let found = count(&rules, texts);
    all.into_iter()
        .zip(found)
        .filter_map(|(c, found)| {
            // an earlier one may have taken all of its tags
            (found.tags >= least(c.sure)).then(|| {
                let word = |e: &String| e.chars().all(|c| c.is_alphabetic() || c == ' ');
                let words = found.examples.iter().any(word).then_some(Doubt::Words);
                Suggestion {
                    mark: c.mark,
                    known: c.ready.is_some(),
                    sure: c.sure,
                    doubt: c.doubt.or(words),
                    found,
                }
            })
        })
        .collect()
}

/// Whether this is a tag for certain: it closes something, has an attribute, or is one of HTML's.
fn is_markup(code: &str) -> bool {
    const HTML: [&str; 22] = [
        "a",
        "b",
        "big",
        "blockquote",
        "br",
        "code",
        "div",
        "em",
        "h1",
        "h2",
        "h3",
        "hr",
        "i",
        "li",
        "ol",
        "p",
        "small",
        "span",
        "strong",
        "u",
        "ul",
        "wbr",
    ];
    let name = code.trim_matches(['<', '>']);
    name.contains(['/', '=']) || HTML.contains(&name.to_ascii_lowercase().as_str())
}

/// How often it must be there: one `{0}` is enough, one `[word]` is not.
fn least(sure: bool) -> usize {
    if sure { 1 } else { 2 }
}

/// Those that would lose their tags to one before them go before it: `%1$s` before `$name`.
fn in_order(all: Vec<Candidate>) -> Vec<Candidate> {
    let mut out = Vec::with_capacity(all.len());
    for c in all {
        add_among(&mut out, Placed::new(c));
    }
    out.into_iter().map(|p| p.what).collect()
}

impl AsRef<Mark> for Candidate {
    fn as_ref(&self) -> &Mark {
        &self.mark
    }
}

/// Where a kind of tag goes in pairs, its rule goes before those that would take the opening ones for a name: `{b}` and
/// `{/b}`.
fn pairs_first(all: &mut Vec<Candidate>, pairs: &HashSet<&str>) {
    for (pair, others) in [
        ("curly", ["braces", "format-fields"]),
        ("square", ["square-small", "square-capitals"]),
    ] {
        let at = |all: &[Candidate], name: &str| all.iter().position(|c| c.mark.name == name);
        let Some(from) = at(all, pair).filter(|_| pairs.contains(pair)) else {
            continue;
        };
        let to = others.iter().filter_map(|o| at(all, o)).min();
        if let Some(to) = to.filter(|to| *to < from) {
            let c = all.remove(from);
            all.insert(to, c);
        }
    }
}

/// Puts [`PLACE`] where something was found, so that it is not found again.
fn cover(t: &mut String, ranges: impl Iterator<Item = Range<usize>>) {
    let mut out = String::new();
    let mut at = 0;
    for r in ranges.filter(|r| !r.is_empty()) {
        out.push_str(&t[at..r.start]);
        out.push(PLACE);
        at = r.end;
    }
    if at > 0 {
        out.push_str(&t[at..]);
        *t = out;
    }
}

fn new_ones(texts: &[String], closed: &HashSet<String>) -> Result<Vec<Candidate>> {
    let mut out = brackets(texts, closed)?;
    out.extend(signs(texts)?);
    out.extend(capitals(texts)?);
    Ok(out)
}

/// What was seen of a word in one kind of brackets.
#[derive(Default)]
struct Seen {
    opening: Vec<String>,
    closing: Vec<String>,
    more: bool,
}

/// Tags in brackets, by the brackets and the word that they start with. Of those in `closed` a ready-made rule has found
/// the closing ones.
fn brackets(texts: &[String], closed: &HashSet<String>) -> Result<Vec<Candidate>> {
    // the bracket, a slash, a word, what follows it, a slash, the bracket
    let pattern = Pattern::new(
        r"([\[<{])(/?)([A-Za-z_][A-Za-z0-9_\-]{0,30})((?:[=: ][^\[\]<>{}\n]{0,60})?)(/?)([\]>}])",
    )?;
    let mut all: BTreeMap<usize, HashMap<String, Seen>> = BTreeMap::new();
    let kinds = [("[", "]"), ("<", ">"), ("{", "}")];
    for t in texts {
        for groups in pattern.find_groups(t) {
            let group = |i: usize| {
                groups
                    .get(i)
                    .copied()
                    .flatten()
                    .map_or("", |(a, b)| &t[a..b])
            };
            let Some(kind) = kinds.iter().position(|k| *k == (group(1), group(6))) else {
                continue;
            };
            let words = all.entry(kind).or_default();
            let seen = words.entry(group(3).to_owned()).or_default();
            if group(2).is_empty() {
                seen.opening.push(group(0).to_owned());
                seen.more |= !group(4).is_empty();
            } else {
                seen.closing.push(group(0).to_owned());
            }
        }
    }
    let mut out = Vec::new();
    for (kind, words) in all {
        let (open, close) = kinds[kind];
        let of = |pairs: bool| {
            let enough = words.iter().filter(move |(w, s)| {
                let closing = format!("{open}/{w}{close}");
                s.opening.len() + s.closing.len() >= least(false)
                    && !s.opening.is_empty()
                    && (s.closing.is_empty() && !closed.contains(&closing)) != pairs
            });
            enough.collect::<BTreeMap<_, _>>()
        };
        let (o, c) = (regex::escape(open), regex::escape(close));
        let rest = |words: &BTreeMap<&String, &Seen>| {
            let more = words.values().any(|s| s.more);
            if more {
                format!(r"(?:[=: ][^{o}{c}\n]{{0,60}})?")
            } else {
                String::new()
            }
        };
        // a "-" or a letter after the word makes it another one
        let any = |words: &BTreeMap<&String, &Seen>| {
            let words: Vec<&str> = words.keys().map(|w| w.as_str()).collect();
            format!(r"(?:{})(?![A-Za-z0-9_\-])", words.join("|"))
        };
        let named = |key: &str, words: &BTreeMap<&String, &Seen>| {
            let all = words.keys().map(|w| format!("{open}{w}{close}"));
            text(key, &[&some(all, 4)])
        };
        let pairs = of(true);
        if !pairs.is_empty() {
            out.push(Candidate::new(
                named("detect.pairs", &pairs),
                format!("{o}/?{}{}{c}", any(&pairs), rest(&pairs)),
                MarkKind::Auto,
                pairs
                    .values()
                    .flat_map(|s| s.opening.iter().chain(&s.closing)),
            ));
        }
        let single = of(false);
        if !single.is_empty() {
            let seen = || single.values().flat_map(|s| &s.opening);
            let mut one = Candidate::new(
                named("detect.codes", &single),
                format!("{o}{}{}/?{c}", any(&single), rest(&single)),
                MarkKind::Alone,
                seen(),
            );
            let word = |s: &String| {
                let inside = s.strip_prefix(open).and_then(|s| s.strip_suffix(close));
                inside.is_some_and(|s| s.chars().all(|c| c.is_alphabetic() || c == ' '))
            };
            if open != "{" && seen().all(word) {
                one.doubt = Some(Doubt::Words);
            }
            out.push(one);
        }
    }
    Ok(out)
}

/// Codes between two signs (`~r~`) and after one (`@PLAYER`).
fn signs(texts: &[String]) -> Result<Vec<Candidate>> {
    let enclosed = Pattern::new(r"([~^|#])([A-Za-z0-9_]{1,24})\1")?;
    let after = Pattern::new(r"(?<![\w.@#^])([@#^])([A-Za-z0-9_]{1,30})")?;
    let mut between: BTreeMap<char, Vec<String>> = BTreeMap::new();
    let mut behind: BTreeMap<char, Vec<String>> = BTreeMap::new();
    let put = |all: &mut BTreeMap<char, Vec<String>>, code: &str| {
        if let Some(sign) = code.chars().next() {
            all.entry(sign).or_default().push(code.to_owned());
        }
    };
    for t in texts {
        let found = enclosed.find_all(t);
        for &(a, b) in &found {
            put(&mut between, &t[a..b]);
        }
        let mut rest = t.clone();
        cover(&mut rest, found.into_iter().map(|(a, b)| a..b));
        for (a, b) in after.find_all(&rest) {
            put(&mut behind, &rest[a..b]);
        }
    }
    let mut out = Vec::new();
    for (sign, seen) in between.iter().filter(|(_, s)| s.len() >= least(false)) {
        let s = regex::escape(&sign.to_string());
        let inner = inner(seen.iter().map(|c| &c[1..c.len() - 1]));
        out.push(Candidate::new(
            text(
                "detect.between",
                &[&sign.to_string(), &some(seen.iter().cloned(), 3)],
            ),
            format!("{s}{inner}{s}"),
            MarkKind::Alone,
            seen,
        ));
    }
    // a sign before a word is more often text
    for (sign, seen) in behind.iter().filter(|(_, s)| s.len() > least(false)) {
        let s = regex::escape(&sign.to_string());
        let inner = inner(seen.iter().map(|c| &c[1..]));
        let mut one = Candidate::new(
            text(
                "detect.after",
                &[&sign.to_string(), &some(seen.iter().cloned(), 3)],
            ),
            format!(r"(?<![\w.]){s}{inner}(?![A-Za-z0-9_])"),
            MarkKind::Alone,
            seen,
        );
        one.doubt = "#@".contains(*sign).then_some(Doubt::Signs);
        out.push(one);
    }
    Ok(out)
}

/// `ITEM_SWORD_NAME`
fn capitals(texts: &[String]) -> Result<Vec<Candidate>> {
    let written = "(?<![A-Za-z0-9_])[A-Z][A-Z0-9]*(?:_[A-Z0-9]+)+(?![A-Za-z0-9_])";
    let pattern = Pattern::new(written)?;
    let seen: Vec<String> = texts
        .iter()
        .flat_map(|t| {
            pattern
                .find_all(t)
                .into_iter()
                .map(|(a, b)| t[a..b].to_owned())
        })
        .collect();
    if seen.len() < least(false) {
        return Ok(Vec::new());
    }
    Ok(vec![Candidate::new(
        text("detect.capitals", &[&some(seen.iter().cloned(), 3)]),
        written.to_owned(),
        MarkKind::Alone,
        &seen,
    )])
}

/// The characters that were seen, and how many, with a little room.
fn inner<'a>(seen: impl Iterator<Item = &'a str> + Clone) -> String {
    let has = |f: fn(char) -> bool| seen.clone().any(|s| s.contains(f));
    let mut out = String::from("[");
    if has(|c| c.is_ascii_alphabetic()) {
        out.push_str("A-Za-z");
    }
    if has(|c| c.is_ascii_digit()) {
        out.push_str("0-9");
    }
    if has(|c| c == '_') {
        out.push('_');
    }
    let least = seen.clone().map(str::len).min().unwrap_or(1);
    let most = seen.clone().map(str::len).max().unwrap_or(1);
    format!("{out}]{{{},{}}}", least.saturating_sub(2).max(1), most + 4)
}

/// The first few that differ.
fn some(all: impl Iterator<Item = String>, most: usize) -> String {
    let mut seen = BTreeSet::new();
    let mut out: Vec<String> = all
        .filter(|s| seen.insert(s.clone()))
        .take(most + 1)
        .collect();
    if out.len() > most {
        out[most] = "…".to_owned();
    }
    out.join(" ")
}

/// A pattern's letters and digits that stand for themselves: the more, the less else it finds.
fn letters(pattern: &str) -> usize {
    let (mut n, mut depth) = (0, 0_usize);
    let mut chars = pattern.chars();
    while let Some(c) = chars.next() {
        match c {
            '\\' => n += usize::from(chars.next().is_some()),
            '[' => depth += 1,
            ']' => depth = depth.saturating_sub(1),
            c if depth == 0 && c.is_alphanumeric() => n += 1,
            _ => {}
        }
    }
    n
}

#[cfg(test)]
mod tests {
    use super::*;

    fn found(texts: &[&str]) -> Vec<(String, usize, Vec<String>)> {
        let texts: Vec<Text> = texts.iter().map(|t| Text::from(*t)).collect();
        let all = detect(&texts).into_iter();
        all.map(|s| (s.mark.name, s.found.tags, s.found.examples))
            .collect()
    }

    fn names(texts: &[&str]) -> Vec<String> {
        found(texts).into_iter().map(|f| f.0).collect()
    }

    #[test]
    fn ready_made_rules_in_an_order_that_works() {
        assert_eq!(
            names(&["Hi {{player}}, you have {0}", "{1} of {{ all }}"]),
            ["double-braces", "braces"]
        );
        // what may be words is only offered
        let texts = ["<empty>", "<unknown>"].map(Text::from);
        assert!(!detect(&texts)[0].sure && detect(&texts)[0].doubt.is_some());
        assert!(detect([&Text::from("a<br>b")])[0].sure);
        assert_eq!(names(&["$count of %1$s"]), ["printf", "dollar"]);
        // one is enough for some
        assert_eq!(names(&["You have {0}", "A [word]"]), ["braces"]);
        assert_eq!(names(&["{b}Hi{/b} {name}", "{i}You{/i}"]), ["curly"]);
        assert_eq!(
            names(&["{name} has {+} and {≤}.", "{ASTRALS[2+]} {ASTRALS[3+]}"]),
            ["sign-braces", "braces"]
        );
        assert!(names(&["Nothing here.", "50% discount, a < b"]).is_empty());
        // what the file's format has marked already
        let mut t = Text::from("a ");
        t.push_tag(crate::TagKind::Literal, "{0}");
        assert!(detect([&t, &t]).is_empty());
    }

    #[test]
    fn codes_of_the_documents_own() {
        let all = found(&[
            "Take [icon:sword] and [icon:shield size=2]",
            "~r~Stop~w~ now, ~r~go",
            "^PLAYER won against ^OTHER and ^THIRD_1",
        ]);
        let of = |name: &str| all.iter().find(|f| f.0.contains(name)).unwrap();
        assert_eq!(of("[icon]").1, 2);
        assert_eq!(of("~r~").1, 3);
        assert_eq!(of("^PLAYER").2, ["^PLAYER", "^OTHER", "^THIRD_1"]);
        // one rule for both halves
        let pairs = detect([&Text::from("[c:red]A[/c] and [c:blue]B[/c]")]);
        assert!(pairs.len() == 1 && pairs[0].found.tags == 4, "{pairs:?}");
        assert_eq!(pairs[0].mark.kind, MarkKind::Auto);
        // both halves are there, so it is no text; a name in brackets may be
        let pair = &detect([&Text::from("[b]A[/b]")])[0];
        assert!(pair.sure && pair.mark.name == "square");
        assert!(!detect([&Text::from("[all] and [none]")])[0].sure);
        // every rule is one that can be used
        let texts = [
            "Take [note a] or [note b]",
            "#one #two #three @x_1 @y_2 @z_3",
        ];
        let texts = texts.map(Text::from);
        for s in detect(&texts) {
            assert!(s.mark.compiled().is_ok(), "{:?}", s.mark);
            assert_eq!(s.doubt.is_some(), !s.known, "{s:?}");
        }
    }
}
