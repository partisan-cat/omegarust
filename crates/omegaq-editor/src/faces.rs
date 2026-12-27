// SPDX-License-Identifier: GPL-3.0-or-later
//! A text in the text box, bold and the like as they look and not as tags.
//!
//! The box has the characters and the blocks of the other tags. The pairs of tags that are not shown are [`Span`]s of
//! it, which follow what is typed; from both comes the text again.

use std::ops::Range;

use gpui_kit::{
    FontStyle, FontWeight, HighlightStyle, StrikethroughStyle, UnderlineStyle,
    component::input::{InlineToken, InputContent},
    px,
};
use omegaq_core::{Face, Tag, TagKind, Text, Turn, text::Piece};

use crate::tags;

/// How tags are shown.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Show {
    /// By their numbers.
    pub short: bool,
    /// Bold and the like as they look.
    pub faces: bool,
}

/// A pair of tags that nobody sees, around a part of the box's text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Span {
    pub range: Range<usize>,
    /// `None` when it started in the segment before, or ends in the next one.
    open: Option<Tag>,
    close: Option<Tag>,
    turn: Turn,
}

/// A text as the box has it.
pub struct View {
    pub value: String,
    pub content: InputContent,
    pub spans: Vec<Span>,
    /// Where each tag of the text is in the box; `None` for one that is not shown.
    pub places: Vec<Option<usize>>,
    /// Every part that looks different, also inside tags that are shown because they do something else too.
    turns: Vec<(Range<usize>, Turn)>,
}

/// Which tags of a text are not shown.
fn hidden(text: &Text, source: &Text) -> Vec<bool> {
    let tags = text.tags();
    let mut out = vec![false; tags.len()];
    // where each tag is, to see whether there is something in a pair
    let places: Vec<usize> = text
        .chars()
        .match_indices(omegaq_core::text::PLACE)
        .map(|(i, p)| i + p.len())
        .collect();
    let whole = |t: &Tag| t.turn().is_some_and(|t| t.whole);
    let in_source = |kind: TagKind, number: u32| {
        let mut tags = source.tags().iter();
        tags.any(|t| t.kind == kind && t.number == number)
    };
    for (i, tag) in tags.iter().enumerate() {
        if out[i] || !whole(tag) {
            continue;
        }
        if tag.kind == TagKind::Open {
            let close = tags.iter().enumerate().skip(i + 1);
            let close = close
                .filter(|(j, t)| !out[*j] && t.kind == TagKind::Close && t.number == tag.number)
                .map(|(j, _)| j)
                .next();
            match close {
                Some(j) if places[j] - omegaq_core::text::PLACE.len_utf8() > places[i] => {
                    (out[i], out[j]) = (true, true);
                }
                None if places[i] < text.chars().len()
                    && in_source(TagKind::Open, tag.number)
                    && !in_source(TagKind::Close, tag.number) =>
                {
                    out[i] = true;
                }
                _ => {}
            }
        } else if places[i] > omegaq_core::text::PLACE.len_utf8()
            && in_source(TagKind::Close, tag.number)
            && !in_source(TagKind::Open, tag.number)
        {
            out[i] = true;
        }
    }
    out
}

