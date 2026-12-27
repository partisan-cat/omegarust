// SPDX-License-Identifier: GPL-3.0-or-later
//! A translation with its tracked changes: what somebody added and what somebody took out, with who and when.
//!
//! The text is kept as pieces. What was taken out stays among them, to be shown struck through, and is no part of the
//! text. The rules are those of the Java version (`Revisions`), with some differences:
//!
//! - what a person changes twice is one change: the text before all changes of theirs is compared with what is there now,
//!   so that something typed and typed back again is no change;
//! - a word for another one, side by side, is one change to accept or reject;
//! - somebody's addition that another person takes out is both, and comes back as an addition.

use std::{collections::HashMap, ops::Range};

use serde::{Deserialize, Serialize};
use unicode_segmentation::UnicodeSegmentation as _;

use crate::{Tag, Text, text::Piece as Part};

/// So many comparisons at most; longer texts are taken as wholly different in the middle.
const MOST: usize = 4_000_000;

/// Who made a change, and when.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Mark {
    pub by: String,
    /// Milliseconds since 1970.
    pub at: i64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Piece {
    pub text: Text,
    /// Somebody added it.
    pub added: Option<Mark>,
    /// Somebody took it out: it is not in the text any more.
    pub taken: Option<Mark>,
}

impl Piece {
    fn plain(text: Text) -> Self {
        Self {
            text,
            added: None,
            taken: None,
        }
    }

    /// Who changed it last.
    fn mark(&self) -> Option<&Mark> {
        self.taken.as_ref().or(self.added.as_ref())
    }

    fn joins(&self, next: &Self) -> bool {
        let by = |m: &Option<Mark>| m.as_ref().map(|m| m.by.clone());
        by(&self.added) == by(&next.added) && by(&self.taken) == by(&next.taken)
    }
}

/// A change as it is shown: something taken out, something added, or one for the other.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Change {
    pieces: Range<usize>,
    pub by: String,
    pub at: i64,
    pub taken: Text,
    pub added: Text,
    /// Where it is among the characters of the text; empty where something was only taken out.
    pub place: Range<usize>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Tracked(Vec<Piece>);

/// As it is kept: `t` the characters, `g` the tags.
#[derive(Serialize, Deserialize)]
struct Kept {
    t: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    g: Vec<Tag>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    a: Option<Mark>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    d: Option<Mark>,
}

