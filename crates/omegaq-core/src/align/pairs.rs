// SPDX-License-Identifier: GPL-3.0-or-later
//! Finds which sentences belong together: first by their lengths and numbers alone, as in the Java version
//! (`SentenceAligner`, `NormalDistribution`), then once more with the words that came together in the first round, and
//! with names and words that both languages share.

use std::{
    collections::{HashMap, HashSet},
    hash::{DefaultHasher, Hash, Hasher},
};

use super::{Piece, Row, SURE};
use crate::tm::words::is_unspaced;
use unicode_normalization::UnicodeNormalization as _;

const S2: f64 = 6.8;
const ONE: f64 = 0.89;
/// How far from the diagonal is looked in the first round, at most, and from the first round's way in the second.
const WIDEST: usize = 500;
const NEAR: usize = 50;
/// How much the words count in the second round, and from which part of what is usual on they speak for two sentences.
/// Tried with 3000 pairs of a TM and of a PO file (en-es), a tenth or a twentieth of them out of place: of the pairs
/// that it is sure of, 97 and 93.5 of 100 were right by the lengths alone, and 99.6 and 99.4 with this.
const WORDS: f64 = 20.0;
const LESS: f64 = 0.3;
/// What a sentence without a translation costs at most in the second round. By the lengths alone, a long one costs so
/// much that it is rather joined with another.
const ALONE: f64 = 7.0;
/// By so many pairs the words are learnt, and by so many words of a sentence.
const LEARNT: usize = 6000;
const LONGEST: usize = 50;
/// So many translations of a word are kept.
const KEPT: usize = 5;

/// The digits of a text, in groups, sorted.
fn numbers(text: &str) -> Vec<String> {
    let all = text.split(|c: char| !c.is_numeric());
    let mut out: Vec<String> = all.filter(|n| !n.is_empty()).map(str::to_owned).collect();
    out.sort();
    out
}

/// The part of a normal distribution below a number (Abramowitz and Stegun, 26.2.17).
fn below(z: f64) -> f64 {
    let t = 1.0 / (1.0 + 0.231_641_9 * z.abs());
    let d = 0.398_942_3 * (-z * z / 2.0).exp();
    let p = d
        * t
        * (0.319_381_5 + t * (-0.356_563_8 + t * (1.781_478 + t * (-1.821_256 + t * 1.330_274))));
    if z > 0.0 { 1.0 - p } else { p }
}

struct Measure {
    length: f64,
    /// The numbers in it, and those in it and the next one, as one number each; 0 when there are none.
    numbers: [u64; 2],
    paragraph: usize,
}

#[allow(clippy::cast_precision_loss)]
fn measured(pieces: &[Piece]) -> Vec<Measure> {
    let of = |all: &[Piece]| {
        let mut out: Vec<String> = all.iter().flat_map(|p| numbers(p.text.chars())).collect();
        if out.is_empty() {
            return 0;
        }
        out.sort();
        let mut hasher = DefaultHasher::new();
        out.hash(&mut hasher);
        hasher.finish().max(1)
    };
    let all = pieces.iter().enumerate().map(|(i, p)| Measure {
        length: p.text.length().max(1) as f64,
        numbers: [1, 2].map(|n| of(&pieces[i..(i + n).min(pieces.len())])),
        paragraph: p.paragraph,
    });
    all.collect()
}

/// The steps that there are: so many sentences of the source with so many of the translation, and how likely that is.
const STEPS: [(usize, usize, f64); 6] = [
    (1, 1, ONE),
    (1, 0, 0.0099 / 2.0),
    (0, 1, 0.0099 / 2.0),
    (2, 1, 0.089 / 2.0),
    (1, 2, 0.089 / 2.0),
    (2, 2, 0.011),
];