/// A text for the box.
pub fn view(text: &Text, source: &Text, show: Show) -> View {
    let hidden = if show.faces {
        hidden(text, source)
    } else {
        vec![false; text.tags().len()]
    };
    let mut value = String::new();
    let mut tokens: Vec<(Range<usize>, InlineToken)> = Vec::new();
    let mut places = Vec::with_capacity(hidden.len());
    // with the place of their first tag among the others: of two at one place it says which is around which
    let mut spans: Vec<(usize, Span)> = Vec::new();
    let mut turns: Vec<(Range<usize>, Turn)> = Vec::new();
    // the pairs that have not ended: their tag, where they start, and whether they are shown
    let mut open: Vec<(&Tag, usize, bool, usize)> = Vec::new();
    for piece in text.pieces() {
        let tag = match piece {
            Piece::Chars(s) => {
                // a tab is drawn as a sign, or nobody would see it
                for (i, _) in s.match_indices('\t') {
                    let at = value.len() + i;
                    let sign = InlineToken::new(tags::TAB, "\t").with_label("⇥");
                    tokens.push((at..at + 1, sign));
                }
                value.push_str(s);
                continue;
            }
            Piece::Tag(tag) => tag,
        };
        let seen = !hidden.get(places.len()).copied().unwrap_or_default();
        places.push(seen.then_some(value.len()));
        let from = value.len();
        if seen {
            value.push_str(&tags::name(tag));
            tokens.push((from..value.len(), tags::token(tag, show.short)));
        }
        if tag.kind == TagKind::Open {
            open.push((tag, value.len(), seen, places.len()));
        } else if tag.kind == TagKind::Close {
            let start = open.iter().rposition(|(t, ..)| t.number == tag.number);
            let start = start.map(|i| open.remove(i));
            // "</pc>" does not say what it ends
            let turn = start.map_or_else(|| tag.turn(), |(t, ..)| t.turn());
            let Some(turn) = turn else { continue };
            let begin = start.map_or(0, |(_, at, ..)| at);
            if !seen {
                let span = Span {
                    range: begin..from,
                    open: start.map(|(t, ..)| t.clone()),
                    close: Some(tag.clone()),
                    turn,
                };
                spans.push((start.map_or(0, |(.., n)| n), span));
            }
            if start.is_some() || !seen {
                turns.push((begin..from, turn));
            }
        }
    }
    for (tag, at, seen, n) in open {
        let Some(turn) = tag.turn() else { continue };
        turns.push((at..value.len(), turn));
        if !seen {
            let span = Span {
                range: at..value.len(),
                open: Some(tag.clone()),
                close: None,
                turn,
            };
            spans.push((n, span));
        }
    }
    spans.sort_by_key(|(n, s)| (s.range.start, std::cmp::Reverse(s.range.end), *n));
    let spans = spans.into_iter().map(|(_, s)| s).collect();
    turns.sort_by_key(|(r, _)| (r.start, std::cmp::Reverse(r.end)));
    let mut content = InputContent::new(value.clone());
    for (range, token) in tokens {
        // one that the box cannot take as a block stays as text
        if let Ok(with) = content.clone().with_token(range, token) {
            content = with;
        }
    }
    View {
        value,
        content,
        spans,
        places,
        turns,
    }
}

/// The parts of a text that `len` bytes long has, each with its look.
fn looks(turns: &[(Range<usize>, Turn)], len: usize, base: Face) -> Vec<(Range<usize>, Face)> {
    let mut cuts: Vec<usize> = turns.iter().flat_map(|(r, _)| [r.start, r.end]).collect();
    cuts.extend([0, len]);
    cuts.sort_unstable();
    cuts.dedup();
    let parts = cuts.windows(2).filter_map(|w| {
        let &[from, to] = w else { return None };
        let around = turns.iter().filter(|(r, _)| r.start <= from && to <= r.end);
        Some((from..to, around.fold(base, |face, (_, t)| t.turned(face))))
    });
    parts.collect()
}

pub fn style(face: Face) -> HighlightStyle {
    HighlightStyle {
        font_weight: face.has(Face::BOLD).then_some(FontWeight::BOLD),
        font_style: face.has(Face::ITALIC).then_some(FontStyle::Italic),
        underline: face.has(Face::UNDERLINED).then(|| UnderlineStyle {
            thickness: px(1.),
            ..UnderlineStyle::default()
        }),
        strikethrough: face.has(Face::STRUCK).then(|| StrikethroughStyle {
            thickness: px(1.),
            ..StrikethroughStyle::default()
        }),
        ..HighlightStyle::default()
    }
}

impl View {
    /// How the box draws its text. `base` is the look of all of it.
    pub fn styles(&self, base: Face) -> Vec<(Range<usize>, HighlightStyle)> {
        looks(&self.turns, self.value.len(), base)
            .into_iter()
            .filter(|(_, face)| !face.is_plain())
            .map(|(range, face)| (range, style(face)))
            .collect()
    }

