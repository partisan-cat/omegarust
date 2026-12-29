// SPDX-License-Identifier: GPL-3.0-or-later
//! Documents, new versions and languages for a project that is on a server, and pre-translation there.
#![allow(clippy::unwrap_used)]

mod common;

use std::path::PathBuf;

use common::{Who, World, es, key, pt, world};
use omegaq_core::{
    Language, Result,
    formats::Options,
    library::Pretranslation,
    project::{Choices, Cutting, Fate, Origin, Overwrite, Project, SegmentId, slices::Slice},
    wire::{
        Build, Built, Filling, Listed, NewFile, NewVersion, Opened, Part, Sort, ToFill, Updates,
    },
    workflow::{Order, Role, Step},
};
use omegaq_net::{Kept, Of};

const T: Role = Role::Works(Step::Translator);

fn of(w: &World, language: Language) -> Of {
    Of {
        project: w.project,
        language,
    }
}

fn copy(w: &World, who: &Who, name: &str) -> (PathBuf, Project) {
    let file = w.folder.0.join(format!("{name}.omegaq"));
    let of = of(w, es());
    who.server.fetch_copy(&of, &who.person, &file).unwrap();
    let project = Project::open(&file, &who.person.name).unwrap();
    (file, project)
}

fn arrive(w: &World, who: &Who, text: &str) -> Result<String> {
    let file = w.folder.0.join("a file on its way");
    std::fs::write(&file, text).unwrap();
    who.server.arrive(w.project, &file)
}

fn new_file(arrival: String, name: &str) -> NewFile {
    NewFile {
        arrival,
        name: name.into(),
        cutting: Cutting::Paragraphs,
        ..NewFile::default()
    }
}

fn add(w: &World, name: &str, text: &str) -> Result<Built> {
    let arrival = arrive(w, &w.pm1, text)?;
    let files = vec![new_file(arrival, name)];
    w.pm1.server.build(w.project, &Build::Add { files })
}

fn opened(w: &World, who: &Who) -> Opened {
    let path = format!("/projects/{}", w.project);
    who.server.get(&path).unwrap()
}

fn updates(w: &World, text: &str, choices: Choices) -> Updates {
    let new = NewVersion {
        document: w.a,
        arrival: arrive(w, &w.pm1, text).unwrap(),
        name: "a.txt".into(),
        ..NewVersion::default()
    };
    Updates {
        files: vec![new],
        choices,
    }
}

fn ids(p: &Project, document: i64) -> Vec<SegmentId> {
    let all = p.segments(document, &es()).unwrap();
    all.iter().map(|s| s.id).collect()
}

fn step(w: &World, who: &Who, copy: &mut Project) -> Kept {
    who.server.keep_in_step(&of(w, es()), None, copy).unwrap()
}

#[test]
fn a_document_comes_in() {
    let w = world("build-add");
    w.set_team(|t| {
        t.assignments = vec![
            // one of everything in Spanish, and one of a single document
            w.assignment(&w.lin1, Part::Translator, None, None),
            w.assignment(&w.lin2, Part::Translator, Some(w.a), None),
        ];
    });
    let (_, mut one) = copy(&w, &w.lin1, "one");
    let (_, mut two) = copy(&w, &w.lin2, "two");
    let built = add(&w, "c.txt", "The duck.\n\nThe cow.\n").unwrap();
    let new = built.documents[0];
    // the one who has all of Spanish has it, the other one does not hear of it
    let all = opened(&w, &w.lin1);
    let names: Vec<&str> = all.work.iter().map(|x| x.name.as_str()).collect();
    assert_eq!(names, ["a.txt", "b.txt", "c.txt"]);
    assert_eq!(opened(&w, &w.lin2).work.len(), 1);
    assert_eq!(key(w.rows(&w.lin2, new, &es())), "server.no_document");
    assert!(step(&w, &w.lin1, &mut one).other);
    assert!(step(&w, &w.lin2, &mut two).other);
    let (_, one) = copy(&w, &w.lin1, "one again");
    assert_eq!(one.segments(new, &es()).unwrap().len(), 2);

    // a second of the same name, names that lead somewhere, and what is no document
    assert_eq!(key(add(&w, "c.txt", "x")), "document.twice");
    for name in ["../c.txt", "C:\\c.txt", "", "c\n.txt"] {
        assert_eq!(key(add(&w, name, "x")), "document.bad_name", "{name:?}");
    }
    assert_eq!(key(add(&w, "c.exe", "x")), "document.format");
    assert_eq!(key(add(&w, "c.xlf", "no XML")), "xliff.wrong");
    // two files of which one is wrong: none comes in
    let files = vec![
        new_file(arrive(&w, &w.pm1, "x").unwrap(), "d.txt"),
        new_file(arrive(&w, &w.pm1, "x").unwrap(), "a.txt"),
    ];
    let done = w.pm1.server.build(w.project, &Build::Add { files });
    assert_eq!(key(done), "document.twice");
    assert_eq!(opened(&w, &w.pm1).work.len(), 6);
}

