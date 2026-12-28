// SPDX-License-Identifier: GPL-3.0-or-later
//! Which segment of a document's new version is which segment of the old one.
//!
//! The rules come from OmegaQ's Java version (its `Reimport`): the surest matches first, over the whole document.
//!
//! 1. The same text with the same name and neighbours.
//! 2. The same name: with the same text it is the same segment; with another one, its text has changed.
//! 3. The same text somewhere else, if it is there once.
//! 4. A similar text that nobody else has: at least half of the words. The nearest one, measured from where the
//!    matches around it say that it should be, so that a block of new texts at the top shifts nothing.
//! 5. Texts that are there several times: the same sheet first, then the same surroundings, then the nearest.
//!
//! New here: names that only count the texts (1, 2, 3...) are not trusted, since one more text at the top gives every
//! other text the name of another.

use std::collections::{BTreeMap, HashMap, HashSet};

use crate::tm::words::is_unspaced;

/// A segment, as far as this needs it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Row {
    /// The name the file gives it, with the plural form; empty: none.
    pub name: String,
    /// The part of the file: a sheet, a screen.
    pub place: String,
    pub source: String,
}

/// What a segment of the new version is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// The same text in the same place, and the ones before and after it are the same too: 102%.
    Whole,
    /// The same text in the same place: 101%.
    Same,
    /// The same text, somewhere else: 100%.
    Elsewhere,
    /// Its text has changed; how alike the two are, in percent, under 100.
    Changed(u8),
    New,
}

/// A segment of the new version, and which old one it was.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Pair {
    pub kind: Kind,
    pub old: Option<usize>,
}

/// Two texts are alike enough from here on: twice the shared words, divided by all words.
const SIMILAR: f64 = 0.5;
/// So many of the names must count for all of them to be only numbers.
const COUNTED: f64 = 0.8;

/// Pairs the segments of a new version with the old ones, one to one. `by_names`: a text under another name is another
/// text, however alike they are.
#[must_use]
pub fn pair(old: &[Row], new: &[Row], by_names: bool) -> Vec<Pair> {
    let mut m = Matching::new(old, new, by_names);
    m.all_the_same();
    m.same_name();
    m.only_ones();
    m.reworded();
    m.repeated();
    m.numbered();
    m.found()
}

/// Whether the names only number the texts: `1`, `2`, `3`, or `tu1`, `tu2`.
fn only_numbers(rows: &[Row]) -> bool {
    let number = |name: &str| {
        let digits = name.len() - name.trim_end_matches(|c: char| c.is_ascii_digit()).len();
        let (before, number) = name.split_at(name.len() - digits);
        Some((before.to_owned(), number.parse::<u64>().ok()?))
    };
    let names: Vec<_> = rows.iter().filter(|r| !r.name.is_empty()).collect();
    let next = |w: &&[&Row]| match (number(&w[0].name), number(&w[1].name)) {
        // the sentences of one paragraph have the same one
        (Some((a, n)), Some((b, m))) => a == b && (m == n || Some(m) == n.checked_add(1)),
        _ => false,
    };
    let counted = names.windows(2).filter(next).count();
    #[expect(clippy::cast_precision_loss, reason = "a share of the rows")]
    let share = counted as f64 / names.len().saturating_sub(1).max(1) as f64;
    names.len() > 2 && share >= COUNTED
}

/// The words of a text, in small letters; where nobody writes spaces, each character. `n` counts how often it was there
/// before, so that they are all different.
fn words<'t>(text: &'t str, of: &mut HashMap<(String, u32), u32>) -> Vec<u32> {
    let mut seen: HashMap<String, u32> = HashMap::new();
    let mut out = Vec::new();
    let mut add = |word: &str| {
        let word = word.to_lowercase();
        let n = seen.entry(word.clone()).or_default();
        let next = u32::try_from(of.len()).unwrap_or(u32::MAX);
        out.push(*of.entry((word, *n)).or_insert(next));
        *n += 1;
    };
    let mut start: Option<usize> = None;
    let mut end = |start: &mut Option<usize>, at: usize, text: &'t str| {
        if let Some(from) = start.take() {
            add(&text[from..at]);
        }
    };
    for (at, c) in text.char_indices() {
        let next = at + c.len_utf8();
        if is_unspaced(c) {
            end(&mut start, at, text);
            start = Some(at);
            end(&mut start, next, text);
        } else if c.is_alphanumeric() {
            start.get_or_insert(at);
        } else {
            end(&mut start, at, text);
        }
    }
    end(&mut start, text.len(), text);
    out.sort_unstable();
    out
}