    /// The part of the box where a part of the text's characters is, `text` being the text it was made from.
    pub fn part(&self, text: &Text, part: &Range<usize>) -> Range<usize> {
        let (mut seen, mut place) = (0, 0);
        let mut out = 0..0;
        let mut tags = self.places.iter();
        for piece in text.pieces() {
            let (long, wide) = match piece {
                Piece::Chars(s) => (s.len(), s.len()),
                Piece::Tag(tag) => {
                    let shown = tags.next().copied().flatten().is_some();
                    let wide = if shown { tags::name(tag).len() } else { 0 };
                    (omegaq_core::text::PLACE.len_utf8(), wide)
                }
            };
            if (place..place + long).contains(&part.start) {
                out.start = seen + (part.start - place).min(wide);
            }
            if (place + 1..=place + long).contains(&part.end) {
                out.end = seen + (part.end - place).min(wide);
            }
            seen += wide;
            place += long;
        }
        out.start..out.end.max(out.start)
    }

    /// The place in the box of a place in the text's characters: where what comes after it begins.
    pub fn place_of(&self, text: &Text, at: usize) -> usize {
        let (mut seen, mut place) = (0, 0);
        let mut tags = self.places.iter();
        for piece in text.pieces() {
            let (long, wide) = match piece {
                Piece::Chars(s) => (s.len(), s.len()),
                Piece::Tag(tag) => {
                    let shown = tags.next().copied().flatten().is_some();
                    let wide = if shown { tags::name(tag).len() } else { 0 };
                    (omegaq_core::text::PLACE.len_utf8(), wide)
                }
            };
            if at < place + long {
                return seen + (at - place.min(at)).min(wide);
            }
            seen += wide;
            place += long;
        }
        seen
    }

    /// The look of the characters in a part of the box, or before the caret: what all of them have.
    pub fn face_of(&self, range: &Range<usize>, base: Face) -> Face {
        let looks = looks(&self.turns, self.value.len(), base);
        let mut all = looks.iter().filter(|(r, _)| {
            if range.is_empty() {
                r.start < range.start && range.start <= r.end || range.start == 0 && r.start == 0
            } else {
                r.start < range.end && range.start < r.end
            }
        });
        let first = all.next().map_or(base, |(_, f)| *f);
        // what one of them has not, all have not
        all.fold(first, |face, (_, f)| face.without(face.without(*f)))
    }

    /// The place in the text's characters of a place in the box. Between two looks, what ends there stays before it.
    pub fn place_in(&self, text: &Text, at: usize) -> Option<usize> {
        let (mut seen, mut place) = (0, 0);
        let mut tags = self.places.iter();
        for piece in text.pieces() {
            match piece {
                Piece::Chars(s) => {
                    if (seen..seen + s.len()).contains(&at) {
                        let inside = place + (at - seen);
                        return text.chars().is_char_boundary(inside).then_some(inside);
                    }
                    seen += s.len();
                    place += s.len();
                }
                Piece::Tag(tag) => {
                    let shown = tags.next().copied().flatten().is_some();
                    if at == seen && (shown || tag.kind != TagKind::Close) {
                        return Some(place);
                    }
                    if shown {
                        seen += tags::name(tag).len();
                    }
                    place += omegaq_core::text::PLACE.len_utf8();
                }
            }
        }
        (at == seen).then_some(place)
    }
}

/// The text that the box has now. `known` are texts whose tags it may have.
pub fn text_of(value: &str, spans: &[Span], known: &[&Text]) -> Text {
    let mut all = Text::default();
    for text in known {
        all.push_text(text);
    }
    // at one place what ends goes before what starts, and the inner one ends first
    let mut marks: Vec<(usize, bool, isize, isize, &Tag)> = Vec::new();
    for (i, span) in spans.iter().enumerate() {
        let (len, i) = (span.range.len().cast_signed(), i.cast_signed());
        if let Some(tag) = &span.open {
            all.push_numbered(tag.kind, &tag.code, tag.number);
            marks.push((span.range.start, true, -len, i, tag));
        }
        if let Some(tag) = &span.close {
            all.push_numbered(tag.kind, &tag.code, tag.number);
            marks.push((span.range.end, false, len, -i, tag));
        }
    }
    marks.sort_by_key(|&(at, starts, len, i, _)| (at, starts, len, i));
    let mut spelled = String::with_capacity(value.len());
    let mut at = 0;
    for (place, .., tag) in marks {
        spelled.push_str(value.get(at..place).unwrap_or_default());
        spelled.push_str(&tags::name(tag));
        at = place.max(at);
    }
    spelled.push_str(value.get(at..).unwrap_or_default());
    Text::from_spelled(&spelled, &all)
}

