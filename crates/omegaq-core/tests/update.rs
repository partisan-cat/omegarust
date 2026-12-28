// SPDX-License-Identifier: GPL-3.0-or-later
//! A new version of a document: the work stays with its segments, and the old version can be put back.
#![allow(clippy::unwrap_used)]

use std::path::PathBuf;

use omegaq_core::{
    Language, Text,
    formats::Options,
    project::{Choices, Cutting, Fate, Project, Segment, Takes, Unconfirmed, Updated},
    workflow::{Order, Role, Step},
};

const T: Role = Role::Works(Step::Translator);
const R1: Role = Role::Works(Step::Reviewer1);

struct File(PathBuf);

impl File {
    fn new(name: &str) -> Self {
        let name = format!("omegaq-update-{name}-{}.omegaq", std::process::id());
        let out = Self(std::env::temp_dir().join(name));
        out.clean();
        out
    }

    fn clean(&self) {
        for more in ["", "-wal", "-shm"] {
            let _ = std::fs::remove_file(format!("{}{more}", self.0.display()));
        }
    }
}

impl Drop for File {
    fn drop(&mut self) {
        self.clean();
    }
}

fn lang(code: &str) -> Language {
    code.parse().unwrap()
}

fn new(file: &File, targets: &[&str]) -> Project {
    let targets: Vec<Language> = targets.iter().map(|t| lang(t)).collect();
    Project::create(&file.0, "Test", &lang("en"), &targets, "Ana").unwrap()
}

fn add(p: &mut Project, name: &str, text: &str) -> i64 {
    let (options, cutting) = (Options::default(), Cutting::Sentences);
    p.add_document(name, text.as_bytes(), &options, &cutting)
        .unwrap()
        .id
}

fn all(p: &Project, document: i64, language: &str) -> Vec<Segment> {
    p.segments(document, &lang(language)).unwrap()
}

/// `source=translation`, with a star for each confirmation, `?` for a draft and `#` for a lock.
fn told(p: &Project, document: i64, language: &str) -> Vec<String> {
    let told = all(p, document, language).into_iter().map(|s| {
        let target = s.target().map(Text::spelled).unwrap_or_default();
        let stars = s
            .confirmed
            .iter()
            .flatten()
            .map(|_| '*')
            .collect::<String>();
        let draft = if s.draft.is_some() { "?" } else { "" };
        let lock = if s.locked { "#" } else { "" };
        format!("{}={target}{stars}{draft}{lock}", s.source.spelled())
    });
    told.collect()
}

fn translate(p: &mut Project, document: i64, language: &str, row: usize, text: &str) -> i64 {
    let id = all(p, document, language)[row].id;
    p.confirm(id, &lang(language), T, Order::SameTime, Some(&text.into()))
        .unwrap();
    id
}

fn update(p: &mut Project, document: i64, name: &str, text: &str, c: &Choices) -> Updated {
    let update = p
        .read_update(document, name, text.as_bytes(), None, c)
        .unwrap();
    let done = p.update_document(&update, c).unwrap();
    p.check().unwrap();
    done
}

const OLD: &str =
    "Welcome to the game.\n\nOpen the big door.\n\nOK\n\nTake the key.\n\nOK\n\nThe end.\n";

