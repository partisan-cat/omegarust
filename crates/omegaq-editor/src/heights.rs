// SPDX-License-Identifier: GPL-3.0-or-later
//! How high every row of the document is, also those that nobody has seen: from it the scroll bar knows how long the
//! document is and where one is in it, from the first moment.
//!
//! The toolkit's list only knows the rows that it has drawn. Here every row has a height at once. For most of them it is
//! the true one, since a short text takes one line. The others are laid out one after the other while the program has
//! time, and until then have a guess.

use std::{
    cell::RefCell,
    rc::Rc,
    time::{Duration, Instant},
};

use gpui_kit::{
    Bounds, ListOffset, ListState, Pixels, Point, Size, component::scroll::ScrollbarHandle, point,
    px,
};
use omegaq_core::{Text, project::SegmentId, text::Piece};

use crate::{faces::Show, tags};

/// Below this a row is never.
const LEAST: f32 = 30.;
/// What a tag takes beside its letters.
const AROUND_TAG: f32 = 12.;

/// What a row's height depends on. Two texts as long as each other count as the same: a row in sight has its true height
/// anyway.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Key {
    pub id: SegmentId,
    pub source: (usize, usize),
    pub target: (usize, usize),
    /// Characters that were taken out and are shown.
    pub taken: usize,
    pub show: Show,
}

/// How wide a text can be at most and how wide it is likely to be, in letter heights.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Extent {
    most: f32,
    likely: f32,
    tags: f32,
    breaks: f32,
}

impl Extent {
    fn of(text: &Text, show: Show) -> Self {
        let mut out = Self::default();
        let mut add = |s: &str| {
            for c in s.chars() {
                let (most, likely) = width(c);
                out.most += most;
                out.likely += likely;
                if c == '\n' {
                    out.breaks += 1.;
                }
            }
        };
        let mut tags = 0.;
        for piece in text.pieces() {
            match piece {
                Piece::Chars(s) => add(s),
                // it is seen, but takes no place
                Piece::Tag(tag) if show.faces && tag.turn().is_some_and(|t| t.whole) => {}
                Piece::Tag(tag) => {
                    add(&tags::label(tag, show.short));
                    tags += 1.;
                }
            }
        }
        out.tags = tags;
        out
    }

    /// With so many characters more.
    fn with(mut self, characters: usize) -> Self {
        let (most, likely) = width('n');
        #[allow(clippy::cast_precision_loss)]
        let n = characters as f32;
        self.most += most * n;
        self.likely += likely * n;
        self
    }

    /// One line for certain.
    fn is_one(self, room: f32, letter: f32) -> bool {
        self.breaks == 0. && self.most * letter + self.tags * AROUND_TAG <= room
    }

    fn lines(self, room: f32, letter: f32) -> f32 {
        let wide = self.likely * letter + self.tags * AROUND_TAG;
        (wide / room.max(1.)).ceil().max(1.) + self.breaks
    }
}

/// At most, and usually, in letter heights.
fn width(c: char) -> (f32, f32) {
    match c {
        '\n' => (0., 0.),
        ' ' | '.' | ',' | ':' | ';' | '\'' | '!' | '|' | 'i' | 'j' | 'l' | 'f' | 't' | 'r'
        | '(' | ')' => (0.5, 0.3),
        'm' | 'w' | 'M' | 'W' | '@' | '%' => (1.1, 0.85),
        'A'..='Z' | '&' | '#' | '+' | '<' | '=' | '>' | '~' => (0.9, 0.65),
        ' '..='~' => (0.7, 0.53),
        // Latin, Greek, Cyrillic, Hebrew, Arabic and the like
        '\u{7f}'..='\u{10ff}' => (1.1, 0.55),
        // Chinese, Japanese and Korean, signs, pictures
        _ => (1.3, 1.),
    }
}

/// A row: what its height depends on, and what is known of it.
#[derive(Clone, Copy, Debug)]
struct Row {
    key: Key,
    source: Extent,
    target: Extent,
    /// Something stands under the translation, or may.
    foot: bool,
    height: f32,
    known: bool,
}

/// The things that change the height of all rows.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Measures {
    /// Of a whole row.
    pub width: f32,
    /// For the text in a cell.
    pub room: f32,
    /// The size of the letters.
    pub letter: f32,
}

#[derive(Default)]
struct Inner {
    rows: Vec<Row>,
    measures: Measures,
    /// What a row with one line takes.
    one: Option<f32>,
    /// No row before this one is unknown.
    next: usize,
    /// While the bar is held it must not change under the hand.
    held: bool,
}