/// What is known of the box of the translation, to follow what is typed.
#[derive(Default)]
pub struct Typing {
    pub value: String,
    pub spans: Vec<Span>,
    /// What the box had before, which it has again when something is undone.
    before: Vec<(String, Vec<Span>)>,
    /// The look of what is typed next, at this place.
    pub next: Option<(usize, Face)>,
}

impl Typing {
    /// The box has another segment now.
    pub fn begin(view: &View) -> Self {
        let mut out = Self::default();
        out.now(view.value.clone(), view.spans.clone());
        out
    }

    /// The box has this now, or will have it at once.
    pub fn now(&mut self, value: String, spans: Vec<Span>) {
        self.before.retain(|(v, _)| *v != value);
        if self.before.len() > 300 {
            self.before.remove(0);
        }
        self.before.push((value.clone(), spans.clone()));
        (self.value, self.spans) = (value, spans);
    }

    /// The spans of what the box has now, and what was typed.
    pub fn follow(&self, new: &str, caret: usize) -> (Vec<Span>, Range<usize>) {
        if let Some((_, spans)) = self.before.iter().find(|(v, _)| v == new) {
            return (spans.clone(), caret..caret);
        }
        follow(&self.spans, &self.value, new, caret)
    }
}

/// The spans after a change of the box from `old` to `new`, with the caret where it is now; and what is new.
pub fn follow(spans: &[Span], old: &str, new: &str, caret: usize) -> (Vec<Span>, Range<usize>) {
    let boundary = |s: &str, mut at: usize| {
        while !s.is_char_boundary(at) {
            at -= 1;
        }
        at
    };
    // after the caret nothing changed, if that is so; of "aa" only the caret says which "a" is the new one
    let after = new.get(caret..).filter(|a| old.ends_with(a));
    let tail = after.map_or_else(
        || {
            let same = old.bytes().rev().zip(new.bytes().rev());
            let n = same.take_while(|(a, b)| a == b).count();
            let mut n = n.min(old.len()).min(new.len());
            while !(old.is_char_boundary(old.len() - n) && new.is_char_boundary(new.len() - n)) {
                n -= 1;
            }
            n
        },
        str::len,
    );
    let most = (old.len() - tail).min(new.len() - tail);
    let head = old.bytes().zip(new.bytes());
    let head = head.take(most).take_while(|(a, b)| a == b).count();
    let head = boundary(old, head).min(boundary(new, head));
    let (old_end, new_end) = (old.len() - tail, new.len() - tail);
    let typed = head..new_end;
    let moved = |at: usize| at - old_end + new_end;
    let out = spans.iter().filter_map(|s| {
        let Range { start, end } = s.range;
        let from = if start < head || (start == head && (old_end > head || head == 0)) {
            start
        } else if start >= old_end {
            moved(start)
        } else {
            new_end
        };
        // what is typed at the end of a look has it too
        let to = if end < head {
            end
        } else if end >= old_end {
            moved(end)
        } else {
            new_end
        };
        (from < to).then(|| Span {
            range: from..to,
            ..s.clone()
        })
    });
    (out.collect(), typed)
}

/// The tags of a pair in the box.
struct Pair {
    open: Range<usize>,
    close: Range<usize>,
}

/// The parts of a range that cross none of these pairs: without the tag that would be alone in it.
fn uncrossed(range: Range<usize>, pairs: &[Pair]) -> Vec<Range<usize>> {
    let inside = |r: &Range<usize>| range.start <= r.start && r.end <= range.end;
    let mut alone: Vec<Range<usize>> = pairs
        .iter()
        .filter_map(|p| match (inside(&p.open), inside(&p.close)) {
            (true, false) => Some(p.open.clone()),
            (false, true) => Some(p.close.clone()),
            _ => None,
        })
        .collect();
    alone.sort_by_key(|r| r.start);
    let mut out = Vec::new();
    let mut at = range.start;
    for tag in alone {
        out.push(at..tag.start);
        at = tag.end;
    }
    out.push(at..range.end);
    out.retain(|r| !r.is_empty());
    out
}