/// What a step costs, and what of that is for the paragraphs.
fn cost(from: &[Measure], to: &[Measure], prior: f64, ratio: f64) -> (f64, f64) {
    let length = |all: &[Measure]| all.iter().map(|m| m.length).sum::<f64>();
    let (l1, l2) = (length(from), length(to));
    let mean = f64::midpoint(l1, l2 / ratio);
    let z = (l2 - l1 * ratio) / (mean.max(1.0) * S2).sqrt();
    let p = 2.0 * (1.0 - below(z.abs()));
    let gathered = |all: &[Measure]| {
        let first = all.first();
        first.map_or(0, |m| m.numbers[usize::from(all.len() > 1)])
    };
    let numbers = match (gathered(from), gathered(to)) {
        (0, 0) => 0.0,
        (0, _) | (_, 0) => 1.5,
        (a, b) if a == b => -3.0,
        _ => 3.0,
    };
    let across = |all: &[Measure]| all.windows(2).any(|w| w[0].paragraph != w[1].paragraph);
    let paragraphs = if across(from) || across(to) { 4.0 } else { 0.0 };
    (
        -prior.ln() - p.max(1e-12).ln() + numbers + paragraphs,
        paragraphs,
    )
}

/// The words of a sentence, once each, without marks on their letters. Where there are no spaces, two characters are one.
fn words(text: &str) -> Vec<String> {
    let folded: String = (text.nfd())
        .filter(|c| !unicode_normalization::char::is_combining_mark(*c))
        .flat_map(char::to_lowercase)
        .collect();
    let mut out: Vec<String> = Vec::new();
    for word in folded.split(|c: char| !c.is_alphanumeric()) {
        if word.chars().next().is_some_and(is_unspaced) {
            let all: Vec<char> = word.chars().collect();
            out.extend(
                all.windows(2.min(all.len()))
                    .map(|w| w.iter().collect::<String>()),
            );
        } else if !word.is_empty() {
            out.push(word.to_owned());
        }
    }
    out.sort();
    out.dedup();
    out.truncate(LONGEST);
    out
}

/// The words of all sentences of a side, as numbers, and what each one weighs: a rare one says more.
struct Side {
    names: Vec<String>,
    of: Vec<Vec<usize>>,
    weights: Vec<f64>,
}

impl Side {
    #[allow(clippy::cast_precision_loss)]
    fn new(pieces: &[Piece]) -> Self {
        let mut numbers: HashMap<String, usize> = HashMap::new();
        let mut names = Vec::new();
        let mut times: Vec<usize> = Vec::new();
        let of: Vec<Vec<usize>> = pieces
            .iter()
            .map(|p| {
                let mut all: Vec<usize> = words(p.text.chars())
                    .into_iter()
                    .map(|w| {
                        let next = names.len();
                        let n = *numbers.entry(w.clone()).or_insert(next);
                        if n == next {
                            names.push(w);
                            times.push(0);
                        }
                        times[n] += 1;
                        n
                    })
                    .collect();
                all.sort_unstable();
                all
            })
            .collect();
        let count = pieces.len() as f64;
        let weights = times
            .iter()
            .map(|&n| ((count + 1.0) / n as f64).ln())
            .collect();
        Self { names, of, weights }
    }

    fn weight(&self, piece: usize) -> f64 {
        self.of[piece].iter().map(|&w| self.weights[w]).sum()
    }
}

/// What the words say in the second round.
struct Lexicon {
    source: Side,
    target: Side,
    /// For each word of the source, words of the translation and how sure they are.
    pairs: Vec<Vec<(usize, f64)>>,
    weights: [Vec<f64>; 2],
    /// How alike two sentences that belong together are here, about.
    usual: f64,
}