impl Inner {
    fn guess(&self, row: &Row) -> f32 {
        let m = self.measures;
        let lines = row
            .source
            .lines(m.room, m.letter)
            .max(row.target.lines(m.room, m.letter));
        let line = (m.letter * 1.4).round();
        let foot = if row.foot { 20. } else { 0. };
        (lines - 1.).mul_add(line, self.one.unwrap_or(LEAST)) + foot
    }

    fn above(&self, row: usize) -> f64 {
        self.rows
            .iter()
            .take(row)
            .map(|r| f64::from(r.height))
            .sum()
    }
}

/// The heights of all rows. A copy is the same heights.
#[derive(Clone, Default)]
pub struct Heights(Rc<RefCell<Inner>>);

impl Heights {
    /// The rows are these now. Those that are as they were keep their heights.
    pub fn set<'a>(&self, rows: impl Iterator<Item = (Key, &'a Text, Option<&'a Text>, bool)>) {
        let mut inner = self.0.borrow_mut();
        let old = std::mem::take(&mut inner.rows);
        // after a join or a split, the rows that follow are the old ones, one place further
        let mut at = 0_usize;
        let new = rows
            .map(|(key, source, target, foot)| {
                let near = at.saturating_sub(1)..(at + 3).min(old.len());
                let same = near
                    .into_iter()
                    .find(|&i| old.get(i).is_some_and(|r| r.key.id == key.id));
                at = same.unwrap_or(at) + 1;
                if let Some(r) = same
                    .and_then(|i| old.get(i))
                    .filter(|r| r.key == key && r.foot == foot)
                {
                    return *r;
                }
                Row {
                    key,
                    source: Extent::of(source, key.show),
                    target: target
                        .map(|t| Extent::of(t, key.show))
                        .unwrap_or_default()
                        .with(key.taken),
                    foot,
                    height: 0.,
                    known: false,
                }
            })
            .collect();
        inner.rows = new;
        inner.next = 0;
        for i in 0..inner.rows.len() {
            let guess = inner
                .rows
                .get(i)
                .filter(|r| !r.known)
                .map(|r| inner.guess(r));
            if let (Some(guess), Some(r)) = (guess, inner.rows.get_mut(i)) {
                r.height = guess;
            }
        }
    }

    /// The window, the letters or the columns may have changed: then no height holds any more.
    pub fn measures(&self, now: Measures) {
        let mut inner = self.0.borrow_mut();
        if inner.measures == now {
            return;
        }
        inner.measures = now;
        inner.one = None;
        inner.next = 0;
        let guesses: Vec<f32> = inner.rows.iter().map(|r| inner.guess(r)).collect();
        for (r, guess) in inner.rows.iter_mut().zip(guesses) {
            r.height = guess;
            r.known = false;
        }
    }

    /// A row's true height.
    pub fn learn(&self, row: usize, height: f32) {
        let mut inner = self.0.borrow_mut();
        if inner.held {
            return;
        }
        if let Some(r) = inner.rows.get_mut(row) {
            r.height = height;
            r.known = true;
        }
    }

    /// The next row that has to be laid out to know its height. Those that take one line for certain get the height of
    /// the first of them.
    pub fn wanted(&self) -> Option<usize> {
        let mut inner = self.0.borrow_mut();
        let Measures { room, letter, .. } = inner.measures;
        if inner.held || room <= 0. {
            return None;
        }
        loop {
            let (at, one) = (inner.next, inner.one);
            let r = inner.rows.get_mut(at)?;
            if !r.known {
                let short =
                    !r.foot && r.source.is_one(room, letter) && r.target.is_one(room, letter);
                let Some(one) = one.filter(|_| short) else {
                    return Some(at);
                };
                r.height = one;
                r.known = true;
            }
            inner.next += 1;
        }
    }

    /// What [`Self::wanted`] asked for.
    pub fn answer(&self, row: usize, height: f32) {
        let mut inner = self.0.borrow_mut();
        let Measures { room, letter, .. } = inner.measures;
        let Some(r) = inner.rows.get_mut(row) else {
            return;
        };
        r.height = height;
        r.known = true;
        if !r.foot && r.source.is_one(room, letter) && r.target.is_one(room, letter) {
            inner.one = Some(height);
        }
        inner.next = inner.next.max(row + 1);
    }

    /// Whether no row has been laid out yet.
    pub fn is_new(&self) -> bool {
        self.0.borrow().one.is_none()
    }
}

