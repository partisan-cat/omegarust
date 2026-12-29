// SPDX-License-Identifier: GPL-3.0-or-later
//! The settings of a project on a server, in the copies of a manager and of the others, and the pictures in its documents.
#![allow(clippy::unwrap_used)]

mod common;

use std::{collections::HashMap, path::PathBuf};

use common::{Who, World, es, key, world};
use omegaq_core::{
    formats::{Mark, Options},
    project::{Cutting, Details, Project, SegmentId},
    qa::{Check, Finding, Severity},
    screenshots::{Inside, Picture},
    wire::{Build, Mine, NewFile, Part, Pictured, Settings, Since},
    workflow::{Order, Role, Step},
};
use omegaq_net::{Kept, Of};

const T: Role = Role::Works(Step::Translator);

fn of(w: &World) -> Of {
    Of {
        project: w.project,
        language: es(),
    }
}

fn file(w: &World, name: &str) -> PathBuf {
    w.folder.0.join(format!("{name}.omegaq"))
}

fn copy(w: &World, who: &Who, name: &str) -> Project {
    let file = file(w, name);
    who.server.fetch_copy(&of(w), &who.person, &file).unwrap();
    Project::open(&file, &who.person.name).unwrap()
}

fn step(w: &World, who: &Who, copy: &mut Project) -> Kept {
    who.server.keep_in_step(&of(w), None, copy).unwrap()
}

/// lin1 translates the first slice of a.txt.
fn team(w: &World) {
    w.set_team(|t| {
        t.assignments = vec![w.assignment(&w.lin1, Part::Translator, Some(w.a), Some("1"))];
    });
}

fn ids(p: &Project, document: i64) -> Vec<SegmentId> {
    let all = p.segments(document, &es()).unwrap();
    all.iter().map(|s| s.id).collect()
}

#[test]
fn a_setting_comes_into_every_copy() {
    let w = world("settings");
    team(&w);
    let mut manager = copy(&w, &w.pm1, "manager");
    let mut one = copy(&w, &w.lin1, "one");
    manager.manage(true);
    manager
        .set_details(&Details {
            client: "Zed".into(),
            subject: "Farming".into(),
            ..Details::default()
        })
        .unwrap();
    manager.set_deadline(Some(77)).unwrap();
    assert_eq!(step(&w, &w.pm1, &mut manager), Kept::default());
    assert!(manager.unsent_settings().unwrap().is_empty());
    // the copy need not be made again for it
    assert_eq!(step(&w, &w.lin1, &mut one), Kept::default());
    assert_eq!(one.deadline().unwrap(), Some(77));
    let details = one.details().unwrap();
    assert_eq!(
        (details.client.as_str(), details.subject.as_str()),
        ("", "Farming")
    );
    // nothing is left to ask for, and a new copy has it too
    let news = |who: &Who| {
        let asked = who.server.exchange(&of(&w), None, &[], Since::default());
        asked.unwrap().1.settings
    };
    assert!(!one.has_other_settings(news(&w.lin1)).unwrap());
    assert!(!manager.has_other_settings(news(&w.pm1)).unwrap());
    let new = copy(&w, &w.lin1, "new").details().unwrap();
    assert_eq!((new.client.as_str(), new.subject.as_str()), ("", "Farming"));
    let mut again = copy(&w, &w.pm1, "again");
    assert_eq!(again.details().unwrap().client, "Zed");
    assert_eq!(step(&w, &w.pm1, &mut again), Kept::default());

    // a linguist whose program lets them
    one.manage(true);
    one.set_deadline(None).unwrap();
    let kept = step(&w, &w.lin1, &mut one);
    assert_eq!(kept.why.unwrap().key, "server.not_allowed");
    assert_eq!(one.deadline().unwrap(), Some(77), "as it is there");
    let own: Settings = w.lin1.server.settings(&of(&w)).unwrap();
    assert!(own.iter().all(|(key, _)| key != "client"));
    let all: Settings = w.pm1.server.settings(&of(&w)).unwrap();
    assert!(all.contains(&("client".into(), "Zed".into())));

    // one that cannot be does not hold up the others
    let asked = vec![
        ("deadline".to_owned(), "soon".to_owned()),
        ("subject".to_owned(), "Cows".to_owned()),
    ];
    let no = w.pm1.server.change_settings(w.project, &asked).unwrap();
    assert_eq!(no.len(), 1);
    assert_eq!(no[0].key, "server.odd_setting");
    step(&w, &w.lin1, &mut one);
    assert_eq!(one.details().unwrap().subject, "Cows");
}