/// Words, spaces, signs and tags, each as a text of its own.
fn tokens(text: &Text) -> Vec<Text> {
    let mut out = Vec::new();
    for part in text.pieces() {
        match part {
            Part::Chars(s) => out.extend(s.split_word_bounds().map(Text::from)),
            Part::Tag(tag) => {
                let mut one = Text::default();
                one.push_numbered(tag.kind, &tag.code, tag.number);
                out.push(one);
            }
        }
    }
    out
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Step {
    Same(usize),
    Gone(usize),
    New(usize),
}

/// The shortest way from one text to another. A space between two words that were both replaced goes with them.
fn steps(old: &[&Text], new: &[Text]) -> Vec<Step> {
    let first = old.iter().zip(new).take_while(|(a, b)| **a == *b).count();
    let (a, b) = (&old[first..], &new[first..]);
    // the same end is set apart only in long texts: it would take the second of two spaces, and what goes and what comes
    // would not be together
    let long = (a.len() + 1).saturating_mul(b.len() + 1) > MOST;
    let last = a.iter().rev().zip(b.iter().rev());
    let last = last.take_while(|(x, y)| long && **x == *y).count();
    let (a, b) = (&a[..a.len() - last], &b[..b.len() - last]);
    let (n, m) = (a.len(), b.len());
    let mut out: Vec<Step> = (0..first).map(Step::Same).collect();
    if (n + 1).saturating_mul(m + 1) > MOST {
        out.extend((0..n).map(|i| Step::Gone(first + i)));
        out.extend((0..m).map(|j| Step::New(first + j)));
    } else {
        // how long the longest common part is from each place on
        let width = m + 1;
        let mut common = vec![0_u32; (n + 1) * width];
        for i in (0..n).rev() {
            for j in (0..m).rev() {
                common[i * width + j] = if *a[i] == b[j] {
                    common[(i + 1) * width + j + 1] + 1
                } else {
                    common[(i + 1) * width + j].max(common[i * width + j + 1])
                };
            }
        }
        let (mut i, mut j) = (0, 0);
        while i < n || j < m {
            if i < n && j < m && *a[i] == b[j] {
                out.push(Step::Same(first + i));
                (i, j) = (i + 1, j + 1);
            } else if i < n && (j == m || common[(i + 1) * width + j] > common[i * width + j + 1]) {
                out.push(Step::Gone(first + i));
                i += 1;
            } else {
                out.push(Step::New(first + j));
                j += 1;
            }
        }
    }
    out.extend((old.len() - last..old.len()).map(Step::Same));
    joined_over_spaces(&out, old, new)
}

fn joined_over_spaces(steps: &[Step], old: &[&Text], new: &[Text]) -> Vec<Step> {
    let same = |s: &Step| matches!(s, Step::Same(_));
    let replaces = |part: &[Step]| {
        part.iter().any(|s| matches!(s, Step::Gone(_)))
            && part.iter().any(|s| matches!(s, Step::New(_)))
    };
    let runs: Vec<&[Step]> = steps.chunk_by(|a, b| same(a) == same(b)).collect();
    let mut out = Vec::with_capacity(steps.len());
    // the place in the new text
    let mut at = 0;
    for (n, run) in runs.iter().enumerate() {
        let around = n > 0 && replaces(runs[n - 1]) && runs.get(n + 1).is_some_and(|r| replaces(r));
        let space = |s: &Step| matches!(s, Step::Same(i) if old[*i].tags().is_empty() && old[*i].is_blank());
        let over = around && run.iter().all(space);
        for step in *run {
            match step {
                Step::Same(i) if over && at < new.len() => {
                    out.extend([Step::Gone(*i), Step::New(at)]);
                    at += 1;
                }
                Step::Same(_) => {
                    out.push(*step);
                    at += 1;
                }
                Step::New(_) => {
                    out.push(*step);
                    at += 1;
                }
                Step::Gone(_) => out.push(*step),
            }
        }
    }
    out
}

impl Tracked {
    /// A text without changes: from here on they are tracked.
    #[must_use]
    pub fn of(text: &Text) -> Self {
        let whole = (!text.is_empty()).then(|| Piece::plain(text.clone()));
        Self(whole.into_iter().collect())
    }

    #[must_use]
    pub fn pieces(&self) -> &[Piece] {
        &self.0
    }

    /// The text: without what was taken out.
    #[must_use]
    pub fn text(&self) -> Text {
        self.those(|p| p.taken.is_none())
    }

    /// The text before all changes.
    #[must_use]
    pub fn before(&self) -> Text {
        self.those(|p| p.added.is_none())
    }

    fn those(&self, wanted: impl Fn(&Piece) -> bool) -> Text {
        let mut out = Text::default();
        for piece in self.0.iter().filter(|p| wanted(p)) {
            out.push_text(&piece.text);
        }
        out
    }

    #[must_use]
    pub fn has_changes(&self) -> bool {
        self.0.iter().any(|p| p.mark().is_some())
    }

    /// The text is another one now. With `by`, the difference is a change of theirs; without, nobody tracks it: it is
    /// as if it had always been so.
    pub fn change(&mut self, new: &Text, by: Option<&Mark>) {
        // when a word of theirs was added or taken out before
        let mut times: HashMap<(bool, String), i64> = HashMap::new();
        if let Some(me) = by {
            let mut old = std::mem::take(&mut self.0);
            old.retain_mut(|p| {
                let mine = |m: &Option<Mark>| m.as_ref().filter(|m| m.by == me.by).map(|m| m.at);
                if let Some(at) = mine(&p.taken) {
                    for t in tokens(&p.text) {
                        times.insert((false, t.spelled()), at);
                    }
                    p.taken = None;
                }
                match mine(&p.added) {
                    Some(at) if p.taken.is_none() => {
                        for t in tokens(&p.text) {
                            times.insert((true, t.spelled()), at);
                        }
                        false
                    }
                    _ => true,
                }
            });
            self.0 = old;
        }
        let mark = |added: bool, token: &Text| {
            by.map(|me| Mark {
                by: me.by.clone(),
                at: times
                    .get(&(added, token.spelled()))
                    .copied()
                    .unwrap_or(me.at),
            })
        };
        let mut atoms: Vec<Piece> = Vec::new();
        for piece in &self.0 {
            if piece.taken.is_some() {
                atoms.push(piece.clone());
            } else {
                atoms.extend(tokens(&piece.text).into_iter().map(|text| Piece {
                    text,
                    ..piece.clone()
                }));
            }
        }
        let shown: Vec<usize> = (0..atoms.len())
            .filter(|&i| atoms[i].taken.is_none())
            .collect();
        let old: Vec<&Text> = shown.iter().map(|&i| &atoms[i].text).collect();
        let tokens = tokens(new);
        let mut out: Vec<Piece> = Vec::with_capacity(atoms.len());
        // what comes in goes after all that goes out at that place
        let mut fresh: Vec<Piece> = Vec::new();
        let mut at = 0;
        for step in steps(&old, &tokens) {
            match step {
                Step::Same(i) => {
                    out.extend_from_slice(&atoms[at..shown[i]]);
                    out.append(&mut fresh);
                    out.push(atoms[shown[i]].clone());
                    at = shown[i] + 1;
                }
                Step::Gone(i) => {
                    out.extend_from_slice(&atoms[at..shown[i]]);
                    let piece = &atoms[shown[i]];
                    if let Some(taken) = mark(false, &piece.text) {
                        out.push(Piece {
                            taken: Some(taken),
                            ..piece.clone()
                        });
                    }
                    at = shown[i] + 1;
                }
                Step::New(j) => fresh.push(Piece {
                    added: mark(true, &tokens[j]),
                    ..Piece::plain(tokens[j].clone())
                }),
            }
        }
        out.extend_from_slice(&atoms[at..]);
        out.append(&mut fresh);
        self.0 = out;
        self.join();
    }

    fn join(&mut self) {
        let mut out: Vec<Piece> = Vec::with_capacity(self.0.len());
        for piece in self.0.drain(..).filter(|p| !p.text.is_empty()) {
            match out.last_mut() {
                Some(last) if last.joins(&piece) => {
                    last.text.push_text(&piece.text);
                    let later = |a: &mut Option<Mark>, b: Option<Mark>| {
                        if let (Some(a), Some(b)) = (a, b) {
                            a.at = a.at.max(b.at);
                        }
                    };
                    later(&mut last.added, piece.added);
                    later(&mut last.taken, piece.taken);
                }
                _ => out.push(piece),
            }
        }
        self.0 = out;
    }

    /// The changes, in the order of the text.
    #[must_use]
    pub fn changes(&self) -> Vec<Change> {
        let mut out: Vec<Change> = Vec::new();
        let mut place = 0;
        for (i, piece) in self.0.iter().enumerate() {
            let taken = piece.taken.is_some();
            let from = place;
            if !taken {
                place += piece.text.chars().len();
            }
            let Some(mark) = piece.mark() else { continue };
            let goes_on = out
                .last_mut()
                .filter(|c| c.pieces.end == i && c.by == mark.by && (c.added.is_empty() || !taken));
            let change = match goes_on {
                Some(change) => change,
                None => {
                    out.push(Change {
                        pieces: i..i,
                        by: mark.by.clone(),
                        at: mark.at,
                        taken: Text::default(),
                        added: Text::default(),
                        place: from..from,
                    });
                    match out.last_mut() {
                        Some(change) => change,
                        None => continue,
                    }
                }
            };
            change.pieces.end = i + 1;
            change.at = change.at.max(mark.at);
            if taken {
                change.taken.push_text(&piece.text);
            } else {
                change.added.push_text(&piece.text);
                change.place.end = place;
            }
        }
        out
    }

    /// Accepts or rejects the changes that `which` says; how many they were.
    pub fn decide(&mut self, accept: bool, which: impl Fn(&Change) -> bool) -> usize {
        let chosen: Vec<Change> = self.changes().into_iter().filter(which).collect();
        for (i, piece) in self.0.iter_mut().enumerate() {
            if !chosen.iter().any(|c| c.pieces.contains(&i)) {
                continue;
            }
            // an empty piece goes when the others are joined
            let stays = if piece.taken.take().is_some() {
                !accept
            } else {
                piece.added = None;
                accept
            };
            if !stays {
                piece.text = Text::default();
            }
        }
        self.join();
        chosen.len()
    }

    /// Adds a piece at the end.
    pub fn push_piece(&mut self, text: Text, added: Option<Mark>, taken: Option<Mark>) {
        self.0.push(Piece { text, added, taken });
        self.join();
    }

    /// Adds another text with its changes at the end.
    pub fn push(&mut self, other: Self) {
        self.0.extend(other.0);
        self.join();
    }

    /// As the project file has it.
    #[must_use]
    pub fn to_json(&self) -> String {
        let all: Vec<Kept> = self
            .0
            .iter()
            .map(|p| Kept {
                t: p.text.chars().to_owned(),
                g: p.text.tags().to_vec(),
                a: p.added.clone(),
                d: p.taken.clone(),
            })
            .collect();
        serde_json::to_string(&all).unwrap_or_default()
    }

    #[must_use]
    pub fn from_json(json: &str) -> Option<Self> {
        let all: Vec<Kept> = serde_json::from_str(json).ok()?;
        all.into_iter()
            .map(|k| {
                Some(Piece {
                    text: Text::from_parts(k.t, k.g)?,
                    added: k.a,
                    taken: k.d,
                })
            })
            .collect::<Option<_>>()
            .map(Self)
    }

    /// `the [-red-]{+blue+} car`, for reports and tests.
    #[must_use]
    pub fn marked(&self) -> String {
        self.0.iter().fold(String::new(), |out, p| {
            let text = p.text.written();
            out + &match (&p.added, &p.taken) {
                (_, Some(_)) => format!("[-{text}-]"),
                (Some(_), None) => format!("{{+{text}+}}"),
                (None, None) => text,
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::TagKind;

    fn by(name: &str, at: i64) -> Mark {
        Mark {
            by: name.into(),
            at,
        }
    }

    #[test]
    fn a_change_is_told_by_words() {
        let mut t = Tracked::of(&"the red car stops".into());
        t.change(&"the blue car stops here".into(), Some(&by("ana", 1)));
        assert_eq!(t.marked(), "the [-red-]{+blue+} car stops{+ here+}");
        assert_eq!(t.text(), "the blue car stops here".into());
        assert_eq!(t.before(), "the red car stops".into());
        // typed and typed back: no change
        t.change(&"the red car stops".into(), Some(&by("ana", 2)));
        assert!(!t.has_changes());
        // two words for two others are one change, with the space
        t.change(&"the blue bike stops".into(), Some(&by("ana", 3)));
        assert_eq!(t.marked(), "the [-red car-]{+blue bike+} stops");
        assert_eq!(t.changes().len(), 1);
        // the time of what stays as it was stays too
        t.change(&"the blue bike stops!".into(), Some(&by("ana", 9)));
        let times: Vec<i64> = t.changes().iter().map(|c| c.at).collect();
        assert_eq!(times, [3, 9]);
    }

    #[test]
    fn several_people() {
        let mut t = Tracked::of(&"one two three".into());
        t.change(&"one two and three".into(), Some(&by("ana", 1)));
        t.change(&"one two three".into(), Some(&by("bob", 2)));
        // what Ana added and Bob took out is known to be both
        assert_eq!(t.marked(), "one two [-and -]three");
        t.change(&"one 2 three".into(), Some(&by("bob", 3)));
        assert_eq!(t.marked(), "one [-two-]{+2+} [-and -]three");
        let mut all = t.clone();
        assert_eq!(all.decide(false, |c| c.by == "bob"), 2);
        assert_eq!(all.marked(), "one two {+and +}three");
        assert_eq!(all.changes()[0].by, "ana");
        assert_eq!(all.decide(false, |_| true), 1);
        assert_eq!(all.marked(), "one two three");
        assert_eq!(t.decide(true, |_| true), 2);
        assert_eq!(t.marked(), "one 2 three");
        assert!(!t.has_changes());
    }

    #[test]
    fn without_tracking_the_marks_of_others_stay() {
        let mut t = Tracked::of(&"a b c".into());
        t.change(&"a x c".into(), Some(&by("ana", 1)));
        t.change(&"new a x c d".into(), None);
        assert_eq!(t.marked(), "new a [-b-]{+x+} c d");
        t.change(&"new a y c d".into(), None);
        assert_eq!(t.marked(), "new a [-b-]y c d");
    }

    #[test]
    fn changes_know_their_place() {
        let mut t = Tracked::of(&"rojo y azul".into());
        t.change(&"verde o azul".into(), Some(&by("ana", 5)));
        let all = t.changes();
        assert_eq!(all.len(), 1);
        assert_eq!(
            (all[0].place.clone(), &all[0].added),
            (0..7, &"verde o".into())
        );
        t.change(&"rojo azul".into(), Some(&by("ana", 5)));
        assert_eq!(t.marked(), "rojo [-y -]azul");
        assert_eq!(t.changes()[0].place, 5..5);
    }

    #[test]
    fn tags_and_letters_without_spaces() {
        let mut old = Text::from("Hola ");
        old.push_tag(TagKind::Marked, "{name}");
        old.push_str("!");
        let mut t = Tracked::of(&old);
        t.change(&"Hola!".into(), Some(&by("ana", 1)));
        assert_eq!(t.marked(), "Hola[- {name}-]!");
        assert_eq!(Tracked::from_json(&t.to_json()), Some(t.clone()));
        t.decide(false, |_| true);
        assert_eq!(t.text(), old);
        assert_eq!(Tracked::from_json("[{\"t\":\"\u{FFFC}\"}]"), None);

        let mut t = Tracked::of(&"青い空".into());
        t.change(&"赤い空".into(), Some(&by("ana", 1)));
        assert_eq!(t.marked(), "[-青-]{+赤+}い空");
        // a word with a combining accent is one word
        let mut t = Tracked::of(&"cafe\u{301} y te".into());
        t.change(&"cafe y te".into(), Some(&by("ana", 1)));
        assert_eq!(t.marked(), "[-cafe\u{301}-]{+cafe+} y te");
    }

    /// Whatever is changed by whomever, the text is the one that was given, and all rejected is what was there first.
    #[test]
    fn nothing_is_lost() {
        let mut seed = 7_u64;
        let mut next = |n: u64| {
            seed = seed
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963);
            (seed >> 33) % n
        };
        for _ in 0..400 {
            let mut text = |n: u64| {
                let words: Vec<&str> = (0..next(n))
                    .map(|_| ["a", "b", "la", ",", "ñu"][usize::try_from(next(5)).unwrap()])
                    .collect();
                Text::from(words.join(" ").as_str())
            };
            let first = text(9);
            let mut t = Tracked::of(&first);
            for who in ["ana", "bob", "ana", "bob"] {
                let new = text(9);
                t.change(&new, Some(&by(who, 1)));
                assert_eq!(t.text(), new, "{}", t.marked());
                assert_eq!(t.before(), first, "{}", t.marked());
            }
            let mut back = t.clone();
            while back.has_changes() {
                back.decide(false, |_| true);
            }
            assert_eq!(back.text(), first, "{}", t.marked());
            let shown = t.text();
            t.decide(true, |_| true);
            assert_eq!(t.text(), shown);
        }
    }
}
