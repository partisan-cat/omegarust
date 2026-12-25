// SPDX-License-Identifier: GPL-3.0-or-later
//! 1,000 texts searched in each of two TMs, as the Java version finds them (see tools/answer-key).
#![allow(clippy::unwrap_used)]

mod common;

use std::path::Path;

use omegaq_core::{
    Text,
    tm::{
        Context, Entry, Memory,
        analysis::{Analysis, Band, Bands},
        delta::Counts,
        tmx,
    },
};
use serde_json::Value;

/// The TM of the answer key, from its list of entries.
fn memory(key: &Path, name: &str) -> Memory {
    let mut m = Memory::temporary(&"en".parse().unwrap(), &"es-AR".parse().unwrap()).unwrap();
    m.together(|m| {
        for e in common::lines(&key.join(format!("tm/{name}.entries.jsonl"))) {
            m.add(&Entry {
                source: e["source"].as_str().unwrap().into(),
                target: e["target"].as_str().unwrap().into(),
                changed_at: e["changedAt"].as_i64().unwrap_or_default(),
                ..Entry::default()
            })?;
        }
        Ok(())
    })
    .unwrap();
    m
}

#[test]
fn matches_are_the_ones_of_java() {
    let Some(key) = common::answer_key() else {
        return;
    };
    let (mut wrong, mut further) = (Vec::new(), 0);
    for name in ["tico19", "interface"] {
        let mut m = memory(&key, name);
        let (mut texts, mut hits) = (0, 0);
        for line in common::lines(&key.join(format!("tm/{name}.matches.jsonl"))) {
            let text = line["text"].as_str().unwrap();
            let expected: Vec<(u64, &str, &str)> = line["hits"]
                .as_array()
                .unwrap()
                .iter()
                .map(|h: &Value| {
                    (
                        h["score"].as_u64().unwrap(),
                        h["source"].as_str().unwrap(),
                        h["target"].as_str().unwrap(),
                    )
                })
                .collect();
            let found = m
                .find(&text.into(), &Context::default(), 50, 20, &|_| true)
                .unwrap();
            let found: Vec<(u64, &str, &str)> = found
                .iter()
                .map(|m| {
                    let (s, t) = (m.entry.source.chars(), m.entry.target.chars());
                    (u64::from(m.rate), s, t)
                })
                .collect();
            texts += 1;
            hits += expected.len();
            // here the translations of one source stand together; Java has them where the TM file has them
            let mut together: Vec<(u64, &str, &str)> = Vec::new();
            for hit in &expected {
                if !together.contains(hit) {
                    let same = |h: &&(u64, &str, &str)| (h.0, h.1) == (hit.0, hit.1);
                    together.extend(expected.iter().filter(same));
                }
            }
            // with more than 20 hits, which of the last equal ones are shown depends on that order
            let last = expected.last().map_or(0, |h| h.0);
            let (sure, cut): (Vec<_>, Vec<_>) = together.into_iter().partition(|h| h.0 > last);
            let same = found.starts_with(&sure)
                && found.len() == expected.len()
                && (found[sure.len()..] == cut
                    || (found.len() == 20 && found[sure.len()..].iter().all(|h| h.0 == last)));
            // Java compares the 300 best pairs, and here it is the 300 best sources: with several translations of
            // many of them, that reaches a little further
            if !same && expected.iter().all(|h| found.contains(h)) && found.len() < 20 {
                further += 1;
                continue;
            }
            if !same {
                wrong.push(format!("{name}: {text}\n  {expected:?}\n  {found:?}"));
            }
        }
        println!("{name}: {texts} texts, {hits} hits");
    }
    println!("{further} texts with more hits than in Java");
    assert!(further <= 1);
    assert!(
        wrong.is_empty(),
        "{} texts\n{}",
        wrong.len(),
        wrong[..wrong.len().min(12)].join("\n")
    );
}

