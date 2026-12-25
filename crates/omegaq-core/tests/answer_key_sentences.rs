// SPDX-License-Identifier: GPL-3.0-or-later
//! The sentences the Java version makes of 1,258 paragraphs. Needs `samples/answer-key` (see `tools/answer-key`).
#![allow(clippy::unwrap_used)]

mod common;

use omegaq_core::{
    Language, Text,
    segmentation::{self, RulesFile, srx},
};

#[test]
fn sentences_are_cut_as_in_java() {
    let Some(key) = common::answer_key() else {
        return;
    };
    let rules = RulesFile::read(srx::DEFAULT).unwrap();
    let mut by_language = std::collections::HashMap::new();
    let mut count = 0;
    let mut wrong = 0;
    for case in common::lines(&key.join("sentences/cases.jsonl")) {
        let language = case["language"].as_str().unwrap().to_owned();
        let rules = by_language.entry(language.clone()).or_insert_with(|| {
            rules
                .for_language(&language.parse::<Language>().unwrap())
                .unwrap()
        });
        let text = Text::from(case["paragraph"].as_str().unwrap());
        let mine: Vec<String> = segmentation::cut(&text, Some(rules), &[], &[])
            .into_iter()
            .map(|r| text.slice(r).spelled())
            .collect();
        let java: Vec<&str> = case["sentences"]
            .as_array()
            .unwrap()
            .iter()
            .map(|s| s.as_str().unwrap())
            .collect();
        count += 1;
        if mine != java {
            wrong += 1;
            eprintln!("{language}\n  java {java:?}\n  rust {mine:?}");
        }
    }
    assert_eq!(wrong, 0, "of {count} paragraphs");
    assert!(count > 1000, "only {count} paragraphs in the key");
}
