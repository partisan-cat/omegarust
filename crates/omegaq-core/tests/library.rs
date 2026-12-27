// SPDX-License-Identifier: GPL-3.0-or-later
//! The library, and projects that are made from a template.
#![allow(clippy::unwrap_used)]

use std::path::PathBuf;

use omegaq_core::{
    Language,
    formats::{Mark, MarkKind},
    library::{About, Kind, Library, Making, Pretranslation, Template},
    project::{Details, Project},
    segmentation::{After, OwnRules, SplitRule},
    tm::Memory,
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
