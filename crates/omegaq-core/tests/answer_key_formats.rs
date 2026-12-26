// SPDX-License-Identifier: GPL-3.0-or-later
//! The segments the Java version finds in the samples of the other formats. Needs `samples/answer-key`.
#![allow(clippy::unwrap_used)]

mod common;

use std::path::{Path, PathBuf};

use omegaq_core::{
    Language, Text,
    formats::{Format, Options, Unit},
    project::{Cutting, Origin, Project, Unconfirmed},
    segmentation::{self, RulesFile, srx},
    workflow::{Role, Step},
};
use serde_json::Value;

/// A segment as the key has it, as far as both programs mean the same by it. Tags are left out: each program gives
/// its own to these formats.
#[derive(Debug, PartialEq, Clone)]
struct Seen {
    source: String,
    id: String,
    comment: String,
    translation: String,
}

fn from_java(s: &Value, format: Format) -> Option<Seen> {
    let str = |k: &str| s[k].as_str().unwrap_or_default().to_owned();
    let mut seen = Seen {
        source: str("source"),
        id: str("id"),
        comment: str("comment"),
        translation: str("translation"),
    };
    for t in s["tags"].as_array().into_iter().flatten() {
        let (text, code) = (t["text"].as_str().unwrap(), t["code"].as_str().unwrap());
        let is_text = matches!(format, Format::Properties | Format::Yaml | Format::Json);
        // Java says which rule found it
        let code = code.split("   [rule ").next().unwrap();
        let code = if is_text {
            code.trim_start_matches(['\u{2060}', '\u{200C}', '\u{200D}'])
        } else {
            ""
        };
        for of in [&mut seen.source, &mut seen.translation] {
            *of = of.replace(text, code);
        }
    }
    match format {
        Format::Yaml => {
            seen.id = seen.id.rsplit_once('_').unwrap().0.replace('/', ".");
            // Okapi has no number for the items of a list
            seen.comment.clear();
            // on purpose: numbers and yes or no are no texts
            if seen.source == "true" || seen.source == "3" {
                return None;
            }
        }
        Format::Properties => {
            // on purpose: without the "#", and an empty line stays one
            seen.comment = seen
                .comment
                .lines()
                .map(|l| l.trim_start_matches(['#', '!']).trim())
                .filter(|l| !l.is_empty())
                .collect::<Vec<_>>()
                .join("\n");
            seen.source = seen.source.replace("\n \n", "\n\n");
        }
        Format::Html => {
            // numbers that Okapi gives; and what holds only tags is no text
            seen.id.clear();
            seen.source = seen.source.split_whitespace().collect::<Vec<_>>().join(" ");
            if seen.source.is_empty() {
                return None;
            }
        }
        Format::Memoq | Format::Phrase => {
            let keep =
                |l: &&str| l.parse::<u32>().is_err() && !l.starts_with("memoQ") && *l != "Phrase";
            seen.comment = seen
                .comment
                .lines()
                .filter(keep)
                .collect::<Vec<_>>()
                .join("\n");
        }
        _ => {}
    }
    Some(seen)
}

fn plain(t: &Text) -> String {
    let mut out = t.clone().spelled();
    for tag in t.tags().iter().filter(|t| !t.kind.is_text()) {
        let mut one = Text::default();
        one.push_numbered(tag.kind, &tag.code, tag.number);
        out = out.replace(&one.spelled(), "");
    }
    out
}

