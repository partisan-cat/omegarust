// SPDX-License-Identifier: GPL-3.0-or-later
//! After somebody is forgotten, no file has their name any more, and their work is still there.
#![allow(clippy::unwrap_used)]

use std::path::Path;

use omegaq_core::{
    Language,
    forget::Forgotten,
    formats::Options,
    library::{About, Deed, Kind, Library},
    project::{Cutting, Origin, Project, slices::Measure},
    terms::{Base, By, Entry, Term},
    tm::{self, Memory},
    workflow::{Order, Role, Step},
};

const WHO: &str = "Zofia Kwiatkowska";
const BEFORE: &str = "Zofia Nowak";

fn forgotten() -> Forgotten {
    Forgotten {
        names: vec![WHO.into(), BEFORE.into()],
        instead: "person-x4k2p9".into(),
    }
}

/// Whether the bytes of a file, or of what is beside it, have a name somewhere.
fn names(file: &Path) -> bool {
    let has = |path: &Path| {
        let bytes = std::fs::read(path).unwrap_or_default();
        [WHO, BEFORE]
            .iter()
            .any(|n| bytes.windows(n.len()).any(|w| w == n.as_bytes()))
    };
    let mut wal = file.as_os_str().to_owned();
    wal.push("-wal");
    has(file) || has(Path::new(&wal))
}

#[test]
fn a_project_and_a_library_forget_a_person() {
    let folder = std::env::temp_dir().join(format!("omegaq-forget-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let (en, es): (Language, Language) = ("en".parse().unwrap(), "es".parse().unwrap());
    let role = Role::Works(Step::Translator);

    let file = folder.join("a.omegaq");
    let mut p = Project::create(&file, "Farm", &en, std::slice::from_ref(&es), BEFORE).unwrap();
    let text = "One cow.\n\nTwo cows.\n\nThree cows.\n";
    p.add_document(
        "a.txt",
        text.as_bytes(),
        &Options::default(),
        &Cutting::Paragraphs,
    )
    .unwrap();
    let a = p.document("a.txt").unwrap().unwrap().id;
    let all: Vec<_> = p.segments(a, &es).unwrap();
    let register = |p: &mut Project, i: usize, text: &str| {
        p.register(all[i].id, &es, role, Some(&text.into()), Origin::Typed)
            .unwrap();
    };
    register(&mut p, 0, "Una vaca.");
    p.confirm(all[0].id, &es, role, Order::SameTime, None)
        .unwrap();
    p.work_as(WHO);
    p.set_tracks(Step::Translator, true).unwrap();
    register(&mut p, 1, "Dos vacas.");
    p.comment(all[1].id, &es, "Two or three?").unwrap();
    p.work_as("Bo");
    p.comment(all[1].id, &es, "Ask Zofia.").unwrap();
    register(&mut p, 1, "Dos vacas grandes.");
    let mut slicing = p.slicing(a, &es).unwrap();
    slicing.cut(2, Measure::Segments);
    slicing.parts[0].people.insert("es".into(), WHO.into());
    slicing.parts[1].people.insert("es".into(), "Bo".into());
    p.set_slicing(a, &slicing).unwrap();
    p.settle().unwrap();
    assert!(names(&file));

    let of = forgotten();
    p.forget(&of).unwrap();
    // once more changes nothing
    p.forget(&of).unwrap();
    p.settle().unwrap();
    drop(p);
    assert!(!names(&file));
    let p = Project::open(&file, "Bo").unwrap();
    let now = p.segments(a, &es).unwrap();
    // two names of hers were two people there, and nobody can see that they were one
    let by = now[0].confirmed[0].as_ref().unwrap().by.clone();
    assert!(by.starts_with("person-x4k2p9"), "{by}");
    assert_eq!(now[1].target(), Some(&"Dos vacas grandes.".into()));
    assert!(now[1].tracked.is_some());
    let comments = p.comments(all[1].id, &es).unwrap();
    let comments: Vec<_> = comments
        .iter()
        .map(|c| (c.by.as_str(), c.text.as_str()))
        .collect();
    assert_eq!(comments[0], ("person-x4k2p9", "Two or three?"));
    assert_eq!(comments[1], ("Bo", "Ask Zofia."));
    let slices = p.slices().unwrap();
    assert_eq!(slices[&a][0].people["es"], "person-x4k2p9");
    assert_eq!(slices[&a][1].people["es"], "Bo");

    let library = Library::new(folder.join("library"));
    let about = About {
        created_by: WHO.into(),
        ..About::default()
    };
    let farm = library
        .create(Kind::Tm, "Farm", &en, &es, about.clone())
        .unwrap();
    let mut memory = Memory::open(&farm.path).unwrap();
    memory
        .put(&tm::Entry {
            source: "One cow.".into(),
            target: "Una vaca.".into(),
            created_by: WHO.into(),
            changed_by: WHO.into(),
            ..tm::Entry::default()
        })
        .unwrap();
    drop(memory);
    let terms = library
        .create(Kind::Terms, "Words", &en, &es, about)
        .unwrap();
    let term = |text: &str| Term {
        text: text.into(),
        ..Term::default()
    };
    let entry = Entry {
        source: vec![term("cow")],
        target: vec![term("vaca")],
        note: format!("not {WHO}'s word").replace(WHO, "Zofia"),
        ..Entry::default()
    };
    let by = By {
        person: WHO,
        at: "2026-12-28 10:00",
    };
    Base::open(&terms.path, &en, &es)
        .unwrap()
        .add(&entry, by)
        .unwrap();
    for r in [&farm, &terms] {
        library.keep(r).unwrap();
        library.note(r, Deed::Edited, WHO, None, "").unwrap();
    }
    library.delete(&terms, WHO).unwrap();
    library.forget(&of).unwrap();

    let mut waiting = vec![folder.join("library")];
    let mut seen = 0;
    while let Some(one) = waiting.pop() {
        if one.is_dir() {
            waiting.extend(one.read_dir().unwrap().map(|e| e.unwrap().path()));
        } else {
            seen += 1;
            assert!(!names(&one), "{}", one.display());
        }
    }
    assert!(seen >= 6, "{seen}");
    let gone = library.deleted(Kind::Terms).unwrap();
    let base = Base::open(&gone[0].path, &en, &es).unwrap();
    assert_eq!(base.entries[0].made_by, "person-x4k2p9");
    assert_eq!(base.entries[0].note, "not Zofia's word");
    let history = library.history(&farm).unwrap();
    assert!(history.iter().all(|e| e.by == "person-x4k2p9"));
    std::fs::remove_dir_all(&folder).unwrap();
}