#[expect(clippy::cast_precision_loss, reason = "numbers of words")]
fn alike(a: &[u32], b: &[u32]) -> f64 {
    if a.is_empty() || b.is_empty() {
        return 0.0;
    }
    let (mut i, mut j, mut shared) = (0, 0, 0);
    while let (Some(x), Some(y)) = (a.get(i), b.get(j)) {
        i += usize::from(x <= y);
        j += usize::from(y <= x);
        shared += usize::from(x == y);
    }
    2.0 * shared as f64 / (a.len() + b.len()) as f64
}

struct Matching<'a> {
    old: &'a [Row],
    new: &'a [Row],
    by_names: bool,
    numbers: bool,
    /// The texts as numbers: equal ones have the same.
    old_text: Vec<u32>,
    new_text: Vec<u32>,
    old_words: Vec<Vec<u32>>,
    new_words: Vec<Vec<u32>>,
    /// The old segments of each text, in order.
    by_text: HashMap<u32, Vec<usize>>,
    used: Vec<bool>,
    out: Vec<Option<Pair>>,
}

/// The text before and after a row; at the ends there is none, and that is the same in both.
fn around(texts: &[u32], at: usize) -> (Option<u32>, Option<u32>) {
    let before = at.checked_sub(1).and_then(|i| texts.get(i));
    (before.copied(), texts.get(at + 1).copied())
}