fn from_rust(unit: &Unit, format: Format, rules: &segmentation::Rules) -> Vec<Seen> {
    let ranges = segmentation::cut(&unit.source, (!unit.whole).then_some(rules), &[], &[]);
    ranges
        .into_iter()
        .map(|r| Seen {
            source: match format {
                Format::Html => plain(&unit.source.slice(r))
                    .split_whitespace()
                    .collect::<Vec<_>>()
                    .join(" "),
                _ => plain(&unit.source.slice(r)),
            },
            id: match format {
                Format::Yaml => unit.id.split('[').next().unwrap().to_owned(),
                _ => unit.id.clone(),
            },
            comment: if format == Format::Yaml {
                String::new()
            } else {
                let notes: Vec<_> = unit.notes.iter().map(|n| n.text.clone()).collect();
                notes.join("\n")
            },
            translation: unit.target.as_ref().map(plain).unwrap_or_default(),
        })
        .collect()
}

fn compare(key: &Path, project: &str, document: &Path) -> usize {
    let name = document.file_name().unwrap().to_str().unwrap();
    let bytes = std::fs::read(document).unwrap();
    let format = Format::of(document, &bytes).unwrap();
    let rules = RulesFile::read(srx::DEFAULT)
        .unwrap()
        .for_language(&"en".parse().unwrap())
        .unwrap();
    let options = Options::default();
    // on purpose: what a page tells other sites about itself is translated too
    let bytes = if format == Format::Html {
        let page = String::from_utf8(bytes).unwrap();
        let page = page
            .replace("\"og:", "\"x-")
            .replace("application-name", "");
        page.into_bytes()
    } else {
        bytes
    };
    let contents = format.read(&bytes, &options).unwrap();
    let mut mine: Vec<Seen> = contents
        .units
        .iter()
        .flat_map(|u| from_rust(u, format, &rules))
        .collect();
    let mut java: Vec<Seen> = common::lines(&key.join(format!("segments/{project}/{name}.jsonl")))
        .iter()
        .filter_map(|s| from_java(s, format))
        .collect();
    if format == Format::Html {
        // the order is the page's; Okapi puts attributes elsewhere
        for of in [&mut mine, &mut java] {
            of.sort_by(|a, b| a.source.cmp(&b.source));
        }
    }
    let mut wrong = 0;
    if mine.len() != java.len() {
        eprintln!("{name}: java {} rust {}", java.len(), mine.len());
        wrong += 1;
    }
    for (i, (m, j)) in mine.iter().zip(&java).enumerate() {
        if m != j {
            wrong += 1;
            if wrong < 8 {
                eprintln!("{name} {}\n  java {j:?}\n  rust {m:?}", i + 1);
            }
        }
    }
    eprintln!("{name}: {} segments, {wrong} different", mine.len());
    wrong
}

fn files() -> Vec<(&'static str, PathBuf)> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let documents = root.join("samples/documents");
    let formats = root.join("tools/answer-key/formats");
    let mut out = Vec::new();
    for name in [
        "07-mastodon-en.json",
        "08-mastodon-en.yml",
        "09-keycloak-admin-en.properties",
    ] {
        out.push(("en-es", documents.join(name)));
    }
    for name in [
        "small.json",
        "list.yaml",
        "resources.resx",
        "text.txt",
        "emoji.txt",
        "memoq.mqxliff",
        "phrase.mxliff",
        "blocks.html",
        "layout.html",
        "page.html",
    ] {
        out.push(("formats", formats.join(name)));
    }
    out
}

#[test]
fn segments_are_the_ones_of_java() {
    let Some(key) = common::answer_key() else {
        return;
    };
    let wrong: usize = files()
        .iter()
        .map(|(project, path)| compare(&key, project, path))
        .sum();
    assert_eq!(wrong, 0);
}

