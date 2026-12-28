// SPDX-License-Identifier: GPL-3.0-or-later
//! The library, and projects that are made from a template.
#![allow(clippy::unwrap_used)]

use std::{path::PathBuf, sync::atomic::AtomicBool};

use omegaq_core::{
    Language,
    formats::{Mark, MarkKind},
    library::{About, Deed, Kind, Library, Making, Pretranslation, Template, User},
    project::{Details, Project, lqa::Lqa},
    search::{Search, Wanted},
    segmentation::{After, OwnRules, SplitRule},
    terms::Base,
    tm::{Entry, Filter, Memory, Order, Place, Show, Within, tmx},
    workflow::{Role, Step},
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

fn lang(code: &str) -> Language {
    code.parse().unwrap()
}

fn names(library: &Library, kind: Kind) -> Vec<String> {
    let all = library.list(kind).unwrap().into_iter();
    all.map(|r| r.name).collect()
}

#[test]
fn tms_and_term_bases_of_the_library() {
    let f = Folder::new("shelf");
    let library = Library::new(f.0.join("Library"));
    // nothing is made until something goes in
    assert!(names(&library, Kind::Tm).is_empty() && !library.root().exists());
    let (en, es, fr) = (lang("en"), lang("es-AR"), lang("fr"));
    let about = About {
        client: "Zed".to_owned(),
        ..About::default()
    };
    let main = library.create(Kind::Tm, "Main: all", &en, &es, about);
    let main = main.unwrap();
    assert_eq!(
        (main.name.as_str(), main.about.client.as_str()),
        ("Main_ all", "Zed")
    );
    assert!(
        library
            .create(Kind::Tm, "MAIN_ ALL", &en, &es, About::default())
            .is_err()
    );
    assert!(main.fits(&en, &lang("es")) && !main.fits(&en, &fr));
    library
        .create(Kind::Terms, "Terms", &en, &fr, About::default())
        .unwrap();
    // put there by hand: a TM says for which languages it is, a term base does not
    Memory::create(
        &library.folder(Kind::Tm).join("By hand.omegatm"),
        "x",
        &en,
        &fr,
    )
    .unwrap();
    std::fs::write(library.folder(Kind::Terms).join("Old.csv"), "one,uno\n").unwrap();
    assert_eq!(names(&library, Kind::Tm), ["By hand", "Main_ all"]);
    assert_eq!(names(&library, Kind::Terms), ["Old", "Terms"]);
    let all = library.list(Kind::Tm).unwrap();
    assert!(all[0].fits(&en, &fr) && !all[0].fits(&en, &es));
    assert!(library.list(Kind::Terms).unwrap()[0].fits(&en, &es));
}

fn template() -> Template {
    let rule = SplitRule {
        split: false,
        after: After::Typed("P.A.N.I.C.".to_owned()),
    };
    Template {
        name: "Zed: games".to_owned(),
        details: Details {
            client: "Zed".to_owned(),
            ..Details::default()
        },
        source: "en".to_owned(),
        targets: vec!["es-AR".to_owned(), "fr".to_owned()],
        breaks_as_tags: true,
        cuts: OwnRules {
            rules: vec![rule],
            alone: false,
        },
        marks: vec![Mark {
            name: "own".to_owned(),
            pattern: "\\[\\w+\\]".to_owned(),
            kind: MarkKind::default(),
            on: true,
        }],
        terms: Making {
            new: true,
            pattern: "{client} terms".to_owned(),
        },
        use_tms: vec!["Main".to_owned(), "Gone".to_owned()],
        track_from: "reviewer1".to_owned(),
        open_to_earlier: true,
        lqa: Lqa {
            corrects: true,
            ..Lqa::default()
        },
        pretranslate: Some(Pretranslation::default()),
        ..Template::default()
    }
}

#[test]
fn a_project_in_several_languages_from_a_template() {
    let f = Folder::new("from-template");
    let library = Library::new(f.0.join("Library"));
    library.save_template(&template()).unwrap();
    let t = library.templates().unwrap().remove(0);
    assert_eq!(t, template());
    let (en, es) = (lang("en"), lang("es-AR"));
    library
        .create(Kind::Tm, "Main", &en, &es, About::default())
        .unwrap();
    // one of the name that the French one would get, for other languages
    library
        .create(Kind::Tm, "Game-TM-fr", &en, &es, About::default())
        .unwrap();

    let make = |name: &str| {
        let path = f.0.join(format!("{name}.omegaq"));
        let targets: Vec<Language> = t.targets.iter().map(|c| lang(c)).collect();
        let mut p = Project::create(&path, "Game", &en, &targets, "Ana").unwrap();
        let text = "Take [it]. This is P.A.N.I.C. Now go.";
        p.add_document("a.txt", text.as_bytes(), &t.options(), &t.cutting())
            .unwrap();
        let done = t.set_up(&mut p, &library).unwrap();
        (path, p, done)
    };
    let (path, p, done) = make("one");
    let segments = p.segments(1, &es).unwrap();
    assert_eq!(segments.len(), 2);
    assert_eq!(segments[0].source.tags().len(), 1);
    let made: Vec<(&str, bool)> = done
        .made
        .iter()
        .map(|m| (m.name.as_str(), m.was_there))
        .collect();
    // the pattern had no language in it, and each language has its own all the same
    assert_eq!(
        made,
        [
            ("Game-TM-es-AR", false),
            ("Zed terms-es-AR", false),
            ("Zed terms-fr", false)
        ]
    );
    let wrong: Vec<&str> = done.wrong.iter().map(|e| e.key).collect();
    assert_eq!(wrong, ["library.missing", "library.languages"]);
    // the new one is written, the one of the library is read; and it is for Spanish only
    let tms = p.memories(&es).unwrap();
    let writes: Vec<bool> = tms.iter().map(|a| a.writes).collect();
    assert_eq!(writes, [true, false]);
    assert!(p.memories(&lang("fr")).unwrap().is_empty());
    assert_eq!(p.term_bases(&lang("fr")).unwrap().len(), 1);
    assert!(p.tracks(Role::Works(Step::Reviewer1)) && !p.tracks(Role::Works(Step::Translator)));
    assert!(p.lqa().corrects);
    let of = library
        .find(Kind::Tm, "Game-TM-es-AR")
        .unwrap()
        .unwrap()
        .about;
    assert_eq!(
        (
            of.client.as_str(),
            of.project.as_str(),
            of.created_by.as_str()
        ),
        ("Zed", "Game", "Ana")
    );

    // what the project has makes the same template again; its own TMs are not in it, since another gets its own
    let again = Template::of(&p, &path, &library).unwrap();
    let wanted = Template {
        name: String::new(),
        terms: Making {
            new: true,
            pattern: "{project}-TB-{lang}".to_owned(),
        },
        use_tms: vec!["Main".to_owned()],
        pretranslate: None,
        ..template()
    };
    assert_eq!(again, wanted);
    drop(p);

    // a second one of the same name uses what is there
    let (_, _, done) = make("two");
    assert!(done.made.iter().all(|m| m.was_there));

    library.delete_template("Zed: games").unwrap();
    assert!(library.templates().unwrap().is_empty());
}

#[test]
fn a_library_that_uses_no_new_tm_writes_into_the_first() {
    let f = Folder::new("first");
    let library = Library::new(f.0.clone());
    let (en, es) = (lang("en"), lang("es"));
    for name in ["A", "B"] {
        library
            .create(Kind::Tm, name, &en, &es, About::default())
            .unwrap();
    }
    let none = |t: Making| Making { new: false, ..t };
    let base = Template::default();
    let t = Template {
        tms: none(base.tms.clone()),
        terms: none(base.terms.clone()),
        use_tms: vec!["A".to_owned(), "B".to_owned()],
        ..base
    };
    let mut p = Project::create(
        &f.0.join("p.omegaq"),
        "P",
        &en,
        std::slice::from_ref(&es),
        "Ana",
    )
    .unwrap();
    t.set_up(&mut p, &library).unwrap();
    let writes: Vec<bool> = p.memories(&es).unwrap().iter().map(|a| a.writes).collect();
    assert_eq!(writes, [true, false]);
    assert!(p.term_bases(&es).unwrap().is_empty());
}

fn entry(source: &str, target: &str, by: &str, at: i64) -> Entry {
    Entry {
        source: source.into(),
        target: target.into(),
        created_by: by.to_owned(),
        created_at: at,
        changed_by: by.to_owned(),
        changed_at: at,
        ..Entry::default()
    }
}

#[test]
fn what_happens_to_a_tm_of_the_library() {
    let f = Folder::new("keeping");
    let library = Library::new(f.0.join("Library"));
    let (en, es) = (lang("en"), lang("es"));
    let about = About {
        created_by: "Ana".to_owned(),
        ..About::default()
    };
    let main = library.create(Kind::Tm, "Main", &en, &es, about).unwrap();
    let file = f.0.join("p.omegaq");
    let mut p = Project::create(&file, "P", &en, std::slice::from_ref(&es), "Ana").unwrap();
    p.attach(&es, &main.path, true).unwrap();
    library
        .save_template(&Template {
            name: "T".to_owned(),
            use_tms: vec!["Main".to_owned()],
            ..Template::default()
        })
        .unwrap();
    let closed = [file.clone(), f.0.join("gone.omegaq")];
    // open here, so that it says itself what it uses
    assert!(library.users(&main, &closed[..1]).len() == 1);
    assert_eq!(
        p.uses(&file, Kind::Tm, &main.path).unwrap(),
        std::slice::from_ref(&es)
    );
    drop(p);
    let users = library.users(&main, &closed);
    assert_eq!(
        users,
        [
            User::Project {
                path: file.clone(),
                languages: vec![es.clone()]
            },
            User::Template("T".to_owned())
        ]
    );
    let mut tm = Memory::open(&main.path).unwrap();
    tm.add(&entry("One", "Uno", "Ana", 5)).unwrap();
    library.keep(&main).unwrap();
    tm.add(&entry("Two", "Dos", "Ana", 6)).unwrap();
    // it is open here
    let busy = library.rename(&main, "Big", "Bob", &closed);
    assert_eq!(busy.unwrap_err().key, "tm.in_use");
    drop(tm);
    let big = library.rename(&main, "Big", "Bob", &closed).unwrap();
    assert!(!main.path.exists() && big.path.is_file());
    let p = Project::open(&file, "Ana").unwrap();
    assert_eq!(p.memories(&es).unwrap()[0].path, big.path);
    p.resource_moved(&file, Kind::Tm, &big.path, &main.path)
        .unwrap();
    assert_eq!(p.memories(&es).unwrap()[0].path, main.path);
    p.resource_moved(&file, Kind::Tm, &main.path, &big.path)
        .unwrap();
    drop(p);
    let main = library.rename(&big, "Main", "Bob", &closed).unwrap();
    let big = library.rename(&main, "Big", "Bob", &closed).unwrap();
    assert_eq!(library.users(&big, &closed).len(), 2);
    assert_eq!(library.templates().unwrap()[0].use_tms, ["Big"]);
    assert_eq!(names(&library, Kind::Tm), ["Big"]);

    let versions = library.versions(&big).unwrap();
    assert_eq!(versions.len(), 1);
    library.restore(&big, &versions[0], "Bob").unwrap();
    let tm = Memory::open(&big.path).unwrap();
    assert_eq!((tm.len().unwrap(), tm.name()), (1, "Big"));
    drop(tm);
    assert_eq!(library.versions(&big).unwrap().len(), 2);

    let copy = library.copy(&big, "Copy", "Bob").unwrap();
    assert!(library.copy(&big, "copy", "Bob").is_err());
    assert_eq!(copy.about.source, "en");
    library.delete(&big, "Bob").unwrap();
    assert_eq!(names(&library, Kind::Tm), ["Copy"]);
    let gone = library.deleted(Kind::Tm).unwrap();
    assert!(library.delete_for_good(&copy).is_err());
    let back = library.put_back(&gone[0], "Ana").unwrap();
    assert_eq!(back.path, big.path);
    let deeds: Vec<Deed> = library
        .history(&back)
        .unwrap()
        .iter()
        .map(|e| e.deed)
        .collect();
    use Deed::{Created, Deleted, PutBack, Renamed, Restored};
    assert_eq!(
        deeds,
        [
            PutBack, Deleted, Restored, Renamed, Renamed, Renamed, Created
        ]
    );
    library.delete(&back, "Ana").unwrap();
    let gone = library.deleted(Kind::Tm).unwrap();
    library.delete_for_good(&gone[0]).unwrap();
    assert!(library.deleted(Kind::Tm).unwrap().is_empty());
    for _ in 0..12 {
        library.keep(&copy).unwrap();
    }
    assert_eq!(library.versions(&copy).unwrap().len(), 10);
}

#[test]
fn a_term_base_is_brought_in_as_it_is() {
    let f = Folder::new("bring");
    let library = Library::new(f.0.join("Library"));
    let file = f.0.join("client.csv");
    std::fs::write(&file, "sword,espada\n").unwrap();
    let r = library.bring(Kind::Terms, &file, "Client", "Ana").unwrap();
    assert!(r.path.ends_with("terms/Client.csv"));
    assert!(library.bring(Kind::Tm, &file, "x", "Ana").is_err());
    let r = library.rename(&r, "Other", "Ana", &[]).unwrap();
    let base = Base::open(&r.path, &lang("en"), &lang("es")).unwrap();
    assert!(base.has("sword", "espada"));
    assert!(library.rename(&r, " ", "Ana", &[]).is_err());
}

#[test]
fn the_entries_of_a_tm_as_a_list() {
    let (en, es) = (lang("en"), lang("es"));
    let mut tm = Memory::temporary(&en, &es).unwrap();
    let named = |name: &str, e: Entry| {
        let mut e = e;
        name.clone_into(&mut e.context.name);
        "a.po".clone_into(&mut e.document);
        e
    };
    let ids: Vec<i64> = [
        entry("Open the door", "Abrir la puerta", "Ana", 100),
        named("menu.open", entry("Open", "Abrir", "Bob", 300)),
        named("door.open", entry("Open", "Abrir", "Ana", 400)),
        named("shop.open", entry("Open", "Abierto", "Ana", 200)),
        entry("OK", "OK", "Ana", 0),
        entry("Close", " ", "Ana", 50),
    ]
    .iter()
    .map(|e| tm.add(e).unwrap())
    .collect();
    let go = AtomicBool::new(false);
    let list = |tm: &Memory, f: Filter| -> Vec<usize> {
        let all = tm.list(&f, &go).unwrap().into_iter();
        all.map(|l| ids.iter().position(|&i| i == l.id).unwrap())
            .collect()
    };
    let with = |change: &dyn Fn(&mut Filter)| {
        let mut f = Filter::default();
        change(&mut f);
        f
    };
    assert_eq!(list(&tm, Filter::default()), [0, 1, 2, 3, 4, 5]);
    assert_eq!(list(&tm, with(&|f| f.words = "ABRIR".into())), [0, 1, 2]);
    let place = |place| {
        with(&|f| {
            f.words = "open".into();
            f.place = place;
        })
    };
    assert_eq!(list(&tm, place(Place::Name)), [1, 2, 3]);
    assert!(list(&tm, place(Place::Target)).is_empty());
    let bob = with(&|f| f.person = Some("Bob".into()));
    assert_eq!(list(&tm, bob), [1]);
    assert!(list(&tm, with(&|f| f.person = Some("Eve".into()))).is_empty());
    let days = with(&|f| (f.from, f.before) = (Some(100), Some(400)));
    assert_eq!(list(&tm, days), [0, 1, 3]);
    let order = |order| with(&|f| f.order = order);
    assert_eq!(list(&tm, order(Order::Newest)), [2, 1, 3, 0, 5, 4]);
    assert_eq!(list(&tm, order(Order::Source))[..2], [5, 4]);
    let show = |show| with(&|f| f.show = show);
    assert_eq!(list(&tm, show(Show::Duplicates)), [2, 1]);
    assert_eq!(list(&tm, show(Show::Different)), [2, 1, 3]);
    assert_eq!(list(&tm, show(Show::Same)), [4]);
    assert_eq!(list(&tm, show(Show::Empty)), [5]);
    assert_eq!(
        tm.people_and_documents().unwrap(),
        [
            vec!["Ana".to_owned(), "Bob".to_owned()],
            vec!["a.po".to_owned()]
        ]
    );

    // the source of one changes; the others with the old one stay
    tm.change(ids[1], &"Open now".into(), &"Abrir ya".into(), "Eve", 900)
        .unwrap();
    let e = tm.get(ids[1]).unwrap().unwrap().entry;
    assert_eq!(
        (e.context.name.as_str(), e.created_by.as_str()),
        ("menu.open", "Bob")
    );
    assert_eq!((e.changed_by.as_str(), e.changed_at), ("Eve", 900));
    let mut find = |s: &str| {
        let all = tm.find(
            &s.into(),
            &omegaq_core::tm::Context::default(),
            100,
            9,
            &|_| true,
        );
        all.unwrap().len()
    };
    assert_eq!((find("Open now"), find("Open")), (1, 2));
    assert!(
        tm.change(ids[1], &"".into(), &"x".into(), "Eve", 1)
            .is_err()
    );
    let mut out = Vec::new();
    assert_eq!(tmx::export_some(&tm, &ids[2..4], &mut out).unwrap(), 2);
    let (from, to) = tmx::languages(&*out).unwrap();
    assert_eq!((from.as_str(), to), ("en", vec!["es".to_owned()]));
    assert!(tmx::languages(&b"<a/>"[..]).is_err());
    assert!(String::from_utf8(out).unwrap().contains("Abierto"));
    tm.remove_all(&ids[1..]).unwrap();
    assert_eq!(tm.len().unwrap(), 1);
    assert_eq!(
        tm.change(ids[1], &"a".into(), &"b".into(), "Eve", 1)
            .unwrap_err()
            .key,
        "tm.entry_gone"
    );
}

#[test]
fn words_are_replaced_in_a_tm() {
    let (en, es) = (lang("en"), lang("es"));
    let mut tm = Memory::temporary(&en, &es).unwrap();
    let mut add = |name: &str, source: &str, target: &str| {
        let mut e = entry(source, target, "Ana", 100);
        name.clone_into(&mut e.context.name);
        tm.add(&e).unwrap()
    };
    let ids = [
        add("menu.PS.save", "Save the game", "Guardar la partida"),
        add("menu.XBOX.save", "Save the game", "Guardar partida"),
        add("menu.quit", "Quit", "Salir"),
        add("odd", "Partida", "partida"),
    ];
    let search = |find: &str, replace: &str| {
        Search::new(&Wanted {
            find: find.into(),
            replace: replace.into(),
            ..Wanted::default()
        })
        .unwrap()
    };
    let go = AtomicBool::new(false);
    let game = search("partida", "juego");
    let find = |tm: &Memory, search: &Search, name: &str, source: bool, most: usize| {
        let within = Within {
            source,
            name: name.into(),
        };
        let (all, more) = tm.places(search, &within, most, &go).unwrap();
        (all.iter().map(|p| p.id).collect::<Vec<_>>(), more)
    };
    let all = [ids[0], ids[1], ids[3]];
    assert_eq!(find(&tm, &game, "", false, 9), (all.to_vec(), false));
    assert_eq!(find(&tm, &game, "", false, 2), (all[..2].to_vec(), true));
    assert_eq!(find(&tm, &game, "xbox", false, 9), (vec![ids[1]], false));
    assert_eq!(find(&tm, &game, "", true, 9), (vec![ids[3]], false));

    assert_eq!(
        tm.replace_words(&ids[1..], &game, false, "Eva", 200)
            .unwrap(),
        2
    );
    let get = |tm: &Memory, i: usize| tm.get(ids[i]).unwrap().unwrap().entry;
    let e = get(&tm, 1);
    assert_eq!((e.target.chars(), &*e.changed_by), ("Guardar juego", "Eva"));
    assert_eq!(get(&tm, 0).target.chars(), "Guardar la partida");
    assert_eq!(get(&tm, 2).changed_by, "Ana");
    // the other entry with the same source keeps it
    let save = search("save", "Store");
    assert_eq!(
        tm.replace_words(&ids[..1], &save, true, "Eva", 300)
            .unwrap(),
        1
    );
    assert_eq!(get(&tm, 0).source.chars(), "Store the game");
    assert_eq!(get(&tm, 1).source.chars(), "Save the game");
    // nobody wants an entry without a text
    let gone = search("salir", "");
    assert_eq!(tm.replace_words(&ids, &gone, false, "Eva", 400).unwrap(), 0);
}
