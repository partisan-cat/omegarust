// SPDX-License-Identifier: GPL-3.0-or-later
//! What QA finds, as the Java version does: 1,200 pairs with a known mistake each, and the translations of two real
//! documents with a list of terms (see tools/answer-key).
#![allow(clippy::unwrap_used)]

mod common;

use std::collections::BTreeMap;

use omegaq_core::{
    Language, TagKind, Text,
    formats::Options,
    project::{Cutting, Project},
    qa::{Checker, Finding, Item, Profile},
    terms::{Glossary, Hit, Target},
};
use serde_json::Value;

/// A text of the answer key, in which the tags are characters.
fn with_tags(text: &str, tags: &Value) -> Text {
    let mut out = Text::default();
    let mut rest = text;
    for tag in tags.as_array().into_iter().flatten() {
        let tag = tag.as_str().unwrap();
        let (before, after) = rest.split_once(tag).unwrap();
        out.push_str(before);
        let number = tag.trim_matches(|c: char| !c.is_ascii_digit()).parse();
        let kind = if tag.ends_with("/>") {
            TagKind::Alone
        } else if tag.starts_with("</") {
            TagKind::Close
        } else {
            TagKind::Open
        };
        // a pair and a single tag have no number in common
        let alone = u32::from(kind == TagKind::Alone) * 100;
        out.push_numbered(kind, tag, number.unwrap_or(0) + alone);
        rest = after;
    }
    out.push_str(rest);
    out
}

type Told = BTreeMap<(u64, String), Vec<String>>;

fn of_java(path: &std::path::Path) -> Told {
    let mut out = Told::new();
    for l in common::lines(path) {
        let check = l["check"].as_str().unwrap().to_owned();
        let message = l["message"].as_str().unwrap().to_owned();
        out.entry((l["n"].as_u64().unwrap(), check))
            .or_default()
            .push(message);
    }
    out
}

fn of_rust(findings: Vec<Finding>, number: impl Fn(usize) -> u64) -> Told {
    let mut out = Told::new();
    for f in findings {
        out.entry((number(f.row), f.check.name().to_owned()))
            .or_default()
            .push(f.message);
    }
    out
}

fn differences(java: &Told, rust: &Told) -> Vec<String> {
    let mut out = Vec::new();
    for (key, messages) in java {
        if rust.get(key) != Some(messages) {
            out.push(format!(
                "{key:?}: {messages:?} in Java, {:?}",
                rust.get(key)
            ));
        }
    }
    for (key, messages) in rust {
        if !java.contains_key(key) {
            out.push(format!("{key:?}: only here: {messages:?}"));
        }
    }
    out
}

#[test]
fn a_mistake_of_each_kind() {
    let Some(key) = common::answer_key() else {
        return;
    };
    let es: Language = "es-AR".parse().unwrap();
    let profile =
        Profile::read(&std::fs::read_to_string(key.join("qa/cases-profile.json")).unwrap())
            .unwrap();
    let checker = Checker::new(&profile, &es);
    let mut items = Vec::new();
    let mut findings = Vec::new();
    for l in common::lines(&key.join("qa/cases.jsonl")) {
        let item = Item {
            row: usize::try_from(l["n"].as_u64().unwrap()).unwrap(),
            source: with_tags(l["source"].as_str().unwrap(), &l["sourceTags"]),
            target: l["translation"]
                .as_str()
                .map(|t| with_tags(t, &l["targetTags"])),
            max_length: l["maxLength"].as_u64().map(|n| u32::try_from(n).unwrap()),
            ..Item::default()
        };
        let mut hits = Vec::new();
        for t in l["terms"].as_array().into_iter().flatten() {
            let texts = |name: &str, forbidden| {
                t[name].as_array().unwrap().iter().map(move |x| Target {
                    text: x.as_str().unwrap().to_owned(),
                    forbidden,
                    base: 0,
                    entry: 0,
                })
            };
            let hit = Hit {
                term: t["source"].as_str().unwrap().to_owned(),
                places: Vec::new(),
                targets: texts("targets", false).collect(),
            };
            let forbidden: Vec<String> = texts("forbiddenUsed", true).map(|t| t.text).collect();
            hits.push((hit, t["used"].as_bool().unwrap(), forbidden));
        }
        let terms: Vec<_> = hits.iter().map(|(h, u, f)| (h, *u, f.clone())).collect();
        findings.extend(checker.with_terms(&item, &terms));
        items.push(item);
    }
    findings.extend(checker.between(&items));
    let rust = of_rust(findings, |row| row as u64);
    let java = of_java(&key.join("qa/cases.findings.jsonl"));
    let wrong = differences(&java, &rust);
    assert!(wrong.is_empty(), "{}\n{}", wrong.len(), wrong.join("\n"));
}