/// Java cuts Android's strings at every element, takes their escapes and comments for text, and does not see what is
/// not to be translated, so only the characters are compared.
#[test]
fn the_texts_of_android() {
    let Some(key) = common::answer_key() else {
        return;
    };
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    for (project, file) in [
        ("en-es", "samples/documents/10-signal-android-en.xml"),
        ("formats", "tools/answer-key/formats/android.xml"),
    ] {
        let path = root.join(file);
        let name = path.file_name().unwrap().to_str().unwrap();
        let bytes = std::fs::read(&path).unwrap();
        let bare = |s: &str| {
            let mut s = s.to_owned();
            while let Some(i) = s.find("\\u") {
                let c = u32::from_str_radix(&s[i + 2..i + 6], 16).ok();
                let c = c.and_then(char::from_u32).unwrap().to_string();
                s.replace_range(i..i + 6, &c);
            }
            let s = s
                .replace("\\n", "")
                .replace("\\t", "")
                .replace(['\\', '"'], "");
            s.split_whitespace().collect::<String>()
        };
        let mut java = String::new();
        for s in common::lines(&key.join(format!("segments/{project}/{name}.jsonl"))) {
            java += &bare(&from_java(&s, Format::Android).unwrap().source);
        }
        let options = Options::default();
        let read = |s: &str| {
            let units = Format::Android.read(s.as_bytes(), &options).unwrap().units;
            let texts: String = units.iter().map(|u| bare(&plain(&u.source))).collect();
            (units.len(), texts)
        };
        let text = String::from_utf8(bytes).unwrap();
        let (count, _) = read(&text);
        let (all, texts) = read(&text.replace("translatable=\"false\"", ""));
        eprintln!(
            "{name}: {count} strings, and {} not to be translated",
            all - count
        );
        // the names of other strings
        while let Some(i) = java.find("@string/") {
            let end = java[i..].find("_all_members").map(|e| e + 12);
            let end = end
                .into_iter()
                .chain(java[i..].find("_only_admins").map(|e| e + 12));
            let end = i + end.min().unwrap();
            java.replace_range(i..end, "");
        }
        assert_eq!(texts, java);
    }
}

/// What a translated file says: each unit's name and text, or its translation where it has both.
fn said(format: Format, bytes: &[u8]) -> Vec<(String, String)> {
    let units = format.read(bytes, &Options::default()).unwrap().units;
    units
        .into_iter()
        .map(|u| (u.id, plain(&u.target.unwrap_or(u.source))))
        .collect()
}