#[test]
fn the_work_goes_on() {
    let f = File::new("work");
    let mut p = new(&f, &["es", "fr"]);
    let d = add(&mut p, "a.txt", OLD);
    for (i, text) in [
        "Hola.",
        "Abre la puerta.",
        "Vale",
        "Toma la llave.",
        "Bien",
        "Fin.",
    ]
    .iter()
    .enumerate()
    {
        translate(&mut p, d, "es", i, text);
    }
    let ids: Vec<i64> = all(&p, d, "es").iter().map(|s| s.id).collect();
    p.confirm(ids[0], &lang("es"), R1, Order::SameTime, None)
        .unwrap();
    p.comment(ids[1], &lang("es"), "Which door?").unwrap();
    p.comment(ids[3], &lang("es"), "Which key?").unwrap();
    p.keep_draft(ids[1], &lang("fr"), T, &"Ouvre".into())
        .unwrap();

    let new = "News!\n\nWelcome to the game.\n\nOpen the small door.\n\nOK\n\nGo out.\n\nOK\n\nThe end.\n";
    let choices = Choices::default();
    let read = p
        .read_update(d, "b.txt", new.as_bytes(), None, &choices)
        .unwrap();
    let before = told(&p, d, "es");
    let report = p.update_report(&[&read]).unwrap();
    assert_eq!(report.lines().count(), 1 + 2 * 6, "{report}");
    assert!(report.contains(
        "a.txt,es,Changed,75,,Open the big door.,Open the small door.,Abre la puerta.\r\n"
    ));
    let sums = read.sums(&lang("es"));
    let n: Vec<usize> = Fate::ALL.iter().map(|f| sums.of(*f).segments).collect();
    // the first two of the same text have both neighbours new: they have to be looked at
    assert_eq!(n, [1, 1, 2, 1, 2, 1], "{:?}", read.lines(&lang("es")));
    assert_eq!(told(&p, d, "es"), before, "only read");
    let done = p.update_document(&read, &choices).unwrap();
    p.check().unwrap();

    assert_eq!(done.to_do[0].1.len(), 3);
    assert_eq!(done.to_do[0].1[1], ids[1]);
    assert_eq!(
        told(&p, d, "es"),
        [
            "News!=",
            "Welcome to the game.=Hola.",
            "Open the small door.=",
            "OK=Vale",
            "Go out.=",
            "OK=Bien*",
            "The end.=Fin.*"
        ]
    );
    let now = all(&p, d, "es");
    assert_eq!(
        [now[1].id, now[2].id, now[3].id, now[5].id, now[6].id],
        [ids[0], ids[1], ids[2], ids[4], ids[5]]
    );
    // what it was, for whoever translates it again
    assert!(now[2].source_changed() && !now[1].source_changed());
    let earlier = now[2].earlier.as_ref().unwrap();
    assert_eq!(
        (earlier.source.spelled(), earlier.target.spelled()),
        ("Open the big door.".into(), "Abre la puerta.".into())
    );
    assert_eq!((earlier.by.as_str(), earlier.confirmed), ("Ana", 1));
    assert_eq!(p.comments(ids[1], &lang("es")).unwrap().len(), 1);
    let history = p.history(ids[1], &lang("es")).unwrap();
    let source = history.iter().find(|e| e.what == "source").unwrap();
    assert_eq!(
        source.text.as_ref().unwrap().spelled(),
        "Open the big door."
    );
    // a draft goes the same way
    let fr = all(&p, d, "fr");
    assert_eq!(fr[2].earlier.as_ref().unwrap().target.spelled(), "Ouvre");
    assert!(!p.can_undo());

    // the old one is all there, with what is not in the new one
    assert_eq!(told(&p, done.before, "es"), before);
    let key = all(&p, done.before, "es")[3].id;
    assert_eq!(p.comments(key, &lang("es")).unwrap()[0].text, "Which key?");
    let versions = p.versions(d).unwrap();
    assert_eq!(versions.len(), 1);
    assert_eq!(
        (
            versions[0].id,
            versions[0].by.as_str(),
            versions[0].segments
        ),
        (done.before, "Ana", 6)
    );
    assert_eq!(p.version_file(d, done.before).unwrap(), OLD.as_bytes());
    assert_eq!(p.documents().unwrap().len(), 1);
    assert!(p.removed_documents().unwrap().is_empty());
    assert_eq!(p.stands(&lang("es")).unwrap()[&d].segments, 7);
    let growth = p.overview().unwrap().growth;
    assert_eq!(growth.now, 15);

    // confirmed again: not marked any more
    translate(&mut p, d, "es", 2, "Abre la puertecita.");
    assert!(!all(&p, d, "es")[2].source_changed());

    // and it comes out right
    let out = p.export(d, &lang("es"), Unconfirmed::Translation).unwrap();
    assert_eq!(
        String::from_utf8(out).unwrap(),
        "News!\n\nHola.\n\nAbre la puertecita.\n\nVale\n\nGo out.\n\nBien\n\nFin.\n"
    );

    p.delete_version(d, done.before).unwrap();
    p.check().unwrap();
    assert!(p.versions(d).unwrap().is_empty());
    assert_eq!(p.comments(ids[1], &lang("es")).unwrap().len(), 1);
}

