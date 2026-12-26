// SPDX-License-Identifier: GPL-3.0-or-later
//! A text with its tags. A tag is one character in the text, `U+FFFC`, and what it stands for is kept beside it, in
//! order: so a tag can never be cut in half, and nobody has to guess whether `<b>` is a tag or two words.

use std::{fmt::Write as _, ops::Range};

use serde::{Deserialize, Serialize};
use unicode_normalization::{UnicodeNormalization, is_nfc};

use crate::segmentation::Pattern;

/// Where a tag is in a [`Text`].
pub const PLACE: char = '\u{FFFC}';
const PLACE_LEN: usize = PLACE.len_utf8();

/// How a tag stands to the text around it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TagKind {
    /// Starts something that a [`TagKind::Close`] with the same number ends.
    Open,
    Close,
    /// Stands alone: a picture, a line break, a placeholder of a format with its own marks.
    Alone,
    /// Starts something that ends in another segment, or nowhere.
    Begin,
    /// Ends something that started in another segment, or nowhere.
    End,
    /// Characters of the text that must stay as they are: `%s`, an escape.
    Literal,
    /// The same, because a rule of the person says so and not the file's format: `{0}`, `[b]`.
    Marked,
}

impl TagKind {
    /// Whether the tag is a piece of the text, which its characters tell from others and not its number.
    #[must_use]
    pub fn is_text(self) -> bool {
        matches!(self, Self::Literal | Self::Marked)
    }
}

/// A tag.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Tag {
    pub kind: TagKind,
    /// Exactly as in the file.
    pub code: String,
    /// Its number in the text: 1, 2, 3...; an opening tag and its closing one share it.
    pub number: u32,
}

/// A text and its tags.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct Text {
    chars: String,
    tags: Vec<Tag>,
}

impl From<&str> for Text {
    fn from(s: &str) -> Self {
        let mut t = Self::default();
        t.push_str(s);
        t
    }
}

impl Text {
    /// Puts a text together again from what [`Self::chars`] and [`Self::tags`] gave; `None` if they do not match.
    #[must_use]
    pub fn from_parts(chars: String, tags: Vec<Tag>) -> Option<Self> {
        (chars.matches(PLACE).count() == tags.len()).then_some(Self { chars, tags })
    }

    /// The characters, each tag as one [`PLACE`].
    #[must_use]
    pub fn chars(&self) -> &str {
        &self.chars
    }

    #[must_use]
    pub fn tags(&self) -> &[Tag] {
        &self.tags
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.chars.is_empty()
    }

    /// Whether there is nothing but white space.
    #[must_use]
    pub fn is_blank(&self) -> bool {
        self.chars.trim().is_empty()
    }

    pub fn push_str(&mut self, s: &str) {
        for (i, part) in s.split(PLACE).enumerate() {
            if i > 0 {
                // the text itself has the character used for tags
                self.push_tag(TagKind::Literal, &PLACE.to_string());
            }
            self.chars.push_str(part);
        }
    }