impl View {
    /// The spans when a part of the box gets another look. `free`: the file can have a look that the source has not.
    /// `None` when it would need one that it cannot have.
    pub fn with_look(
        &self,
        range: &Range<usize>,
        source: &Text,
        base: Face,
        free: bool,
        look: impl Fn(Face) -> Face,
    ) -> Option<Vec<Span>> {
        // what the tags that are shown do stays under it
        let hidden = |r: &Range<usize>, t: &Turn| {
            let mut spans = self.spans.iter();
            spans.any(|s| s.range == *r && s.turn == *t)
        };
        let shown: Vec<_> = self
            .turns
            .iter()
            .filter(|(r, t)| !hidden(r, t))
            .cloned()
            .collect();
        let len = self.value.len();
        let mut parts: Vec<(Range<usize>, Turn)> = Vec::new();
        let now = looks(&self.turns, len, base);
        let under = looks(&shown, len, base);
        let mut cuts: Vec<usize> = now.iter().chain(&under).map(|(r, _)| r.start).collect();
        cuts.extend([range.start, range.end, len]);
        cuts.sort_unstable();
        cuts.dedup();
        let at = |of: &[(Range<usize>, Face)], place: usize| {
            let found = of.iter().find(|(r, _)| r.contains(&place));
            found.map_or(base, |(_, f)| *f)
        };
        for w in cuts.windows(2) {
            let &[from, to] = w else { continue };
            let mut face = at(&now, from);
            if range.start <= from && to <= range.end {
                face = look(face);
            }
            let turn = Turn::between(at(&under, from), face);
            match parts.last_mut() {
                Some((last, t)) if *t == turn && last.end == from => last.end = to,
                _ => parts.push((from..to, turn)),
            }
        }
        let plain = Turn {
            whole: true,
            ..Turn::default()
        };
        let pairs = self.visible_pairs();
        let parts = parts
            .into_iter()
            .filter(|(_, t)| *t != plain)
            .flat_map(|(r, t)| uncrossed(r, &pairs).into_iter().map(move |r| (r, t)));
        let parts: Vec<_> = parts.collect();
        self.tagged(&parts, source, free)
    }

    /// The pairs whose tags are shown.
    fn visible_pairs(&self) -> Vec<Pair> {
        let mut out = Vec::new();
        let mut open: Vec<(String, Range<usize>)> = Vec::new();
        for span in self.content.tokens() {
            let (range, name) = (span.range(), span.token().id().to_string());
            if let Some(n) = name.strip_prefix("</g") {
                if let Some(at) = open.iter().rposition(|(o, _)| o == n) {
                    let (_, open) = open.remove(at);
                    out.push(Pair { open, close: range });
                }
            } else if let Some(n) = name.strip_prefix("<g") {
                open.push((n.to_owned(), range));
            }
        }
        out
    }

    /// Gives each part a pair of tags: the one it has, else one of the source that is not used, else a new one.
    fn tagged(
        &self,
        parts: &[(Range<usize>, Turn)],
        source: &Text,
        free: bool,
    ) -> Option<Vec<Span>> {
        let mut left: Vec<Span> = self.spans.clone();
        let mut out: Vec<Option<Span>> = Vec::with_capacity(parts.len());
        for (range, turn) in parts {
            let same = left.iter().position(|s| {
                let over = s.range.start < range.end && range.start < s.range.end;
                over && s.turn == *turn && s.open.is_some() && s.close.is_some()
            });
            out.push(same.map(|i| Span {
                range: range.clone(),
                ..left.remove(i)
            }));
        }
        let mut taken: Vec<u32> = out.iter().flatten().filter_map(Span::number).collect();
        let highest = source.tags().iter().map(|t| t.number).chain(taken.clone());
        let mut next = highest.max().unwrap_or(0);
        for ((range, turn), span) in parts.iter().zip(&mut out) {
            if span.is_some() {
                continue;
            }
            let of_source = source.tags().iter().find(|t| {
                t.kind == TagKind::Open && t.turn() == Some(*turn) && !taken.contains(&t.number)
            });
            let of_source = of_source.and_then(|open| {
                let mut tags = source.tags().iter();
                let close = tags.find(|t| t.kind == TagKind::Close && t.number == open.number)?;
                Some((open.clone(), close.clone()))
            });
            let (open, close) = match of_source {
                Some(pair) => pair,
                None if free => {
                    next += 1;
                    let tag = |kind, close| Tag {
                        kind,
                        code: turn.code(close),
                        number: next,
                    };
                    (tag(TagKind::Open, false), tag(TagKind::Close, true))
                }
                None => return None,
            };
            taken.push(open.number);
            *span = Some(Span {
                range: range.clone(),
                open: Some(open),
                close: Some(close),
                turn: *turn,
            });
        }
        Some(out.into_iter().flatten().collect())
    }
}

