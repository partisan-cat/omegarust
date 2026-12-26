// SPDX-License-Identifier: GPL-3.0-or-later
//! Tags inside a text, for the formats where a wrong one would break the file.

use std::ops::Range;

use super::{
    encoding::Decoded,
    xml::{Token, Tokens, escape},
};
use crate::{Result, Tag, TagKind, Text, text::Piece};

/// A piece of a translation, as [`sound`] gives it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Sound {
    Chars(String),
    /// Characters of the text that the format itself protects.
    Literal(String),
    /// One of the known tags, by its place among them.
    Tag(usize),
}

/// The pieces of a translation as they can go in a file: every pair closed, none crossed, and no tag but the `known`
/// ones, those of the source.
pub(super) fn sound(text: &Text, known: &[Tag]) -> Vec<Sound> {
    let same = |a: &Tag, b: &Tag| {
        a.code == b.code && (a.kind == TagKind::Close) == (b.kind == TagKind::Close)
    };
    let find = |t: &Tag| {
        known
            .iter()
            .position(|k| same(k, t) && k.number == t.number)
            .or_else(|| known.iter().position(|k| same(k, t)))
    };
    let mut out: Vec<Sound> = Vec::new();
    // the closing tag of each open pair
    let mut open: Vec<usize> = Vec::new();
    for piece in text.pieces() {
        let tag = match piece {
            Piece::Chars(s) => {
                out.push(Sound::Chars(s.to_owned()));
                continue;
            }
            Piece::Tag(t) => t,
        };
        match tag.kind {
            TagKind::Marked => out.push(Sound::Chars(tag.code.clone())),
            TagKind::Literal => out.push(Sound::Literal(tag.code.clone())),
            _ => {
                let Some(at) = find(tag) else {
                    continue;
                };
                let number = known[at].number;
                if known[at].kind == TagKind::Open {
                    let close = known
                        .iter()
                        .position(|k| k.kind == TagKind::Close && k.number == number);
                    if let Some(close) = close {
                        open.push(close);
                        out.push(Sound::Tag(at));
                    }
                } else if known[at].kind == TagKind::Close {
                    let of = open
                        .iter()
                        .rposition(|&c| c == at)
                        .or_else(|| open.iter().rposition(|&c| same(&known[c], tag)));
                    if let Some(of) = of {
                        // those that started after it end with it
                        out.extend(open.drain(of..).rev().map(Sound::Tag));
                    }
                } else {
                    out.push(Sound::Tag(at));
                }
            }
        }
    }
    out.extend(open.into_iter().rev().map(Sound::Tag));
    out
}

/// Something for each tag of a text, when `of` has it only for those that the format made: the text itself can have the
/// character that stands for a tag.
pub(super) fn for_each_tag<T: Default>(text: &Text, of: Vec<T>) -> Vec<T> {
    let mut of = of.into_iter();
    text.tags()
        .iter()
        .map(|t| {
            let made = t.kind != TagKind::Literal;
            made.then(|| of.next()).flatten().unwrap_or_default()
        })
        .collect()
}

/// What is inside an element: its texts, and the elements in them as tags.
#[derive(Debug, Default)]
pub(super) struct Inside {
    pub text: Text,
    /// All of it is one CDATA section.
    pub cdata: bool,
    /// It has a reference that only the file explains.
    pub unknown: bool,
}

/// Reads what is inside an element. `plain` gives characters their meaning in the format, piece by piece.
pub(super) fn inside(
    text: &str,
    range: Range<usize>,
    mut plain: impl FnMut(&str) -> String,
) -> Result<Inside> {
    let mut out = Inside::default();
    let mut tokens = Tokens::new(&text[range.clone()]);
    let mut open: Vec<u32> = Vec::new();
    let mut next = 0;
    let mut pieces = 0;
    let mut chars = String::new();
    while let Some((token, place)) = tokens.next()? {
        let raw = &text[range.start + place.start..range.start + place.end];
        match token {
            Token::Text { text, cdata, known } => {
                if cdata || !text.trim().is_empty() {
                    pieces += 1;
                    out.cdata = cdata && pieces == 1;
                }
                out.unknown |= !known;
                chars.push_str(&text);
                continue;
            }
            // nobody needs it in a translation
            Token::Comment(_) => continue,
            Token::Start { empty, .. } => {
                pieces += 1;
                out.cdata = false;
                next += 1;
                out.text.push_str(&plain(&std::mem::take(&mut chars)));
                let kind = if empty { TagKind::Alone } else { TagKind::Open };
                out.text.push_numbered(kind, raw, next);
                if !empty {
                    open.push(next);
                }
            }
            Token::End { .. } => {
                out.text.push_str(&plain(&std::mem::take(&mut chars)));
                if let Some(n) = open.pop() {
                    out.text.push_numbered(TagKind::Close, raw, n);
                }
            }
            Token::Other => {
                out.text.push_str(&plain(&std::mem::take(&mut chars)));
                next += 1;
                out.text.push_numbered(TagKind::Alone, raw, next);
            }
        }
    }
    out.text.push_str(&plain(&chars));
    Ok(out)
}

/// A translation as the inside of an element. `escaped` writes characters as the format wants them, before XML's own
/// escapes.
pub(super) fn write_inside(
    new: &Text,
    source: &Text,
    file: &Decoded,
    escaped: impl Fn(&str) -> String,
) -> String {
    let mut out = String::new();
    let known = source.tags();
    for piece in sound(new, known) {
        match piece {
            Sound::Chars(s) => escape(&escaped(&s), |c| file.has(c), &mut out),
            Sound::Literal(s) => escape(&s, |c| file.has(c), &mut out),
            Sound::Tag(i) => out.push_str(&known[i].code),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tags_that_would_break_the_file() {
        let s = "a <b x=\"1\">b</b> <i>c</i><br/>";
        let source = inside(s, 0..s.len(), str::to_owned).unwrap().text;
        assert_eq!(source.spelled(), "a <g1>b</g1> <g2>c</g2><x3/>");
        let file = Decoded::new(b"", None).unwrap();
        let write = |t: &str| {
            let new = Text::from_spelled(t, &source);
            write_inside(&new, &source, &file, str::to_owned)
        };
        assert_eq!(write(&source.spelled()), s);
        assert_eq!(write("<g1>x<g2>y</g1>z</g2>"), "<b x=\"1\">x<i>y</i></b>z");
        assert_eq!(write("</g1>x<g2>y & z"), "x<i>y &amp; z</i>");
        let mut other = Text::from("x");
        other.push_tag(TagKind::Alone, "<evil/>");
        assert_eq!(write_inside(&other, &source, &file, str::to_owned), "x");
    }
}