    /// How many characters count for a length limit: without the tags and the marks of direction, as in Java. A line
    /// break is one, also as a tag.
    #[must_use]
    pub fn length(&self) -> usize {
        let of = |piece: Piece<'_>| match piece {
            Piece::Chars(s) => s.chars().filter(|c| !is_direction(*c)).count(),
            Piece::Tag(t) => usize::from(t.is_break()),
        };
        self.pieces().map(of).sum()
    }

    /// Adds a tag; its number follows from the ones before it.
    pub fn push_tag(&mut self, kind: TagKind, code: &str) {
        let next = self.tags.iter().map(|t| t.number).max().unwrap_or(0) + 1;
        self.push_numbered(kind, code, next);
    }

    /// Adds a tag with a number the caller knows (a file's own pairs may cross).
    pub fn push_numbered(&mut self, kind: TagKind, code: &str, number: u32) {
        self.chars.push(PLACE);
        self.tags.push(Tag {
            kind,
            code: code.to_owned(),
            number,
        });
    }

    /// The text with the code of each tag in its place, as the file has it.
    #[must_use]
    pub fn written(&self) -> String {
        self.pieces().fold(String::new(), |mut out, piece| {
            out.push_str(match piece {
                Piece::Chars(s) => s,
                Piece::Tag(t) => &t.code,
            });
            out
        })
    }

    pub fn push_text(&mut self, other: &Self) {
        self.chars.push_str(&other.chars);
        self.tags.extend(other.tags.iter().cloned());
    }

    /// A part of the text (a range of [`Self::chars`]) with its tags. Places inside a character are moved back.
    #[must_use]
    pub fn slice(&self, range: Range<usize>) -> Self {
        let start = self.chars.floor_char_boundary(range.start);
        let end = self.chars.floor_char_boundary(range.end).max(start);
        let before = self.chars[..start].matches(PLACE).count();
        let chars = self.chars[start..end].to_owned();
        let count = chars.matches(PLACE).count();
        Self {
            chars,
            tags: self.tags[before..before + count].to_vec(),
        }
    }

    /// The pieces of the text: characters, or a tag.
    pub fn pieces(&self) -> impl Iterator<Item = Piece<'_>> {
        let mut tags = self.tags.iter();
        self.chars
            .split_inclusive(PLACE)
            .flat_map(move |part| {
                let (chars, tag) = match part.strip_suffix(PLACE) {
                    Some(chars) => (chars, tags.next()),
                    None => (part, None),
                };
                [
                    (!chars.is_empty()).then_some(Piece::Chars(chars)),
                    tag.map(Piece::Tag),
                ]
            })
            .flatten()
    }

    /// The text with each tag spelled out: `<g1>`, `</g1>`, `<x2/>`, `<b3/>`, `<e3/>`, `%s`.
    #[must_use]
    pub fn spelled(&self) -> String {
        self.spelled_with_places().0
    }

    /// [`Self::spelled`], and for each byte place of it the place in [`Self::chars`] (one more for the end).
    #[must_use]
    pub fn spelled_with_places(&self) -> (String, Vec<usize>) {
        let mut out = String::with_capacity(self.chars.len());
        let mut places = Vec::with_capacity(self.chars.len() + 1);
        let mut at = 0;
        for piece in self.pieces() {
            match piece {
                Piece::Chars(s) => {
                    out.push_str(s);
                    places.extend(at..at + s.len());
                    at += s.len();
                }
                Piece::Tag(tag) => {
                    tag.spell(&mut out);
                    places.push(at);
                    at += PLACE_LEN;
                    // a place inside the spelling is after the tag
                    places.resize(out.len(), at);
                }
            }
        }
        places.push(at);
        (out, places)
    }

    /// Reads a text written as [`Self::spelled`] writes it, with the tags of `known` (usually the source). What looks
    /// like a tag and is not one of them stays as text.
    #[must_use]
    pub fn from_spelled(spelled: &str, known: &Self) -> Self {
        let mut names: Vec<(String, &Tag)> = known
            .tags
            .iter()
            .map(|t| {
                let mut s = String::new();
                t.spell(&mut s);
                (s, t)
            })
            .collect();
        // the longest first: "%1$s" before "%1"
        names.sort_by_key(|(s, _)| std::cmp::Reverse(s.len()));
        let mut out = Self::default();
        let mut rest = spelled;
        let mut plain = String::new();
        while let Some(c) = rest.chars().next() {
            if let Some((name, _)) = names.iter().find(|(n, _)| rest.starts_with(n.as_str())) {
                // of two "%s" the one that is not there yet
                let mut same = names.iter().filter(|(n, _)| n == name).map(|(_, t)| *t);
                let first = same.clone().next();
                let free = same.find(|t| !out.tags.iter().any(|o| o.number == t.number));
                let Some(tag) = free.filter(|t| t.kind.is_text()).or(first) else {
                    break;
                };
                out.push_str(&std::mem::take(&mut plain));
                out.push_numbered(tag.kind, &tag.code, tag.number);
                rest = &rest[name.len()..];
            } else {
                plain.push(c);
                rest = &rest[c.len_utf8()..];
            }
        }
        out.push_str(&plain);
        out
    }

    /// Marks the parts of the text that `find` gives as [`TagKind::Literal`] tags.
    #[must_use]
    pub fn with_literals(&self, find: impl Fn(&str) -> Vec<Range<usize>>) -> Self {
        self.with_tags(TagKind::Literal, find)
    }

    fn with_tags(&self, kind: TagKind, find: impl Fn(&str) -> Vec<Range<usize>>) -> Self {
        let mut out = Self::default();
        for piece in self.pieces() {
            match piece {
                Piece::Tag(t) => out.push_numbered(t.kind, &t.code, t.number),
                Piece::Chars(s) => {
                    let mut at = 0;
                    for r in find(s) {
                        if r.start < at || r.is_empty() {
                            continue;
                        }
                        out.push_str(&s[at..r.start]);
                        out.push_tag(kind, &s[r.clone()]);
                        at = r.end;
                    }
                    out.push_str(&s[at..]);
                }
            }
        }
        out
    }
}