#[test]
fn files_come_back_as_they_were_and_translated_as_in_java() {
    let Some(key) = common::answer_key() else {
        return;
    };
    let folder = std::env::temp_dir().join(format!("omegaq-formats-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let android = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../samples/documents/10-signal-android-en.xml");
    for (project, path) in files().into_iter().chain([("en-es", android)]) {
        let name = path.file_name().unwrap().to_str().unwrap();
        let bytes = std::fs::read(&path).unwrap();
        let language: Language = "es-ES".parse().unwrap();
        let mut p = Project::create(
            &folder.join(format!("{name}.omegaq")),
            name,
            &"en".parse().unwrap(),
            std::slice::from_ref(&language),
            "Ana",
        )
        .unwrap();
        let id = p
            .add_document(name, &bytes, &Options::default(), &Cutting::Sentences)
            .unwrap()
            .id;
        assert_eq!(
            p.export(id, &language, Unconfirmed::Translation),
            Ok(bytes.clone()),
            "{name}"
        );
        let texts: Vec<_> = p
            .segments(id, &language)
            .unwrap()
            .into_iter()
            .map(|s| {
                let mut out = Text::from("«ñ ");
                out.push_text(&s.source);
                out.push_str(" 字»");
                (s.id, Some(out))
            })
            .collect();
        let role = Role::Works(Step::Translator);
        p.register_all(&language, role, Origin::Program, texts)
            .unwrap();
        let mine = p.export(id, &language, Unconfirmed::Translation).unwrap();
        let format = Format::of(&path, &bytes).unwrap();
        let again = said(format, &mine);
        assert_eq!(again.len(), said(format, &bytes).len(), "{name}");
        assert!(again.iter().all(|(_, t)| t.contains("«ñ ")), "{name}");
        // Java put something else in the page's lists and its description
        if matches!(format, Format::Android | Format::Html) {
            continue;
        }
        // some of its names say the language
        let folder = key.join(format!("written/{project}/marked/{name}"));
        let file = std::fs::read_dir(folder).unwrap().next().unwrap();
        let file = file.unwrap().path();
        let java = std::fs::read(file).unwrap();
        let mut wrong = 0;
        for (m, j) in again.iter().zip(said(format, &java)) {
            if *m != j {
                wrong += 1;
                if wrong < 8 {
                    eprintln!("{name}\n  java {j:?}\n  rust {m:?}");
                }
            }
        }
        let same = mine == java;
        eprintln!(
            "{name}: {} texts, {wrong} not as in Java's file; the same bytes: {same}",
            again.len()
        );
        assert_eq!(wrong, 0);
    }
    std::fs::remove_dir_all(&folder).unwrap();
}

/// What Office files say, one segment for each line, for a comparison by hand and by the test below.
fn office(project: &str, name: &str, options: &Options) -> Option<(Vec<String>, Vec<String>)> {
    let key = common::answer_key()?;
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../samples/documents")
        .join(name);
    let bytes = std::fs::read(&path).unwrap();
    let format = Format::of(&path, &bytes).unwrap();
    let language = if project == "ar-en" { "ar" } else { "en" };
    let rules = RulesFile::read(srx::DEFAULT)
        .unwrap()
        .for_language(&language.parse().unwrap())
        .unwrap();
    let spaces = |s: String| s.split_whitespace().collect::<Vec<_>>().join(" ");
    let start = std::time::Instant::now();
    let units = format.read(&bytes, options).unwrap().units;
    eprintln!(
        "{name}: {} paragraphs in {:?}",
        units.len(),
        start.elapsed()
    );
    let mine = units
        .iter()
        .flat_map(|u| {
            segmentation::cut(&u.source, Some(&rules), &[], &[])
                .into_iter()
                .map(|r| spaces(plain(&u.source.slice(r))))
        })
        .collect();
    let java = common::lines(&key.join(format!("segments/{project}/{name}.jsonl")))
        .iter()
        .map(|s| spaces(from_java(s, format).unwrap().source))
        .filter(|s| !s.is_empty())
        .collect();
    Some((mine, java))
}

#[test]
fn office_files() {
    // on purpose: the names that Office gives to pictures, the prompts of layouts, authors, and numbers are no texts
    let nothing = |s: &str| {
        s.starts_with("Picture")
            || s.ends_with(".png")
            || !s.contains(' ') && !s.contains(char::is_lowercase)
            || [
                "Enter Title",
                "Click to edit Master text styles",
                "Deleersnyder Sebastien",
            ]
            .contains(&s)
            || s.ends_with(" level")
            || s.ends_with(" Standard Team")
            || s.starts_with("Andrew van der Stock;")
    };
    for (project, name) in [
        ("en-es", "01-asvs-en.docx"),
        ("ar-en", "02-asvs-arabic.docx"),
        ("en-es", "04-top10-en.pptx"),
        ("en-es-plain-excel", "03-samm-toolbox.xlsx"),
    ] {
        let Some((mine, java)) = office(project, name, &Options::default()) else {
            return;
        };
        let bare = |s: &str| s.split_whitespace().collect::<String>();
        let (all_mine, all_java) = (bare(&mine.join(" ")), bare(&java.join(" ")));
        // sentences may be cut in other places: Java gives the rules texts with its tags in them
        let mut missing: Vec<&String> = java
            .iter()
            .filter(|s| !all_mine.contains(&bare(s)) && !nothing(s))
            .collect();
        missing.dedup();
        let more: Vec<&String> = mine
            .iter()
            .filter(|s| !all_java.contains(&bare(s)))
            .collect();
        eprintln!(
            "{name}: {} here, {} in Java; missing {missing:?}, more {more:?}",
            mine.len(),
            java.len()
        );
        assert!(missing.is_empty() && more.len() <= 4);
    }
}
