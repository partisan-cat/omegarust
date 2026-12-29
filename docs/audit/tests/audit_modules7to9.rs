// SPDX-License-Identifier: GPL-3.0-or-later
//! Regression tests of the audit of module 7 (parts 3 to 5), module 8 and the first part of module 9: each fails on
//! the code as audited (28 December) and passes once the finding is repaired. See `docs/audit/AUDIT-modules-7-9.md`;
//! copy this file to `crates/omegaq-core/tests/` to run it.
#![allow(clippy::unwrap_used)]

use std::{
    io::{Cursor, Read as _},
    path::{Path, PathBuf},
};

use omegaq_core::{
    Language, Text,
    actions::{Action, Around, What, When, Which},
    formats::Options,
    kit::{self, Kit, Part, Wish},
    library::Pretranslation,
    project::{Choices, Cutting, Project, Unconfirmed},
    review::Kind,
    tm::{Entry, Memory, analysis::Weights},
    workflow::{Order, Role, Step},
};

struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Self {
        let path =
            std::env::temp_dir().join(format!("omegaq-audit8-{name}-{}", std::process::id()));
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

const T: Role = Role::Works(Step::Translator);

fn lang(code: &str) -> Language {
    code.parse().unwrap()
}

fn project(f: &Folder, files: &[(&str, &str)]) -> (PathBuf, Project) {
    let path = f.0.join("game.omegaq");
    let mut p = Project::create(&path, "Game", &lang("en"), &[lang("es")], "Ana").unwrap();
    for (name, text) in files {
        p.add_document(
            name,
            text.as_bytes(),
            &Options::default(),
            &Cutting::Paragraphs,
        )
        .unwrap();
    }
    (path, p)
}

/// What the segments of a document are: source and translation.
fn texts(p: &Project, name: &str) -> Vec<(String, String)> {
    let all = p.documents().unwrap();
    let id = all.iter().find(|d| d.name == name).unwrap().id;
    let segments = p.segments(id, &lang("es")).unwrap();
    let text = |t: Option<&Text>| t.map(Text::spelled).unwrap_or_default();
    segments
        .iter()
        .map(|s| (s.source.spelled(), text(s.target())))
        .collect()
}

fn confirm_all(p: &mut Project, name: &str) {
    let all = p.documents().unwrap();
    let id = all.iter().find(|d| d.name == name).unwrap().id;
    for s in p.segments(id, &lang("es")).unwrap() {
        let text = Text::from_spelled(&format!("ES {}", s.source.spelled()), &s.source);
        p.confirm(s.id, &lang("es"), T, Order::SameTime, Some(&text))
            .unwrap();
    }
}

/// A kit with one document for one person; the XLIFF file in it.
fn kit_for(p: &mut Project, path: &Path, person: &str, document: &str) -> (Kit, String) {
    let all = p.documents().unwrap();
    let d = all.iter().find(|d| d.name == document).unwrap();
    let wish = Wish {
        person: person.to_owned(),
        step: Step::Translator,
        language: lang("es"),
        parts: vec![Part {
            document: d.id,
            name: d.name.clone(),
            slice: None,
        }],
        kind: Kind::Xliff12,
        lowest: 60,
    };
    let made = p.prepare_kit(path, &wish).unwrap();
    let made = made.run(&|| true).unwrap().unwrap();
    p.keep_kit(&made.kit).unwrap();
    let mut zip = zip::ZipArchive::new(Cursor::new(&made.bytes)).unwrap();
    let mut xliff = String::new();
    for i in 0..zip.len() {
        let mut part = zip.by_index(i).unwrap();
        if part.name().unwrap().ends_with(".xlf") {
            part.read_to_string(&mut xliff).unwrap();
        }
    }
    (made.kit, xliff)
}

/// The file with a translation for one source text.
fn translate(xliff: &str, source: &str, target: &str) -> String {
    let at = xliff.find(&format!(">{source}</source>")).unwrap();
    let end = at + xliff[at..].find("</source>").unwrap() + "</source>".len();
    let rest = xliff[end..].trim_start();
    let rest = match rest.strip_prefix("<target") {
        Some(old) => &old[old.find("</target>").unwrap() + "</target>".len()..],
        None => rest,
    };
    format!(
        "{}\n<target state=\"translated\">{target}</target>{rest}",
        &xliff[..end]
    )
}

/// Finding 1: a new version of a JSON file with one more group (or a second record) is read as if it had no text: all
/// segments go and nothing comes in their place.
#[test]
fn a_new_version_of_a_json_file_with_one_more_group_keeps_its_texts() {
    let old = r#"{"menu":{"open":"Open file","close":"Close file"}}"#;
    let new = r#"{"menu":{"open":"Open file","close":"Close file"},"dialog":{"ok":"Accept all"}}"#;
    let f = Folder::new("json-group");
    let (_, mut p) = project(&f, &[("app.json", old)]);
    confirm_all(&mut p, "app.json");
    assert_eq!(texts(&p, "app.json").len(), 2);
    let id = p.documents().unwrap()[0].id;
    let choices = Choices::default();
    let update = p
        .read_update(id, "app.json", new.as_bytes(), None, &choices)
        .unwrap();
    p.update_document(&update, &choices).unwrap();
    let after = texts(&p, "app.json");
    let wanted = [
        ("Open file".to_owned(), "ES Open file".to_owned()),
        ("Close file".to_owned(), "ES Close file".to_owned()),
    ];
    for one in &wanted {
        assert!(
            after.contains(one),
            "{one:?} is not there any more: {after:?}"
        );
    }
    assert!(
        after.iter().any(|(source, _)| source == "Accept all"),
        "the new text did not come in: {after:?}"
    );
}

/// Finding 1, the other common shape: a list with one record gets a second one.
#[test]
fn a_new_version_of_a_json_list_with_one_more_record_keeps_its_texts() {
    let old = r#"[{"id":"a1","name":"Sword of dawn","desc":"A blade."}]"#;
    let new = r#"[{"id":"a1","name":"Sword of dawn","desc":"A blade."},{"id":"a2","name":"Shield of dusk","desc":"It holds."}]"#;
    let f = Folder::new("json-list");
    let (_, mut p) = project(&f, &[("items.json", old)]);
    confirm_all(&mut p, "items.json");
    let before = texts(&p, "items.json");
    let id = p.documents().unwrap()[0].id;
    let choices = Choices::default();
    let update = p
        .read_update(id, "items.json", new.as_bytes(), None, &choices)
        .unwrap();
    p.update_document(&update, &choices).unwrap();
    let after = texts(&p, "items.json");
    let sword = ("Sword of dawn".to_owned(), "ES Sword of dawn".to_owned());
    assert!(before.contains(&sword), "{before:?}");
    assert!(after.contains(&sword), "the translation went: {after:?}");
    assert!(
        after.iter().any(|(source, _)| source == "Shield of dusk"),
        "the new record did not come in: {after:?}"
    );
}

/// Finding 5: what comes back for a kit is taken only for the documents that the kit was made of.
#[test]
fn a_kit_that_comes_back_changes_only_its_own_documents() {
    let f = Folder::new("kit-own");
    let files = [
        ("a.txt", "Open the door.\n\nRun."),
        ("b.txt", "Close the window.\n\nJump."),
    ];
    let (path, mut p) = project(&f, &files);
    let (evas, _) = kit_for(&mut p, &path, "Eva", "a.txt");
    let (_, maxs_file) = kit_for(&mut p, &path, "Max", "b.txt");
    // Eva sends back a file with the texts of Max's document
    let file = translate(&maxs_file, "Close the window.", "Eva was here.");
    let back = kit::read(file.as_bytes()).unwrap();
    let (_, taken) = p.take_kit(&evas, &back.rows).unwrap();
    assert_eq!(
        texts(&p, "b.txt")[0].1,
        "",
        "Eva's kit has only a.txt, but b.txt was changed ({} changed)",
        taken.changed
    );
}

/// Finding 4 (and finding 1 of the audit of module 7): an action of the project, as a template or the project file
/// gives it, fills from any match however poor, confirms and locks it.
#[test]
fn an_action_fills_from_no_less_than_the_program_allows() {
    let f = Folder::new("action-poor");
    let (path, mut p) = project(&f, &[("a.txt", "Open the door.")]);
    let (en, es) = (lang("en"), lang("es"));
    let mut tm = Memory::create(&f.0.join("Old.omegatm"), "Old", &en, &es).unwrap();
    tm.add(&Entry {
        source: "Open the window right now, please, and close the gate.".into(),
        target: "Abrí la ventana ya, por favor, y cerrá el portón.".into(),
        ..Entry::default()
    })
    .unwrap();
    drop(tm);
    p.attach(&es, Path::new("Old.omegatm"), true).unwrap();
    // as it is read from a template or a project file: nothing checks the numbers
    let written = r#"{"when":"import","what":"pretranslate","fill":{"lowest":1,"confirm_from":1,"lock":true},"which":"confirmed"}"#;
    let action: Action = serde_json::from_str(written).unwrap();
    assert_eq!(
        (action.when, action.what),
        (When::Import, What::Pretranslate)
    );
    assert_eq!(action.which, Which::Confirmed);
    assert_eq!(action.fill.lowest, 1, "{:?}", Pretranslation::default());
    let around = Around {
        moment: "",
        weights: Weights::default(),
        word: str::to_owned,
    };
    let ready = p.prepare(&path, action, &[1], &es, Unconfirmed::default());
    if let Ok(ready) = ready
        && let Ok(Some(done)) = ready.run(around, &|| true)
    {
        p.finish(done).unwrap();
    }
    let s = &p.segments(1, &es).unwrap()[0];
    let text = s.target().map(Text::spelled).unwrap_or_default();
    assert_eq!(text, "", "filled from a match far below 50%");
    assert!(s.confirmed[0].is_none(), "and confirmed");
}

/// Finding 6: a project that comes from outside (to the server) is taken though it has an index of its own, which
/// the database then works out at every change: here it makes 60 MB of each translation that is saved.
#[test]
fn a_project_from_outside_with_an_index_of_its_own_is_refused() {
    let f = Folder::new("vouch-index");
    let (path, p) = project(&f, &[("a.txt", "Open the door.")]);
    drop(p);
    Project::vouch(&path).unwrap();
    let db = rusqlite::Connection::open(&path).unwrap();
    db.execute_batch(
        "CREATE INDEX slow ON translations (hex(zeroblob(length(coalesce(text, '')) * 0 + 60000000)));",
    )
    .unwrap();
    drop(db);
    assert!(
        Project::vouch(&path).is_err(),
        "a project file with an index that is not OmegaQ's was let in"
    );
}

/// Finding 6, the same with a rule on a column: a table has the right name and columns, and yet is another one.
#[test]
fn a_project_from_outside_with_other_tables_of_the_same_names_is_refused() {
    let f = Folder::new("vouch-tables");
    let (path, p) = project(&f, &[("a.txt", "Open the door.")]);
    drop(p);
    let db = rusqlite::Connection::open(&path).unwrap();
    let said: String = db
        .query_row(
            "SELECT sql FROM sqlite_master WHERE name = 'translations'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    // the same table with one rule more: no translation may have an "a" in it
    let column = "locked     INTEGER NOT NULL DEFAULT 0";
    assert!(said.contains(column), "{said}");
    let with_rule = said.replacen(column, &format!("{column} CHECK (text NOT LIKE '%a%')"), 1);
    db.execute_batch("PRAGMA writable_schema = ON;").unwrap();
    db.execute(
        "UPDATE sqlite_master SET sql = ? WHERE name = 'translations'",
        [&with_rule],
    )
    .unwrap();
    db.execute_batch("PRAGMA writable_schema = OFF;").unwrap();
    drop(db);
    assert!(
        Project::vouch(&path).is_err(),
        "a project file whose table has a rule that is not OmegaQ's was let in"
    );
}

/// What is in a folder and the folders in it.
fn files_in(at: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for entry in std::fs::read_dir(at).unwrap().flatten() {
        let path = entry.path();
        if path.is_dir() {
            out.extend(files_in(&path));
        } else {
            out.push(path);
        }
    }
    out
}

/// Finding 3 (and finding 1 of the first audit): the action "Export" writes each document under its name, and a name
/// with `..` in it leads out of the project's folder. Nobody has to choose Export for it.
#[test]
fn the_export_action_writes_only_beside_the_project() {
    let f = Folder::new("action-export");
    let home = f.0.join("clients").join("zed").join("project");
    std::fs::create_dir_all(&home).unwrap();
    let path = home.join("game.omegaq");
    let es = lang("es");
    let mut p =
        Project::create(&path, "Game", &lang("en"), std::slice::from_ref(&es), "Ana").unwrap();
    let name = "../../../escaped.txt";
    let added = p.add_document(
        name,
        b"Open the door.",
        &Options::default(),
        &Cutting::Paragraphs,
    );
    if added.is_ok() {
        let action = Action {
            what: What::Export,
            ..Action::default()
        };
        let around = Around {
            moment: "",
            weights: Weights::default(),
            word: str::to_owned,
        };
        let ready = p.prepare(&path, action, &[1], &es, Unconfirmed::default());
        if let Ok(ready) = ready
            && let Ok(Some(done)) = ready.run(around, &|| true)
        {
            let _ = p.finish(done);
        }
    }
    let outside: Vec<PathBuf> = files_in(&f.0)
        .into_iter()
        .filter(|file| !file.starts_with(&home))
        .collect();
    assert!(
        outside.is_empty(),
        "written outside the project's folder: {outside:?}"
    );
}