#[test]
fn a_version_is_put_back() {
    let f = File::new("back");
    let mut p = new(&f, &["es"]);
    let d = add(&mut p, "a.txt", OLD);
    for i in 0..6 {
        translate(&mut p, d, "es", i, &format!("T{i}"));
    }
    let before = told(&p, d, "es");
    let new = "Welcome to the game.\n\nOpen the little door.\n\nOK\n\nThe end.\n";
    let first = update(&mut p, d, "a.txt", new, &Choices::default()).before;
    translate(&mut p, d, "es", 1, "Otra cosa");
    let second = told(&p, d, "es");

    let back = Choices {
        from: Some(first),
        ..Choices::default()
    };
    let file = p.version_file(d, first).unwrap();
    let read = p.read_update(d, "a.txt", &file, None, &back).unwrap();
    assert_eq!(read.sums(&lang("es")).of(Fate::Whole).segments, 6);
    let done = p.update_document(&read, &back).unwrap();
    p.check().unwrap();
    assert_eq!(told(&p, d, "es"), before);
    assert_eq!(told(&p, done.before, "es"), second);
    assert_eq!(p.versions(d).unwrap().len(), 2);
    // the first version is as it was
    assert_eq!(told(&p, first, "es"), before);

    // taken out and deleted: nothing of it stays
    p.remove_document(d).unwrap();
    assert_eq!(p.removed_documents().unwrap().len(), 1);
    p.delete_document(d).unwrap();
    p.check().unwrap();
    assert!(p.versions(d).unwrap().is_empty());
}

#[test]
fn a_new_revision() {
    let f = File::new("revision");
    let mut p = new(&f, &["es"]);
    let old = "One.\n\nTwo.\n\nThree.\n\nFour is a number.\n";
    let d = add(&mut p, "a.txt", old);
    let one = translate(&mut p, d, "es", 0, "Uno.");
    translate(&mut p, d, "es", 1, "Dos.");
    translate(&mut p, d, "es", 3, "Cuatro es un número.");
    for role in [R1, Role::Works(Step::Reviewer2)] {
        p.confirm(one, &lang("es"), role, Order::SameTime, None)
            .unwrap();
    }
    let third = all(&p, d, "es")[2].id;
    p.keep_draft(third, &lang("es"), T, &"Tres".into()).unwrap();
    let new = "One.\n\nTwo.\n\nThree.\n\nFour was a number.\n";
    let c = Choices {
        revision: true,
        takes: Takes::Reviewer2,
        lock: true,
        keep_old: true,
        ..Choices::default()
    };
    let done = update(&mut p, d, "a.txt", new, &c);
    assert_eq!(
        told(&p, d, "es"),
        [
            "One.=Uno.***#",
            "Two.=",
            "Three.=",
            "Four was a number.=Cuatro es un número."
        ]
    );
    let two = &all(&p, d, "es")[1];
    assert_eq!(two.earlier.as_ref().unwrap().target.spelled(), "Dos.");
    // the source is the same: nothing to look at
    assert!(!two.source_changed());

    // from the version before, all of them, as confirmed by reviewer 1
    let c = Choices {
        revision: true,
        takes: Takes::All,
        level: 2,
        from: Some(done.before),
        ..Choices::default()
    };
    update(&mut p, d, "a.txt", new, &c);
    assert_eq!(
        told(&p, d, "es"),
        [
            "One.=Uno.**",
            "Two.=Dos.**",
            "Three.=Tres**",
            "Four was a number.="
        ]
    );
    assert_eq!(p.versions(d).unwrap()[0].choices, c);
}

