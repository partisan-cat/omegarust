// SPDX-License-Identifier: GPL-3.0-or-later
//! How a source differs from the source of its match: word by word for the counts, piece by piece to show it.
//!
//! The counts are those of the Java version (`SourceDelta`, its rules 3).

use std::{collections::HashSet, ops::Range, sync::LazyLock};

use regex::Regex;

use super::words::is_unspaced;
use crate::{Text, text::Piece};

/// The rules by which words are counted and compared, for reports.
pub const RULES: u32 = 3;
/// So many comparisons at most; longer texts are taken as wholly different in the middle.
const MOST: usize = 4_000_000;

/// `<b>` and the like in a text that has them as characters.
static TAG: LazyLock<Option<Regex>> = LazyLock::new(|| Regex::new(r"^<[^<>\s]{1,12}>").ok());
static PLACEHOLDER: LazyLock<Option<Regex>> = LazyLock::new(|| {
    Regex::new(concat!(
        r"^(?:\{\{[0-9A-Za-z_.\-]{1,40}\}\}|\$\{[0-9A-Za-z_.\-]{1,40}\}|\{[0-9]{1,3}(?:,[^{}<>]{0,40})?\}|",
        r"\{[A-Za-z_][0-9A-Za-z_.\-]{0,39}\}|",
        r"%(?:[0-9]{1,2}\$)?[-+0#]{0,3}(?:[0-9]{1,3}|\*)?(?:\.[0-9]{1,3})?(?:hh|h|ll|l|L|q|j|z|t)?",
        r"[diouxXeEfFgGaAcspn@])"
    ))
    .ok()
});
static WORD: LazyLock<Option<Regex>> =
    LazyLock::new(|| Regex::new(r"^[\p{L}\p{N}][\p{L}\p{N}'\u{2019}_-]*").ok());
/// What cannot be seen in a text and is no part of it.
static UNSEEN: LazyLock<Option<Regex>> = LazyLock::new(|| Regex::new(r"^[\p{Z}\p{Cf}\s]").ok());
static NUMBER: LazyLock<Option<Regex>> =
    LazyLock::new(|| Regex::new(r"^[0-9]+([.,][0-9]+)*$").ok());

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Word,
    Tag,
    Sign,
}

#[derive(Clone, Debug)]
struct Token<'a> {
    kind: Kind,
    /// Its characters; of a tag, what it stands for.
    text: &'a str,
    /// Where it is in [`Text::chars`].
    range: Range<usize>,
}

impl PartialEq for Token<'_> {
    fn eq(&self, other: &Self) -> bool {
        self.kind == other.kind && self.text == other.text
    }
}

fn tokens(text: &Text) -> Vec<Token<'_>> {
    let mut out = Vec::new();
    let mut start = 0;
    for piece in text.pieces() {
        match piece {
            Piece::Tag(tag) => {
                let end = start + crate::text::PLACE.len_utf8();
                out.push(Token {
                    kind: Kind::Tag,
                    text: &tag.code,
                    range: start..end,
                });
                start = end;
            }
            Piece::Chars(chars) => {
                tokens_of(chars, start, &mut out);
                start += chars.len();
            }
        }
    }
    out
}

fn tokens_of<'a>(chars: &'a str, start: usize, out: &mut Vec<Token<'a>>) {
    let mut at = 0;
    while let Some(c) = chars[at..].chars().next() {
        let rest = &chars[at..];
        let find =
            |r: &LazyLock<Option<Regex>>| r.as_ref().and_then(|r| r.find(rest)).map(|m| m.end());
        let seen = c.is_ascii_graphic() || find(&UNSEEN).is_none();
        let (kind, length) = if !seen {
            at += c.len_utf8();
            continue;
        } else if let Some(n) = (c == '<').then(|| find(&TAG)).flatten() {
            (Kind::Tag, n)
        } else if let Some(n) = "{$%".contains(c).then(|| find(&PLACEHOLDER)).flatten() {
            (Kind::Tag, n)
        } else if is_unspaced(c) {
            (Kind::Word, c.len_utf8())
        } else if let Some(n) = find(&WORD) {
            let n = rest[..n].find(is_unspaced).unwrap_or(n);
            (Kind::Word, n)
        } else {
            (Kind::Sign, c.len_utf8())
        };
        out.push(Token {
            kind,
            text: &rest[..length],
            range: start + at..start + at + length,
        });
        at += length;
    }
}