#[test]
fn files_wait_only_for_those_who_sent_them() {
    let w = world("build-wait");
    w.set_team(|t| t.managers.push(w.pm2.person.id));
    let mine = arrive(&w, &w.pm1, "The duck.").unwrap();
    let take = |who: &Who, project, arrival: &str| {
        let files = vec![new_file(arrival.into(), "c.txt")];
        key(who.server.build(project, &Build::Add { files }))
    };
    // another manager of the same project, and the same one in another project
    assert_eq!(take(&w.pm2, w.project, &mine), "server.no_arrival");
    let file = w.folder.0.join("second.omegaq");
    common::project(&file);
    let second: Listed = w.pm1.server.send_file("/projects", &file).unwrap();
    assert_eq!(take(&w.pm1, second.id, &mine), "server.no_arrival");
    assert_eq!(take(&w.pm1, w.project, "../server.db"), "server.no_arrival");
    assert_eq!(take(&w.pm1, w.project, &mine), "done");
    // and only once
    assert_eq!(take(&w.pm1, w.project, &mine), "server.no_arrival");
    let left = std::fs::read_dir(common::options(&w.folder.0).data.join("arriving"));
    assert_eq!(left.unwrap().count(), 0);
}

#[test]
fn a_new_version_comes_in() {
    let w = world("build-update");
    let team = w.set_team(|t| {
        t.assignments = vec![
            w.assignment(&w.lin1, Part::Translator, Some(w.a), Some("1")),
            w.assignment(&w.lin2, Part::Translator, Some(w.a), Some("2")),
        ];
    });
    let (file, mut one) = copy(&w, &w.lin1, "one");
    let all = ids(&one, w.a);
    let confirm = |p: &mut Project, id, text: &str| {
        p.confirm(id, &es(), T, Order::SameTime, Some(&text.into()))
            .unwrap();
    };
    confirm(&mut one, all[0], "La vaca.");
    confirm(&mut one, all[1], "El cerdo.");
    step(&w, &w.lin1, &mut one);
    let path = format!(
        "/projects/{}/assignments/{}/deliver",
        w.project, team.assignments[1].id
    );
    let _: serde_json::Value = w.lin2.server.post(&path, &()).unwrap();
    // written, and not sent yet: one in a segment that stays, one in a segment that changes
    confirm(&mut one, all[0], "La vaca roja.");
    confirm(&mut one, all[1], "El cerdito.");

    let text = "The cow.\n\nThe pink pig.\n\nThe hen.\n\nThe dog.\n\nThe cat.\n\nThe old goat.\n";
    let asked = updates(&w, text, Choices::default());
    let looked = w.pm1.server.look_at_updates(w.project, &asked).unwrap();
    let looked = looked[0].as_ref().unwrap();
    assert!(looked.ready && !looked.same && looked.sums.len() == 2);
    let sums = &looked.sums[0].1;
    assert_eq!(sums.of(Fate::Changed).segments, 2);
    let report = w.pm1.server.report_on_updates(w.project, &asked).unwrap();
    assert!(report.contains("The pink pig.") && report.contains("El cerdo."));
    // looking has changed nothing
    assert!(!step(&w, &w.lin1, &mut one).other);
    confirm(&mut one, all[0], "La vaca azul.");
    confirm(&mut one, all[1], "El puerco.");

    let built = w
        .pm1
        .server
        .build(w.project, &Build::Update(asked))
        .unwrap();
    assert_eq!(built.documents, [w.a]);
    let (_, to_do) = built.to_do.iter().find(|(l, _)| *l == es()).unwrap();
    assert_eq!(to_do.len(), 2);
    assert_eq!(built.delivered, 1, "the second slice has a new text");
    // the copy is fetched again, and what was not sent is not lost
    assert!(step(&w, &w.lin1, &mut one).other);
    drop(one);
    let left = w
        .lin1
        .server
        .fetch_copy(&of(&w, es()), &w.lin1.person, &file);
    let left = left.unwrap();
    let mut one = Project::open(&file, "Linguist One").unwrap();
    let now = one.segments(w.a, &es()).unwrap();
    let sources: Vec<String> = now.iter().map(|s| s.source.spelled()).collect();
    assert_eq!(sources, ["The cow.", "The pink pig.", "The hen."]);
    assert_eq!(now[0].translation, Some("La vaca azul.".into()));
    step(&w, &w.lin1, &mut one);
    let rows = w.rows(&w.pm1, w.a, &es()).unwrap().rows;
    assert_eq!(rows[0].target.as_deref(), Some("La vaca azul."));
    // a text for a source that is another one now: in the older copy, which is kept
    assert_eq!(left, None);
    // a text for a source that is another one now waits beside it
    let two = one.two_versions(&es()).unwrap();
    assert_eq!((two.len(), two[0].waiting.segment), (1, all[1]));
    assert_eq!(two[0].waiting.text, "El puerco.".into());
    assert_eq!(rows[1].target, None);

    // the earlier version is there, for managers
    let all = w.pm1.server.inventory(w.project).unwrap();
    let (_, versions) = all.versions.iter().find(|(d, _)| *d == w.a).unwrap();
    let version = versions[0].id;
    assert_eq!(versions[0].by, "Manager One");
    let to = w.folder.0.join("old.txt");
    w.pm1.server.version(w.project, w.a, version, &to).unwrap();
    assert!(std::fs::read_to_string(&to).unwrap().contains("The pig."));
    // only as a version of that document
    let get = |d, v| key(w.pm1.server.version(w.project, d, v, &to));
    assert_eq!(get(w.b, version), "server.no_document");
    assert_eq!(get(version, version), "server.no_document");
    assert_eq!(key(w.rows(&w.pm1, version, &es())), "server.no_document");
    // and back to it, without a file
    let back = Updates {
        files: vec![NewVersion {
            document: w.a,
            version: Some(version),
            ..NewVersion::default()
        }],
        choices: Choices {
            from: Some(version),
            ..Choices::default()
        },
    };
    w.pm1.server.build(w.project, &Build::Update(back)).unwrap();
    let rows = w.rows(&w.pm1, w.a, &es()).unwrap().rows;
    assert_eq!(rows[1].target.as_deref(), Some("El cerdito."));
}