/// The analysis of the nine English documents against each TM.
#[test]
fn the_analysis_is_the_one_of_java() {
    let Some(key) = common::answer_key() else {
        return;
    };
    // both only with --release: without it that takes a minute
    let names = ["interface", "tico19"];
    let names = &names[..if cfg!(debug_assertions) { 1 } else { 2 }];
    for &name in names {
        let mut m = memory(&key, name);
        let report = std::fs::read_to_string(key.join(format!("tm/analysis-{name}.json"))).unwrap();
        let report: Value = serde_json::from_str(&report).unwrap();
        let mut analysis = Analysis::default();
        for document in report["documents"].as_array().unwrap() {
            let file = document["document"].as_str().unwrap();
            let (mut bands, mut spaces) = (Bands::default(), [0; 8]);
            for row in common::lines(&key.join(format!("segments/en-es/{file}.jsonl"))) {
                let source: Text = row["source"].as_str().unwrap().into();
                let best = m
                    .find(&source, &Context::default(), 50, 20, &|_| true)
                    .unwrap();
                let band = analysis.count(&mut bands, &source, best.first());
                // Java counts a no-break space as a character
                let odd = |c: &char| matches!(c, '\u{A0}' | '\u{2007}' | '\u{202F}');
                spaces[band as usize] += source.chars().chars().filter(odd).count();
            }
            let names = [
                "CONTEXT",
                "REPETITION",
                "EXACT",
                "FUZZY_95",
                "FUZZY_85",
                "FUZZY_75",
                "FUZZY_50",
                "NO_MATCH",
            ];
            for (band, name) in Band::ALL.into_iter().zip(names) {
                let java = |what: &str| {
                    let n = document["bands"][name][what].as_u64().unwrap_or_default();
                    usize::try_from(n).unwrap()
                };
                let l = bands.get(band);
                let counts = |c: Counts| [c.added, c.replaced, c.deleted];
                assert_eq!(
                    (
                        l.segments,
                        l.size.characters + spaces[band as usize],
                        l.size.tags,
                        counts(l.words),
                        counts(l.tags)
                    ),
                    (
                        java("segments"),
                        java("characters"),
                        java("tags"),
                        ["addedWords", "replacedWords", "deletedWords"].map(java),
                        ["addedTags", "replacedTags", "deletedTags"].map(java)
                    ),
                    "{name} of {file}"
                );
                // and the words inside tags, which are none here: "<x0/>"
                assert!(l.size.words <= java("words"), "{name} of {file}");
            }
        }
    }
}

/// The TMX files themselves, read here, give the entries that Java read.
#[test]
fn a_tmx_file_gives_the_entries_of_java() {
    let Some(key) = common::answer_key() else {
        return;
    };
    let samples = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../samples");
    for (name, file) in [
        ("tico19", samples.join("tm/tico19-en-es-LA.tmx")),
        ("interface", key.join("tm/interface-en-es-AR.tmx")),
    ] {
        let pairs = |m: &Memory| {
            let mut out = Vec::new();
            m.each(|m| {
                out.push((m.entry.source.spelled(), m.entry.target.spelled()));
                Ok(true)
            })
            .unwrap();
            out
        };
        let mut read =
            Memory::temporary(&"en".parse().unwrap(), &"es-AR".parse().unwrap()).unwrap();
        let done = tmx::import(std::fs::File::open(file).unwrap(), &mut read).unwrap();
        println!("{name}: {done:?}, {} entries", read.len().unwrap());
        let (mine, java) = (pairs(&read), pairs(&memory(&key, name)));
        let missing: Vec<_> = java.iter().filter(|p| !mine.contains(p)).take(5).collect();
        let more: Vec<_> = mine.iter().filter(|p| !java.contains(p)).take(5).collect();
        assert!(
            missing.is_empty() && more.is_empty(),
            "{missing:?}\n{more:?}"
        );
        // written and read again: the same TM
        let mut out = Vec::new();
        tmx::export(&read, &mut out).unwrap();
        let mut again =
            Memory::temporary(&"en".parse().unwrap(), &"es-AR".parse().unwrap()).unwrap();
        tmx::import(out.as_slice(), &mut again).unwrap();
        assert_eq!(pairs(&again), mine);
    }
}