impl Text {
    /// Marks what each of `rules` finds as [`TagKind::Marked`] tags, instead of what was marked before. An earlier rule
    /// goes before a later one. Nothing is marked across one of the `cuts` (places in [`Self::chars`], in order);
    /// where they are in the new text is given back.
    #[must_use]
    pub fn marked(&self, rules: &[Pattern], cuts: &[usize]) -> (Self, Vec<usize>) {
        let mut out = Self::default();
        let mut places = Vec::with_capacity(cuts.len());
        let mut at = 0;
        for &cut in cuts.iter().chain([&self.chars.len()]) {
            let mut piece = self.slice(at..cut.max(at)).unmarked();
            for rule in rules {
                piece = piece.with_tags(TagKind::Marked, |s| {
                    let all = rule.find_all(s).into_iter();
                    all.map(|(from, to)| from..to).collect()
                });
            }
            out.push_text(&piece);
            places.push(out.chars.len());
            at = cut.max(at);
        }
        places.pop();
        let source = out.clone();
        (out.marks_like(&source), places)
    }

    /// The text without the marks of rules: their characters are characters again.
    #[must_use]
    pub fn unmarked(&self) -> Self {
        let mut out = Self::default();
        for piece in self.pieces() {
            match piece {
                Piece::Tag(t) if t.kind == TagKind::Marked => out.push_str(&t.code),
                Piece::Tag(t) => out.push_numbered(t.kind, &t.code, t.number),
                Piece::Chars(s) => out.push_str(s),
            }
        }
        out
    }

    /// Gives the marks the numbers that the same ones have in `source`; if that is this text, new ones after those of
    /// the other tags.
    #[must_use]
    pub fn marks_like(mut self, source: &Self) -> Self {
        let new = self == *source;
        let others = |t: &&Tag| t.kind != TagKind::Marked;
        let mine = self.tags.iter().filter(others).map(|t| t.number);
        let theirs = source.tags.iter().filter(|t| others(t) || !new);
        let mut next = mine.chain(theirs.map(|t| t.number)).max().unwrap_or(0);
        let mut taken: Vec<u32> = Vec::new();
        for tag in self.tags.iter_mut().filter(|t| t.kind == TagKind::Marked) {
            let found = source.tags.iter().find(|t| {
                !new && t.kind == tag.kind && t.code == tag.code && !taken.contains(&t.number)
            });
            tag.number = found.map(|t| t.number).unwrap_or_else(|| {
                next += 1;
                next
            });
            taken.push(tag.number);
        }
        self
    }

    /// The same text with "e" and an accent as one "é" (Unicode's NFC).
    #[must_use]
    pub fn composed(mut self) -> Self {
        if !is_nfc(&self.chars) {
            // the character for tags joins no other, so the tags stay where they are
            self.chars = self.chars.nfc().collect();
        }
        self
    }