#[test]
fn what_is_wrong_with_a_new_version_is_told() {
    let w = world("build-odd");
    let mut asked = updates(&w, "The cow.\n", Choices::default());
    let again = asked.files[0].clone();
    asked.files.push(again.clone());
    asked.files.push(NewVersion {
        document: 999,
        ..again.clone()
    });
    asked.files.push(NewVersion {
        document: w.b,
        name: "b.json".into(),
        ..again
    });
    let all = w.pm1.server.look_at_updates(w.project, &asked).unwrap();
    let keys: Vec<&str> = all.into_iter().map(key).collect();
    assert_eq!(
        keys,
        ["done", "update.twice", "document.missing", "update.format"]
    );
    let done = w.pm1.server.build(w.project, &Build::Update(asked));
    assert_eq!(key(done), "update.twice");
    let rows = w.rows(&w.pm1, w.a, &es()).unwrap().rows;
    assert_eq!(rows.len(), 6, "all of it or nothing");
}

#[test]
fn languages_come_in() {
    let w = world("build-languages");
    w.set_team(|t| {
        t.assignments = vec![w.assignment(&w.lin1, Part::Translator, None, None)];
    });
    let fr: Language = "fr".parse().unwrap();
    let all = vec![fr.clone(), "it".parse().unwrap()];
    let built = w.pm1.server.build(w.project, &Build::Languages { all });
    assert_eq!(built.unwrap().languages.len(), 2);
    assert_eq!(opened(&w, &w.pm1).about.targets.len(), 4);
    assert_eq!(w.rows(&w.pm1, w.a, &fr).unwrap().rows.len(), 6);
    assert_eq!(opened(&w, &w.lin1).about.targets, [es()]);
    assert_eq!(key(w.rows(&w.lin1, w.a, &fr)), "server.no_document");
    // one that is there: neither comes in
    let all = vec!["de".parse().unwrap(), fr];
    let done = w.pm1.server.build(w.project, &Build::Languages { all });
    assert_eq!(key(done), "project.has_language");
    assert_eq!(opened(&w, &w.pm1).about.targets.len(), 4);
    let all = w.pm1.server.inventory(w.project).unwrap();
    assert_eq!(all.languages.len(), 4);
}