impl Lexicon {
    #[allow(clippy::cast_precision_loss)]
    fn learn(sources: &[Piece], targets: &[Piece], rows: &[Row]) -> Self {
        let (source, target) = (Side::new(sources), Side::new(targets));
        let one: Vec<(usize, usize)> = rows
            .iter()
            .filter(|r| r.source.len() == 1 && r.target.len() == 1 && !r.doubtful)
            .map(|r| (r.source.start, r.target.start))
            .collect();
        let step = one.len().div_ceil(LEARNT).max(1);
        let mut together: HashMap<(usize, usize), usize> = HashMap::new();
        let mut alone = [
            vec![0usize; source.names.len()],
            vec![0; target.names.len()],
        ];
        for &(i, j) in one.iter().step_by(step) {
            for &s in &source.of[i] {
                alone[0][s] += 1;
                for &t in &target.of[j] {
                    *together.entry((s, t)).or_default() += 1;
                }
            }
            for &t in &target.of[j] {
                alone[1][t] += 1;
            }
        }
        let mut pairs: Vec<Vec<(usize, f64)>> = vec![Vec::new(); source.names.len()];
        for ((s, t), n) in together {
            // once says nothing: it would only say that the first round was right
            if n > 1 {
                let sure = 2.0 * (n as f64 - 0.9) / (alone[0][s] + alone[1][t]) as f64;
                if sure > 0.15 {
                    pairs[s].push((t, sure));
                }
            }
        }
        // names, and words that both languages have from a third one
        let start = |w: &str| {
            let letters = w.chars().count() >= 5 && w.chars().all(char::is_alphabetic);
            letters.then(|| w.chars().take(4).collect::<String>())
        };
        let mut same: HashMap<&str, usize> = HashMap::new();
        let mut starts: HashMap<String, Vec<usize>> = HashMap::new();
        for (t, w) in target.names.iter().enumerate() {
            same.insert(w, t);
            if let Some(start) = start(w) {
                starts.entry(start).or_default().push(t);
            }
        }
        for (s, w) in source.names.iter().enumerate() {
            let known = pairs[s].iter().map(|(_, p)| *p).fold(0.0, f64::max);
            if known < 0.6 {
                for t in start(w)
                    .and_then(|s| starts.get(&s))
                    .into_iter()
                    .flatten()
                    .take(8)
                {
                    pairs[s].push((*t, 0.6));
                }
            }
            if let Some(t) = same.get(w.as_str()).filter(|_| w.len() > 2) {
                pairs[s].push((*t, 0.9));
            }
            pairs[s].sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
            let mut seen = HashSet::new();
            pairs[s].retain(|(t, _)| seen.insert(*t));
            pairs[s].truncate(KEPT);
        }
        let weights =
            [&source, &target].map(|side| (0..side.of.len()).map(|i| side.weight(i)).collect());
        let mut out = Self {
            source,
            target,
            pairs,
            weights,
            usual: 0.0,
        };
        let mut alike: Vec<f64> = one
            .iter()
            .map(|&(i, j)| out.alike((i, i + 1), (j, j + 1)))
            .collect();
        alike.sort_by(f64::total_cmp);
        out.usual = alike.get(alike.len() / 2).copied().unwrap_or(0.0);
        out
    }

    /// How much of the words of two sentences belongs together.
    fn shared(&self, i: usize, j: usize) -> f64 {
        let target = &self.target.of[j];
        let best = |s: usize| {
            let there = self.pairs[s].iter();
            let mut there = there.filter(|(t, _)| target.binary_search(t).is_ok());
            there.next().map_or(0.0, |(_, sure)| *sure)
        };
        let words = self.source.of[i].iter();
        words.map(|&s| self.source.weights[s] * best(s)).sum()
    }

    /// 0 to about 1.
    fn alike(&self, from: (usize, usize), to: (usize, usize)) -> f64 {
        let mut shared = 0.0;
        for i in from.0..from.1 {
            for j in to.0..to.1 {
                shared += self.shared(i, j);
            }
        }
        let weight =
            |side: usize, (a, b): (usize, usize)| self.weights[side][a..b].iter().sum::<f64>();
        let all = f64::midpoint(weight(0, from), weight(1, to));
        if all > 0.0 {
            (shared / all).min(1.0)
        } else {
            0.0
        }
    }

    fn cost(&self, from: (usize, usize), to: (usize, usize)) -> f64 {
        WORDS * (self.usual * LESS - self.alike(from, to))
    }
}

/// The rows of two lists of sentences.
pub(super) fn align(sources: &[Piece], targets: &[Piece]) -> Vec<Row> {
    let (n, m) = (sources.len(), targets.len());
    let spread = 40.max(n.abs_diff(m) + (n.max(m) / 10).min(WIDEST));
    let middles: Vec<usize> = (0..=n)
        .map(|i| (i * m).checked_div(n).unwrap_or(0))
        .collect();
    let first = round(sources, targets, &middles, spread, None);
    if n < 2 || m < 2 {
        return first;
    }
    // sentences without a translation are where the ones before them are
    let mut middles = vec![0; n + 1];
    for row in &first {
        middles[row.source.start + 1..=row.source.end].fill(row.target.end);
    }
    let lexicon = Lexicon::learn(sources, targets, &first);
    // the ends must be in reach
    let last = m - middles[n];
    round(sources, targets, &middles, NEAR.max(last), Some(&lexicon))
}