/// What a text has to translate.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Size {
    /// In Chinese, Japanese, Thai and the like each character is a word.
    pub words: usize,
    /// Without spaces, and without tags.
    pub characters: usize,
    /// Tags and placeholders.
    pub tags: usize,
}

#[must_use]
pub fn size(text: &Text) -> Size {
    let mut out = Size::default();
    for t in tokens(text) {
        match t.kind {
            Kind::Word => out.words += 1,
            Kind::Tag => out.tags += 1,
            Kind::Sign => {}
        }
    }
    let chars = text.chars().chars();
    out.characters = chars
        .filter(|&c| !c.is_whitespace() && c != crate::text::PLACE)
        .count();
    out
}

/// The words of a text of which only its characters are at hand: as many as [`size`] counts.
pub(crate) fn words_in(chars: &str) -> usize {
    let mut all = Vec::new();
    chars
        .split(crate::text::PLACE)
        .map(|part| {
            all.clear();
            tokens_of(part, 0, &mut all);
            all.iter().filter(|t| t.kind == Kind::Word).count()
        })
        .sum()
}

/// What must be done to a match's source to get the text: a word for another counts once, as replaced.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Counts {
    pub added: usize,
    pub replaced: usize,
    pub deleted: usize,
}

impl Counts {
    fn block(&mut self, new: usize, gone: usize) {
        let both = new.min(gone);
        self.replaced += both;
        self.added += new - both;
        self.deleted += gone - both;
    }

    #[must_use]
    pub fn all(self) -> usize {
        self.added + self.replaced + self.deleted
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Step {
    /// The same in both: their places in the text and in the match.
    Same(usize, usize),
    /// Only in the text.
    New(usize),
    /// Only in the match.
    Gone(usize),
}

/// The shortest way from the match to the text.
fn align(a: &[Token<'_>], b: &[Token<'_>]) -> Vec<Step> {
    let first = a.iter().zip(b).take_while(|(x, y)| x == y).count();
    let (rest_a, rest_b) = (&a[first..], &b[first..]);
    let last = rest_a.iter().rev().zip(rest_b.iter().rev());
    let last = last.take_while(|(x, y)| x == y).count();
    let (mid_a, mid_b) = (
        &rest_a[..rest_a.len() - last],
        &rest_b[..rest_b.len() - last],
    );
    let (n, m) = (mid_a.len(), mid_b.len());
    let mut out: Vec<Step> = (0..first).map(|i| Step::Same(i, i)).collect();
    if (n + 1) * (m + 1) > MOST {
        out.extend((0..m).map(|j| Step::Gone(first + j)));
        out.extend((0..n).map(|i| Step::New(first + i)));
    } else {
        // how long the longest common part is from each place on
        let width = m + 1;
        let mut common = vec![0_u32; (n + 1) * width];
        for i in (0..n).rev() {
            for j in (0..m).rev() {
                common[i * width + j] = if mid_a[i] == mid_b[j] {
                    common[(i + 1) * width + j + 1] + 1
                } else {
                    common[(i + 1) * width + j].max(common[i * width + j + 1])
                };
            }
        }
        let (mut i, mut j) = (0, 0);
        while i < n || j < m {
            if i < n && j < m && mid_a[i] == mid_b[j] {
                out.push(Step::Same(first + i, first + j));
                i += 1;
                j += 1;
            } else if j < m && (i == n || common[i * width + j + 1] >= common[(i + 1) * width + j])
            {
                out.push(Step::Gone(first + j));
                j += 1;
            } else {
                out.push(Step::New(first + i));
                i += 1;
            }
        }
    }
    out.extend((0..last).map(|k| Step::Same(a.len() - last + k, b.len() - last + k)));
    out
}

/// The changes between two places where the texts agree.
fn blocks(steps: &[Step]) -> impl Iterator<Item = &[Step]> {
    steps
        .split(|s| matches!(s, Step::Same(..)))
        .filter(|b| !b.is_empty())
}

/// The words and the tags in which a text differs from its match's source.
#[must_use]
pub fn counts(text: &Text, matched: &Text) -> (Counts, Counts) {
    let (text, matched) = (text.clone().composed(), matched.clone().composed());
    let (a, b) = (tokens(&text), tokens(&matched));
    let (mut words, mut tags) = (Counts::default(), Counts::default());
    for block in blocks(&align(&a, &b)) {
        let count = |kind| {
            let (mut new, mut gone) = (0, 0);
            for step in block {
                match *step {
                    Step::New(i) => new += usize::from(a[i].kind == kind),
                    Step::Gone(j) => gone += usize::from(b[j].kind == kind),
                    Step::Same(..) => {}
                }
            }
            (new, gone)
        };
        let ((new, gone), (new_tags, gone_tags)) = (count(Kind::Word), count(Kind::Tag));
        words.block(new, gone);
        tags.block(new_tags, gone_tags);
    }
    (words, tags)
}

/// A piece of a match's source, or of what the text has instead.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    Same,
    /// Only in the match.
    Gone,
    /// Only in the text.
    New,
}

/// All that differs is of one kind.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Only {
    Nothing,
    Spaces,
    Capitals,
    Punctuation,
    Tags,
    /// Each number of the match and the one there is now.
    Numbers(Vec<(String, String)>),
}