    /// Gives the tags the numbers that the same tags have in another text (a source): those it does not have get new
    /// ones.
    #[must_use]
    pub fn numbered_like(mut self, source: &Self) -> Self {
        let mut taken: Vec<u32> = Vec::new();
        let mut next = source.tags.iter().map(|t| t.number).max().unwrap_or(0);
        // the number it has now, and the new one: so that both ends of a pair get the same
        let mut numbers: Vec<(u32, u32)> = Vec::new();
        for tag in &mut self.tags {
            if let Some((_, new)) = numbers.iter().find(|(old, _)| *old == tag.number) {
                tag.number = *new;
                continue;
            }
            let found = source
                .tags
                .iter()
                .find(|t| t.kind == tag.kind && t.code == tag.code && !taken.contains(&t.number))
                .map(|t| t.number);
            let new = found.unwrap_or_else(|| {
                next += 1;
                next
            });
            taken.push(new);
            numbers.push((tag.number, new));
            tag.number = new;
        }
        self
    }

    /// The same text with every number higher by this much.
    #[must_use]
    pub fn numbered_from(mut self, before: u32) -> Self {
        for tag in &mut self.tags {
            tag.number = tag.number.saturating_add(before);
        }
        self
    }

    /// Numbers the tags as they come; those that share a number keep sharing one.
    #[must_use]
    pub fn renumbered(mut self) -> Self {
        let mut seen: Vec<u32> = Vec::new();
        for tag in &mut self.tags {
            let at = seen
                .iter()
                .position(|&n| n == tag.number)
                .unwrap_or_else(|| {
                    seen.push(tag.number);
                    seen.len() - 1
                });
            tag.number = u32::try_from(at + 1).unwrap_or(u32::MAX);
        }
        self
    }
}

/// A character that only says in which direction the text around it goes.
fn is_direction(c: char) -> bool {
    matches!(c, '\u{61C}' | '\u{200E}' | '\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}')
}

/// What is wrong with a tag of a translation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TagProblem {
    /// The source has no such tag.
    NotInSource,
    /// It is there more often than in the source.
    TooMany,
    /// A pair that ends before it starts.
    WrongOrder,
    /// Half of a pair whose other half is not there.
    Alone,
    /// Two pairs that cross.
    Crossed,
}

/// The tags of a translation compared with those of its source.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TagCheck {
    /// The source's tags that are not in the translation, in the source's order.
    pub missing: Vec<Tag>,
    /// What is wrong with the translation's tags, by their place in [`Text::tags`].
    pub wrong: Vec<(usize, TagProblem)>,
}

impl TagCheck {
    #[must_use]
    pub fn is_fine(&self) -> bool {
        self.missing.is_empty() && self.wrong.is_empty()
    }
}

impl Text {
    /// Looks for missing, superfluous and misplaced tags in a translation of `source`.
    #[must_use]
    pub fn check_tags(&self, source: &Self) -> TagCheck {
        self.check_tags_in(source, false)
    }

    /// The same. With `faces`, for a format that has them, bold and the like may also be where the source has none.
    #[must_use]
    pub fn check_tags_in(&self, source: &Self, faces: bool) -> TagCheck {
        let same = |a: &Tag, b: &Tag| {
            // "%s" is any "%s"
            a.kind == b.kind && a.code == b.code && (a.kind.is_text() || a.number == b.number)
        };
        let mut missing: Vec<Tag> = source.tags.clone();
        let mut out = TagCheck::default();
        for (i, tag) in self.tags.iter().enumerate() {
            if let Some(at) = missing.iter().position(|t| same(t, tag)) {
                missing.remove(at);
            } else if faces && tag.turn().is_some_and(|t| t.whole) {
                // one more
            } else if source.tags.iter().any(|t| same(t, tag)) {
                out.wrong.push((i, TagProblem::TooMany));
            } else {
                out.wrong.push((i, TagProblem::NotInSource));
            }
        }
        out.missing = missing;
        // pairs: what a source does (its first half may be in another segment) is no mistake in its translation
        let expected = |tag: &Tag| {
            let has = |kind| {
                source
                    .tags
                    .iter()
                    .any(|t| t.kind == kind && t.number == tag.number)
            };
            has(TagKind::Open) && has(TagKind::Close)
        };
        let mut open: Vec<(usize, u32)> = Vec::new();
        for (i, tag) in self.tags.iter().enumerate() {
            if out.wrong.iter().any(|(w, _)| *w == i) || !expected(tag) {
                continue;
            }
            match tag.kind {
                TagKind::Open => open.push((i, tag.number)),
                TagKind::Close => match open.iter().rposition(|(_, n)| *n == tag.number) {
                    Some(at) => {
                        if at + 1 < open.len() {
                            out.wrong.push((i, TagProblem::Crossed));
                        }
                        open.remove(at);
                    }
                    None if self.tags[i..]
                        .iter()
                        .any(|t| t.kind == TagKind::Open && t.number == tag.number) =>
                    {
                        out.wrong.push((i, TagProblem::WrongOrder));
                    }
                    None => out.wrong.push((i, TagProblem::Alone)),
                },
                _ => {}
            }
        }
        for (i, number) in open {
            let closed_before = self.tags[..i]
                .iter()
                .any(|t| t.kind == TagKind::Close && t.number == number);
            out.wrong.push((
                i,
                if closed_before {
                    TagProblem::WrongOrder
                } else {
                    TagProblem::Alone
                },
            ));
        }
        out.wrong.sort_by_key(|(i, _)| *i);
        out
    }
}