#[test]
fn documents_go_and_come_back() {
    let w = world("build-remove");
    w.set_team(|t| {
        t.assignments = vec![w.assignment(&w.lin1, Part::Translator, Some(w.a), None)];
    });
    let build = |b: &Build| key(w.pm1.server.build(w.project, b));
    let named = |name: &str| Build::Rename {
        document: w.a,
        name: name.into(),
    };
    assert_eq!(build(&named("d.txt")), "done");
    assert_eq!(opened(&w, &w.lin1).work[0].name, "d.txt");
    assert_eq!(build(&named("d.docx")), "document.ending");
    assert_eq!(build(&named("../d.txt")), "document.bad_name");
    assert_eq!(build(&named("b.txt")), "document.twice");
    // the work in a document is a match for the others, until it is taken out
    let (_, mut manager) = copy(&w, &w.pm1, "manager");
    let cow = ids(&manager, w.a)[0];
    manager
        .confirm(cow, &es(), T, Order::SameTime, Some(&"La vaca.".into()))
        .unwrap();
    step(&w, &w.pm1, &mut manager);
    let other = add(&w, "e.txt", "The cow.\n").unwrap().documents[0];
    let matches = || {
        let id = w.rows(&w.pm1, other, &es()).unwrap().rows[0].id;
        let path = format!("{}/{id}/matches", w.document(other, &es()));
        let all: Vec<omegaq_core::wire::Match> = w.pm1.server.get(&path).unwrap();
        all.len()
    };
    assert_eq!(matches(), 1);
    // not for good before it was taken out
    let delete = Build::Delete { document: w.a };
    assert_eq!(build(&delete), "document.missing");
    assert_eq!(build(&Build::Remove { document: w.a }), "done");
    assert_eq!(matches(), 0);
    assert_eq!(build(&Build::Remove { document: other }), "done");
    assert_eq!(build(&Build::Delete { document: other }), "done");
    assert_eq!(key(w.rows(&w.lin1, w.a, &es())), "server.no_document");
    assert!(opened(&w, &w.lin1).work.is_empty());
    let all = w.pm1.server.inventory(w.project).unwrap();
    assert_eq!((all.documents.len(), all.removed.len()), (1, 1));
    assert_eq!(build(&Build::PutBack { document: w.a }), "done");
    assert_eq!(w.rows(&w.lin1, w.a, &es()).unwrap().rows.len(), 6);
    assert_eq!(build(&Build::Remove { document: w.a }), "done");
    assert_eq!(build(&delete), "done");
    let all = w.pm1.server.inventory(w.project).unwrap();
    assert_eq!((all.documents.len(), all.removed.len()), (1, 0));
    // the team still says so, and a new document is not the one that was given
    let new = add(&w, "a.txt", "The duck.\n").unwrap().documents[0];
    assert_ne!(new, w.a);
    assert!(opened(&w, &w.lin1).work.is_empty());
}

#[test]
fn a_document_is_sliced_there() {
    let w = world("build-slices");
    let all = w.pm1.server.inventory(w.project).unwrap();
    let (_, before) = all.slices[0].clone();
    assert_eq!(before.len(), 2);
    let build = |document, slices: Vec<Slice>| {
        let b = Build::Slices { document, slices };
        key(w.pm1.server.build(w.project, &b))
    };
    let named = |s: &Slice, name: &str| Slice {
        name: name.into(),
        ..s.clone()
    };
    assert_eq!(build(w.a, before[..1].to_vec()), "done");
    assert!(w.pm1.server.inventory(w.project).unwrap().slices.is_empty());
    let new = vec![before[0].clone(), named(&before[1], "end")];
    assert_eq!(build(w.a, new), "done");
    let odd = "server.odd_slices";
    let twice = vec![before[0].clone(), named(&before[1], "1")];
    assert_eq!(build(w.a, twice), odd);
    assert_eq!(
        build(w.a, vec![before[0].clone(), named(&before[1], "")]),
        odd
    );
    // paragraphs of another document
    assert_eq!(build(w.b, before.clone()), odd);
    assert_eq!(build(999, before), "document.missing");
    let slices = opened(&w, &w.pm1).slices;
    assert!(slices.contains(&(w.a, vec!["1".into(), "end".into()])));
}

