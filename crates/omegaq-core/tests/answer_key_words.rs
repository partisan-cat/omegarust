// SPDX-License-Identifier: GPL-3.0-or-later
//! The words of the real TMs' texts, as Lucene gives them in the Java version (see tools/answer-key).
#![allow(clippy::unwrap_used)]

mod common;

use omegaq_core::tm::words::Words;

#[test]
fn words_are_the_ones_of_java() {
    let Some(key) = common::answer_key() else {
        return;
    };
    for (file, words) in [("en", Words::English), ("es", Words::Spanish)] {
        // made apart from the rest of the key
        let Ok(text) = std::fs::read_to_string(key.join(format!("tm/stems-{file}.txt"))) else {
            eprintln!("skipped: no stems-{file}.txt");
            continue;
        };
        let (mut all, mut wrong) = (0, Vec::new());
        for line in text.lines() {
            let (text, expected) = line.split_once('\u{3}').unwrap();
            let expected: Vec<(&str, &str)> = expected
                .split('\u{1}')
                .filter_map(|w| w.split_once('\u{2}'))
                .filter(|(stem, _)| !stem.contains(char::is_numeric))
                .collect();
            let found = words.find(text);
            let found: Vec<(&str, &str)> = found
                .iter()
                .map(|w| (w.stem.as_str(), &text[w.range.clone()]))
                .collect();
            all += expected.len();
            if found != expected {
                wrong.push(format!("{text}\n  {expected:?}\n  {found:?}"));
            }
        }
        assert!(
            wrong.is_empty(),
            "{file}: {} texts\n{}",
            wrong.len(),
            wrong[..wrong.len().min(8)].join("\n")
        );
        println!("{file}: {all} words");
        assert!(all > 40_000);
    }
}
