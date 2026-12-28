// SPDX-License-Identifier: GPL-3.0-or-later
//! Files of every format through a project: in, translated, out, and in again.
#![allow(clippy::unwrap_used)]

use std::path::{Path, PathBuf};

use omegaq_core::{
    Face, Language, Text,
    formats::{Format, Options},
    project::{Cutting, Origin, Project, Unconfirmed},
    workflow::{Order, Role, Step},
};

struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Self {
        let path = std::env::temp_dir().join(format!("omegaq-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).unwrap();
        Self(path)
    }

    fn project(&self, targets: &[&str]) -> Project {
        let targets: Vec<Language> = targets.iter().map(|t| t.parse().unwrap()).collect();
        let file = self.0.join("p.omegaq");
        Project::create(&file, "P", &"en".parse().unwrap(), &targets, "Ana").unwrap()
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn file(name: &str) -> Vec<u8> {
    let here = Path::new(env!("CARGO_MANIFEST_DIR"));
    let own = here.join("tests/files").join(name);
    let path = if own.exists() {
        own
    } else {
        here.join("../../tools/answer-key/formats").join(name)
    };
    std::fs::read(path).unwrap()
}

fn sources(name: &str, bytes: &[u8]) -> Vec<String> {
    let format = Format::of(Path::new(name), bytes).unwrap();
    let units = format.read(bytes, &Options::default()).unwrap().units;
    units
        .iter()
        .map(|u| u.source.spelled().trim().to_owned())
        .collect()
}

fn words(list: &[&str]) -> Vec<String> {
    list.iter().map(|s| (*s).to_owned()).collect()
}

#[test]
fn texts_of_office_files() {
    assert_eq!(
        sources("small.docx", &file("small.docx")),
        words(&[
            "First steps",
            "Press <g1>Save</g1> to keep your work. Then close <g2>the window</g2>.",
            "See page <x1/> for more.<x2/>End",
            "Read <g1>the guide</g1> first.",
            "Name",
            "Price",
            "Tea & cake",
            "5",
            "Page",
            "A small document",
        ])
    );
    assert_eq!(
        sources("small.pptx", &file("small.pptx")),
        words(&[
            "Welcome",
            "One point",
            "Another <g1>bold</g1> point",
            "Left",
            "Right",
            "Say hello."
        ])
    );
    assert_eq!(
        sources("small.xlsx", &file("small.xlsx")),
        words(&["Item", "Price", "Total", "Tea", "Milk\nand sugar"])
    );
}

/// Takes a file in, translates each segment into the same between marks, and gives the file and what it says then.
fn translated(name: &str, language: &str) -> (Vec<u8>, Vec<String>) {
    let folder = Folder::new(&format!("formats-{name}-{language}"));
    let mut p = folder.project(&[language]);
    let language: Language = language.parse().unwrap();
    let bytes = file(name);
    let id = p
        .add_document(name, &bytes, &Options::default(), &Cutting::Paragraphs)
        .unwrap()
        .id;
    assert_eq!(
        p.export(id, &language, Unconfirmed::Translation).unwrap(),
        bytes,
        "{name}"
    );
    let texts: Vec<_> = p
        .segments(id, &language)
        .unwrap()
        .into_iter()
        .map(|s| {
            let mut t = Text::from("[");
            t.push_text(&s.source);
            t.push_str("ñ]");
            (s.id, Some(t))
        })
        .collect();
    p.register_all(
        &language,
        Role::Works(Step::Translator),
        Origin::Program,
        texts,
    )
    .unwrap();
    let out = p.export(id, &language, Unconfirmed::Translation).unwrap();
    let says = sources(name, &out);
    (out, says)
}

#[test]
fn office_files_translated() {
    for name in ["small.docx", "small.pptx", "small.xlsx"] {
        for language in ["es", "ar"] {
            let (_, says) = translated(name, language);
            let expected: Vec<String> = sources(name, &file(name))
                .iter()
                .map(|s| format!("[{}ñ]", s.trim_end()))
                .collect();
            let says: Vec<String> = says.iter().map(|s| s.replace(" ñ]", "ñ]")).collect();
            assert_eq!(says, expected, "{name} {language}");
        }
    }
}

/// The columns of a table in Excel are called as the cells above them, also in formulas.
#[test]
fn names_of_columns_in_excel() {
    let (out, _) = translated("small.xlsx", "es");
    let mut z = zip::ZipArchive::new(std::io::Cursor::new(&out)).unwrap();
    let mut part = |name: &str| std::io::read_to_string(z.by_name(name).unwrap()).unwrap();
    let table = part("xl/tables/table1.xml");
    assert!(
        table.contains("name=\"[Itemñ]\"") && table.contains("name=\"[Priceñ]\""),
        "{table}"
    );
    let sheet = part("xl/worksheets/sheet1.xml");
    assert!(sheet.contains("SUM(T1['[Priceñ']])"), "{sheet}");
}

#[test]
fn a_table_with_all_languages() {
    let folder = Folder::new("formats-table");
    let mut p = folder.project(&["es-ES", "fr", "ar"]);
    let languages: Vec<Language> = p.targets().cloned().collect();
    for name in ["languages.xlsx", "languages.csv"] {
        let bytes = file(name);
        let id = p
            .add_document(name, &bytes, &Options::default(), &Cutting::Sentences)
            .unwrap()
            .id;
        assert!(p.holds_all(id).unwrap());
        // the translations of the file are there, each in its language
        let of = |p: &Project, l: usize| -> Vec<Option<String>> {
            let segments = p.segments(id, &languages[l]).unwrap();
            let texts = segments
                .iter()
                .map(|s| s.translation.as_ref().map(Text::spelled));
            texts.collect()
        };
        assert!(of(&p, 0).iter().any(Option::is_some), "{name}");
        assert!(of(&p, 2).iter().all(Option::is_none), "{name}");
        assert_eq!(
            p.export_together(id, &languages, Unconfirmed::Translation)
                .unwrap(),
            bytes,
            "{name}"
        );

        for (l, word) in ["uno", "un", "واحد"].iter().enumerate() {
            let first = p.segments(id, &languages[l]).unwrap()[0].id;
            let text = vec![(first, Some(Text::from(*word)))];
            p.register_all(
                &languages[l],
                Role::Works(Step::Translator),
                Origin::Program,
                text,
            )
            .unwrap();
        }
        let all = p
            .export_together(id, &languages, Unconfirmed::Translation)
            .unwrap();
        let again = format!("again-{name}");
        let id = p
            .add_document(&again, &all, &Options::default(), &Cutting::Sentences)
            .unwrap()
            .id;
        for (l, word) in ["uno", "un", "واحد"].iter().enumerate() {
            let first = &p.segments(id, &languages[l]).unwrap()[0];
            assert_eq!(first.translation.as_ref().unwrap().chars(), *word, "{name}");
        }
    }
    let id = p
        .add_document(
            "small.json",
            &file("small.json"),
            &Options::default(),
            &Cutting::Sentences,
        )
        .unwrap()
        .id;
    assert_eq!(
        p.export_together(id, &languages, Unconfirmed::Translation)
            .unwrap_err()
            .key,
        "export.one"
    );
}

#[test]
fn confirmations_of_memoq_and_phrase() {
    let folder = Folder::new("formats-levels");
    let mut p = folder.project(&["es-ES"]);
    let es = p.targets().next().unwrap().clone();
    let role = Role::Works(Step::Translator);
    for (name, confirmed, status, other) in [
        (
            "memoq.mqxliff",
            "ManuallyConfirmed\" ",
            "mq:status=\"",
            "PartiallyEdited",
        ),
        ("phrase.mxliff", "1\"", "m:confirmed=\"", "0"),
    ] {
        let bytes = file(name);
        let id = p
            .add_document(name, &bytes, &Options::default(), &Cutting::Sentences)
            .unwrap()
            .id;
        let segments = p.segments(id, &es).unwrap();
        assert_eq!(segments.len(), 5, "the locked row stays out");
        let welcome = segments
            .iter()
            .position(|s| s.name == "menu.welcome")
            .unwrap();
        let by = segments[welcome].confirmed[0].as_ref().unwrap().by.clone();
        assert!(by.starts_with("memoQ: ") || by == "Phrase", "{by}");
        assert_eq!(
            segments.iter().filter(|s| s.confirmed[0].is_some()).count(),
            1
        );
        assert_eq!(
            p.export(id, &es, Unconfirmed::Translation).unwrap(),
            bytes,
            "{name}"
        );

        // confirmed as it is: only the status changes
        let quit = segments.iter().find(|s| s.name == "menu.quit").unwrap();
        let text = quit.translation.clone().unwrap();
        p.confirm(quit.id, &es, role, Order::SameTime, Some(&text))
            .unwrap();
        // and one that was confirmed gets another text
        let mut text = Text::from("¡");
        text.push_text(segments[welcome].translation.as_ref().unwrap());
        p.register(segments[welcome].id, &es, role, Some(&text), Origin::Typed)
            .unwrap();
        let out = String::from_utf8(p.export(id, &es, Unconfirmed::Translation).unwrap()).unwrap();
        let rows = |s: &str| s.matches(&format!("{status}{confirmed}")).count();
        let before = String::from_utf8(bytes).unwrap();
        assert_eq!(rows(&out), rows(&before), "{name}\n{out}");
        assert!(out.contains(">¡Hola "));
        assert!(out.contains(&format!("{status}{other}\"")));
        assert_eq!(out.matches("Aviso de copyright").count(), 1);
        assert_eq!(out.lines().count(), before.lines().count());
    }
}

#[test]
fn an_older_project_gets_the_looks_of_its_texts() {
    let f = Folder::new("looks");
    let path = f.0.join("p.omegaq");
    let (en, es): (Language, Language) = ("en".parse().unwrap(), "es".parse().unwrap());
    let targets = std::slice::from_ref(&es);
    let mut p = Project::create(&path, "P", &en, targets, "Ana").unwrap();
    let page = b"<h1>Title</h1><p>Text <b>bold</b></p>";
    p.add_document("a.html", page, &Options::default(), &Cutting::Sentences)
        .unwrap();
    let looks = |p: &Project| -> Vec<bool> {
        let all = p.segments(1, &es).unwrap();
        all.iter().map(|s| s.face.has(Face::BOLD)).collect()
    };
    assert_eq!(looks(&p), [true, false]);
    drop(p);
    let db = rusqlite::Connection::open(&path).unwrap();
    db.execute_batch("DROP TABLE term_bases; DROP TABLE qa_ignored; ALTER TABLE units DROP COLUMN look; ALTER TABLE units DROP COLUMN room; DROP TABLE highlights; DROP TABLE views; ALTER TABLE translations DROP COLUMN tracked; ALTER TABLE documents DROP COLUMN removed; ALTER TABLE documents DROP COLUMN removed_at; ALTER TABLE documents DROP COLUMN removed_by; DROP TABLE earlier; ALTER TABLE documents DROP COLUMN version_of; ALTER TABLE documents DROP COLUMN version; ALTER TABLE lqa_errors DROP COLUMN before; ALTER TABLE lqa_errors DROP COLUMN before_tags; ALTER TABLE lqa_errors DROP COLUMN proposal; ALTER TABLE lqa_errors DROP COLUMN proposal_tags; ALTER TABLE lqa_errors DROP COLUMN state; ALTER TABLE lqa_errors DROP COLUMN answer; ALTER TABLE lqa_errors DROP COLUMN answered_by; ALTER TABLE lqa_errors DROP COLUMN answered_at; PRAGMA user_version = 2;")
        .unwrap();
    drop(db);
    let p = Project::open(&path, "Ana").unwrap();
    assert_eq!(looks(&p), [true, false]);
}
