// SPDX-License-Identifier: GPL-3.0-or-later
//! What the audit of 2026-12-26 found. Each test fails on commit e60731e and says which finding of the audit report
//! it is. The two about speed are meant for `cargo test --release -p omegaq-core --test audit_regressions`.
#![allow(clippy::unwrap_used)]

use std::{
    io::Cursor,
    path::{Component, Path, PathBuf},
    time::{Duration, Instant},
};

use omegaq_core::{
    Language, Text,
    formats::{
        Change, Changes, Format, Options,
        table::{Column, Role, SheetColumns, Table},
    },
    project::{Cutting, Project},
    tm::{Memory, tmx},
};

fn lang(code: &str) -> Language {
    code.parse().unwrap()
}

/// A folder that goes away with the test.
struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Self {
        let path = std::env::temp_dir().join(format!("omegaq-audit-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).unwrap();
        Self(path)
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A name that stays in the folder it is written to.
fn stays_inside(name: &str) -> bool {
    let mut parts = Path::new(name).components();
    matches!(parts.next(), Some(Component::Normal(_)))
        && parts.next().is_none()
        && !name.contains(['/', '\\', ':'])
}

/// Finding 1. A document's name becomes the name of the exported file. A name with a folder in it, or a whole path,
/// would write the export wherever the name says.
#[test]
fn a_document_name_is_only_a_file_name() {
    let f = Folder::new("names");
    let en = lang("en");
    for name in [
        "../outside.txt",
        "..\\outside.txt",
        "/tmp/outside.txt",
        "C:\\Users\\Public\\outside.txt",
        "\\\\server\\share\\outside.txt",
    ] {
        let path = f.0.join("new.omegaq");
        let _ = std::fs::remove_file(&path);
        let mut p = Project::create(&path, "Test", &en, &[lang("es")], "Ana").unwrap();
        let added = p.add_document(name, b"Hello.\n", &Options::default(), &Cutting::Sentences);
        assert!(
            added.is_err(),
            "{name:?} was taken as the name of a document"
        );
    }

    // the same when the name is already in a project file that came from somebody else
    let path = f.0.join("received.omegaq");
    let mut p = Project::create(&path, "Test", &en, &[lang("es")], "Ana").unwrap();
    p.add_document(
        "note.txt",
        b"Hello.\n",
        &Options::default(),
        &Cutting::Sentences,
    )
    .unwrap();
    p.settle().unwrap();
    drop(p);
    let db = rusqlite::Connection::open(&path).unwrap();
    db.execute("UPDATE documents SET name = '../../outside.txt'", [])
        .unwrap();
    drop(db);
    if let Ok(documents) = Project::open(&path, "Ana").and_then(|p| p.documents()) {
        for d in documents {
            assert!(
                stays_inside(&d.name),
                "{:?} leaves the export folder",
                d.name
            );
        }
    }
}

/// Finding 2. Every segment of a paragraph costs as much as the whole paragraph is long: a text file of 20,000 lines
/// with no empty line between them took 45 seconds, and one of 45,000 sentences more memory than the computer had.
#[test]
fn a_long_paragraph_is_read_quickly() {
    let f = Folder::new("long");
    let text = "This is one line of the file.\n".repeat(20_000);
    let mut p = Project::create(
        &f.0.join("p.omegaq"),
        "Test",
        &lang("en"),
        &[lang("es")],
        "Ana",
    )
    .unwrap();
    let start = Instant::now();
    let added = p
        .add_document(
            "lines.txt",
            text.as_bytes(),
            &Options::default(),
            &Cutting::Sentences,
        )
        .unwrap();
    let segments = p.segments(added.id, &lang("es")).unwrap();
    assert_eq!(segments.len(), 20_000);
    assert!(
        start.elapsed() < Duration::from_secs(10),
        "20,000 sentences in one paragraph took {:?}",
        start.elapsed()
    );
}

/// Finding 3. The separator of a CSV file is found anew each time the file is read. When a table is exported with two
/// languages, the second is written into the output of the first, whose first line may now have more ";" than ",".
#[test]
fn the_separator_of_a_table_stays_the_same() {
    let bytes = b"Hello,,\nBye,,\n";
    let column = |index, role, language: &str| Column {
        index,
        role,
        language: language.to_owned(),
    };
    let options = Options {
        table: Some(Table {
            sheets: vec![SheetColumns {
                first_row: false,
                columns: vec![
                    column(0, Role::Source, ""),
                    column(1, Role::Target, "es"),
                    column(2, Role::Target, "fr"),
                ],
                ..SheetColumns::default()
            }],
            separator: None,
        }),
        ..Options::default()
    };
    let (en, es, fr) = (lang("en"), lang("es"), lang("fr"));
    // as a project does it: what is guessed is settled once
    let options = Format::Csv
        .settled(bytes, &options, &en, &[es.clone(), fr.clone()])
        .unwrap();
    let units = Format::Csv.read(bytes, &options).unwrap().units;
    assert_eq!(units.len(), 2);
    let changes = |to: [&str; 2]| -> Changes {
        units
            .iter()
            .zip(to)
            .map(|(u, t)| (u.key.clone(), Change::of(Text::from(t))))
            .collect()
    };
    let spanish = ["Hola; qué tal; todo bien; sí", "Chau"];
    let one = Format::Csv
        .write(bytes, &options, &es, &changes(spanish))
        .unwrap();
    let two = Format::Csv
        .write(&one, &options, &fr, &changes(["Salut", "Au revoir"]))
        .unwrap();
    assert_eq!(
        String::from_utf8(two).unwrap(),
        "Hello,Hola; qué tal; todo bien; sí,Salut\nBye,Chau,Au revoir\n"
    );
}

/// Finding 5. In a Phrase file a "\" before "{" says that the "{" is no tag. A translation that ends in "\" right
/// before a tag was written so, and the tag was read as text.
#[test]
fn a_backslash_before_a_phrase_tag() {
    let here = Path::new(env!("CARGO_MANIFEST_DIR"));
    let bytes = std::fs::read(here.join("../../tools/answer-key/formats/phrase.mxliff")).unwrap();
    let options = Options::default();
    let units = Format::Phrase.read(&bytes, &options).unwrap().units;
    let unit = units.iter().find(|u| !u.source.tags().is_empty()).unwrap();
    let mut text = Text::from("C:\\folder\\");
    for tag in unit.source.tags() {
        text.push_numbered(tag.kind, &tag.code, tag.number);
    }
    let changes: Changes = [(unit.key.clone(), Change::of(text.clone()))].into();
    let written = Format::Phrase
        .write(&bytes, &options, &lang("es"), &changes)
        .unwrap();
    let again = Format::Phrase.read(&written, &options).unwrap().units;
    let target = again
        .iter()
        .find(|u| u.key == unit.key)
        .unwrap()
        .target
        .clone()
        .unwrap();
    assert_eq!(
        target.tags().len(),
        unit.source.tags().len(),
        "{:?}",
        target.spelled()
    );
    assert_eq!(target.chars(), text.chars());
}

/// Finding 10. Each field of a JSON file was looked up in a list of all fields: 40,000 keys took ten seconds, twice as many
/// four times as long.
#[test]
fn a_json_file_with_many_keys_is_read_quickly() {
    let pairs: Vec<String> = (0..80_000)
        .map(|i| format!("\"key{i}\":\"Text number {i}.\""))
        .collect();
    let bytes = format!("{{{}}}", pairs.join(",")).into_bytes();
    let start = Instant::now();
    let options = Format::Json
        .settled(&bytes, &Options::default(), &lang("en"), &[lang("es")])
        .unwrap();
    let units = Format::Json.read(&bytes, &options).unwrap().units;
    assert_eq!(units.len(), 80_000);
    assert!(
        start.elapsed() < Duration::from_secs(10),
        "80,000 keys took {:?}",
        start.elapsed()
    );
}

/// Finding 11. The first line of a TMX file named its encoding between quotation marks that are not the plain ones
/// (as a word processor makes them): the program stopped with a panic.
#[test]
fn a_tmx_file_with_other_quotation_marks() {
    for first in [
        "<?xml version=\"1.0\" encoding=\u{201c}UTF-8\u{201d}?>",
        "<?xml version=\"1.0\" encoding=\u{feff}\"UTF-8\"?>",
        "<?xml version=\"1.0\" encoding=é?>",
    ] {
        let file = format!(
            "{first}\n<tmx version=\"1.4\"><header srclang=\"en\"/><body><tu><tuv xml:lang=\"en\"><seg>Hello</seg></tuv>\
             <tuv xml:lang=\"es\"><seg>Hola</seg></tuv></tu></body></tmx>\n"
        );
        let mut tm = Memory::temporary(&lang("en"), &lang("es")).unwrap();
        // read or refused, either is fine
        let _ = tmx::import(Cursor::new(file.as_bytes()), &mut tm);
    }
}