/// How long the rows out of sight may take in one picture: little while somebody types.
pub fn time_for(new: bool, typed: Option<Instant>) -> Duration {
    if new {
        Duration::from_millis(40)
    } else if typed.is_some_and(|at| at.elapsed() < Duration::from_secs(1)) {
        Duration::from_millis(2)
    } else {
        Duration::from_millis(12)
    }
}

/// The list as the scroll bar sees it.
#[derive(Clone)]
pub struct WholeList {
    pub list: ListState,
    pub heights: Heights,
}

#[allow(clippy::cast_possible_truncation)]
fn pixels(n: f64) -> Pixels {
    px(n as f32)
}

impl ScrollbarHandle for WholeList {
    fn viewport_bounds(&self) -> Bounds<Pixels> {
        self.list.viewport_bounds()
    }

    fn offset(&self) -> Point<Pixels> {
        let top = self.list.logical_scroll_top();
        let above = self.heights.0.borrow().above(top.item_ix);
        point(px(0.), -(pixels(above) + top.offset_in_item))
    }

    fn set_offset(&self, offset: Point<Pixels>) {
        let inner = self.heights.0.borrow();
        let mut left = f64::from(f32::from(-offset.y)).max(0.);
        let mut row = 0;
        for r in &inner.rows {
            let height = f64::from(r.height);
            if left < height {
                break;
            }
            left -= height;
            row += 1;
        }
        self.list.scroll_to(ListOffset {
            item_ix: row,
            offset_in_item: pixels(left),
        });
    }

    fn content_size(&self) -> Size<Pixels> {
        let inner = self.heights.0.borrow();
        Size {
            width: self.viewport_bounds().size.width,
            height: pixels(inner.above(inner.rows.len())),
        }
    }

    fn start_drag(&self) {
        self.heights.0.borrow_mut().held = true;
    }

    fn end_drag(&self) {
        self.heights.0.borrow_mut().held = false;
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

    fn key(id: SegmentId, text: &Text) -> Key {
        Key {
            id,
            source: (text.chars().len(), text.tags().len()),
            target: (0, 0),
            taken: 0,
            show: SHOW,
        }
    }

    fn all(h: &Heights) -> Vec<f32> {
        h.0.borrow().rows.iter().map(|r| r.height).collect()
    }

    #[test]
    fn short_rows_are_known_and_long_ones_are_asked_for() {
        let short = Text::from("Update data");
        let long = Text::from("word ".repeat(60).as_str());
        let h = Heights::default();
        let set = |rows: &[(SegmentId, &Text)]| {
            h.set(rows.iter().map(|(id, t)| (key(*id, t), *t, None, false)));
        };
        set(&[(1, &short), (2, &long), (3, &short), (4, &short)]);
        assert_eq!(h.wanted(), None, "nothing is known of the window yet");
        let measures = Measures {
            width: 1000.,
            room: 400.,
            letter: 14.,
        };
        h.measures(measures);
        // the long one has a guess at once
        assert!(all(&h)[1] > all(&h)[0] * 2.);
        // the first short one stands for the others
        assert_eq!(h.wanted(), Some(0));
        h.answer(0, 31.);
        assert_eq!(h.wanted(), Some(1));
        h.answer(1, 111.);
        assert_eq!(h.wanted(), None);
        assert_eq!(all(&h), [31., 111., 31., 31.]);
        // a split in the first row: the others keep what is known
        set(&[
            (1, &short),
            (9, &short),
            (2, &long),
            (3, &short),
            (4, &short),
        ]);
        assert_eq!(h.wanted(), None);
        assert_eq!(all(&h), [31., 31., 111., 31., 31.]);
        // and a join of the last two
        set(&[(1, &short), (9, &short), (2, &long), (3, &long)]);
        assert_eq!(h.wanted(), Some(3));
        // another width: nothing holds any more
        h.measures(Measures {
            width: 500.,
            room: 150.,
            ..measures
        });
        assert_eq!(h.wanted(), Some(0));
    }

    #[test]
    fn a_line_that_may_be_too_long_is_not_taken_for_one() {
        for text in ["WWWWWWWWWW", "年年年年年年年年年年", "@@@@@@@@@@", "a\nb"] {
            assert!(
                !Extent::of(&Text::from(text), SHOW).is_one(99., 10.),
                "{text}"
            );
        }
        assert!(Extent::of(&Text::from("Tornado"), SHOW).is_one(99., 10.));
    }
}
