// SPDX-License-Identifier: GPL-3.0-or-later
//! The segments the Java version finds in the PO and XLIFF samples. Needs `samples/answer-key`.
#![allow(clippy::unwrap_used)]

mod common;

use std::path::{Path, PathBuf};

use omegaq_core::{
    Language, TagKind, Text,
    formats::{Format, NoteKind, Options, Unit},
    project::{Cutting, Origin, Project, Unconfirmed},
    segmentation::{self, RulesFile, srx},
    workflow::{Role, Step},
};
use serde_json::Value;

const T: Role = Role::Works(Step::Translator);

/// A segment as the key has it, as far as both programs mean the same by it.
#[derive(Debug, PartialEq)]
struct Seen {
    source: String,
    paragraph: bool,
    translation: Option<String>,
    fuzzy: bool,
    context: String,
    id: String,
    tags: Vec<String>,
    comment: String,
}

fn from_java(s: &Value, format: Format) -> Seen {
    let str = |k: &str| s[k].as_str().unwrap_or_default().to_owned();
    let mut seen = Seen {
        source: str("source"),
        paragraph: s["paragraph"].as_bool().unwrap_or_default(),
        translation: s["translation"].as_str().map(str::to_owned),
        fuzzy: s["fuzzy"].as_bool().unwrap_or_default(),
        context: str("path"),
        id: str("id"),
        tags: s["tags"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|t| t["code"].as_str().unwrap().to_owned())
            .collect(),
        comment: str("comment"),
    };
    // Java gives each sentence every "%s" of the paragraph
    let mut kept: Vec<String> = Vec::new();
    for t in std::mem::take(&mut seen.tags) {
        let before = kept.iter().filter(|k| **k == t).count();
        if format == Format::Xliff || before < seen.source.matches(&t).count() {
            kept.push(t);
        }
    }
    seen.tags = kept;
    if format == Format::Xliff {
        // Okapi numbers the segments of a file cut before, and calls a unit by its resname; it writes ">" as it is,
        // and says that an <x/> is its equiv-text
        seen.id = seen.id.rsplit_once('_').unwrap().0.to_owned();
        seen.comment = seen
            .comment
            .lines()
            .filter(|l| !l.starts_with("name = ") && !l.starts_with("Term: "))
            .collect::<Vec<_>>()
            .join("\n");
        for t in &mut seen.tags {
            "<x id=\"2\" equiv-text=\"[img]\"/>".clone_into(if t == "[img]" {
                t
            } else {
                continue;
            });
        }
    }
    seen
}

fn from_rust(unit: &Unit, format: Format, rules: &segmentation::Rules) -> Vec<Seen> {
    let ranges = if unit.parts.is_empty() {
        segmentation::cut(&unit.source, (!unit.whole).then_some(rules), &[], &[])
    } else {
        unit.parts.iter().map(|p| p.source.clone()).collect()
    };
    let one = ranges.len() == 1;
    let trim = |t: &Text| t.spelled().trim().to_owned();
    ranges
        .into_iter()
        .enumerate()
        .map(|(i, r)| {
            let source = unit.source.slice(r);
            let translation = if let Some(p) = unit.parts.get(i) {
                p.target.as_ref().map(trim)
            } else if one && unit.previous.is_none() {
                unit.target.as_ref().map(trim)
            } else {
                None
            }
            // Java takes a translation equal to the source for none
            .filter(|t| *t != source.spelled());
            let mut context = unit.context.clone();
            let mut id = String::new();
            let mut comment = String::new();
            if format == Format::Po {
                context = context.replace('\n', "\\n");
                if let Some(n @ 1..) = unit.form {
                    context += &format!("[{n}]");
                    comment += &format!("Translate this plural as a plural form #{n}.\n");
                }
                for note in &unit.notes {
                    let label = match note.kind {
                        NoteKind::Plural => "Corresponding plural source:",
                        NoteKind::Translator => "Translator comments:",
                        NoteKind::Developer => "Extracted comments:",
                        NoteKind::Reference => "References:",
                    };
                    comment += &format!("{label}\n{}\n\n", note.text);
                }
            } else {
                context.clear();
                id = if unit.context.is_empty() {
                    &unit.id
                } else {
                    &unit.context
                }
                .clone();
                if unit.parts.len() > 1 {
                    id = unit.id.clone();
                }
                comment = unit
                    .notes
                    .iter()
                    .map(|n| n.text.clone())
                    .collect::<Vec<_>>()
                    .join("\n");
            }
            Seen {
                paragraph: i == 0 || !unit.parts.is_empty(),
                fuzzy: one && unit.fuzzy && unit.previous.is_none() && !unit.source.is_empty(),
                tags: source
                    .tags()
                    .iter()
                    .map(|t| match t.kind {
                        TagKind::Literal => t.code.clone(),
                        _ => t.code.replace("&gt;", ">"),
                    })
                    .collect(),
                source: source.spelled(),
                translation,
                context,
                id,
                comment,
            }
        })
        .collect()
}