#[test]
fn joined_and_split_segments() {
    let f = File::new("cuts");
    let mut p = new(&f, &["es", "fr"]);
    let old = "Come in. Sit down. Be quiet now.\n\nLook at it. It is red.\n\nThe last one, and the best.\n";
    let d = add(&mut p, "a.txt", old);
    let (es, fr) = (lang("es"), lang("fr"));
    for i in 0..5 {
        translate(&mut p, d, "fr", i, &format!("F{i}"));
        translate(&mut p, d, "es", i, &format!("T{i}"));
    }
    let id = |p: &Project, i: usize| all(p, d, "es")[i].id;
    let come = p.join(id(&p, 0), &es, T).unwrap();
    p.comment(come, &es, "Together").unwrap();
    let look = p.join(id(&p, 2), &es, T).unwrap();
    let best = id(&p, 3);
    translate(&mut p, d, "es", 3, "El último");
    let halves = p.split(best, &es, T, "The last one,".len()).unwrap();
    p.confirm(
        halves[1],
        &es,
        T,
        Order::SameTime,
        Some(&"y el mejor.".into()),
    )
    .unwrap();
    p.confirm(
        halves[0],
        &es,
        T,
        Order::SameTime,
        Some(&"El último,".into()),
    )
    .unwrap();
    p.confirm(
        look,
        &es,
        T,
        Order::SameTime,
        Some(&"Míralo, es rojo.".into()),
    )
    .unwrap();
    p.confirm(
        come,
        &es,
        T,
        Order::SameTime,
        Some(&"Entra y siéntate.".into()),
    )
    .unwrap();

    // the paragraph in the middle is as it was; the others are not
    let new = "Come in. Sit down. Be quiet please.\n\nLook at it. It is red.\n\nThe last one, and the best. Really.\n";
    let read = p
        .read_update(d, "a.txt", new.as_bytes(), None, &Choices::default())
        .unwrap();
    assert_eq!(read.sums(&es).cut_again, 2);
    assert_eq!(read.sums(&fr).cut_again, 0);
    p.update_document(&read, &Choices::default()).unwrap();
    p.check().unwrap();
    assert_eq!(
        told(&p, d, "es"),
        [
            "Come in.=",
            "Sit down.=",
            "Be quiet please.=",
            "Look at it. It is red.=Míralo, es rojo.*",
            "The last one, and the best.=El último, y el mejor.",
            "Really.="
        ]
    );
    let now = all(&p, d, "es");
    assert_eq!(now[3].id, look);
    for s in &now[..2] {
        let earlier = s.earlier.as_ref().unwrap();
        assert_eq!(earlier.source.spelled(), "Come in. Sit down.");
        assert_eq!(earlier.target.spelled(), "Entra y siéntate.");
    }
    assert_eq!(p.comments(now[0].id, &es).unwrap()[0].text, "Together");
    let history = p.history(now[0].id, &es).unwrap();
    assert!(history.iter().any(|e| e.what == "joined"));
    // the other language knows nothing of that
    assert_eq!(
        told(&p, d, "fr")[..5],
        [
            "Come in.=F0*",
            "Sit down.=F1*",
            "Be quiet please.=",
            "Look at it.=F3*",
            "It is red.=F4*"
        ]
    );
}

