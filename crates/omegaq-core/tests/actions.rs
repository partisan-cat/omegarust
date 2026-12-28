// SPDX-License-Identifier: GPL-3.0-or-later
//! What a project does by itself.
#![allow(clippy::unwrap_used)]

use std::path::{Path, PathBuf};

use omegaq_core::{
    Language,
    actions::{Action, Around, What, When, Which, is_done},
    formats::Options,
    library::{Kind, Library, Making, Pretranslation, Template},
    project::{Cutting, Project, Unconfirmed},
    qa::{Check, Gate, Severity},
    tm::{Context, Entry, Memory, Put, analysis::Weights},
    workflow::{Order, Role, Step},
};

/// A folder that goes away with the test.
struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Self {
        let path = std::env::temp_dir().join(format!("omegaq-{name}-{}", std::process::id()));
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

fn made(what: What) -> Action {
    Action {
        what,
        ..Action::default()
    }
}

/// Does an action for all documents, and gives what it says.
fn run(p: &mut Project, path: &Path, action: Action, to: &str) -> omegaq_core::actions::Line {
    let ids: Vec<i64> = p.documents().unwrap().iter().map(|d| d.id).collect();
    let to = lang(to);
    let ready = p.prepare(path, action, &ids, &to, Unconfirmed::default());
    let around = Around {
        moment: "2026-12-27 10.00",
        weights: Weights::default(),
        word: str::to_owned,
    };
    let done = ready.unwrap().run(around, &|| true).unwrap().unwrap();
    p.finish(done).unwrap()
}

fn project(f: &Folder, texts: &[(&str, &str)]) -> (PathBuf, Project) {
    let path = f.0.join("game.omegaq");
    let targets = [lang("es-AR"), lang("fr")];
    let mut p = Project::create(&path, "Game", &lang("en"), &targets, "Ana").unwrap();
    for (name, text) in texts {
        let options = Options::default();
        p.add_document(name, text.as_bytes(), &options, &Cutting::Paragraphs)
            .unwrap();
    }
    (path, p)
}

fn confirm(p: &mut Project, document: i64, row: usize, text: &str, role: Role) {
    let es = lang("es-AR");
    let id = p.segments(document, &es).unwrap()[row].id;
    p.confirm(id, &es, role, Order::SameTime, Some(&text.into()))
        .unwrap();
}

#[test]
fn pretranslation_analysis_and_export() {
    let f = Folder::new("actions");
    let (path, mut p) = project(&f, &[("a.txt", "Open the door.\n\nClose it now.\n\nRun!")]);
    let (en, es) = (lang("en"), lang("es-AR"));
    let mut tm = Memory::create(&f.0.join("Main.omegatm"), "Main", &en, &es).unwrap();
    for (source, target) in [("Open the door.", "Abre."), ("Close it now.", "Cierra.")] {
        tm.add(&Entry {
            source: source.into(),
            target: target.into(),
            ..Entry::default()
        })
        .unwrap();
    }
    drop(tm);
    p.attach(&es, Path::new("Main.omegatm"), true).unwrap();

    let before = p
        .prepare(
            &path,
            made(What::Pretranslate),
            &[1],
            &es,
            Unconfirmed::default(),
        )
        .unwrap();
    assert_eq!(before.size(), 3);
    // somebody works on the first one meanwhile
    confirm(&mut p, 1, 0, "Abrid.", T);
    let around = Around {
        moment: "",
        weights: Weights::default(),
        word: str::to_owned,
    };
    let done = before.run(around, &|| true).unwrap().unwrap();
    p.finish(done).unwrap();
    let now = p.segments(1, &es).unwrap();
    let targets: Vec<_> = now
        .iter()
        .map(|s| s.target().map_or("", |t| t.chars()).to_owned())
        .collect();
    assert_eq!(targets, ["Abrid.", "Cierra.", ""]);
    assert!(now[1].confirmed[0].is_none());

    let line = run(&mut p, &path, made(What::Analyse), "es-AR");
    let file = line.file.unwrap();
    assert_eq!(file.parent().unwrap(), f.0.join("reports"));
    let table = std::fs::read_to_string(&file).unwrap();
    assert!(table.contains("a.txt"), "{table}");

    let line = run(&mut p, &path, made(What::Export), "es-AR");
    assert_eq!(line.file.unwrap(), f.0.join("es-AR").join("a.txt"));
    let text = std::fs::read_to_string(f.0.join("es-AR").join("a.txt")).unwrap();
    assert_eq!(text, "Abrid.\n\nCierra.\n\nRun!");
    // the last thing done comes first
    let said = p.actions_done().unwrap();
    assert_eq!(said.len(), 3);
    assert!(said[0].said.contains("exported: 1"), "{}", said[0].said);

    // it can be stopped
    let ready = p.prepare(
        &path,
        made(What::Analyse),
        &[1],
        &es,
        Unconfirmed::default(),
    );
    assert!(ready.unwrap().run(around, &|| false).unwrap().is_none());
}

#[test]
fn a_document_with_errors_is_held_back() {
    let f = Folder::new("held");
    let (path, mut p) = project(&f, &[("a.txt", "You have 3 lives."), ("b.txt", "Run!")]);
    let mut profiles = p.profiles().unwrap();
    profiles.all.gate = Gate::Block;
    profiles.all.set(Check::Numbers, true, Severity::Error);
    p.set_profiles(&profiles).unwrap();
    confirm(&mut p, 1, 0, "Tienes 4 vidas.", T);
    confirm(&mut p, 2, 0, "¡Corre!", T);
    let line = run(&mut p, &path, made(What::Check), "es-AR");
    let report = std::fs::read_to_string(line.file.unwrap()).unwrap();
    assert!(
        report.contains("a.txt") && !report.contains("b.txt"),
        "{report}"
    );
    let line = run(&mut p, &path, made(What::Export), "es-AR");
    assert!(line.said.contains("a.txt"), "{}", line.said);
    let folder = f.0.join("es-AR");
    assert!(!folder.join("a.txt").exists() && folder.join("b.txt").is_file());
}

#[test]
fn the_master_tm_gets_what_is_finished() {
    let f = Folder::new("master");
    let (path, mut p) = project(&f, &[("a.txt", "One.\n\nTwo.\n\nThree.\n\nFour.")]);
    let (en, es) = (lang("en"), lang("es-AR"));
    let master = Action {
        which: Which::Reviewer1,
        ..made(What::Master)
    };
    let none = p.prepare(&path, master, &[1], &es, Unconfirmed::default());
    assert_eq!(none.unwrap_err().key, "actions.no_master");
    for name in ["Main", "Master"] {
        let file = format!("{name}.omegatm");
        Memory::create(&f.0.join(&file), name, &en, &es).unwrap();
        p.attach(&es, Path::new(&file), name == "Main").unwrap();
    }
    let id = p.memories(&es).unwrap()[1].id;
    p.set_master(&es, Some(id)).unwrap();
    assert!(p.master(&lang("fr")).unwrap().is_none());

    for (row, text) in ["Uno.", "Dos.", "Tres."].into_iter().enumerate() {
        confirm(&mut p, 1, row, text, T);
    }
    confirm(&mut p, 1, 0, "Uno.", Role::Works(Step::Reviewer1));
    let line = run(&mut p, &path, master, "es-AR");
    assert!(line.said.contains("1 new"), "{}", line.said);
    assert!(line.said.contains("2 not sent"), "{}", line.said);
    let everybody = Action {
        which: Which::Confirmed,
        ..master
    };
    let line = run(&mut p, &path, everybody, "es-AR");
    let said = "2 new, 0 changed, 1 already there";
    assert!(line.said.contains(said), "{}", line.said);
    // a better translation takes the place of the first one
    confirm(&mut p, 1, 1, "Son dos.", T);
    let line = run(&mut p, &path, everybody, "es-AR");
    let said = "0 new, 1 changed, 2 already there";
    assert!(line.said.contains(said), "{}", line.said);

    // the master is one of the TMs, and gone with it
    p.detach(id).unwrap();
    assert!(p.master(&es).unwrap().is_none());
}

#[test]
fn a_newer_translation_stays() {
    let f = Folder::new("put");
    let mut tm = Memory::create(&f.0.join("a.omegatm"), "a", &lang("en"), &lang("es")).unwrap();
    let entry = |target: &str, at: i64| Entry {
        source: "One.".into(),
        target: target.into(),
        context: Context {
            name: "id".to_owned(),
            ..Context::default()
        },
        changed_at: at,
        ..Entry::default()
    };
    assert_eq!(tm.put(&entry("Uno.", 10)).unwrap(), Put::Added);
    assert_eq!(tm.put(&entry("Un.", 5)).unwrap(), Put::Older);
    assert_eq!(tm.put(&entry("Uno.", 5)).unwrap(), Put::Same);
    assert_eq!(tm.put(&entry("Una.", 20)).unwrap(), Put::Replaced);
    assert_eq!(tm.len().unwrap(), 1);
}

#[test]
fn a_step_is_done_when_all_of_it_is() {
    let f = Folder::new("done");
    let (_, mut p) = project(&f, &[("a.txt", "One.\n\nTwo.")]);
    let es = lang("es-AR");
    let done = |p: &Project| {
        let segments = p.segments(1, &es).unwrap();
        Step::ALL.map(|s| is_done(&segments, s))
    };
    confirm(&mut p, 1, 0, "Uno.", T);
    assert_eq!(done(&p), [false; 3]);
    let id = p.segments(1, &es).unwrap()[1].id;
    p.set_locked(id, &es, true).unwrap();
    assert_eq!(done(&p), [true, false, false]);
    assert!(!is_done(&[], Step::Translator));
}

#[test]
fn actions_go_with_a_project_and_its_template() {
    let f = Folder::new("kept");
    let (path, mut p) = project(&f, &[]);
    assert!(p.actions().unwrap().is_empty());
    let all = [
        Action {
            fill: Pretranslation {
                lowest: 85,
                ..Pretranslation::default()
            },
            ..made(What::Pretranslate)
        },
        Action {
            when: When::Reviewer1,
            ..made(What::Master)
        },
    ];
    p.set_actions(&all).unwrap();
    assert_eq!(p.actions().unwrap(), all);
    assert_eq!(p.actions_for(When::Reviewer1).unwrap(), all[1..]);
    // one of a newer version is kept from being done, and does not hide the others
    let newer = r#"[{"when":"moon","what":"dance"},{"when":"import","what":"check"}]"#;
    let read: Vec<Action> = serde_json::from_str(newer).unwrap();
    p.set_actions(&read).unwrap();
    assert_eq!(p.actions_for(When::Unknown).unwrap(), []);
    assert_eq!(p.actions_for(When::Import).unwrap().len(), 1);
    p.set_actions(&all).unwrap();

    // a template with a master TM: both projects use the same one
    let library = Library::new(f.0.join("Library"));
    let t = Template {
        name: "T".to_owned(),
        master: Making {
            new: true,
            pattern: "{client}-Master-{lang}".to_owned(),
        },
        actions: all.to_vec(),
        ..Template::default()
    };
    let first = t.set_up(&mut p, &library).unwrap();
    assert!(first.wrong.is_empty(), "{:?}", first.wrong);
    let es = lang("es-AR");
    let master = p.master(&es).unwrap().unwrap();
    assert!(!master.writes);
    // no client: no dash is left over
    assert_eq!(master.path.file_name().unwrap(), "Master-es-AR.omegatm");
    let other = f.0.join("other.omegaq");
    let mut q = Project::create(&other, "Other", &lang("en"), &[lang("es-AR")], "Ana").unwrap();
    let second = t.set_up(&mut q, &library).unwrap();
    assert!(second.made.iter().any(|m| m.was_there));
    assert_eq!(q.master(&es).unwrap().unwrap().path, master.path);
    assert_eq!(q.actions().unwrap(), all);

    let back = Template::of(&p, &path, &library).unwrap();
    assert_eq!(back.actions, all);
    assert_eq!(back.master.pattern, "Master-{lang}");
    assert!(back.master.new && back.use_tms.is_empty());
    assert!(library.list(Kind::Tm).unwrap().len() == 5);
}