fn compare(key: &Path, project: &str, document: &Path, target: &str) -> (usize, Vec<String>) {
    let name = document.file_name().unwrap().to_str().unwrap();
    let bytes = std::fs::read(document).unwrap();
    let format = Format::of(document, &bytes).unwrap();
    let target: Language = target.parse().unwrap();
    let options = Options::default();
    let forms = format
        .plural_forms(&bytes, &Options::default(), None, &target)
        .unwrap()
        .unwrap_or(1);
    let rules = RulesFile::read(srx::DEFAULT)
        .unwrap()
        .for_language(&"en".parse().unwrap())
        .unwrap();
    let mut contents = format.read(&bytes, &options).unwrap();
    // translations into another language are not for this project
    if contents
        .target_language
        .as_ref()
        .is_some_and(|l| !l.same_base(&target))
    {
        contents.units.iter_mut().for_each(|u| u.target = None);
    }
    let mine: Vec<Seen> = contents
        .units
        .iter()
        .filter(|u| u32::from(u.form.unwrap_or_default()) < forms)
        .flat_map(|u| from_rust(u, format, &rules))
        .collect();
    let mut java: Vec<Seen> = common::lines(&key.join(format!("segments/{project}/{name}.jsonl")))
        .iter()
        .map(|s| from_java(s, format))
        .collect();
    // on purpose: a PO header is one segment; Java cuts it at the "?" of its plural rule
    while format == Format::Po && java.get(1).is_some_and(|s| !s.paragraph) {
        let part = java.remove(1);
        java[0].source += &format!(" {}", part.source);
    }
    let mut out = Vec::new();
    if mine.len() != java.len() {
        out.push(format!("{name}: java {} rust {}", java.len(), mine.len()));
    }
    for (i, (m, j)) in mine.iter().zip(&java).enumerate() {
        // on purpose: Java takes the translation of an approved unit for its source
        if m.id == "approved" && j.source == "Aprobado" {
            assert_eq!(m.source, "Approved");
            continue;
        }
        if m != j {
            out.push(format!("{name} {}\n  java {j:?}\n  rust {m:?}", i + 1));
        }
    }
    (mine.len(), out)
}

/// The project of the key, the file, and the language it goes into.
fn files() -> Vec<(&'static str, PathBuf, &'static str)> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let documents = root.join("samples/documents");
    let formats = root.join("tools/answer-key/formats");
    vec![
        (
            "en-es",
            documents.join("05-firefox-ios-es-AR.xliff"),
            "es-AR",
        ),
        ("en-es", documents.join("06-godot-editor-es_AR.po"), "es-AR"),
        ("formats", formats.join("corners.po"), "es-ES"),
        ("formats", formats.join("corners-crlf.po"), "es-ES"),
        ("formats", formats.join("multilines.po"), "es-ES"),
        ("formats", formats.join("monolingual.po"), "es-ES"),
        ("formats", formats.join("plural-context.po"), "es-ES"),
        ("formats", formats.join("corners.xlf"), "es-ES"),
        ("formats", formats.join("v1.xlf"), "es-ES"),
    ]
}

#[test]
fn segments_are_the_ones_of_java() {
    let Some(key) = common::answer_key() else {
        return;
    };
    let mut all = Vec::new();
    for (project, path, target) in files() {
        let (count, wrong) = compare(&key, project, &path, target);
        eprintln!(
            "{}: {count} segments, {} different",
            path.display(),
            wrong.len()
        );
        all.extend(wrong);
    }
    for w in all.iter().take(20) {
        eprintln!("{w}");
    }
    assert!(all.is_empty(), "{} differences", all.len());
}