impl Span {
    fn number(&self) -> Option<u32> {
        self.open.as_ref().or(self.close.as_ref()).map(|t| t.number)
    }
}

#[cfg(test)]
mod tests {
    // not the toolkit's macro of that name
    use core::prelude::v1::test;

    use super::*;

    const SHOW: Show = Show {
        short: true,
        faces: true,
    };

    /// `[`, `]`: `<b>`; `(`, `)`: `<i>`; `{`, `}`: `<link>`; `|`: a picture.
    fn text(s: &str) -> Text {
        let mut t = Text::default();
        let mut open: Vec<u32> = Vec::new();
        let mut next = 0;
        for c in s.chars() {
            let name = match c {
                '[' | ']' => "b",
                '(' | ')' => "i",
                '{' | '}' => "link",
                _ => "x",
            };
            match c {
                '[' | '(' | '{' => {
                    next += 1;
                    open.push(next);
                    t.push_numbered(TagKind::Open, &format!("<{name}>"), next);
                }
                ']' | ')' | '}' => {
                    let n = open.pop().unwrap();
                    t.push_numbered(TagKind::Close, &format!("</{name}>"), n);
                }
                '|' => {
                    next += 1;
                    t.push_numbered(TagKind::Alone, "<x/>", next);
                }
                c => t.push_str(c.encode_utf8(&mut [0; 4])),
            }
        }
        t
    }

    /// The other way, with what each new pair does.
    fn written(t: &Text) -> String {
        t.written()
    }

    #[test]
    fn a_text_and_back() {
        for s in [
            "a [b] c",
            "[a]",
            "a [b (c)] {d [e] |f}(g)[h]",
            "[a][b]",
            "([ñ])",
            "a[]b",
        ] {
            let t = text(s);
            let v = view(&t, &t, SHOW);
            assert_eq!(text_of(&v.value, &v.spans, &[&t]), t, "{s}: {}", v.value);
        }
        let v = view(&text("a [b (c)] {d}"), &text(""), SHOW);
        assert_eq!(v.value, "a b c <g3>d</g3>");
        assert_eq!(v.places, [None, None, None, None, Some(6), Some(11)]);
        let looks: Vec<_> = looks(&v.turns, v.value.len(), Face::PLAIN);
        assert_eq!(looks[1], (2..4, Face::BOLD));
        assert_eq!(looks[2], (4..5, Face::BOLD.and(Face::ITALIC)));
        // nothing is in it, so it is shown, or nobody could find it
        assert_eq!(view(&text("a[]b"), &text(""), SHOW).value, "a<g1></g1>b");
        let all = Show {
            faces: false,
            ..SHOW
        };
        assert_eq!(view(&text("a [b]"), &text(""), all).value, "a <g1>b</g1>");
    }

    #[test]
    fn half_a_pair() {
        // bold goes from one sentence into the next
        let whole = text("One [two. Three] four.");
        let (first, second) = (whole.slice(0..11), whole.slice(12..whole.chars().len()));
        let v = view(&first, &first, SHOW);
        assert_eq!(
            (v.value.as_str(), v.spans[0].range.clone()),
            ("One two.", 4..8)
        );
        assert_eq!(text_of(&v.value, &v.spans, &[&first]), first);
        let v = view(&second, &second, SHOW);
        assert_eq!(
            (v.value.as_str(), v.spans[0].range.clone()),
            ("Three four.", 0..5)
        );
        assert_eq!(text_of(&v.value, &v.spans, &[&second]), second);
    }