impl<'a> Matching<'a> {
    fn new(old: &'a [Row], new: &'a [Row], by_names: bool) -> Self {
        let mut texts: HashMap<&str, u32> = HashMap::new();
        let mut number = |rows: &'a [Row]| -> Vec<u32> {
            rows.iter()
                .map(|r| {
                    let next = u32::try_from(texts.len()).unwrap_or(u32::MAX);
                    *texts.entry(&r.source).or_insert(next)
                })
                .collect()
        };
        let (old_text, new_text) = (number(old), number(new));
        let mut by_text: HashMap<u32, Vec<usize>> = HashMap::new();
        for (i, t) in old_text.iter().enumerate() {
            by_text.entry(*t).or_default().push(i);
        }
        Self {
            old,
            new,
            by_names,
            numbers: only_numbers(old) && only_numbers(new),
            by_text,
            old_text,
            new_text,
            old_words: Vec::new(),
            new_words: Vec::new(),
            used: vec![false; old.len()],
            out: vec![None; new.len()],
        }
    }

    fn take(&mut self, new: usize, old: usize, kind: Kind) {
        self.used[old] = true;
        self.out[new] = Some(Pair {
            kind,
            old: Some(old),
        });
    }

    fn free(&self) -> Vec<usize> {
        (0..self.new.len())
            .filter(|&f| self.out[f].is_none())
            .collect()
    }

    /// Both have a name that means something.
    fn named(&self, old: usize, new: usize) -> bool {
        !self.numbers && !self.old[old].name.is_empty() && !self.new[new].name.is_empty()
    }

    /// The same name; without names, one neighbour is enough.
    fn same_place(&self, old: usize, new: usize) -> bool {
        if self.named(old, new) {
            return self.old[old].name == self.new[new].name;
        }
        let (a, b) = (around(&self.old_text, old), around(&self.new_text, new));
        a.0 == b.0 || a.1 == b.1
    }

    fn same_text(&mut self, new: usize, old: usize) {
        let kind = if self.same_place(old, new) {
            Kind::Same
        } else {
            Kind::Elsewhere
        };
        self.take(new, old, kind);
    }

    /// 1. Everything is the same: text, name, neighbours, part of the file.
    fn all_the_same(&mut self) {
        type Key<'k> = (u32, (Option<u32>, Option<u32>), &'k str, &'k str);
        let mut all: HashMap<Key<'_>, Vec<usize>> = HashMap::new();
        for (i, r) in self.old.iter().enumerate().rev() {
            let key = (
                self.old_text[i],
                around(&self.old_text, i),
                r.name.as_str(),
                r.place.as_str(),
            );
            all.entry(key).or_default().push(i);
        }
        for (f, r) in self.new.iter().enumerate() {
            let key = (
                self.new_text[f],
                around(&self.new_text, f),
                r.name.as_str(),
                r.place.as_str(),
            );
            if let Some(i) = all.get_mut(&key).and_then(Vec::pop) {
                self.take(f, i, Kind::Same);
            }
        }
    }

    /// The free rows with each name that both versions have, in the order of the new one.
    fn groups(&self) -> Vec<(Vec<usize>, Vec<usize>)> {
        let mut olds: HashMap<&str, Vec<usize>> = HashMap::new();
        for (i, r) in self.old.iter().enumerate() {
            if !self.used[i] && !r.name.is_empty() {
                olds.entry(&r.name).or_default().push(i);
            }
        }
        let mut news: HashMap<&str, Vec<usize>> = HashMap::new();
        for f in self.free() {
            news.entry(&self.new[f].name).or_default().push(f);
        }
        let both = news
            .into_iter()
            .filter_map(|(name, news)| Some((olds.remove(name)?, news)));
        let mut out: Vec<_> = both.collect();
        out.sort_unstable_by_key(|(_, news)| news[0]);
        out
    }

    /// 2. The same name. Several segments can share one: the sentences of a paragraph.
    fn same_name(&mut self) {
        let groups = self.groups();
        for (olds, news) in &groups {
            for &f in news {
                let same = |&&i: &&usize| !self.used[i] && self.old_text[i] == self.new_text[f];
                if let Some(&i) = olds.iter().find(same) {
                    self.take(f, i, Kind::Same);
                }
            }
        }
        if self.numbers {
            return;
        }
        self.count_words();
        for (olds, news) in &groups {
            // one and one: the name says that it is the same, whatever the text
            let sure = olds.len() == 1 && news.len() == 1;
            for &f in news {
                if self.out[f].is_some() {
                    continue;
                }
                let mut best: Option<(f64, usize)> = None;
                for &i in olds.iter().filter(|&&i| !self.used[i]) {
                    let rate = alike(&self.old_words[i], &self.new_words[f]);
                    if (sure || rate >= SIMILAR) && best.is_none_or(|(b, _)| rate > b) {
                        best = Some((rate, i));
                    }
                }
                if let Some((rate, i)) = best {
                    self.take(f, i, changed(rate));
                }
            }
        }
    }

    /// The words of the rows that are still free.
    fn count_words(&mut self) {
        if !self.old_words.is_empty() || !self.new_words.is_empty() {
            return;
        }
        let mut of = HashMap::new();
        let mut rows = |rows: &[Row], done: &dyn Fn(usize) -> bool| -> Vec<Vec<u32>> {
            rows.iter()
                .enumerate()
                .map(|(i, r)| {
                    if done(i) {
                        Vec::new()
                    } else {
                        words(&r.source, &mut of)
                    }
                })
                .collect()
        };
        self.old_words = rows(self.old, &|i| self.used[i]);
        self.new_words = rows(self.new, &|f| self.out[f].is_some());
    }

    /// Whether a text may be the same as one with another name.
    fn may_move(&self, old: usize, new: usize) -> bool {
        if self.named(old, new) && self.old[old].name != self.new[new].name {
            return !self.by_names;
        }
        !self.by_names || self.old[old].name.is_empty() && self.new[new].name.is_empty()
    }

    /// 3. A text that is there once, in both.
    fn only_ones(&mut self) {
        let mut times: HashMap<u32, u32> = HashMap::new();
        for t in &self.new_text {
            *times.entry(*t).or_default() += 1;
        }
        for f in self.free() {
            let text = self.new_text[f];
            if times.get(&text) != Some(&1) {
                continue;
            }
            let all = self.by_text.get(&text).into_iter().flatten().copied();
            let mut free = all.filter(|&i| !self.used[i] && self.may_move(i, f));
            if let (Some(i), None) = (free.next(), free.next()) {
                self.same_text(f, i);
            }
        }
    }

    /// 4. Other words, but at least half of them the same.
    fn reworded(&mut self) {
        self.count_words();
        let free = self.free();
        // what some new segment still has word for word is left to it
        let kept: HashSet<u32> = free.iter().map(|&f| self.new_text[f]).collect();
        let mut with: HashMap<u32, Vec<usize>> = HashMap::new();
        for i in 0..self.old.len() {
            if !self.used[i] && !kept.contains(&self.old_text[i]) {
                for w in &self.old_words[i] {
                    with.entry(*w).or_default().push(i);
                }
            }
        }
        let places = self.places();
        let mut looked = vec![usize::MAX; self.old.len()];
        for f in free {
            let words = &self.new_words[f];
            // with half of all words shared, a third of these are: so one of the rarest two thirds is
            let mut rare: Vec<u32> = words.clone();
            rare.sort_by_key(|w| with.get(w).map_or(0, Vec::len));
            rare.truncate(words.len() - words.len().div_ceil(3) + 1);
            let expected = self.expected(&places, f);
            let mut best: Option<(f64, usize, usize)> = None;
            for i in rare.iter().filter_map(|w| with.get(w)).flatten().copied() {
                if self.used[i] || std::mem::replace(&mut looked[i], f) == f {
                    continue;
                }
                let other = self.named(i, f) && self.old[i].name != self.new[f].name;
                let some = !self.old[i].name.is_empty() || !self.new[f].name.is_empty();
                if other || self.by_names && some {
                    continue;
                }
                let rate = alike(&self.old_words[i], words);
                let far = i.abs_diff(expected);
                let better = |(b, away, at): (f64, usize, usize)| {
                    rate.total_cmp(&b)
                        .then(away.cmp(&far))
                        .then(at.cmp(&i))
                        .is_gt()
                };
                if rate >= SIMILAR && best.is_none_or(better) {
                    best = Some((rate, far, i));
                }
            }
            if let Some((rate, _, i)) = best {
                self.take(f, i, changed(rate));
            }
        }
    }

    /// 5. Texts that are there several times.
    fn repeated(&mut self) {
        let places = self.places();
        for f in self.free() {
            let all = self.by_text.get(&self.new_text[f]).into_iter().flatten();
            let expected = self.expected(&places, f);
            let best = all
                .copied()
                .filter(|&i| !self.used[i] && self.may_move(i, f))
                .min_by_key(|&i| {
                    let other_part = self.old[i].place != self.new[f].place;
                    (other_part, !self.same_place(i, f), i.abs_diff(expected), i)
                });
            if let Some(i) = best {
                self.same_text(f, i);
            }
        }
    }

    /// 6. Names that are only numbers say something after all when nothing else is left and the text before or after is
    ///    the same: this one was written anew.
    fn numbered(&mut self) {
        if !self.numbers {
            return;
        }
        for (olds, news) in self.groups() {
            let ([i], [f]) = (olds.as_slice(), news.as_slice()) else {
                continue;
            };
            let next_to = |step: isize| {
                let old = i.checked_add_signed(step);
                let of = f
                    .checked_add_signed(step)
                    .and_then(|f| self.out.get(f).copied().flatten());
                old.is_some() && of.is_some_and(|p| p.old == old)
            };
            if next_to(-1) || next_to(1) {
                let rate = alike(&self.old_words[*i], &self.new_words[*f]);
                self.take(*f, *i, changed(rate));
            }
        }
    }

    /// The new rows that have an old one, with it.
    fn places(&self) -> BTreeMap<usize, usize> {
        let found = self.out.iter().enumerate();
        found
            .filter_map(|(f, p)| Some((f, p.as_ref()?.old?)))
            .collect()
    }

    /// Where the old row should be: as far from the one before it as here, but not behind the one after it.
    fn expected(&self, places: &BTreeMap<usize, usize>, f: usize) -> usize {
        let before = places.range(..f).next_back();
        let after = places.range(f + 1..).next();
        let back = after.map(|(g, i)| i.saturating_sub(g - f));
        match (before, back) {
            (Some((g, i)), Some(back)) => (i + f - g).min(back).max(i + 1),
            (Some((g, i)), None) => i + f - g,
            (None, Some(back)) => back,
            (None, None) => f,
        }
    }

    fn found(self) -> Vec<Pair> {
        let whole = |f: usize, i: usize| around(&self.old_text, i) == around(&self.new_text, f);
        let pairs = self.out.iter().enumerate().map(|(f, p)| match p {
            Some(Pair {
                kind: Kind::Same,
                old: Some(i),
            }) if whole(f, *i) => Pair {
                kind: Kind::Whole,
                old: Some(*i),
            },
            Some(p) => *p,
            None => Pair {
                kind: Kind::New,
                old: None,
            },
        });
        pairs.collect()
    }
}