/// The marks with which `tools/answer-key` fills in every segment.
fn marked(source: &Text) -> Text {
    let mut out = Text::from("«ñ ");
    out.push_text(source);
    out.push_str(" 字»");
    out
}

/// What a translated file says: each unit's key and translation.
fn said(format: Format, bytes: &[u8]) -> Vec<(String, String, Vec<String>)> {
    let options = Options {
        po_header: false,
        ..Options::default()
    };
    format
        .read(bytes, &options)
        .unwrap()
        .units
        .iter()
        .filter_map(|u| {
            let t = u.target.as_ref()?;
            let codes = t
                .tags()
                .iter()
                .map(|t| t.code.replace("&gt;", ">"))
                .collect();
            Some((u.key.clone(), t.spelled(), codes))
        })
        .collect()
}

#[test]
fn files_come_back_as_they_were_and_translated_as_in_java() {
    let Some(key) = common::answer_key() else {
        return;
    };
    let folder = std::env::temp_dir().join(format!("omegaq-key-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    for (project, path, target) in files() {
        let name = path.file_name().unwrap().to_str().unwrap();
        let bytes = std::fs::read(&path).unwrap();
        let language: Language = target.parse().unwrap();
        let file = folder.join(format!("{name}.omegaq"));
        let english = "en".parse().unwrap();
        let mut p = Project::create(
            &file,
            name,
            &english,
            std::slice::from_ref(&language),
            "Ana",
        )
        .unwrap();
        let options = Options::default();
        let id = p
            .add_document(name, &bytes, &options, &Cutting::Sentences)
            .unwrap()
            .id;
        assert_eq!(
            p.export(id, &language, Unconfirmed::Translation),
            Ok(bytes.clone()),
            "{name}"
        );

        // Java writes the header itself
        let header =
            |s: &Text| s.chars().contains("Content-Type: ") || s.chars().contains("Plural-Forms");
        let texts: Vec<_> = p
            .segments(id, &language)
            .unwrap()
            .into_iter()
            .filter(|s| !header(&s.source))
            .map(|s| (s.id, Some(marked(&s.source))))
            .collect();
        p.register_all(&language, T, Origin::Program, texts)
            .unwrap();
        let format = Format::of(&path, &bytes).unwrap();
        let mine = p.export(id, &language, Unconfirmed::Translation).unwrap();
        let java =
            std::fs::read(key.join(format!("written/{project}/marked/{name}/{name}"))).unwrap();
        // Java wrote this one in UTF-8 and left "ISO8859-1" in its header
        let java = String::from_utf8(java)
            .unwrap()
            .replace("ISO8859-1", "UTF-8")
            .into_bytes();
        let (before, mine, java) = (
            said(format, &bytes),
            said(format, &mine),
            said(format, &java),
        );
        let find = |of: &[(String, String, Vec<String>)], key: &str| {
            of.iter().find(|(k, ..)| k == key).cloned()
        };
        // Java left a repeated text its own translation from the file, and an approved unit too
        let (marked, left): (Vec<_>, Vec<_>) =
            java.into_iter().partition(|(_, t, _)| t.contains("«ñ "));
        for j in &marked {
            assert_eq!(find(&mine, &j.0).as_ref(), Some(j), "{name}");
        }
        for j in &left {
            // where the file had none, it put the source
            assert!(find(&before, &j.0).is_none_or(|b| b == *j), "{name} {j:?}");
        }
        for m in &mine {
            assert!(m.1.trim_start().starts_with("«ñ "), "{name} {m:?}");
        }
        eprintln!(
            "{name}: {} translations, {} the same as in Java's file, {} that Java left alone",
            mine.len(),
            marked.len(),
            left.len()
        );
        // Java writes nothing into a file that says it is in another language than the project's ("xx")
        if name != "v1.xlf" {
            assert_eq!(mine.len(), marked.len() + left.len(), "{name}");
        }
    }
    std::fs::remove_dir_all(&folder).unwrap();
}