    #[test]
    fn typing_in_and_around_a_look() {
        let t = text("a [bb] c");
        let v = view(&t, &t, SHOW);
        let after = |new: &str, caret: usize| {
            let (spans, _) = follow(&v.spans, &v.value, new, caret);
            text_of(new, &spans, &[&t]).written()
        };
        assert_eq!(after("a bxb c", 4), "a <b>bxb</b> c");
        assert_eq!(after("a bbx c", 5), "a <b>bbx</b> c");
        // the caret says that the first one is new
        assert_eq!(after("a bbb c", 3), "a b<b>bb</b> c");
        assert_eq!(after("a bbb c", 5), "a <b>bbb</b> c");
        assert_eq!(after("a xbb c", 3), "a x<b>bb</b> c");
        assert_eq!(after("xa bb c", 1), "xa <b>bb</b> c");
        assert_eq!(after("a b c", 3), "a <b>b</b> c");
        assert_eq!(after("a  c", 2), "a  c");
        assert_eq!(after("ax c", 2), "ax c");
        assert_eq!(after("a ñ c", 4), "a <b>ñ</b> c");
        assert_eq!(after("", 0), "");
        // at the start of the text it is bold too
        let t = text("[b] c");
        let v = view(&t, &t, SHOW);
        let (spans, typed) = follow(&v.spans, &v.value, "xb c", 1);
        assert_eq!((spans[0].range.clone(), typed), (0..2, 0..1));
    }

    #[test]
    fn another_look() {
        let source = text("One [two] (three) {four}");
        let change = |t: &str, range: Range<usize>, free: bool, on: bool, face: Face| {
            let t = text(t).numbered_like(&source);
            let v = view(&t, &source, SHOW);
            let spans = v.with_look(&range, &source, Face::PLAIN, free, |f| {
                if on { f.and(face) } else { f.without(face) }
            })?;
            Some(written(&text_of(&v.value, &spans, &[&source, &t])))
        };
        // the pair of the source first, then a new one if there can be
        assert_eq!(
            change("a b c", 2..3, false, true, Face::BOLD).unwrap(),
            "a <b>b</b> c"
        );
        assert_eq!(change("a [b] c", 4..5, false, true, Face::BOLD), None);
        assert_eq!(
            change("a [b] c", 4..5, true, true, Face::BOLD).unwrap(),
            "a <b>b</b> <b>c</b>"
        );
        assert_eq!(
            change("a [b] c", 1..5, true, true, Face::BOLD).unwrap(),
            "a<b> b c</b>"
        );
        assert_eq!(
            change("a [bcd] e", 3..4, true, false, Face::BOLD).unwrap(),
            "a <b>b</b>c<b>d</b> e"
        );
        assert_eq!(
            change("a [b] c", 0..5, true, false, Face::BOLD).unwrap(),
            "a b c"
        );
        assert_eq!(
            change("a [bc]", 3..4, true, true, Face::ITALIC).unwrap(),
            "a <b>b</b><b i>c</b i>"
        );
        // not across a link: "a <g3>b</g3> c"
        let crossed = change("a {b} c", 0..7, true, true, Face::BOLD).unwrap();
        assert_eq!(crossed, "<b>a </b><link><b>b</b></link> c");
        let around = change("a {b} c", 0..14, true, true, Face::BOLD).unwrap();
        assert_eq!(around, "<b>a <link>b</link> c</b>");
        // in a heading that is bold, not bold is what differs
        let t = Text::from("a b");
        let v = view(&t, &t, SHOW);
        let spans = v.with_look(&(2..3), &t, Face::BOLD, true, |f| f.without(Face::BOLD));
        assert_eq!(
            text_of(&v.value, &spans.unwrap(), &[]).written(),
            "a <no-b>b</no-b>"
        );
    }