#[test]
fn what_is_ignored_comes_into_the_other_copies() {
    let w = world("settings-asides");
    w.set_team(|t| {
        t.assignments = vec![
            w.assignment(&w.lin1, Part::Translator, Some(w.a), None),
            w.assignment(&w.lin3, Part::Reviewer1, Some(w.a), None),
        ];
    });
    let mut one = copy(&w, &w.lin1, "one");
    let mut review = copy(&w, &w.lin3, "review");
    let id = ids(&one, w.a)[0];
    let cow = "La vaca.".into();
    one.confirm(id, &es(), T, Order::SameTime, Some(&cow))
        .unwrap();
    let found = Finding {
        segment: id,
        check: Check::Spelling,
        severity: Severity::Warning,
        detail: "vaca".into(),
        document: 0,
        row: 0,
        message: String::new(),
    };
    one.ignore(&es(), &[(&found, Some(&cow))], true).unwrap();
    one.set_linked_queries(&HashMap::from([("q1".into(), id)]))
        .unwrap();
    step(&w, &w.lin1, &mut one);
    assert_eq!(one.count_unsent().unwrap(), 0);
    step(&w, &w.lin3, &mut review);
    assert!(review.ignored(&es()).unwrap().has(&found, Some(&cow)));
    assert_eq!(review.linked_queries().unwrap()["q1"], id);

    // whoever has handed it in can still say what a query is about, but not what QA passes over
    let mine: Vec<Mine> = w.lin1.server.get("/me/assignments").unwrap();
    let path = format!(
        "/projects/{}/assignments/{}/deliver",
        w.project, mine[0].assignment.id
    );
    let _: serde_json::Value = w.lin1.server.post(&path, &()).unwrap();
    one.ignore(&es(), &[(&found, Some(&cow))], false).unwrap();
    one.set_linked_queries(&HashMap::new()).unwrap();
    step(&w, &w.lin1, &mut one);
    assert_eq!(one.count_unsent().unwrap(), 0);
    assert!(one.ignored(&es()).unwrap().has(&found, Some(&cow)));
    step(&w, &w.lin3, &mut review);
    assert!(review.linked_queries().unwrap().is_empty());
    assert!(review.ignored(&es()).unwrap().has(&found, Some(&cow)));
}

#[test]
fn pictures_in_a_document_for_whoever_has_the_segment() {
    let w = world("settings-pictures");
    let sheet = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../omegaq-core/tests/data/screenshots.xlsx"
    );
    let arrival = w.pm1.server.arrive(w.project, sheet.as_ref()).unwrap();
    let new = NewFile {
        arrival,
        name: "menu.xlsx".into(),
        options: Options::default(),
        cutting: Cutting::Paragraphs,
    };
    let build = Build::Add { files: vec![new] };
    let built = w.pm1.server.build(w.project, &build).unwrap();
    let document = built.documents[0];
    w.set_team(|t| {
        t.assignments = vec![
            w.assignment(&w.lin1, Part::Translator, Some(document), None),
            w.assignment(&w.lin2, Part::Translator, Some(w.a), None),
        ];
    });
    let all: Pictured = w.lin1.server.pictured(&of(&w)).unwrap();
    let parts = |all: &Pictured| -> Vec<(SegmentId, usize)> {
        let of = |(id, all): &(SegmentId, Vec<Picture>)| {
            let at = all
                .iter()
                .position(|p| matches!(p, Picture::Part(Inside::Document(d), _) if *d == document));
            at.map(|at| (*id, at))
        };
        all.iter().filter_map(of).collect()
    };
    let here = parts(&all);
    assert!(!here.is_empty(), "{all:?}");
    let (id, at) = here[0];
    let bytes = w.lin1.server.picture(&of(&w), id, at).unwrap();
    assert!(bytes.starts_with(b"\x89PNG"));
    assert_eq!(
        key(w.lin1.server.picture(&of(&w), id, 99)),
        "server.no_picture"
    );
    // somebody else
    assert!(w.lin2.server.pictured(&of(&w)).unwrap().is_empty());
    assert_eq!(
        key(w.lin2.server.picture(&of(&w), id, at)),
        "server.no_picture"
    );
    // the document is gone, and its pictures with it
    let build = Build::Remove { document };
    w.pm1.server.build(w.project, &build).unwrap();
    assert!(w.pm1.server.pictured(&of(&w)).unwrap().is_empty());
}

#[test]
fn tags_are_marked_in_a_document_there() {
    let w = world("settings-marks");
    team(&w);
    let mut one = copy(&w, &w.lin1, "one");
    let id = ids(&one, w.a)[0];
    one.confirm(id, &es(), T, Order::SameTime, Some(&"La cow.".into()))
        .unwrap();
    let rules = vec![Mark::own("cow").unwrap()];
    let marks = |documents| Build::Marks {
        documents,
        rules: rules.clone(),
    };
    let none = w.pm1.server.build(w.project, &marks(vec![w.a, 999]));
    assert_eq!(key(none), "document.missing");
    w.pm1.server.build(w.project, &marks(vec![w.a])).unwrap();
    // it was written without them, and the copy has to be made again
    assert!(step(&w, &w.lin1, &mut one).other);
    drop(one);
    let one = copy(&w, &w.lin1, "one");
    let s = one.segment(id, &es()).unwrap();
    assert_eq!(s.source.tags().len(), 1);
    assert_eq!(s.translation.unwrap().tags(), s.source.tags());

    let take = |only_count| Build::TakeOut {
        documents: vec![w.a],
        only_count,
    };
    let would = w.pm1.server.build(w.project, &take(true)).unwrap();
    assert_eq!((would.taken_out.tags, would.taken_out.segments), (1, 1));
    assert_eq!(would, w.pm1.server.build(w.project, &take(true)).unwrap());
    w.pm1.server.build(w.project, &take(false)).unwrap();
    let one = copy(&w, &w.lin1, "two");
    let s = one.segment(id, &es()).unwrap();
    assert_eq!(s.translation, Some("La.".into()));
}