#[test]
fn a_table_whose_columns_moved() {
    let f = File::new("table");
    let mut p = new(&f, &["es", "fr"]);
    let old = "ID,English,Spanish\nstart,Start,Empezar\nquit,Quit,\nload,Load the game,Cargar\n";
    let d = add(&mut p, "a.csv", old);
    translate(&mut p, d, "es", 1, "Salir");
    assert_eq!(
        told(&p, d, "es"),
        ["Start=Empezar", "Quit=Salir*", "Load the game=Cargar"]
    );
    let new = "ID,Notes,English,French,Spanish\nquit,x,Quit,Quitter,\nstart,y,Start,Lancer,Otra\nload,,Load a game,,Cargar\nnew,,New,Nouveau,Nuevo\n";
    let read = p
        .read_update(d, "a.csv", new.as_bytes(), None, &Choices::default())
        .unwrap();
    assert!(read.is_ready());
    assert_eq!(read.findings.len(), 2, "{:?}", read.findings);
    p.update_document(&read, &Choices::default()).unwrap();
    p.check().unwrap();
    assert_eq!(
        told(&p, d, "es"),
        // the project's own stays; the file's comes where there is none
        [
            "Quit=Salir*",
            "Start=Empezar",
            "Load a game=Cargar",
            "New=Nuevo"
        ]
    );
    assert!(all(&p, d, "es")[2].source_changed());
    assert_eq!(
        told(&p, d, "fr"),
        [
            "Quit=Quitter",
            "Start=Lancer",
            "Load a game=",
            "New=Nouveau"
        ]
    );
    let out = p.export(d, &lang("es"), Unconfirmed::Translation).unwrap();
    assert!(
        String::from_utf8(out)
            .unwrap()
            .contains("quit,x,Quit,Quitter,Salir\n")
    );

    let read = p
        .read_update(
            d,
            "a.csv",
            b"ID,Text\nquit,Quit\n",
            None,
            &Choices::default(),
        )
        .unwrap();
    assert!(!read.is_ready());
    assert_eq!(
        p.update_document(&read, &Choices::default())
            .unwrap_err()
            .key,
        "update.not_ready"
    );
    let e = p
        .read_update(d, "a.txt", b"Quit", None, &Choices::default())
        .unwrap_err();
    assert_eq!(e.key, "update.format");
}

#[test]
fn the_header_of_a_po_is_not_lost() {
    let f = File::new("po");
    let mut p = new(&f, &["ru"]);
    let po = |date: &str, more: &str| {
        format!(
            "msgid \"\"\nmsgstr \"\"\n\"POT-Creation-Date: {date}\\n\"\n\"Language: en\\n\"\n\"Content-Type: text/plain; charset=UTF-8\\n\"\n\"Plural-Forms: nplurals=2; plural=(n != 1);\\n\"\n\n#: a.c\nmsgctxt \"menu\"\nmsgid \"Open\"\nmsgstr \"\"\n\nmsgid \"%d file\"\nmsgid_plural \"%d files\"\nmsgstr[0] \"\"\nmsgstr[1] \"\"\n{more}"
        )
    };
    let d = add(&mut p, "a.po", &po("2026-01-01", ""));
    let n = all(&p, d, "ru").len();
    for i in 0..n {
        let text = if i == 0 {
            "Language: ru\n".to_owned()
        } else {
            format!("T{i}")
        };
        translate(&mut p, d, "ru", i, &text);
    }
    update(
        &mut p,
        d,
        "a.po",
        &po("2026-02-02", "\nmsgid \"New\"\nmsgstr \"\"\n"),
        &Choices::default(),
    );
    let now = all(&p, d, "ru");
    assert_eq!(now.len(), n + 1);
    assert_eq!(now[0].target().unwrap().spelled(), "Language: ru\n");
    assert!(now[0].confirmed.iter().all(Option::is_none));
    assert!(
        now[1..n].iter().all(|s| s.confirmed[0].is_some()),
        "{:?}",
        told(&p, d, "ru")
    );
}

#[test]
fn views_lose_what_is_gone() {
    let f = File::new("views");
    let mut p = new(&f, &["es"]);
    let d = add(&mut p, "a.txt", OLD);
    let ids: Vec<i64> = all(&p, d, "es").iter().map(|s| s.id).collect();
    let conditions = omegaq_core::view::Conditions::default();
    p.add_view(&lang("es"), "All", &conditions, &ids, 10)
        .unwrap();
    let new = "Welcome to the game.\n\nOK\n\nTake the blue key.\n";
    update(&mut p, d, "a.txt", new, &Choices::default());
    let views = p.views(&lang("es")).unwrap();
    let now: Vec<i64> = all(&p, d, "es").iter().map(|s| s.id).collect();
    assert_eq!(views[0].segments, now);
}

