// SPDX-License-Identifier: GPL-3.0-or-later
//! 148 concordance searches in a real TM, as the Java version does them (see tools/answer-key).
#![allow(clippy::unwrap_used)]

mod common;

use std::ops::Range;

use omegaq_core::tm::{
    Entry,
    concordance::{Options, Search},
    words::Words,
};

/// Java counts places in 16-bit units.
fn units(text: &str, r: &Range<usize>) -> (usize, usize) {
    let to = |at: usize| text[..at].encode_utf16().count();
    (to(r.start), to(r.end))
}

#[test]
fn searches_find_what_java_finds() {
    let Some(key) = common::answer_key() else {
        return;
    };
    let entries: Vec<Entry> = common::lines(&key.join("tm/tico19.entries.jsonl"))
        .iter()
        .map(|e| Entry {
            source: e["source"].as_str().unwrap().into(),
            target: e["target"].as_str().unwrap().into(),
            changed_at: e["changedAt"].as_i64().unwrap_or_default(),
            ..Entry::default()
        })
        .collect();
    let (mut searches, mut hits, mut guesses, mut spaces) = (0, 0, 0, 0);
    let mut wrong = Vec::new();
    // all of them only with --release: without it they take minutes
    let step = if cfg!(debug_assertions) { 5 } else { 1 };
    for line in common::lines(&key.join("tm/concordance.jsonl"))
        .into_iter()
        .step_by(step)
    {
        let flag = |name: &str| line[name].as_bool().unwrap();
        let options = Options {
            query: line["query"].as_str().unwrap().into(),
            whole_words: flag("wholeWords"),
            endings: flag("endings"),
            match_case: flag("matchCase"),
            ..Options::default()
        };
        let mut search = Search::new(&options, Words::English, Words::Spanish).unwrap();
        for (i, e) in entries.iter().enumerate() {
            if !search.look(0, i64::try_from(i).unwrap(), e) {
                break;
            }
        }
        let found = search.finish();
        searches += 1;
        let total = usize::try_from(line["total"].as_u64().unwrap()).unwrap();
        if found.hits.len() != total {
            wrong.push(format!(
                "{options:?}: {} hits, Java {total}",
                found.hits.len()
            ));
            continue;
        }
        for (hit, java) in found.hits.iter().zip(line["hits"].as_array().unwrap()) {
            let searched = if hit.in_target {
                &hit.target
            } else {
                &hit.source
            };
            let mine = (
                hit.source.as_str(),
                if hit.in_target { "TARGET" } else { "SOURCE" },
                hit.found
                    .iter()
                    .map(|r| units(searched, r))
                    .collect::<Vec<_>>(),
                hit.guessed(),
            );
            let places = java["found"].as_array().unwrap().iter().map(|r| {
                let n = |i: usize| usize::try_from(r[i].as_u64().unwrap()).unwrap();
                (n(0), n(1))
            });
            let theirs = (
                java["source"].as_str().unwrap(),
                java["side"].as_str().unwrap(),
                places.collect::<Vec<_>>(),
                java["guess"].as_str(),
            );
            hits += 1;
            guesses += usize::from(mine.3.is_some());
            // a no-break space parts two words for Java; here they can be one translation: "Estados Unidos"
            let odd = hit.guessed().is_some_and(|g| g.contains('\u{A0}'));
            if odd && (mine.0, mine.1, &mine.2) == (theirs.0, theirs.1, &theirs.2) {
                spaces += 1;
            } else if mine != theirs {
                wrong.push(format!("{options:?}\n  {theirs:?}\n  {mine:?}"));
            }
        }
    }
    println!(
        "{searches} searches, {hits} hits compared, {guesses} with a guess, {spaces} better than Java's"
    );
    assert!(
        wrong.is_empty(),
        "{}\n{}",
        wrong.len(),
        wrong[..wrong.len().min(10)].join("\n")
    );
}