    #[test]
    fn places_and_looks() {
        let t = text("a [b] {c}");
        let v = view(&t, &t, SHOW);
        assert_eq!(v.value, "a b <g2>c</g2>");
        let at = |i| v.place_in(&t, i).map(|p| t.slice(0..p).spelled());
        assert_eq!(at(0).as_deref(), Some(""));
        assert_eq!(at(2).as_deref(), Some("a "));
        assert_eq!(at(3).as_deref(), Some("a <g1>b</g1>"));
        assert_eq!(at(8).as_deref(), Some("a <g1>b</g1> <g2>"));
        assert_eq!(at(14).as_deref(), Some("a <g1>b</g1> <g2>c</g2>"));
        assert_eq!(v.face_of(&(2..3), Face::PLAIN), Face::BOLD);
        assert_eq!(v.face_of(&(1..3), Face::PLAIN), Face::PLAIN);
        assert_eq!(v.face_of(&(3..3), Face::PLAIN), Face::BOLD);
        assert_eq!(v.face_of(&(2..2), Face::PLAIN), Face::PLAIN);
        assert_eq!(v.styles(Face::PLAIN).len(), 1);
        assert_eq!(v.styles(Face::ITALIC).len(), 3);
    }

    #[test]
    fn a_part_of_the_text_in_the_box() {
        let mut t = Text::from("The ");
        t.push_numbered(TagKind::Open, "<b>", 1);
        t.push_str("red");
        t.push_numbered(TagKind::Close, "</b>", 1);
        t.push_str(" fox ");
        t.push_tag(TagKind::Literal, "%s");
        t.push_str(" runs");
        for faces in [true, false] {
            let v = view(&t, &t, Show { short: true, faces });
            for word in ["red", "fox", "runs"] {
                let at = t.chars().find(word).unwrap();
                let part = v.part(&t, &(at..at + word.len()));
                assert_eq!(&v.value[part], word);
            }
        }
    }

    #[test]
    fn tags_as_blocks() {
        let mut t = Text::from("Press ");
        t.push_numbered(TagKind::Open, "<b>", 1);
        t.push_str("Start");
        t.push_numbered(TagKind::Close, "</b>", 1);
        t.push_str(" ");
        t.push_tag(TagKind::Alone, "<br/>");
        t.push_tag(TagKind::Literal, "%s");
        t.push_tag(TagKind::Marked, "\n");
        let blocks = |short| Show {
            short,
            faces: false,
        };
        let v = view(&t, &t, blocks(true));
        let labels: Vec<_> = v
            .content
            .tokens()
            .iter()
            .map(|t| t.token().label().to_string())
            .collect();
        assert_eq!(labels, ["1▸", "◂1", "2", "%s", "\\n"]);
        assert!(!v.value.contains('\n') && v.spans.is_empty());
        assert_eq!(text_of(&v.value, &[], &[&t]), t);
        let whole = view(&t, &t, blocks(false));
        assert_eq!(whole.content.tokens()[0].token().label().as_ref(), "<b>");
        assert_eq!(whole.value, v.value);
        let tab = view(&"a\tb".into(), &t, SHOW);
        assert_eq!(tab.content.tokens().len(), 1);
        assert_eq!(text_of(&tab.value, &[], &[&t]), "a\tb".into());
        // one that the source has not is still a tag
        let mut old = Text::from("x");
        old.push_numbered(TagKind::Alone, "<hr/>", 9);
        assert_eq!(text_of("x<x9/>%s", &[], &[&t, &old]).tags().len(), 2);
        assert_eq!(text_of("x<x9/>", &[], &[&t]).tags().len(), 0);
    }

    #[test]
    fn an_end_that_does_not_say_of_what() {
        let mut t = Text::from("a ");
        t.push_numbered(TagKind::Open, "<pc id=\"1\" subType=\"xlf:b\">", 1);
        t.push_str("b");
        t.push_numbered(TagKind::Close, "</pc>", 1);
        let v = view(&t, &t, SHOW);
        assert_eq!((v.value.as_str(), v.spans.len()), ("a b", 1));
        assert_eq!(v.face_of(&(2..3), Face::PLAIN), Face::BOLD);
        assert_eq!(text_of(&v.value, &v.spans, &[&t]), t);
        let new = Text::from("x y");
        let v = view(&new, &t, SHOW);
        let spans = v.with_look(&(2..3), &t, Face::PLAIN, false, |f| f.and(Face::BOLD));
        assert_eq!(text_of(&v.value, &spans.unwrap(), &[&t]).tags(), t.tags());
    }
}