/// Documents that change in every way, with work of every kind in them.
#[test]
fn whatever_changes_nothing_is_lost() {
    struct Dice(u64);
    impl Dice {
        fn roll(&mut self, n: usize) -> usize {
            self.0 = self
                .0
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1);
            usize::try_from(self.0 >> 33).unwrap() % n
        }
    }
    let f = File::new("dice");
    for seed in 0..40 {
        f.clean();
        let mut dice = Dice(seed);
        let sentence = |dice: &mut Dice| {
            const WORDS: [&str; 8] = ["red", "door", "key", "the", "takes", "old", "game", "king"];
            let n = 1 + dice.roll(5);
            let words: Vec<&str> = (0..n).map(|_| WORDS[dice.roll(8)]).collect();
            let mut text = words.join(" ");
            text[..1].make_ascii_uppercase();
            text + "."
        };
        let paragraph = |dice: &mut Dice| {
            let n = 1 + dice.roll(3);
            (0..n).map(|_| sentence(dice)).collect::<Vec<_>>().join(" ")
        };
        let mut texts: Vec<String> = (0..12).map(|_| paragraph(&mut dice)).collect();
        let file = |texts: &[String]| texts.join("\n\n") + "\n";
        let mut p = new(&f, &["es", "fr"]);
        let d = add(&mut p, "a.txt", &file(&texts));
        for round in 0..4 {
            for language in ["es", "fr"] {
                let l = lang(language);
                for i in 0..10 {
                    let segments = all(&p, d, language);
                    let s = &segments[dice.roll(segments.len())];
                    let text: Text = format!("{language} {round}.{i}").as_str().into();
                    match dice.roll(7) {
                        0 => drop(p.join(s.id, &l, T)),
                        1 => drop(p.split(s.id, &l, T, s.source.chars().len() / 2)),
                        2 => drop(p.keep_draft(s.id, &l, T, &text)),
                        3 => p.comment(s.id, &l, "c").unwrap(),
                        4 => drop(p.confirm(s.id, &l, R1, Order::SameTime, None)),
                        _ => drop(p.confirm(s.id, &l, T, Order::SameTime, Some(&text))),
                    }
                }
            }
            let comments = |p: &Project| -> usize {
                let of = ["es", "fr"].map(|l| p.all_comments(&lang(l)).unwrap());
                of.iter().flat_map(|m| m.values().map(Vec::len)).sum()
            };
            let (before, said) = (["es", "fr"].map(|l| told(&p, d, l)), comments(&p));
            for _ in 0..dice.roll(5) {
                let at = dice.roll(texts.len());
                match dice.roll(5) {
                    0 => texts.insert(at, paragraph(&mut dice)),
                    1 if texts.len() > 2 => drop(texts.remove(at)),
                    2 => texts[at] += &format!(" {}", sentence(&mut dice)),
                    3 => texts[at] = texts[at].replace("the", "a"),
                    _ => {
                        let to = dice.roll(texts.len());
                        texts.swap(at, to);
                    }
                }
            }
            let versions = p.versions(d).unwrap();
            let c = Choices {
                revision: dice.roll(3) == 0,
                takes: [Takes::All, Takes::Confirmed][dice.roll(2)],
                level: u8::try_from(dice.roll(4)).unwrap(),
                lock: false,
                by_names: false,
                keep_old: dice.roll(2) == 0,
                from: versions.get(dice.roll(8)).map(|v| v.id),
            };
            let new = file(&texts);
            let read = p.read_update(d, "a.txt", new.as_bytes(), None, &c).unwrap();
            let done = p.update_document(&read, &c).unwrap();
            p.check().unwrap();
            // the old one is as it was, and no comment is lost
            assert_eq!(
                ["es", "fr"].map(|l| told(&p, done.before, l)),
                before,
                "{seed}"
            );
            assert_eq!(comments(&p), said, "{seed}");
            // each language has all of the text, once
            for language in ["es", "fr"] {
                let segments = all(&p, d, language);
                let text: Vec<String> = segments.iter().map(|s| s.source.spelled()).collect();
                // somebody may have split it in the middle of a word
                let tight = |all: &[String]| all.concat().replace(' ', "");
                assert_eq!(tight(&text), tight(&texts), "{seed} {language}");
                let sums = read.sums(&lang(language));
                assert_eq!(
                    sums,
                    done.sums
                        .iter()
                        .find(|(l, _)| *l == lang(language))
                        .unwrap()
                        .1
                );
            }
            let out = p.export(d, &lang("es"), Unconfirmed::Source).unwrap();
            assert!(!out.is_empty());
        }
        // back to the first one, with what was in it
        let first = p.versions(d).unwrap().pop().unwrap().id;
        let was = told(&p, first, "fr");
        let c = Choices {
            from: Some(first),
            ..Choices::default()
        };
        let bytes = p.version_file(d, first).unwrap();
        let read = p.read_update(d, "a.txt", &bytes, None, &c).unwrap();
        p.update_document(&read, &c).unwrap();
        p.check().unwrap();
        let now = told(&p, d, "fr");
        for line in was.iter().filter(|l| l.ends_with('*')) {
            let source = line.split('=').next().unwrap();
            // those that somebody had joined or split are cut by the rules again
            if now.iter().any(|n| n.split('=').next() == Some(source)) {
                assert!(now.contains(line), "{seed}: {line} {now:#?}");
            }
        }
    }
}