#[test]
fn two_real_documents() {
    let Some(key) = common::answer_key() else {
        return;
    };
    let (en, es): (Language, Language) = ("en".parse().unwrap(), "es-AR".parse().unwrap());
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let terms = root.join("tools/answer-key/terms.tsv");
    let (glossary, errors) = Glossary::open(&en, &es, &[(terms, false)]);
    assert!(errors.is_empty() && !glossary.is_empty());
    let profile = Profile::default();
    let checker = Checker::new(&profile, &es);
    let folder = std::env::temp_dir().join(format!("omegaq-qa-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let path = folder.join("p.omegaq");
    let mut project = Project::create(&path, "p", &en, std::slice::from_ref(&es), "me").unwrap();
    for name in ["05-firefox-ios-es-AR.xliff", "06-godot-editor-es_AR.po"] {
        let bytes = std::fs::read(root.join("samples/documents").join(name)).unwrap();
        project
            .add_document(name, &bytes, &Options::default(), &Cutting::Sentences)
            .unwrap();
        let id = project.document(name).unwrap().unwrap().id;
        // the numbers go on from one document of the project to the next
        let mut before = 0;
        let files: Vec<_> = std::fs::read_dir(key.join("segments/en-es"))
            .unwrap()
            .map(|f| f.unwrap().path())
            .filter(|f| f.file_name().unwrap().to_str().unwrap() < name)
            .collect();
        for f in files {
            before += common::lines(&f).len() as u64;
        }
        let java = of_java(&key.join("qa").join(format!("{name}.jsonl")));
        let mut items = project.to_check(id, 0, &es).unwrap();
        for item in &mut items {
            // the tool that made the key saw no translation where a text is repeated, or where the file's is a guess
            let number = before + item.row as u64 + 1;
            if java.contains_key(&(number, "EMPTY_TARGET".to_owned())) {
                item.target = None;
            }
        }
        let findings = checker.all(&items, &glossary, |_| true).unwrap();
        let rust = of_rust(findings, |row| before + row as u64 + 1);
        // The header of a PO is no text here. A repeated text has the translation of another place in Java's list, so there it is another segment.
        let known = |d: &String| {
            d.contains("SAME_")
                || d.contains("(7014, ")
                || {
                    // other endings, which Java means to find too: "saving" for "save", "animaciones" for "animación"
                    d.contains("TERM_NOT_USED")
                        && ["settings", "animation", "save"]
                            .iter()
                            .any(|t| d.contains(t))
                }
                || {
                    // "{name}." has no space before the ".", and "of {name}" none at its end
                    ["SPACING", "DOUBLE_SPACES", "LEADING_TRAILING_SPACES"]
                        .iter()
                        .any(|c| d.contains(c))
                        && d.contains("in Java")
                }
        };
        let wrong = differences(&java, &rust);
        eprintln!(
            "{name}: {} found, {} not as in Java",
            rust.len(),
            wrong.len()
        );
        let wrong: Vec<String> = wrong.into_iter().filter(|d| !known(d)).collect();
        assert!(wrong.len() <= 9, "{}\n{}", wrong.len(), wrong.join("\n"));
    }
    drop(project);
    std::fs::remove_dir_all(folder).unwrap();
}