/// A match's source as it becomes the text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Difference {
    pub pieces: Vec<(Part, Text)>,
    pub words: Counts,
    pub tags: Counts,
    /// `None`: words differ.
    pub only: Option<Only>,
}

#[must_use]
pub fn difference(text: &Text, matched: &Text) -> Difference {
    let (text, matched) = (text.clone().composed(), matched.clone().composed());
    let (a, b) = (tokens(&text), tokens(&matched));
    let steps = align(&a, &b);
    let (words, tags) = counts(&text, &matched);
    let mut pieces: Vec<(Part, Text)> = Vec::new();
    let mut put = |part, new: Text| {
        if new.is_empty() {
            return;
        }
        match pieces.last_mut() {
            Some((last, old)) if *last == part => old.push_text(&new),
            _ => pieces.push((part, new)),
        }
    };
    // where the last token of each side ended
    let (mut old, mut cur) = (0, 0);
    let mut at = 0;
    while at < steps.len() {
        if let Step::Same(i, j) = steps[at] {
            put(Part::Same, matched.slice(old..b[j].range.end));
            (old, cur) = (b[j].range.end, a[i].range.end);
            at += 1;
            continue;
        }
        let block: Vec<Step> = steps[at..]
            .iter()
            .copied()
            .take_while(|s| !matches!(s, Step::Same(..)))
            .collect();
        at += block.len();
        let gone: Vec<&Token<'_>> = block
            .iter()
            .filter_map(|s| match s {
                Step::Gone(j) => b.get(*j),
                _ => None,
            })
            .collect();
        let new: Vec<&Token<'_>> = block
            .iter()
            .filter_map(|s| match s {
                Step::New(i) => a.get(*i),
                _ => None,
            })
            .collect();
        // one word for one word: only the letters that differ
        if let ([x], [y]) = (gone.as_slice(), new.as_slice())
            && x.kind == Kind::Word
            && y.kind == Kind::Word
            && let Some((before, after)) = same_letters(x.text, y.text)
        {
            put(Part::Same, matched.slice(old..x.range.start + before));
            put(Part::Gone, x.text[before..x.text.len() - after].into());
            put(Part::New, y.text[before..y.text.len() - after].into());
            put(Part::Same, x.text[x.text.len() - after..].into());
            (old, cur) = (x.range.end, y.range.end);
            continue;
        }
        if let Some(last) = gone.last() {
            put(Part::Gone, matched.slice(old..last.range.end));
            old = last.range.end;
        }
        if let (Some(first), Some(last)) = (new.first(), new.last()) {
            let spaced = first.range.start > cur || gone.is_empty();
            let mut piece =
                text.slice(if spaced { cur } else { first.range.start }..last.range.end);
            // two words must not stick together
            if cur == first.range.start && gone.is_empty() && first.kind == Kind::Word && old > 0 {
                let mut with = Text::from(" ");
                with.push_text(&piece);
                piece = with;
            }
            put(Part::New, piece);
            cur = last.range.end;
        }
    }
    put(Part::Same, matched.slice(old..matched.chars().len()));
    let only = only(&text, &matched, &a, &b, &steps);
    Difference {
        pieces,
        words,
        tags,
        only,
    }
}