/// Slices stay with their texts when a document gets a new version.
#[test]
fn slices_follow_their_texts() {
    use omegaq_core::project::slices::Measure;
    let f = File::new("slices");
    let mut p = new(&f, &["es"]);
    let lines = |all: &[&str]| all.join("\n\n") + "\n";
    let old = [
        "Alpha one is here.",
        "Alpha two is here.",
        "Alpha three is here.",
        "Beta one was there.",
        "Beta two was there.",
        "Beta three was there.",
        "Gamma one will come.",
        "Gamma two will come.",
        "Gamma three will come.",
    ];
    let d = add(&mut p, "a.txt", &lines(&old));
    let es = lang("es");
    let mut s = p.slicing(d, &es).unwrap();
    assert_eq!(s.parts.len(), 1);
    s.cut(3, Measure::Words);
    s.parts[1].people.insert("es".into(), "Ana".into());
    p.set_slicing(d, &s).unwrap();
    let first = |p: &Project| -> Vec<(String, String)> {
        let s = p.slicing(d, &es).unwrap();
        let all = all(p, d, "es");
        let of = |i: usize| all[s.numbers(i).0 - 1].source.spelled();
        (0..s.parts.len())
            .map(|i| (s.parts[i].name.clone(), of(i)))
            .collect()
    };
    let pair = |a: &str, b: &str| (a.to_owned(), b.to_owned());
    assert_eq!(
        first(&p),
        [pair("1", old[0]), pair("2", old[3]), pair("3", old[6])]
    );
    // something new at the start and at a border, the first of slice 2 gone, one of slice 3 far away
    let new = [
        "A new beginning.",
        "Gamma three will come.",
        old[0],
        old[1],
        old[2],
        "Something else entirely.",
        old[4],
        old[5],
        old[6],
        old[7],
    ];
    update(&mut p, d, "a.txt", &lines(&new), &Choices::default());
    p.check().unwrap();
    assert_eq!(
        first(&p),
        [pair("1", new[0]), pair("2", old[4]), pair("3", old[6])]
    );
    let s = p.slicing(d, &es).unwrap();
    assert_eq!(s.parts[1].people["es"], "Ana");
    // all of slice 2 goes: the others keep their names
    update(
        &mut p,
        d,
        "a.txt",
        &lines(&[old[0], old[1], old[6], old[7]]),
        &Choices::default(),
    );
    assert_eq!(first(&p), [pair("1", old[0]), pair("3", old[6])]);
    // joining and splitting do not touch them, and a document can be whole again
    let mut s = p.slicing(d, &es).unwrap();
    s.join(0);
    p.set_slicing(d, &s).unwrap();
    assert!(p.slices().unwrap().is_empty());
}