fn changed(rate: f64) -> Kind {
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "between 0 and 99"
    )]
    Kind::Changed((rate * 100.0).round().clamp(0.0, 99.0) as u8)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rows(all: &[&str]) -> Vec<Row> {
        all.iter()
            .map(|r| {
                let mut parts = r.split('|');
                let source = parts.next().unwrap_or_default().to_owned();
                Row {
                    source,
                    name: parts.next().unwrap_or_default().to_owned(),
                    place: parts.next().unwrap_or_default().to_owned(),
                }
            })
            .collect()
    }

    /// `w0`: 102% from row 0; `s`: 101%; `e`: 100%; `c`: changed; `n`: new.
    fn told_by(old: &[&str], new: &[&str], by_names: bool) -> String {
        let told = pair(&rows(old), &rows(new), by_names).into_iter().map(|p| {
            let kind = match p.kind {
                Kind::Whole => "w",
                Kind::Same => "s",
                Kind::Elsewhere => "e",
                Kind::Changed(_) => "c",
                Kind::New => "n",
            };
            format!("{kind}{}", p.old.map_or(String::new(), |i| i.to_string()))
        });
        told.collect::<Vec<_>>().join(" ")
    }

    fn told(old: &[&str], new: &[&str]) -> String {
        told_by(old, new, false)
    }

    #[test]
    fn nothing_changed() {
        let all = ["One", "OK", "Two", "OK", "OK", "OK"];
        assert_eq!(told(&all, &all), "w0 w1 w2 w3 w4 w5");
        assert_eq!(told(&[], &["One"]), "n");
        assert_eq!(told(&["One"], &[]), "");
    }

    #[test]
    fn a_name_is_the_segment() {
        let old = ["Start the game|start", "Leave|quit", "Options|options"];
        assert_eq!(
            told(&old, &["Begin|start", "Leave|quit", "Options|options"]),
            "c0 s1 w2"
        );
        // the same text under another name
        assert_eq!(
            told(
                &old,
                &["Leave|exit", "Start the game|start", "Options|options"]
            ),
            "e1 s0 s2"
        );
        assert_eq!(
            told_by(
                &old,
                &["Leave|exit", "Start the game|start", "Options|options"],
                true
            ),
            "n s0 s2"
        );
    }

    #[test]
    fn sentences_with_one_name() {
        let old = [
            "The door is closed.|p",
            "You need a key.|p",
            "Look for it in the garden.|p",
        ];
        let new = [
            "You need a key.|p",
            "The old door is closed.|p",
            "Look for it in the garden.|p",
        ];
        assert_eq!(told(&old, &new), "s1 c0 s2");
    }

    #[test]
    fn a_new_block_shifts_nothing() {
        let old = [
            "Alpha",
            "Take the red key",
            "Beta",
            "Gamma",
            "Take the red door",
            "Delta",
        ];
        let new = [
            "New 1",
            "New 2",
            "New 3",
            "New 4",
            "Alpha",
            "Take the red box",
            "Beta",
            "Gamma",
            "Take the red hat",
            "Delta",
        ];
        assert_eq!(told(&old, &new), "n n n n e0 c1 s2 s3 c4 s5");
    }

    #[test]
    fn repeated_texts_stay_in_their_sheet() {
        let old = ["A||x", "OK||x", "B||x", "C||y", "OK||y", "D||y"];
        let new = ["C||y", "OK||y", "E||y", "A||x", "F||x", "OK||x"];
        assert_eq!(told(&old, &new), "s3 s4 n e0 n e1");
    }

    #[test]
    fn a_text_that_is_still_there_is_not_taken() {
        let old = ["Open the big door", "Close it"];
        let new = ["Open the small door", "Close it", "Open the big door"];
        assert_eq!(told(&old, &new), "n e1 e0");
    }

    #[test]
    fn names_that_only_count() {
        let old = ["One|1", "Two words|2", "Three|3", "Four|4", "Five|5"];
        let new = [
            "Zero|1",
            "One|2",
            "Two words|3",
            "Three|4",
            "Four|5",
            "Five|6",
        ];
        assert_eq!(told(&old, &new), "n s0 w1 w2 w3 w4");
        // one that was written anew
        let new = ["One|1", "Another thing|2", "Three|3", "Four|4", "Five|5"];
        assert_eq!(told(&old, &new), "s0 c1 s2 w3 w4");
    }

    #[test]
    fn languages_without_spaces() {
        assert_eq!(told(&["赤い鍵を取る"], &["青い鍵を取る"]), "c0");
        assert_eq!(told(&["赤い鍵を取る"], &["終わり"]), "n");
    }

    /// The short way to the similar texts finds what looking at every one of them does.
    #[test]
    fn nothing_alike_is_missed() {
        let mut seed = 7_u64;
        let mut next = |n: u64| {
            seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
            (seed >> 33) % n
        };
        for _ in 0..200 {
            let mut text = || {
                let n = 1 + next(7);
                let words = (0..n).map(|_| format!("w{}", next(6)));
                words.collect::<Vec<_>>().join(" ")
            };
            let old: Vec<Row> = (0..12)
                .map(|_| Row {
                    source: text(),
                    ..Row::default()
                })
                .collect();
            let new: Vec<Row> = (0..12)
                .map(|_| Row {
                    source: text(),
                    ..Row::default()
                })
                .collect();
            let pairs = pair(&old, &new, false);
            let mut taken: Vec<usize> = pairs.iter().filter_map(|p| p.old).collect();
            let all = taken.len();
            taken.sort_unstable();
            taken.dedup();
            assert_eq!(taken.len(), all, "one to one");
            let mut of = HashMap::new();
            let mut count = |r: &Row| words(&r.source, &mut of);
            let still: HashSet<&str> = new.iter().map(|r| r.source.as_str()).collect();
            for (f, p) in pairs.iter().enumerate() {
                let here = count(&new[f]);
                match p.kind {
                    Kind::New => {
                        for (i, o) in old.iter().enumerate() {
                            let free = taken.binary_search(&i).is_err();
                            let near = alike(&count(o), &here) >= SIMILAR;
                            assert!(
                                !(free && near && !still.contains(o.source.as_str())),
                                "{o:?} for {:?}",
                                new[f]
                            );
                        }
                    }
                    Kind::Changed(rate) => assert!(rate >= 50),
                    _ => assert_eq!(Some(&new[f].source), p.old.map(|i| &old[i].source)),
                }
            }
        }
    }

    #[test]
    fn a_big_document() {
        let old: Vec<Row> = (0..20_000)
            .map(|i| Row {
                source: format!(
                    "The text number {i} of the game says something about {}",
                    i % 97
                ),
                ..Row::default()
            })
            .collect();
        let mut new = old.clone();
        for (i, r) in new.iter_mut().enumerate() {
            if i % 10 == 0 {
                r.source.push_str(" today");
            }
        }
        let pairs = pair(&old, &new, false);
        assert!(
            pairs
                .iter()
                .enumerate()
                .all(|(i, p)| p.old == Some(i)
                    && (i % 10 == 0) == matches!(p.kind, Kind::Changed(_)))
        );
    }
}