/// How many bytes two words share at the start and at the end, if that is enough to show only the rest.
fn same_letters(x: &str, y: &str) -> Option<(usize, usize)> {
    let before: usize = x
        .chars()
        .zip(y.chars())
        .take_while(|(a, b)| a == b)
        .map(|(c, _)| c.len_utf8())
        .sum();
    let after: usize = x[before..]
        .chars()
        .rev()
        .zip(y[before..].chars().rev())
        .take_while(|(a, b)| a == b)
        .map(|(c, _)| c.len_utf8())
        .sum();
    (before + after >= (x.len().min(y.len()) / 2).max(1)).then_some((before, after))
}

fn only(
    text: &Text,
    matched: &Text,
    a: &[Token<'_>],
    b: &[Token<'_>],
    steps: &[Step],
) -> Option<Only> {
    if steps.iter().all(|s| matches!(s, Step::Same(..))) {
        let same = text.chars() == matched.chars();
        return Some(if same { Only::Nothing } else { Only::Spaces });
    }
    if text.spelled().to_lowercase() == matched.spelled().to_lowercase() {
        return Some(Only::Capitals);
    }
    let number = |t: &Token<'_>| NUMBER.as_ref().is_some_and(|n| n.is_match(t.text));
    let (mut gone, mut new) = (Vec::new(), Vec::new());
    for step in steps {
        match *step {
            Step::New(i) => new.push(&a[i]),
            Step::Gone(j) => gone.push(&b[j]),
            Step::Same(..) => {}
        }
    }
    let all = |f: &dyn Fn(&Token<'_>) -> bool| gone.iter().chain(&new).all(|t| f(t));
    if all(&|t| t.kind == Kind::Tag) {
        Some(Only::Tags)
    } else if all(&|t| t.kind == Kind::Sign) {
        Some(Only::Punctuation)
    } else if all(&number) && gone.len() == new.len() {
        let pairs = gone.iter().zip(&new);
        Some(Only::Numbers(
            pairs
                .map(|(g, n)| (g.text.to_owned(), n.text.to_owned()))
                .collect(),
        ))
    } else {
        None
    }
}

/// Where a text and its match agree, and where one has something for something else: a place in the match and the
/// place in the text, in order. One of them is empty where something was added or taken out. "a" and "an" are the same
/// word here: they follow the word after them.
#[must_use]
pub fn aligned(text: &Text, matched: &Text) -> Vec<(Range<usize>, Range<usize>)> {
    fn plain(mut all: Vec<Token<'_>>) -> Vec<Token<'_>> {
        for t in &mut all {
            t.text = match t.text {
                "an" => "a",
                "An" => "A",
                other => other,
            };
        }
        all
    }
    let (a, b) = (plain(tokens(text)), plain(tokens(matched)));
    let steps = align(&a, &b);
    let mut out: Vec<(Range<usize>, Range<usize>)> = Vec::new();
    let (mut old, mut new) = (0, 0);
    let mut changed: Option<(Range<usize>, Range<usize>)> = None;
    for step in steps {
        match step {
            Step::Same(i, j) => {
                out.extend(changed.take());
                (new, old) = (a[i].range.end, b[j].range.end);
                out.push((b[j].range.clone(), a[i].range.clone()));
            }
            Step::New(i) => {
                let (_, to) = changed.get_or_insert((old..old, new..new));
                if to.start == to.end {
                    to.start = a[i].range.start;
                }
                to.end = a[i].range.end;
            }
            Step::Gone(j) => {
                let (from, _) = changed.get_or_insert((old..old, new..new));
                if from.start == from.end {
                    from.start = b[j].range.start;
                }
                from.end = b[j].range.end;
            }
        }
    }
    out.extend(changed);
    out
}

/// A match's translation with the text's numbers, when nothing but numbers differs. `None`: that is not so, or the
/// translation writes one of them in another way.
#[must_use]
pub fn with_numbers(difference: &Difference, target: &Text) -> Option<Text> {
    let Some(Only::Numbers(pairs)) = &difference.only else {
        return None;
    };
    // the numbers of the translation that have a new one already
    let mut done: HashSet<usize> = HashSet::new();
    let all = tokens(target);
    let mut edits: Vec<(Range<usize>, &str)> = Vec::new();
    for (old, new) in pairs {
        let (at, token) = all
            .iter()
            .enumerate()
            .find(|(i, t)| t.text == old && !done.contains(i))?;
        done.insert(at);
        edits.push((token.range.clone(), new));
    }
    edits.sort_by_key(|(r, _)| r.start);
    let mut out = Text::default();
    let mut at = 0;
    for (range, new) in edits {
        out.push_text(&target.slice(at..range.start));
        out.push_str(new);
        at = range.end;
    }
    out.push_text(&target.slice(at..target.chars().len()));
    Some(out)
}

/// A match's translation with the tags of the text it goes to. Tags of the match's source stand for those at the same
/// place among the text's tags; a tag that the text has no such one for is left out, but if it is a piece of the text
/// (`%s`), its characters stay.
#[must_use]
pub fn with_tags_of(target: &Text, matched: &Text, text: &Text) -> Text {
    let mut free: Vec<bool> = vec![true; text.tags().len()];
    // the same code first, then the same kind in the same order
    let mut partner: Vec<Option<usize>> = vec![None; matched.tags().len()];
    for exact in [true, false] {
        for (i, tag) in matched.tags().iter().enumerate() {
            if partner[i].is_some() {
                continue;
            }
            let found = text.tags().iter().enumerate().find(|(j, t)| {
                free[*j]
                    && if exact {
                        t.code == tag.code
                    } else {
                        t.kind.is_text() == tag.kind.is_text() && t.kind == tag.kind
                    }
            });
            if let Some((j, _)) = found {
                free[j] = false;
                partner[i] = Some(j);
            }
        }
    }
    let mut used = vec![false; matched.tags().len()];
    let mut out = Text::default();
    for piece in target.pieces() {
        match piece {
            Piece::Chars(s) => out.push_text(&Text::from_spelled(s, &literals(text))),
            Piece::Tag(tag) => {
                let same = |i: &usize| {
                    let t = &matched.tags()[*i];
                    t.kind == tag.kind
                        && t.code == tag.code
                        && (tag.kind.is_text() || t.number == tag.number)
                };
                let all = 0..matched.tags().len();
                let at = all
                    .clone()
                    .filter(same)
                    .find(|&i| !used[i])
                    .or_else(|| all.clone().find(same));
                let new = at.and_then(|i| {
                    used[i] = true;
                    text.tags().get(partner[i]?)
                });
                match new.or_else(|| text.tags().iter().find(|t| t.code == tag.code)) {
                    Some(t) => out.push_numbered(t.kind, &t.code, t.number),
                    None if tag.kind.is_text() => out.push_str(&tag.code),
                    None => {}
                }
            }
        }
    }
    out
}

/// Only the tags that are characters of the text: a TM may have them as such.
fn literals(text: &Text) -> Text {
    let mut out = Text::default();
    for t in text.tags().iter().filter(|t| t.kind.is_text()) {
        out.push_numbered(t.kind, &t.code, t.number);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::TagKind;

    fn shown(text: &str, matched: &str) -> String {
        let d = difference(&text.into(), &matched.into());
        let pieces = d.pieces.iter().map(|(part, t)| match part {
            Part::Same => t.spelled(),
            Part::Gone => format!("[-{}-]", t.spelled()),
            Part::New => format!("[+{}+]", t.spelled()),
        });
        pieces.collect()
    }

    fn only_of(text: &str, matched: &str) -> Option<Only> {
        difference(&text.into(), &matched.into()).only
    }

    #[test]
    fn words_that_differ_are_counted() {
        let c = |a: &str, b: &str| {
            let (w, t) = counts(&a.into(), &b.into());
            (
                (w.added, w.replaced, w.deleted),
                (t.added, t.replaced, t.deleted),
            )
        };
        assert_eq!(
            c("Open the red file", "Open a file"),
            ((1, 1, 0), (0, 0, 0))
        );
        assert_eq!(c("Open {0}", "Open %s now"), ((0, 0, 1), (0, 1, 0)));
        assert_eq!(c("これは", "これも"), ((0, 1, 0), (0, 0, 0)));
        let s = size(&"It's {name} <b>42</b> 文字!".into());
        assert_eq!((s.words, s.tags, s.characters), (4, 3, 22));
    }

    #[test]
    fn what_differs_is_shown() {
        assert_eq!(
            shown("Open the red file", "Open the file"),
            "Open the[+ red+] file"
        );
        assert_eq!(
            shown("Open the file", "Open the red file"),
            "Open the[- red-] file"
        );
        assert_eq!(
            shown("The color is on", "The colour is on"),
            "The colo[-u-]r is on"
        );
        assert_eq!(shown("Close it", "Open it"), "[-Open-][+Close+] it");
        assert_eq!(shown("Same", "Same"), "Same");
        assert_eq!(shown("", "Gone"), "[-Gone-]");
        assert_eq!(shown("New", ""), "[+New+]");
        assert_eq!(only_of("a b", "a  b"), Some(Only::Spaces));
        assert_eq!(only_of("A b", "a b"), Some(Only::Capitals));
        assert_eq!(only_of("a b!", "a b."), Some(Only::Punctuation));
        assert_eq!(only_of("a {1}", "a {0}"), Some(Only::Tags));
        assert_eq!(only_of("a", "a"), Some(Only::Nothing));
        assert_eq!(only_of("a b", "a c"), None);
    }

    #[test]
    fn numbers_go_into_the_translation() {
        let d = difference(&"Level 3 of 12".into(), &"Level 2 of 10".into());
        let new = |t: &str| with_numbers(&d, &t.into()).map(|t| t.spelled());
        assert_eq!(new("Nivel 2 de 10").as_deref(), Some("Nivel 3 de 12"));
        assert_eq!(
            new("De 10 niveles, el 2").as_deref(),
            Some("De 12 niveles, el 3")
        );
        assert_eq!(new("Nivel dos de 10"), None);
    }

    #[test]
    fn a_translation_gets_the_tags_of_its_new_source() {
        let mut matched = Text::from("Press ");
        matched.push_numbered(TagKind::Open, "<g id=\"1\">", 1);
        matched.push_str("OK");
        matched.push_numbered(TagKind::Close, "</g>", 1);
        let mut target = Text::from("Pulsa ");
        target.push_text(&matched.slice(6..matched.chars().len()));
        target.push_tag(TagKind::Alone, "<x/>");
        target.push_str(" %s {0}");
        let mut text = Text::from("Press ");
        text.push_tag(TagKind::Marked, "{0}");
        text.push_numbered(TagKind::Open, "<b>", 2);
        text.push_str("OK");
        text.push_numbered(TagKind::Close, "</b>", 2);
        let new = with_tags_of(&target, &matched, &text);
        let codes: Vec<_> = new.tags().iter().map(|t| t.code.as_str()).collect();
        assert_eq!(codes, ["<b>", "</b>", "{0}"]);
        assert_eq!(new.spelled(), "Pulsa <g2>OK</g2> %s {0}");
        assert!(new.check_tags(&text).is_fine());
    }
}
