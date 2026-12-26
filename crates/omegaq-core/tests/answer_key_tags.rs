// SPDX-License-Identifier: GPL-3.0-or-later
//! The ready-made tag rules, the rules that are suggested, and what they find one after the other, as the Java
//! version does it (see tools/answer-key/tags).
#![allow(clippy::unwrap_used)]

mod common;

use std::collections::{BTreeMap, BTreeSet};

use omegaq_core::{
    Text,
    formats::{
        Mark, MarkKind,
        detect::detect,
        marks::{READY, spans},
    },
};
use serde_json::Value;

/// These differ on purpose (see `ready.rs`).
const OTHERS: [&str; 4] = ["printf", "named-percent", "ruby", "html"];

fn strings(v: &Value) -> Vec<&str> {
    let all = v.as_array().unwrap().iter();
    all.map(|s| s.as_str().unwrap()).collect()
}

#[test]
fn rules_find_what_they_find_in_java() {
    let Some(key) = common::answer_key().map(|k| k.join("tags")) else {
        return;
    };
    let Ok(files) = std::fs::read_dir(&key) else {
        eprintln!("skipped: no tags in this answer key");
        return;
    };
    let (mut alone, mut marked, mut other) = (0, 0, Vec::new());
    let mut suggested = Vec::new();
    let own = regex::Regex::new("</?[a-zA-Z]+[0-9]+/?>").unwrap();
    // "\Q[\E" and "\[" are the same
    let quoted = regex::Regex::new(r"\\Q(.)\\E").unwrap();
    for file in files {
        let path = file.unwrap().path();
        let name = path.file_stem().unwrap().to_string_lossy().into_owned();
        let doc: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        let texts = strings(&doc["texts"]);

        // each rule alone
        for (ready, java) in READY.iter().zip(doc["rules"].as_array().unwrap()) {
            let rule = Mark::from(ready).compiled().unwrap();
            for (i, text) in texts.iter().enumerate() {
                let found = spans(text, [Some(&rule)]);
                let found: Vec<&str> = found.iter().map(|s| &text[s.range.clone()]).collect();
                let theirs = java["found"].get(i.to_string()).map(strings);
                if !OTHERS.contains(&ready.name) {
                    assert_eq!(found, theirs.unwrap_or_default(), "{}: {text}", ready.name);
                    alone += found.len();
                }
            }
        }

        // Java's suggestions, one after the other
        let rules: Vec<Mark> = doc["suggestions"]
            .as_array()
            .unwrap()
            .iter()
            .map(|s| serde_json::from_value(s["rule"].clone()).unwrap())
            .collect();
        let compiled: Vec<_> = rules.iter().map(|r| r.compiled().unwrap()).collect();
        for (i, text) in texts.iter().enumerate() {
            let found: Vec<(u64, &str)> = spans(text, compiled.iter().map(Some))
                .into_iter()
                .map(|s| (s.rule as u64, &text[s.range]))
                .collect();
            let theirs = doc["marked"].get(i.to_string()).map(|all| {
                let all = all.as_array().unwrap().iter();
                all.map(|s| (s[0].as_u64().unwrap(), s[1].as_str().unwrap()))
                    .collect::<Vec<_>>()
            });
            let theirs = theirs.unwrap_or_default();
            if found == theirs {
                marked += found.len();
            } else {
                other.push(format!("{name} {text}\n    {found:?}\n    {theirs:?}"));
            }
        }

        // what is suggested here
        let of_java: BTreeMap<String, u64> = doc["suggestions"]
            .as_array()
            .unwrap()
            .iter()
            .map(|s| {
                let rule = &s["rule"];
                let pattern = rule["pattern"].as_str().unwrap();
                let pattern = pattern.replace("[-+ 0#]", "[-+0#]");
                let pattern = quoted.replace_all(&pattern, r"\$1");
                let html = pattern.starts_with("</?");
                (
                    if html {
                        format!("</>|{pattern}")
                    } else {
                        pattern.into_owned()
                    },
                    s["occurrences"].as_u64().unwrap(),
                )
            })
            .collect();
        // Java's signs for the file's own tags
        let all: Vec<Text> = texts
            .iter()
            .map(|t| Text::from(own.replace_all(t, "\u{FFFC}").as_ref()))
            .collect();
        let here = detect(&all);
        let ours: BTreeSet<&str> = here.iter().map(|s| s.mark.pattern.as_str()).collect();
        for s in &here {
            let there = of_java.get(s.mark.pattern.as_str());
            if there != Some(&(s.found.tags as u64)) {
                let known = if s.known {
                    &s.mark.name
                } else {
                    &s.mark.pattern
                };
                suggested.push(format!("{name}: {known} {} {there:?}", s.found.tags));
            }
            assert!(s.mark.kind != MarkKind::Auto || s.mark.name == "html");
        }
        for (pattern, n) in &of_java {
            if !ours.contains(pattern.as_str()) {
                suggested.push(format!("{name}: only Java {n} {pattern}"));
            }
        }
    }
    suggested.sort();
    println!("{alone} alone, {marked} marked; other suggestions:");
    suggested.iter().for_each(|o| println!("{o}"));
    assert!(other.is_empty(), "{}", other.join("\n"));
    // looked at one by one: "% a" is no tag here; a rule that finds one sure tag is suggested; `<a href="https://...">`
    // is one tag; a "{" need not be escaped
    let real = suggested.iter().filter(|s| s.starts_with(char::is_numeric));
    assert_eq!(real.count(), 14);
}