#[test]
fn the_server_pretranslates() {
    let w = world("build-fill");
    let tm = w.resource(Sort::Tm, "Animals");
    w.link(&tm, true);
    w.set_team(|t| {
        t.assignments = vec![
            w.assignment(&w.lin1, Part::Translator, Some(w.a), Some("1")),
            w.assignment(&w.lin2, Part::Translator, Some(w.a), Some("2")),
        ];
    });
    let (_, mut manager) = copy(&w, &w.pm1, "manager");
    let all = ids(&manager, w.a);
    // the TM knows two animals, one of each slice; and there is a new document with both
    for (id, text) in [(all[0], "La vaca."), (all[3], "El perro.")] {
        manager
            .confirm(id, &es(), T, Order::SameTime, Some(&text.into()))
            .unwrap();
    }
    step(&w, &w.pm1, &mut manager);
    let new = add(&w, "c.txt", "The cow.\n\nThe dog.\n\nThe duck.\n").unwrap();
    let new = new.documents[0];
    let mut asked = Filling {
        document: Some(new),
        how: Pretranslation {
            lowest: 100,
            confirm_from: 100,
            lock: true,
        },
        overwrite: Overwrite::Nothing,
        from: None,
    };
    let fill = |l: &Language, asked: &Filling| {
        w.pm1
            .server
            .pretranslate(w.project, l, asked, |_| true)
            .unwrap()
    };
    let done = fill(&es(), &asked);
    assert_eq!((done.wanted, done.filled, done.sure), (3, 2, 2));
    let rows = w.rows(&w.pm1, new, &es()).unwrap().rows;
    assert_eq!(rows[1].target.as_deref(), Some("El perro."));
    assert!(rows[0].locked && !rows[2].locked);
    // nothing is filled twice, and a language without anything has nothing
    assert_eq!(fill(&es(), &asked).wanted, 1);
    asked.document = None;
    assert_eq!(fill(&pt(), &asked).filled, 0);
    let there = format!("{}/pretranslate", w.language("fr"));
    let done: Result<serde_json::Value> = w.pm1.server.post(&there, &asked);
    assert_eq!(key(done), "server.no_language");

    // a linguist asks for their own segments only
    let of = of(&w, es());
    let to_fill = ToFill {
        segments: all.clone(),
        lowest: 50,
        sure_from: 101,
    };
    let found = w.lin1.server.fills(&of, &to_fill).unwrap();
    assert_eq!(found.looked, 6);
    let of_slice: Vec<i64> = found.found.iter().map(|f| f.segment).collect();
    assert!(!of_slice.is_empty() && of_slice.iter().all(|s| all[..3].contains(s)));
    // and what they fill in goes the way of all work
    let (_, mut one) = copy(&w, &w.lin1, "one");
    let text = found.found[0].text.text().unwrap();
    let texts = std::iter::once((of_slice[0], Some(text)));
    one.register_all(&es(), T, Origin::Memory, texts).unwrap();
    let kept = step(&w, &w.lin1, &mut one);
    assert!(kept.why.is_none());
}

#[test]
fn a_table_gets_the_column_of_a_new_language() {
    let w = world("build-table");
    let arrival = arrive(&w, &w.pm1, "ID,en,es-419,fr\n1,cow,vaca,vache\n").unwrap();
    let files = vec![NewFile {
        options: Options::default(),
        ..new_file(arrival, "t.csv")
    }];
    w.pm1
        .server
        .build(w.project, &Build::Add { files })
        .unwrap();
    let fr: Language = "fr".parse().unwrap();
    let all = vec![fr.clone()];
    let built = w
        .pm1
        .server
        .build(w.project, &Build::Languages { all })
        .unwrap();
    assert_eq!(built.languages, [(fr, 1)]);
}