/// See [`Text::pieces`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Piece<'a> {
    Chars(&'a str),
    Tag(&'a Tag),
}

impl Tag {
    /// Whether it is a line break of the text.
    #[must_use]
    pub fn is_break(&self) -> bool {
        self.kind.is_text() && self.code == "\n"
    }

    fn spell(&self, out: &mut String) {
        let n = self.number;
        // writing to a String cannot fail
        let _ = match self.kind {
            TagKind::Open => write!(out, "<g{n}>"),
            TagKind::Close => write!(out, "</g{n}>"),
            TagKind::Alone => write!(out, "<x{n}/>"),
            TagKind::Begin => write!(out, "<b{n}/>"),
            TagKind::End => write!(out, "<e{n}/>"),
            // as itself it would be a line break again
            TagKind::Literal | TagKind::Marked if self.is_break() => write!(out, "<n{n}/>"),
            TagKind::Literal | TagKind::Marked => write!(out, "{}", self.code),
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Text {
        let mut t = Text::from("Press ");
        t.push_numbered(TagKind::Open, "<b>", 1);
        t.push_str("Start");
        t.push_numbered(TagKind::Close, "</b>", 1);
        t.push_str(" é ");
        t.push_tag(TagKind::Alone, "<br/>");
        t
    }

    #[test]
    fn spelled_out_and_back() {
        let t = sample();
        assert_eq!(t.spelled(), "Press <g1>Start</g1> é <x2/>");
        assert_eq!(Text::from_spelled(&t.spelled(), &t), t);
        let other = Text::from_spelled("<x2/> <g1>a</g1> <x9/>", &t);
        assert_eq!(other.tags().len(), 3);
        assert!(other.chars().ends_with("<x9/>"));
    }

    #[test]
    fn a_slice_takes_its_tags_along() {
        let t = sample();
        let from = t.chars().find("Start").unwrap();
        let s = t.slice(from..t.chars().len());
        assert_eq!(s.spelled(), "Start</g1> é <x2/>");
        assert_eq!(t.slice(0..0), Text::default());
        // never inside a character
        let e = t.chars().find('é').unwrap();
        assert_eq!(t.slice(e + 1..e + 1).chars(), "");
    }

    #[test]
    fn places_go_back_to_the_text() {
        let t = sample();
        let (s, places) = t.spelled_with_places();
        assert_eq!(places.len(), s.len() + 1);
        let start = s.find("Start").unwrap();
        assert!(t.chars()[places[start]..].starts_with("Start"));
        assert_eq!(places[s.len()], t.chars().len());
    }

    #[test]
    fn the_character_of_the_places_may_be_in_a_file() {
        let t = Text::from("a\u{FFFC}b");
        assert_eq!(t.tags().len(), 1);
        assert_eq!(t.spelled(), "a\u{FFFC}b");
        assert!(Text::from_parts("a\u{FFFC}".into(), vec![]).is_none());
    }

    #[test]
    fn a_translation_has_the_numbers_of_its_source() {
        let source = sample();
        let mut t = Text::default();
        t.push_tag(TagKind::Alone, "<br/>");
        t.push_numbered(TagKind::Open, "<i>", 7);
        t.push_numbered(TagKind::Close, "</b>", 7);
        t.push_numbered(TagKind::Open, "<b>", 8);
        t.push_numbered(TagKind::Close, "</b>", 8);
        assert_eq!(
            t.numbered_like(&source).spelled(),
            "<x2/><g3></g3><g1></g1>"
        );
    }

    #[test]
    fn tags_are_checked() {
        let mut source = sample();
        source.push_text(
            &Text::from(" %s %s")
                .with_literals(|s| s.match_indices("%s").map(|(i, _)| i..i + 2).collect()),
        );
        let check = |t: &str| Text::from_spelled(t, &source).check_tags(&source);
        assert!(check("<g1>a</g1> <x2/> %s %s").is_fine());
        let c = check("<g1>a <x2/> %s");
        let codes: Vec<_> = c.missing.iter().map(|t| t.code.as_str()).collect();
        assert_eq!(codes, ["</b>", "%s"]);
        assert_eq!(c.wrong, [(0, TagProblem::Alone)]);
        let c = check("</g1>a<g1><x2/><x2/>%s%s%s");
        assert_eq!(
            c.wrong,
            [
                (0, TagProblem::WrongOrder),
                (1, TagProblem::WrongOrder),
                (3, TagProblem::TooMany),
                (6, TagProblem::TooMany)
            ]
        );
        let mut other = Text::default();
        other.push_tag(TagKind::Alone, "<hr/>");
        assert_eq!(
            other.check_tags(&source).wrong,
            [(0, TagProblem::NotInSource)]
        );
        // a source with half a pair (it was cut there) wants the same half
        let half = source.slice(0..source.chars().find("Start").unwrap());
        assert!(half.check_tags(&half).is_fine());
    }

    #[test]
    fn marks_come_and_go() {
        let rules = [r"\{\{\w+\}\}", r"\{\w+\}"].map(|p| Pattern::new(p).unwrap());
        let mut t = Text::from("{a} ");
        t.push_tag(TagKind::Alone, "<br/>");
        t.push_str("{{b}}. {a. {c}");
        let cut = t.chars().find(". ").unwrap() + 2;
        let (m, places) = t.marked(&rules, &[cut]);
        let codes: Vec<_> = m
            .tags()
            .iter()
            .map(|t| (t.code.as_str(), t.number))
            .collect();
        assert_eq!(codes, [("{a}", 2), ("<br/>", 1), ("{{b}}", 3), ("{c}", 4)]);
        assert!(m.chars()[places[0]..].starts_with("{a. "));
        assert_eq!(m.spelled(), t.spelled());
        assert_eq!(m.unmarked(), t);
        assert_eq!(m.marked(&rules, &places), (m.clone(), places));
        let (es, _) = Text::from("{c} {a} {a}").marked(&rules, &[]);
        let es = es.marks_like(&m);
        let numbers: Vec<_> = es.tags().iter().map(|t| t.number).collect();
        assert_eq!(numbers, [4, 2, 5]);
        assert_eq!(es.check_tags(&m).wrong, [(2, TagProblem::TooMany)]);
        // a mark across a cut would tie two segments together
        assert_eq!(Text::from("{ab}").marked(&rules, &[2]).0.tags().len(), 0);
    }

    #[test]
    fn literals_are_marked() {
        let t = Text::from("Copy %s of %d")
            .with_literals(|s| s.match_indices('%').map(|(i, _)| i..i + 2).collect());
        assert_eq!(
            t.tags().iter().map(|t| t.number).collect::<Vec<_>>(),
            [1, 2]
        );
        assert_eq!(t.spelled(), "Copy %s of %d");
        assert_eq!(Text::from_spelled("%d %s %x", &t).tags().len(), 2);
    }
}