/// One round, near a way: for each number of sentences of the source, how many there are of the translation.
#[allow(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss
)]
fn round(
    sources: &[Piece],
    targets: &[Piece],
    middles: &[usize],
    spread: usize,
    lexicon: Option<&Lexicon>,
) -> Vec<Row> {
    let (a, b) = (measured(sources), measured(targets));
    let (n, m) = (a.len(), b.len());
    let total = |all: &[Measure]| all.iter().map(|x| x.length).sum::<f64>();
    let ratio = if n == 0 || m == 0 {
        1.0
    } else {
        total(&b) / total(&a)
    };
    let starts = |all: &[Measure], i: usize| {
        i > 0 && i < all.len() && all[i].paragraph != all[i - 1].paragraph
    };
    let several = |all: &[Measure]| (1..all.len()).any(|i| !starts(all, i));
    // it says something only where paragraphs have more than one sentence
    let by_paragraph = several(&a) && several(&b);
    let words = |i: usize, x: usize, j: usize, y: usize| match lexicon {
        Some(l) if x > 0 && y > 0 => l.cost((i, i + x), (j, j + y)),
        _ => 0.0,
    };
    let width = 2 * spread + 1;
    // the place of a cell in its line, if it is near enough to the way
    let place = |i: usize, j: usize| (j + spread).checked_sub(middles[i]).filter(|&p| p < width);
    // of the line and the two before it
    let mut costs = vec![f64::INFINITY; width * 3];
    let mut steps = vec![u8::MAX; width * (n + 1)];
    if let Some(p) = place(0, 0) {
        costs[p] = 0.0;
    }
    for i in 0..=n {
        if i > 0 {
            costs[width * (i % 3)..width * (i % 3 + 1)].fill(f64::INFINITY);
        }
        let first = middles[i].saturating_sub(spread);
        for j in first..=(middles[i] + spread).min(m) {
            if i + j == 0 {
                continue;
            }
            let Some(here) = place(i, j) else { continue };
            for (k, &(x, y, prior)) in STEPS.iter().enumerate() {
                let (Some(i0), Some(j0)) = (i.checked_sub(x), j.checked_sub(y)) else {
                    continue;
                };
                let Some(before) = place(i0, j0) else {
                    continue;
                };
                let before = costs[width * (i0 % 3) + before];
                if before.is_infinite() {
                    continue;
                }
                let mut sum = before + cost(&a[i0..i], &b[j0..j], prior, ratio).0;
                sum += words(i0, x, j0, y);
                if lexicon.is_some() && x * y == 0 {
                    sum = sum.min(before + ALONE);
                }
                if by_paragraph && x > 0 && y > 0 && starts(&a, i0) != starts(&b, j0) {
                    sum += 1.0;
                }
                if sum < costs[width * (i % 3) + here] {
                    costs[width * (i % 3) + here] = sum;
                    steps[width * i + here] = k as u8;
                }
            }
        }
    }
    let mut out = Vec::new();
    let (mut i, mut j) = (n, m);
    while i + j > 0 {
        let step = place(i, j).map(|p| steps[width * i + p]);
        let Some(&(x, y, prior)) = step.and_then(|s| STEPS.get(usize::from(s))) else {
            // no way: one by one, and everything is to be looked at
            return (0..n.max(m))
                .map(|k| Row::of(k.min(n)..(k + 1).min(n), k.min(m)..(k + 1).min(m), 0, true))
                .collect();
        };
        let (from, to) = (i - x..i, j - y..j);
        let (own, paragraphs) = cost(&a[from.clone()], &b[to.clone()], prior, ratio);
        let more = own - paragraphs + ONE.ln() + words(i - x, x, j - y, y);
        let confidence = (100.0 * (-more.max(0.0) / 2.0).exp())
            .round()
            .clamp(0.0, 100.0) as u8;
        out.push(Row::of(
            from,
            to,
            confidence,
            x != 1 || y != 1 || confidence < SURE,
        ));
        (i, j) = (i - x, j - y);
    }
    out.reverse();
    out
}
