// SPDX-License-Identifier: GPL-3.0-or-later
//! A project from beginning to end: documents in, work on the segments, documents out.
#![allow(clippy::unwrap_used)]

use std::{
    collections::{HashMap, HashSet},
    io::{BufRead as _, BufReader},
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

use omegaq_core::{
    Language, Text,
    filter::{Filter, Known, Order as SortOrder},
    formats::{Mark, Options},
    limits::{From, Gives, LimitRule, Limits},
    project::{
        Cutting, Origin, Overwrite, Project, Segment, Severity, Taken, Unconfirmed, lqa::Found,
    },
    pseudo::Pseudo,
    review::{self, Kind},
    tm::Fill,
    view::Conditions,
    workflow::{Order, Role, Step},
};

const T: Role = Role::Works(Step::Translator);
const R1: Role = Role::Works(Step::Reviewer1);
const R2: Role = Role::Works(Step::Reviewer2);

const PO: &str = "msgid \"\"\nmsgstr \"Language: es\\n\"\n\nmsgid \"One. Two. Three.\"\nmsgstr \"Uno. Dos. Tres.\"\n\n\
                  msgid \"Yes. No.\"\nmsgstr \"Sí, y además no\"\n\n#, fuzzy\nmsgid \"Guess\"\nmsgstr \"Conjetura\"\n\n\
                  msgid \"  Copy %s now. Or not.\\n\"\nmsgstr \"\"\n";

/// A folder that goes away with the test.
struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Self {
        let path = std::env::temp_dir().join(format!("omegaq-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).unwrap();
        Self(path)
    }

    fn project(&self) -> PathBuf {
        self.0.join("test.omegaq")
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

fn new(path: &Path, targets: &[&str]) -> Project {
    let targets: Vec<Language> = targets.iter().map(|t| lang(t)).collect();
    Project::create(path, "Test", &lang("en"), &targets, "Ana").unwrap()
}

/// Id, source and target of each segment.
fn list(p: &Project, language: &str) -> Vec<(i64, String, String)> {
    p.segments(1, &lang(language))
        .unwrap()
        .iter()
        .map(|s| {
            let target = s.target().map(Text::spelled).unwrap_or_default();
            (s.id, s.source.spelled(), target)
        })
        .collect()
}

fn id(p: &Project, language: &str, source: &str) -> i64 {
    list(p, language).iter().find(|s| s.1 == source).unwrap().0
}

fn exported(p: &Project, language: &str) -> String {
    exported_as(p, language, Unconfirmed::Translation)
}

fn exported_as(p: &Project, language: &str, unconfirmed: Unconfirmed) -> String {
    let bytes = p.export(1, &lang(language), unconfirmed).unwrap();
    String::from_utf8(bytes).unwrap()
}

fn add(p: &mut Project, name: &str, text: &str) {
    p.add_document(
        name,
        text.as_bytes(),
        &Options::default(),
        &Cutting::Sentences,
    )
    .unwrap();
}

#[test]
fn the_files_translations_go_to_their_sentences() {
    let f = Folder::new("placed");
    let mut p = new(&f.project(), &["es-AR"]);
    add(&mut p, "a.po", PO);
    let es = lang("es-AR");
    let s = p.segments(1, &es).unwrap();
    let get = |i: usize| s[i].translation.as_ref().map(Text::chars);
    assert_eq!(
        [get(1), get(2), get(3)],
        [Some("Uno."), Some("Dos."), Some("Tres.")]
    );
    assert_eq!(s[1].origin, Some(Origin::File));
    // two sentences and one: nobody can tell which is whose, but it is not lost
    assert_eq!([get(4), get(5)], [None, None]);
    let whole = p.file_translation(s[4].unit, &es).unwrap().unwrap();
    assert_eq!(whole.chars(), "Sí, y además no");
    // a guess is a draft
    assert_eq!(
        (get(6), s[6].draft.as_ref().map(Text::chars)),
        (None, Some("Conjetura"))
    );
    assert_eq!(exported(&p, "es-AR"), PO);
}

#[test]
fn a_changed_paragraph_is_written_whole() {
    let f = Folder::new("written");
    let mut p = new(&f.project(), &["es-AR"]);
    add(&mut p, "a.po", PO);
    let es = lang("es-AR");
    let two = id(&p, "es-AR", "Two.");
    p.confirm(two, &es, T, Order::SameTime, Some(&"Son dos.".into()))
        .unwrap();
    let copy = id(&p, "es-AR", "Copy %s now.");
    let source = p.segment(copy, &es).unwrap().source;
    p.confirm(
        copy,
        &es,
        T,
        Order::SameTime,
        Some(&Text::from_spelled("Copie %s ya.", &source)),
    )
    .unwrap();
    let guess = id(&p, "es-AR", "Guess");
    p.confirm(guess, &es, T, Order::SameTime, None).unwrap();
    let expected = PO
        .replace("Uno. Dos. Tres.", "Uno. Son dos. Tres.")
        .replace("#, fuzzy\n", "")
        // half translated: the program must not use it as it is
        .replace("msgid \"  Copy", "#, fuzzy\nmsgid \"  Copy")
        .replace("msgstr \"\"\n", "msgstr \"  Copie %s ya. Or not.\\n\"\n")
        .replace(
            "Language: es\\n\"",
            "\"\n\"Language: es_AR\\n\"\n\"Plural-Forms: nplurals=2; plural=(n != 1);\\n\"",
        );
    assert_eq!(exported(&p, "es-AR"), expected);

    // a draft goes out as it is seen, or not at all
    p.keep_draft(two, &es, T, &"Borrador".into()).unwrap();
    assert_eq!(
        p.segment(two, &es).unwrap().target().unwrap().chars(),
        "Borrador"
    );
    assert_eq!(
        exported(&p, "es-AR"),
        expected.replace("Son dos.", "Borrador")
    );
    assert_eq!(exported_as(&p, "es-AR", Unconfirmed::Source), expected);
    // the same text again takes the draft away
    p.keep_draft(two, &es, T, &"Son dos.".into()).unwrap();
    assert_eq!(p.segment(two, &es).unwrap().draft, None);
}

#[test]
fn a_translation_taken_out_is_taken_out_of_the_file() {
    let f = Folder::new("taken");
    let mut p = new(&f.project(), &["es"]);
    add(&mut p, "a.po", "msgid \"a\"\nmsgstr \"b\"\n");
    let es = lang("es");
    p.register(1, &es, T, None, Origin::Typed).unwrap();
    assert_eq!(exported(&p, "es"), "msgid \"a\"\nmsgstr \"\"\n");
}

#[test]
fn confirmations_follow_the_roles() {
    let f = Folder::new("roles");
    let mut p = new(&f.project(), &["es"]);
    add(&mut p, "a.po", "msgid \"a\"\nmsgstr \"\"\n");
    let es = lang("es");
    let text = |s: &str| Some(Text::from(s));
    let order = Order::SameTime;
    assert_eq!(
        p.confirm(1, &es, T, order, None).unwrap_err().key,
        "segment.empty"
    );
    assert_eq!(
        p.confirm(1, &es, Role::Lqa, order, text("x").as_ref())
            .unwrap_err()
            .key,
        "workflow.lqa"
    );
    let e = p
        .confirm(1, &es, R1, Order::InTurn, text("x").as_ref())
        .unwrap_err();
    assert_eq!(
        e.to_string(),
        "Waiting for the translator to confirm first."
    );
    p.confirm(1, &es, T, order, text("x").as_ref()).unwrap();
    p.confirm(1, &es, R1, order, None).unwrap();
    let s = p.segment(1, &es).unwrap();
    assert_eq!(s.confirmed[0].as_ref().unwrap().by, "Ana");
    assert!(s.confirmed[1].is_some());
    assert_eq!(
        p.keep_draft(1, &es, T, &"y".into()).unwrap_err().key,
        "workflow.later"
    );
    // the reviewer changes the text: the translator's confirmation stays
    p.confirm(1, &es, R1, order, text("z").as_ref()).unwrap();
    let has = |p: &Project| p.segment(1, &es).unwrap().confirmed.map(|c| c.is_some());
    assert_eq!(has(&p), [true, true, false]);
    p.take_back(1, &es, R1).unwrap();
    assert_eq!(has(&p), [true, false, false]);
    p.register(1, &es, T, text("w").as_ref(), Origin::Typed)
        .unwrap();
    assert_eq!(has(&p), [false; 3]);

    p.set_locked(1, &es, true).unwrap();
    assert_eq!(
        p.keep_draft(1, &es, R2, &"y".into()).unwrap_err().key,
        "segment.locked"
    );
    p.comment(1, &es, "Why?").unwrap();
    assert_eq!(p.all_comments(&es).unwrap()[&1], ["Why?"]);
    let found = Found {
        category: "Accuracy".to_owned(),
        severity: Severity::Major,
        note: "wrong".to_owned(),
        proposal: None,
    };
    p.record_lqa(1, &es, Role::Lqa, &found).unwrap();
    assert_eq!(p.comments(1, &es).unwrap()[0].text, "Why?");
    assert_eq!(p.lqa_errors(1, &es).unwrap()[0].severity, Severity::Major);
    let what: Vec<String> = p
        .history(1, &es)
        .unwrap()
        .into_iter()
        .map(|e| e.what)
        .collect();
    assert_eq!(
        what,
        [
            "confirmed",
            "confirmed",
            "confirmed",
            "reopened",
            "text",
            "locked"
        ]
    );
}

#[test]
fn joined_and_split_in_one_language_only() {
    let f = Folder::new("cuts");
    let mut p = new(&f.project(), &["es", "fr"]);
    add(&mut p, "a.po", PO);
    let (es, fr) = (lang("es"), lang("fr"));
    let before = list(&p, "fr");
    let (one, two, three) = (
        id(&p, "es", "One."),
        id(&p, "es", "Two."),
        id(&p, "es", "Three."),
    );
    p.confirm(one, &es, T, Order::SameTime, None).unwrap();
    p.confirm(two, &es, T, Order::SameTime, None).unwrap();
    p.comment(two, &es, "Note").unwrap();

    let joined = p.join(one, &es, R1).unwrap();
    let s = p.segment(joined, &es).unwrap();
    assert_eq!(
        (s.source.chars(), s.translation.as_ref().unwrap().chars()),
        ("One. Two.", "Uno. Dos.")
    );
    assert!(s.confirmed[0].is_some() && s.starts);
    assert_eq!(p.comments(joined, &es).unwrap().len(), 1);
    // the one beside is the same one, and French is as it was
    assert_eq!(id(&p, "es", "Three."), three);
    assert_eq!(list(&p, "fr"), before);
    assert_eq!(p.segment(one, &es).unwrap_err().key, "segment.missing");
    assert_eq!(p.join(three, &es, T).unwrap_err().key, "cut.last");
    assert_eq!(exported(&p, "es"), PO);

    let [a, b] = p.split(joined, &es, T, "One. T".len()).unwrap();
    let s = list(&p, "es");
    assert!(s.contains(&(a, "One. T".into(), "Uno. Dos.".into())));
    assert!(s.contains(&(b, "wo.".into(), String::new())));
    assert_eq!(p.segment(a, &es).unwrap().confirmed, [None, None, None]);
    assert_eq!(p.split(b, &es, T, 0).unwrap_err().key, "cut.empty");
    assert_eq!(p.split(b, &es, T, 999).unwrap_err().key, "cut.empty");
    // its history goes back to before the join
    let what: Vec<String> = p
        .history(a, &es)
        .unwrap()
        .into_iter()
        .map(|e| e.what)
        .collect();
    assert_eq!(what, ["confirmed", "confirmed", "joined", "split"]);
    assert!(p.history(a, &fr).unwrap().is_empty());
    p.check().unwrap();

    // it is all there when the project is opened again
    drop(p);
    let p = Project::open(&f.project(), "Ben").unwrap();
    assert_eq!(list(&p, "es"), s);
}

#[test]
fn each_document_is_cut_its_own_way() {
    let f = Folder::new("rules");
    let mut p = new(&f.project(), &["es"]);
    let po = "msgid \"One. Two; three.\"\nmsgstr \"\"\n";
    let srx = "<srx><body><languagerules><languagerule languagerulename='x'><rule break='yes'><beforebreak>;</beforebreak>\
               <afterbreak>\\s</afterbreak></rule></languagerule></languagerules><maprules><languagemap \
               languagepattern='.*' languagerulename='x'/></maprules></body></srx>";
    let own = Cutting::Rules {
        name: "semicolons".into(),
        srx: srx.into(),
    };
    let mut count = |name: &str, cutting: &Cutting| {
        p.add_document(name, po.as_bytes(), &Options::default(), cutting)
            .map(|a| (a.units, a.segments))
    };
    assert_eq!(count("a.po", &Cutting::Sentences), Ok((1, 2)));
    assert_eq!(count("b.po", &Cutting::Paragraphs), Ok((1, 1)));
    assert_eq!(count("c.po", &own), Ok((1, 2)));
    assert_eq!(count("a.po", &own).unwrap_err().key, "document.twice");
    let other = Cutting::Rules {
        name: "semicolons".into(),
        srx: srx.replace(';', ","),
    };
    assert_eq!(count("d.po", &other).unwrap_err().key, "rules.twice");
    assert_eq!(count("d.exe", &own).unwrap_err().key, "document.format");
    assert_eq!(count("d.xlf", &own).unwrap_err().key, "xliff.wrong");
    assert_eq!(p.documents().unwrap().len(), 3);
}

#[test]
fn each_language_has_its_plural_forms() {
    let f = Folder::new("plurals");
    let mut p = new(&f.project(), &["ar", "es", "ja"]);
    add(
        &mut p,
        "a.po",
        "msgid \"%d file\"\nmsgid_plural \"%d files\"\nmsgstr[0] \"\"\nmsgstr[1] \"\"\n",
    );
    assert_eq!(["ar", "es", "ja"].map(|l| list(&p, l).len()), [6, 2, 1]);
}

#[test]
fn a_file_that_was_cut_stays_cut_as_it_is() {
    let f = Folder::new("precut");
    let mut p = new(&f.project(), &["es"]);
    let xlf = "<xliff version='1.2'><file original='a' target-language='es'><trans-unit id='1'><source>A. B. C.</source>\
               <seg-source><mrk mtype='seg' mid='1'>A. B.</mrk> <mrk mtype='seg' mid='2'>C.</mrk></seg-source><target>\
               <mrk mtype='seg' mid='1'>Á. Be.</mrk> <mrk mtype='seg' mid='2'></mrk></target></trans-unit></file></xliff>";
    add(&mut p, "a.xlf", xlf);
    let es = lang("es");
    assert_eq!(list(&p, "es").len(), 2);
    assert_eq!(p.join(1, &es, T).unwrap_err().key, "cut.by_file");
    assert_eq!(p.split(1, &es, T, 2).unwrap_err().key, "cut.by_file");
    assert_eq!(exported(&p, "es"), xlf);
    p.confirm(2, &es, T, Order::SameTime, Some(&"Ce.".into()))
        .unwrap();
    assert!(exported(&p, "es").contains(
        "<target><mrk mtype=\"seg\" mid=\"1\">Á. Be.</mrk> <mrk mtype=\"seg\" mid=\"2\">Ce.</mrk></target>"
    ));
}

#[test]
fn only_projects_are_opened_and_by_one_program() {
    let f = Folder::new("open");
    let path = f.project();
    let open = |path: &Path| Project::open(path, "Ana").map(|_| ()).unwrap_err().key;
    assert_eq!(open(&path), "project.missing");
    std::fs::write(
        &path,
        "hello, this is only a text file, and long enough to be looked at as something",
    )
    .unwrap();
    assert_eq!(open(&path), "project.not_one");
    let e = Project::create(&path, "T", &lang("en"), &[lang("es")], "Ana").unwrap_err();
    assert_eq!(e.key, "project.exists");
    let path = f.0.join("b.omegaq");
    let e = Project::create(&path, "T", &lang("en"), &[lang("en")], "Ana").unwrap_err();
    assert_eq!(e.key, "project.same_language");
    assert!(!path.exists());
    let first = new(&path, &["es"]);
    assert_eq!(open(&path), "project.open_elsewhere");
    drop(first);
    let p = Project::open(&path, "Ana").unwrap();
    assert_eq!(p.name(), "Test");
    assert_eq!(p.targets().collect::<Vec<_>>(), [&lang("es")]);
    p.settle().unwrap();
    let journal = std::fs::metadata(f.0.join("b.omegaq-wal")).map_or(0, |m| m.len());
    assert_eq!(journal, 0);
    // nothing is left beside the project
    drop(p);
    let names: Vec<_> = std::fs::read_dir(&f.0)
        .unwrap()
        .map(|e| e.unwrap().file_name())
        .collect();
    assert_eq!(names.len(), 2, "{names:?}");
}

/// What "Replace all" does, and what somebody types after it, are two changes.
#[test]
fn many_drafts_and_then_one() {
    let f = Folder::new("undo-drafts");
    let mut p = new(&f.project(), &["es"]);
    add(&mut p, "a.po", PO);
    let es = lang("es");
    let (one, guess) = (id(&p, "es", "One."), id(&p, "es", "Guess"));
    let old = p.segment(guess, &es).unwrap().target().cloned().unwrap();
    let draft = |p: &Project, id| p.segment(id, &es).unwrap().draft;
    let start = (draft(&p, one), draft(&p, guess));
    let new = Text::from("Nuevo");
    p.keep_drafts(&es, T, [(one, &new), (guess, &new)]).unwrap();
    // it is typed back by hand in one of them
    p.keep_draft(guess, &es, T, &old).unwrap();
    assert_eq!(draft(&p, guess), start.1);
    p.undo().unwrap();
    assert_eq!(draft(&p, guess).as_ref(), Some(&new));
    p.undo().unwrap();
    assert_eq!((draft(&p, one), draft(&p, guess)), start);
    assert_eq!(p.undo().unwrap(), None);
}

#[test]
fn what_was_done_is_undone() {
    let f = Folder::new("undo");
    let mut p = new(&f.project(), &["es", "fr"]);
    add(&mut p, "a.po", PO);
    let es = lang("es");
    let now = |p: &Project| {
        let s = p.segments(1, &es).unwrap();
        s.into_iter()
            .map(|s| (s.id, s.translation, s.draft, s.confirmed, s.locked))
            .collect::<Vec<_>>()
    };
    let start = now(&p);
    assert!(!p.can_undo());
    let one = id(&p, "es", "One.");
    let guess = id(&p, "es", "Guess");
    p.confirm(guess, &es, T, Order::SameTime, None).unwrap();
    p.comment(one, &es, "Note").unwrap();
    let confirmed = now(&p);
    let joined = p.join(one, &es, T).unwrap();
    p.split(joined, &es, T, 6).unwrap();
    assert_eq!(p.undo().unwrap(), Some(joined));
    assert_eq!(p.comments(joined, &es).unwrap().len(), 1);
    assert_eq!(p.undo().unwrap(), Some(one));
    assert_eq!(now(&p), confirmed);
    assert_eq!(p.comments(one, &es).unwrap().len(), 1);
    p.undo().unwrap();
    assert_eq!(now(&p), start);
    assert_eq!(p.undo().unwrap(), None);

    // many as one: all or nothing
    let ids: Vec<i64> = start
        .iter()
        .filter(|s| s.1.is_some())
        .map(|s| s.0)
        .collect();
    p.together(|p| {
        for id in &ids {
            p.confirm(*id, &es, T, Order::SameTime, None)?;
            p.set_locked(*id, &es, true)?;
        }
        Ok(())
    })
    .unwrap();
    assert!(now(&p).iter().filter(|s| s.4).count() == ids.len());
    let e = p.together(|p| {
        p.set_locked(guess, &es, true)?;
        p.confirm(ids[0], &es, T, Order::SameTime, None)
    });
    assert_eq!(e.unwrap_err().key, "segment.locked");
    assert!(!p.segment(guess, &es).unwrap().locked);
    p.undo().unwrap();
    assert_eq!(now(&p), start);
    assert_eq!(exported(&p, "es"), PO);
    p.check().unwrap();
}

#[test]
fn the_header_says_how_many_plural_forms_there_are() {
    let f = Folder::new("header");
    let mut p = new(&f.project(), &["es"]);
    let po = "msgid \"\"\nmsgstr \"\"\n\"Title. And more. Language: en\\n\"\n\"Language: en\\n\"\n\
              \"Plural-Forms: nplurals=2; plural=(n != 1);\\n\"\n\nmsgid \"%d a\"\nmsgid_plural \"%d b\"\nmsgstr[0] \"\"\n\
              msgstr[1] \"\"\n";
    add(&mut p, "a.po", po);
    let es = lang("es");
    // the header is one segment, sentences or not
    assert_eq!(list(&p, "es").len(), 3);
    let typed = "Título.\nLanguage: es\nPlural-Forms: nplurals=3; plural=x;";
    p.confirm(1, &es, T, Order::SameTime, Some(&typed.into()))
        .unwrap();
    assert_eq!(list(&p, "es").len(), 4);
    assert!(exported(&p, "es").contains("nplurals=3; plural=x;\\n\"\n\nmsgid"));
    assert!(exported(&p, "es").ends_with("msgstr[2] \"\"\n"));
    p.undo().unwrap();
    assert_eq!(list(&p, "es").len(), 3);
    assert_eq!(exported(&p, "es"), po);
}

/// The other half of the next test: confirms segments until it is killed, and says each one once it is done.
#[test]
#[ignore = "run by the next test, in another process"]
fn writer() {
    let Some(path) = std::env::var_os("OMEGAQ_TEST_PROJECT") else {
        return;
    };
    let mut p = Project::open(Path::new(&path), "Ana").unwrap();
    let es = lang("es");
    let ids: Vec<i64> = p.segments(1, &es).unwrap().iter().map(|s| s.id).collect();
    for round in 0..=i32::MAX {
        for id in &ids {
            let text = Text::from(format!("{round}").as_str());
            p.confirm(*id, &es, T, Order::SameTime, Some(&text))
                .unwrap();
            println!("done {id} {round}");
        }
    }
}

/// Killed at any moment, a project keeps everything that was said to be done, and nothing by halves.
#[test]
fn a_killed_program_loses_nothing() {
    let f = Folder::new("killed");
    let path = f.project();
    let mut p = new(&path, &["es"]);
    let po: String = (0..50)
        .map(|i| format!("msgid \"t{i}\"\nmsgstr \"\"\n\n"))
        .collect();
    add(&mut p, "a.po", &po);
    drop(p);
    let es = lang("es");
    let mut events = 0;
    for turn in 0..12 {
        let mut child = Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "writer", "--ignored", "--nocapture"])
            .env("OMEGAQ_TEST_PROJECT", &path)
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
        let mut done = Vec::new();
        let mut read = |done: &mut Vec<(i64, String)>| -> bool {
            let Some(Ok(line)) = lines.next() else {
                return false;
            };
            // the test program writes on the first line too
            if let Some((_, said)) = line.split_once("done ") {
                let (id, text) = said.split_once(' ').unwrap();
                done.push((id.parse().unwrap(), text.to_owned()));
            }
            true
        };
        while done.len() < 5 + turn * 7 {
            assert!(read(&mut done), "the writer stopped by itself");
        }
        child.kill().unwrap();
        child.wait().unwrap();
        while read(&mut done) {}

        let p = Project::open(&path, "Ana").unwrap();
        p.check().unwrap();
        let segments = p.segments(1, &es).unwrap();
        let last: std::collections::HashMap<i64, String> = done.iter().cloned().collect();
        let mut ahead = 0;
        for s in &segments {
            let text = s.translation.as_ref().map(Text::spelled);
            // a text and its confirmation came together, or not at all
            assert_eq!(text.is_some(), s.confirmed[0].is_some());
            if let Some(said) = last.get(&s.id) {
                // one more may have been written, and not yet said
                ahead += usize::from(text.as_ref() != Some(said));
            }
        }
        assert!(ahead <= 1, "{ahead} differ from what was said");
        let now: usize = segments
            .iter()
            .map(|s| p.history(s.id, &es).unwrap().len())
            .sum();
        let new = now - events;
        assert!(
            new == done.len() || new == done.len() + 1,
            "{new} written, {} said",
            done.len()
        );
        events = now;
    }
}

#[test]
fn tags_are_marked_in_a_document_that_is_there() {
    let f = Folder::new("marks");
    let mut p = new(&f.project(), &["es-AR"]);
    let po = "msgid \"\"\nmsgstr \"Language: es\\n\"\n\nmsgid \"Hi {name}. <b>You</b> have {n} %s.\"\n\
              msgstr \"Hola {name}. <b>Tienes</b> {n} %s.\"\n\nmsgid \"{n} left\"\nmsgstr \"\"\n";
    add(&mut p, "a.po", po);
    let es = lang("es-AR");
    let left = id(&p, "es-AR", "{n} left");
    p.keep_draft(left, &es, T, &"Quedan {n}".into()).unwrap();
    let hi = id(&p, "es-AR", "Hi {name}.");
    p.confirm(hi, &es, T, Order::SameTime, None).unwrap();
    let before = list(&p, "es-AR");
    let rules = ["braces", "html"].map(|n| Mark::ready(n).unwrap());
    p.set_marks(1, &rules).unwrap();
    assert_eq!(list(&p, "es-AR"), before);
    let s = p.segments(1, &es).unwrap();
    let tags = |t: &Text| t.tags().iter().map(|t| t.code.clone()).collect::<Vec<_>>();
    assert_eq!(tags(&s[2].source), ["<b>", "</b>", "{n}", "%s"]);
    assert_eq!(tags(s[2].target().unwrap()), ["<b>", "</b>", "{n}", "%s"]);
    assert_eq!(tags(s[3].draft.as_ref().unwrap()), ["{n}"]);
    assert!(
        s.iter()
            .all(|s| s.target().is_none_or(|t| t.check_tags(&s.source).is_fine()))
    );
    assert!(s[1].confirmed[0].is_some() && !p.can_undo());
    let wrong = Text::from_spelled("Hola", &s[1].source);
    assert_eq!(wrong.check_tags(&s[1].source).missing[0].code, "{name}");
    assert_eq!(exported_as(&p, "es-AR", Unconfirmed::Source), po);
    p.confirm(left, &es, T, Order::SameTime, None).unwrap();
    assert!(exported(&p, "es-AR").ends_with("msgstr \"Quedan {n}\"\n"));
    // as if the rules had been there from the beginning
    let options = Options {
        marks: rules.to_vec(),
        ..Options::default()
    };
    p.add_document("b.po", po.as_bytes(), &options, &Cutting::Sentences)
        .unwrap();
    let other = p.segments(2, &es).unwrap();
    assert_eq!(other[2].source, s[2].source);
    assert_eq!(other[2].translation, s[2].translation);
    // and without them again
    p.set_marks(1, &[]).unwrap();
    assert_eq!(p.segments(1, &es).unwrap()[2].source.tags().len(), 1);
    assert!(p.set_marks(1, &[Mark::own("[0-9]").unwrap()]).is_ok());
}

#[test]
fn what_is_marked_can_be_taken_out_of_the_translations() {
    let f = Folder::new("take-out");
    let mut p = new(&f.project(), &["es-AR", "de"]);
    let po = "msgid \"Hi {name}!\"\nmsgstr \"\"\n\nmsgid \"[b]Go[/b] now\"\nmsgstr \"\"\n\n\
              msgid \"{n} left\"\nmsgstr \"\"\n";
    add(&mut p, "a.po", po);
    let rules = ["braces", "square"].map(|n| Mark::ready(n).unwrap());
    p.set_marks(1, &rules).unwrap();
    let (es, de) = (lang("es-AR"), lang("de"));
    let of = |p: &Project, text: &str, to: &str, language: &Language| {
        let all = p.segments(1, language).unwrap();
        let s = all.iter().find(|s| s.source.spelled() == text).unwrap();
        (s.id, Text::from_spelled(to, &s.source))
    };
    let (hi, text) = of(&p, "Hi {name}!", "¡Hola {name}!", &es);
    p.register(hi, &es, T, Some(&text), Origin::Typed).unwrap();
    p.confirm(hi, &es, T, Order::SameTime, None).unwrap();
    let (go, text) = of(&p, "[b]Go[/b] now", "[b]Ve[/b] ya", &es);
    p.keep_draft(go, &es, T, &text).unwrap();
    let (left, text) = of(&p, "{n} left", "{n} übrig", &de);
    p.register(left, &de, T, Some(&text), Origin::Typed)
        .unwrap();
    p.set_locked(left, &de, true).unwrap();
    let before = list(&p, "es-AR");
    let would = p.take_out_marks(1, true).unwrap();
    assert_eq!((would.tags, would.segments, would.locked), (3, 2, 1));
    assert_eq!(list(&p, "es-AR"), before);
    assert_eq!(p.take_out_marks(1, false).unwrap(), would);
    let s = p.segments(1, &es).unwrap();
    assert_eq!(s[0].translation.as_ref().unwrap().spelled(), "¡Hola!");
    assert!(s[0].confirmed[0].is_some());
    assert_eq!(s[1].draft.as_ref().unwrap().spelled(), "Ve ya");
    assert!(s.iter().all(|s| s.source.tags().is_empty()));
    let german = p.segments(1, &de).unwrap();
    assert_eq!(german[2].target().unwrap().spelled(), "{n} übrig");
    assert!(exported(&p, "es-AR").contains("msgstr \"¡Hola!\""));
    // the rules are there still, and the tags come back
    let mut rules = p.options(1).unwrap().marks;
    assert!(rules.len() == 2 && rules.iter().all(|r| !r.on));
    rules.iter_mut().for_each(|r| r.on = true);
    p.set_marks(1, &rules).unwrap();
    assert_eq!(p.segments(1, &es).unwrap()[1].source.tags().len(), 2);
    assert_eq!(p.take_out_marks(1, true).unwrap().segments, 0);
}

#[test]
fn pre_translation_is_one_change() {
    let f = Folder::new("fill");
    let mut p = new(&f.project(), &["es-AR"]);
    add(&mut p, "a.po", PO);
    let es = lang("es-AR");
    let before = p.segments(1, &es).unwrap();
    let free: Vec<_> = before
        .iter()
        .filter(|s| Overwrite::Nothing.takes(s))
        .collect();
    // not the header, not what the file has, not its guess
    assert_eq!(free.len(), 4);
    let fills: Vec<Fill> = free
        .iter()
        .map(|s| Fill {
            segment: s.id,
            text: "x".into(),
            rate: 101,
            sure: true,
            unclear: false,
        })
        .collect();
    p.fill(&es, T, &fills, true, true).unwrap();
    let s = p.segment(free[0].id, &es).unwrap();
    assert_eq!(s.origin, Some(Origin::Memory));
    assert!(s.locked && s.confirmed[0].is_some() && !Overwrite::Unconfirmed.takes(&s));
    p.undo().unwrap();
    let after = p.segments(1, &es).unwrap();
    let state =
        |s: &omegaq_core::project::Segment| (s.translation.clone(), s.locked, s.confirmed.clone());
    assert_eq!(
        after.iter().map(state).collect::<Vec<_>>(),
        before.iter().map(state).collect::<Vec<_>>()
    );
    // text, confirmed, locked, and undone once
    assert_eq!(p.history(free[0].id, &es).unwrap().len(), 4);
}

#[test]
fn a_project_and_its_tms() {
    let f = Folder::new("tms");
    let mut p = new(&f.project(), &["es-AR", "fr"]);
    add(&mut p, "a.po", PO);
    let es = lang("es-AR");
    p.attach(&es, Path::new("Main.omegatm"), true).unwrap();
    p.attach(&es, Path::new("Old.omegatm"), true).unwrap();
    p.attach(&es, Path::new("Old.omegatm"), false).unwrap();
    let two = id(&p, "es-AR", "Two.");
    p.confirm(two, &es, T, Order::SameTime, Some(&"Son dos.".into()))
        .unwrap();
    let own = p.own_work(&es).unwrap();
    // not the header, not the guess, not what has no translation
    let texts: Vec<_> = own.iter().map(|o| o.entry.target.chars()).collect();
    assert_eq!(texts, ["Uno.", "Son dos.", "Tres."]);
    let second = &own[1].entry;
    assert_eq!(second.context.before.as_deref(), Some("One."));
    assert_eq!(second.context.after.as_deref(), Some("Three."));
    assert_eq!(
        (second.changed_by.as_str(), second.document.as_str()),
        ("Ana", "a.po")
    );
    assert!(p.own_work(&lang("fr")).unwrap().is_empty());
    let all = p.memories(&es).unwrap();
    let writes: Vec<_> = all
        .iter()
        .map(|a| (a.path.to_str().unwrap(), a.writes))
        .collect();
    assert_eq!(writes, [("Main.omegatm", true), ("Old.omegatm", false)]);
    let older = "msgid \"\"\nmsgstr \"Language: es\\n\"\n\n#, fuzzy\n#| msgid \"Open %s\"\nmsgid \"Open the %s\"\nmsgstr \"Abrir %s\"\n";
    add(&mut p, "b.po", older);
    let own = p.own_work(&es).unwrap();
    let older = own.iter().find(|o| o.segment < 0).unwrap();
    assert_eq!(older.entry.source.spelled(), "Open %s");
    assert_eq!(older.entry.target.tags().len(), 1);
    p.detach(all[0].id).unwrap();
    assert_eq!(p.memories(&es).unwrap().len(), 1);
    let before = list(&p, "es-AR");
    drop(p);

    // a project of version 1 had no TMs; it gets the place for them when it is opened
    let db = rusqlite::Connection::open(f.project()).unwrap();
    db.execute_batch(
        "DROP TABLE memories; DROP TABLE term_bases; DROP TABLE qa_ignored; \
         ALTER TABLE units DROP COLUMN look; ALTER TABLE units DROP COLUMN room; DROP TABLE highlights; DROP TABLE views; ALTER TABLE translations DROP COLUMN tracked; ALTER TABLE documents DROP COLUMN removed; ALTER TABLE documents DROP COLUMN removed_at; ALTER TABLE documents DROP COLUMN removed_by; DROP TABLE earlier; ALTER TABLE documents DROP COLUMN version_of; ALTER TABLE documents DROP COLUMN version; ALTER TABLE lqa_errors DROP COLUMN before; ALTER TABLE lqa_errors DROP COLUMN before_tags; ALTER TABLE lqa_errors DROP COLUMN proposal; ALTER TABLE lqa_errors DROP COLUMN proposal_tags; ALTER TABLE lqa_errors DROP COLUMN state; ALTER TABLE lqa_errors DROP COLUMN answer; ALTER TABLE lqa_errors DROP COLUMN answered_by; ALTER TABLE lqa_errors DROP COLUMN answered_at; PRAGMA user_version = 1;",
    )
    .unwrap();
    drop(db);
    let mut p = Project::open(&f.project(), "Ana").unwrap();
    assert_eq!(list(&p, "es-AR"), before);
    assert!(p.memories(&es).unwrap().is_empty());
    p.attach(&es, Path::new("Main.omegatm"), true).unwrap();
    drop(p);
    let p = Project::open(&f.project(), "Ana").unwrap();
    assert_eq!(p.memories(&es).unwrap().len(), 1);
    p.check().unwrap();
}

#[test]
fn limits_come_from_the_file_and_from_rules() {
    let f = Folder::new("limits");
    let mut p = new(&f.project(), &["es"]);
    let es = lang("es");
    let csv = "ID,English,Max width (px),Text style\nbtn_a,Start,90,Title\nbtn_b,Quit,,\n";
    let mut add = |name: &str, text: &str| {
        let usual = Options::default();
        p.add_document(name, text.as_bytes(), &usual, &Cutting::Sentences)
            .unwrap();
    };
    add("a.csv", csv);
    add(
        "b.po",
        "#. Max length: 9\nmsgctxt \"btn_c\"\nmsgid \"Go\"\nmsgstr \"\"\n",
    );
    let xliff = r#"<xliff version="1.2"><file original="x" source-language="en" target-language="es" datatype="x"><body>
        <trans-unit id="1" maxwidth="70"><source>A</source></trans-unit>
        <trans-unit id="2" maxwidth="8" size-unit="char"><source>B</source></trans-unit></body></file></xliff>"#;
    add("c.xlf", xliff);
    let of = |p: &Project, document| -> Vec<(Option<u32>, Option<String>, Option<u32>)> {
        let all = p.segments(document, &es).unwrap().into_iter();
        all.map(|s| (s.max_length, s.room.style, s.room.width))
            .collect()
    };
    let style = |name: &str| Some(name.to_owned());
    let before = [(None, style("Title"), Some(90)), (None, None, None)];
    assert_eq!(of(&p, 1), before);
    assert_eq!(of(&p, 2), [(None, None, None)]);
    let xliff = [(None, None, Some(70)), (Some(8), None, None)];
    assert_eq!(of(&p, 3), xliff);

    let button = LimitRule {
        style: "Button".into(),
        pattern: "^btn_".into(),
        ..LimitRule::default()
    };
    let length = LimitRule {
        gives: Gives::Characters,
        from: From::Comment,
        ..LimitRule::default()
    };
    let limits = Limits {
        styles: Vec::new(),
        rules: vec![button, length],
    };
    p.set_limits(&limits).unwrap();
    // the file's own go first
    let after = [
        (None, style("Title"), Some(90)),
        (None, style("Button"), None),
    ];
    assert_eq!(of(&p, 1), after);
    assert_eq!(of(&p, 2), [(Some(9), style("Button"), None)]);
    drop(p);
    let mut p = Project::open(&f.project(), "Ana").unwrap();
    assert_eq!(p.limits().unwrap(), limits);
    assert_eq!(of(&p, 1), after);
    p.set_limits(&Limits::default()).unwrap();
    assert_eq!(of(&p, 1), before);
    assert_eq!(of(&p, 3), xliff);
}

#[test]
fn line_breaks_as_tags() {
    let f = Folder::new("breaks");
    let mut p = new(&f.project(), &["es"]);
    let json = r#"{"a": "One.\nTwo {x\ny}.\n\n", "b": "C:\\new"}"#;
    let mut count = |name: &str, options: &Options| {
        let added = p.add_document(name, json.as_bytes(), options, &Cutting::Sentences);
        added.unwrap().segments
    };
    assert_eq!(count("cut.json", &Options::default()), 3);
    let tags = Options {
        breaks_as_tags: true,
        marks: vec![Mark::own(r"\{[^}]*\}").unwrap()],
        ..Options::default()
    };
    assert_eq!(count("tags.json", &tags), 2);
    let es = lang("es");
    let s = &p.segments(2, &es).unwrap()[0];
    assert_eq!(s.source.spelled(), "One.<n1/>Two {x\ny}.<n3/><n4/>");
    assert_eq!(s.source.length(), 12);
    let new = Text::from_spelled("Uno.<n1/>Dos {x\ny}.<n3/>", &s.source);
    assert_eq!(new.check_tags(&s.source).missing.len(), 1);
    p.confirm(s.id, &es, T, Order::SameTime, Some(&new))
        .unwrap();
    let out = p.export(2, &es, Unconfirmed::Source).unwrap();
    let expected = json
        .replace("One.\\nTwo", "Uno.\\nDos")
        .replace(".\\n\\n", ".\\n");
    assert_eq!(String::from_utf8(out).unwrap(), expected);
    // other rules later keep them
    p.set_marks(2, &[]).unwrap();
    let s = &p.segments(2, &es).unwrap()[0];
    assert_eq!(s.source.spelled(), "One.<n1/>Two {x<n2/>y}.<n3/><n4/>");
    assert_eq!(
        s.target().unwrap().spelled(),
        "Uno.<n1/>Dos {x<n2/>y}.<n3/>"
    );
}

#[test]
fn made_up_translations() {
    let f = Folder::new("pseudo");
    let mut p = new(&f.project(), &["es", "fr"]);
    let csv = "id,en,es,fr,maxlength\n1,Save,,,5\n2,Go {0},,,\n";
    p.add_document(
        "a.csv",
        csv.as_bytes(),
        &Options::default(),
        &Cutting::Sentences,
    )
    .unwrap();
    let before = list(&p, "es");
    let both = [lang("es"), lang("fr")];
    let (out, long) = p.pseudo(1, &both, Pseudo::default()).unwrap();
    assert_eq!(
        String::from_utf8(out).unwrap(),
        "id,en,es,fr,maxlength\n1,Save,[Šåṽé~~],[Šåṽé~~],5\n2,Go {0},[Ĝö {0}~],[Ĝö {0}~],\n"
    );
    assert_eq!(long.len(), 2);
    assert_eq!((long[0].number, long[0].length, long[0].most), (1, 8, 5));
    assert_eq!(list(&p, "es"), before);
    // the header of a PO file says how many plural forms there are
    add(&mut p, "a.po", PO);
    let (out, _) = p.pseudo(2, &both[..1], Pseudo::default()).unwrap();
    let out = String::from_utf8(out).unwrap();
    assert!(out.starts_with("msgid \"\"\nmsgstr \"") && out.contains("Language: es\\n"));
    assert!(
        out.contains("msgstr \"[Öñé.~~] [Ţŵö.~~] [Ţĥŕéé.~~]\""),
        "{out}"
    );
}

#[test]
fn terms_and_what_qa_finds() {
    use omegaq_core::{
        qa::{Check, Checker, Profiles, Severity},
        terms::Glossary,
    };
    let f = Folder::new("qa");
    let mut p = new(&f.project(), &["es-AR", "fr"]);
    let es = lang("es-AR");
    add(
        &mut p,
        "a.po",
        "msgid \"\"\nmsgstr \"Language: es\\n\"\n\nmsgid \"Save 2 files\"\nmsgstr \"Guardar  3 files\"\n\nmsgid \"Exit\"\nmsgstr \"\"\n",
    );
    let terms = f.0.join("t.tsv");
    std::fs::write(&terms, "file\tarchivo\n").unwrap();
    p.attach_terms(&es, Path::new("x.tsv"), true).unwrap();
    p.attach_terms(&es, Path::new("t.tsv"), true).unwrap();
    let bases = p.term_bases(&es).unwrap();
    // new terms go into one of them only
    assert_eq!(
        bases.iter().map(|b| b.writes).collect::<Vec<_>>(),
        [false, true]
    );
    p.detach_terms(bases[0].id).unwrap();
    assert_eq!(p.term_bases(&es).unwrap().len(), 1);
    assert!(p.term_bases(&lang("fr")).unwrap().is_empty());

    let mut profiles = p.profiles().unwrap();
    assert_eq!(profiles, Profiles::default());
    profiles
        .all
        .set(Check::SameAsSource, false, Severity::Warning);
    p.set_profiles(&profiles).unwrap();
    let profiles = p.profiles().unwrap();
    assert!(!profiles.all.is_on(Check::SameAsSource));

    let (glossary, _) = Glossary::open(&lang("en"), &es, &[(terms, true)]);
    let items = p.to_check(1, 0, &es).unwrap();
    let found = Checker::new(profiles.of(&es), &es)
        .all(&items, &glossary, |_| true)
        .unwrap();
    let kinds: Vec<Check> = found.iter().map(|f| f.check).collect();
    let all = [Check::DoubleSpaces, Check::Numbers, Check::TermNotUsed];
    assert_eq!(kinds, [&all[..], &[Check::Empty]].concat());
    let target = p.segment(found[1].segment, &es).unwrap().target().cloned();
    p.ignore(&es, &[(&found[1], target.as_ref())], true)
        .unwrap();
    p.ignore_kind(&es, &found[2].kind(), true).unwrap();
    // an error is not ignored by its kind
    p.ignore_kind(&es, &found[3].kind(), true).unwrap();
    let ignored = p.ignored(&es).unwrap();
    let open: Vec<Check> = found
        .iter()
        .filter(|f| {
            !ignored.has(
                f,
                if f.check == Check::Empty {
                    None
                } else {
                    target.as_ref()
                },
            )
        })
        .map(|f| f.check)
        .collect();
    assert_eq!(open, [Check::DoubleSpaces, Check::Empty]);
    // another translation is looked at again
    assert!(!ignored.has(&found[1], Some(&"Guardar 4 files".into())));
    p.ignore(&es, &[(&found[1], target.as_ref())], false)
        .unwrap();
    p.ignore_kind(&es, &found[2].kind(), false).unwrap();
    assert!(!p.ignored(&es).unwrap().has(&found[1], target.as_ref()));
    p.set_locked(found[0].segment, &es, true).unwrap();
    assert_eq!(p.to_check(1, 0, &es).unwrap().len(), items.len() - 1);
}

/// What a segment's cell shows, with its tracked changes.
fn marked(p: &Project, id: i64) -> String {
    let s = p.segment(id, &lang("es")).unwrap();
    let plain = s.target().map(Text::written).unwrap_or_default();
    s.tracked.map_or(plain, |t| t.marked())
}

#[test]
fn a_reviewers_changes_are_tracked() {
    let folder = Folder::new("tracked");
    let es = lang("es");
    let mut p = new(&folder.project(), &["es"]);
    add(&mut p, "a.po", PO);
    let one = id(&p, "es", "One.");
    // the translator's are not
    p.confirm(one, &es, T, Order::SameTime, Some(&"Uno solo.".into()))
        .unwrap();
    assert_eq!(marked(&p, one), "Uno solo.");
    drop(p);
    let mut p = Project::open(&folder.project(), "Bob").unwrap();
    p.keep_draft(one, &es, R1, &"Una sola.".into()).unwrap();
    assert_eq!(marked(&p, one), "[-Uno solo-]{+Una sola+}.");
    p.keep_draft(one, &es, R1, &"Una solo.".into()).unwrap();
    p.confirm(one, &es, R1, Order::SameTime, None).unwrap();
    assert_eq!(marked(&p, one), "[-Uno-]{+Una+} solo.");
    // the other parts of the program see only the text
    assert!(exported(&p, "es").contains("Una solo."));
    // accepted: the text stays, and so do the confirmations
    let all = |_: &omegaq_core::tracked::Change| true;
    assert_eq!(p.decide(&es, R1, &[one], true, all).unwrap(), 1);
    let s = p.segment(one, &es).unwrap();
    assert!(s.tracked.is_none() && s.draft.is_none() && s.confirmed[1].is_some());
    p.undo().unwrap();
    assert_eq!(marked(&p, one), "[-Uno-]{+Una+} solo.");
    // rejected: the old text is there again, as a draft
    assert_eq!(p.decide(&es, R1, &[one], false, all).unwrap(), 1);
    let s = p.segment(one, &es).unwrap();
    assert_eq!((s.draft, s.tracked), (Some("Uno solo.".into()), None));
    p.undo().unwrap();
    assert_eq!(marked(&p, one), "[-Uno-]{+Una+} solo.");
    // not over a later confirmation
    p.confirm(one, &es, R2, Order::SameTime, None).unwrap();
    assert!(p.decide(&es, R1, &[one], true, all).is_err());

    // joined and split, the marks stay
    let two = id(&p, "es", "Two.");
    p.keep_draft(two, &es, R1, &"Dos veces.".into()).unwrap();
    assert_eq!(marked(&p, two), "Dos{+ veces+}.");
    let joined = p.join(two, &es, R1).unwrap();
    assert_eq!(marked(&p, joined), "Dos{+ veces+}. Tres.");
    let at = "Two.".len();
    let [first, _] = p.split(joined, &es, R1, at).unwrap();
    assert_eq!(marked(&p, first), "Dos{+ veces+}. Tres.");

    // each project says whose changes are tracked
    p.set_tracks(Step::Translator, true).unwrap();
    p.set_tracks(Step::Reviewer1, false).unwrap();
    drop(p);
    let p = Project::open(&folder.project(), "Bob").unwrap();
    assert_eq!(
        [T, R1, R2, Role::Lqa].map(|r| p.tracks(r)),
        [true, false, true, true]
    );
}

#[test]
fn highlights_are_kept_beside_the_texts() {
    let folder = Folder::new("highlights");
    let es = lang("es");
    let mut p = new(&folder.project(), &["es"]);
    add(&mut p, "a.po", PO);
    let one = id(&p, "es", "One.");
    let (source, target): (Text, Text) = ("One.".into(), "Uno.".into());
    p.highlight(one, &es, false, &source, 0..3, Some(2))
        .unwrap();
    let all = p.highlight(one, &es, true, &target, 0..4, Some(1)).unwrap();
    assert_eq!(all.len(), 2);
    // part of it another colour, part of it none
    p.highlight(one, &es, true, &target, 1..2, Some(5)).unwrap();
    p.highlight(one, &es, true, &target, 3..4, None).unwrap();
    drop(p);
    let mut p = Project::open(&folder.project(), "Bob").unwrap();
    let there = |p: &Project, id: i64, text: &Text| -> Vec<(usize, usize, u8)> {
        let all = p.highlights(&es).unwrap().remove(&id).unwrap_or_default();
        let mut out: Vec<_> = (all.iter().filter(|h| h.target))
            .filter_map(|h| h.range(text).map(|r| (r.start, r.end, h.colour)))
            .collect();
        out.sort_unstable();
        out
    };
    assert_eq!(there(&p, one, &target), [(0, 1, 1), (1, 2, 5), (2, 3, 1)]);
    assert_eq!(p.highlights(&es).unwrap()[&one][0].by, "Ana");
    assert!(exported(&p, "es").contains("Uno."));
    // they go along when segments are joined
    let joined = p.join(one, &es, T).unwrap();
    let text = p.segment(joined, &es).unwrap().target().cloned().unwrap();
    assert_eq!(there(&p, joined, &text).len(), 3);
    p.undo().unwrap();
    assert_eq!(there(&p, one, &target).len(), 3);
}

#[test]
fn review_files_go_out_and_come_back() {
    let folder = Folder::new("review");
    let es = lang("es");
    let mut p = new(&folder.project(), &["es"]);
    add(&mut p, "a.po", PO);
    let one = id(&p, "es", "One.");
    let two = id(&p, "es", "Two.");
    let copy = id(&p, "es", "Copy %s now.");
    p.confirm(one, &es, T, Order::SameTime, None).unwrap();
    let mut text = p.segment(copy, &es).unwrap().source;
    p.keep_draft(copy, &es, T, &text).unwrap();
    p.comment(two, &es, "Right?").unwrap();
    let options = |kind| review::Options {
        kind,
        names: true,
        protect: true,
    };

    // as it went out: nothing changes
    for kind in Kind::ALL {
        let bytes = p.review("a.po", &[1], &es, None, options(kind)).unwrap();
        let back = review::read(&bytes).unwrap();
        assert!(back.len() > 2, "{kind:?}");
        let taken = p.take_review(&es, R1, &back, "Rita").unwrap();
        let nothing = Taken {
            rows: back.len(),
            ..Taken::default()
        };
        assert_eq!(taken, nothing, "{kind:?}");
    }

    // Rita corrects it in Word, which tracks it
    let edit = |bytes: &[u8], part: &str, from: &str, to: &str| -> Vec<u8> {
        let mut archive = zip::ZipArchive::new(std::io::Cursor::new(bytes)).unwrap();
        let mut out = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        for i in 0..archive.len() {
            let mut file = archive.by_index(i).unwrap();
            let name = file.name().unwrap().into_owned();
            let mut text = String::new();
            std::io::Read::read_to_string(&mut file, &mut text).unwrap();
            if name == part {
                assert!(text.contains(from), "{from}");
                text = text.replace(from, to);
            }
            out.start_file(name, zip::write::SimpleFileOptions::default())
                .unwrap();
            std::io::Write::write_all(&mut out, text.as_bytes()).unwrap();
        }
        out.finish().unwrap().into_inner()
    };
    let bytes = p
        .review("a.po", &[1], &es, None, options(Kind::Word))
        .unwrap();
    let words = "<w:t xml:space=\"preserve\">Uno.</w:t></w:r>";
    let rita = "w:id=\"900\" w:author=\"Rita\" w:date=\"2026-12-26T10:00:00Z\"";
    let better = format!(
        "<w:t>Uno</w:t></w:r><w:ins {rita}><w:r><w:rPr><w:highlight w:val=\"yellow\"/></w:rPr><w:t> solo</w:t></w:r></w:ins>\
         <w:del {rita}><w:r><w:delText>.</w:delText></w:r></w:del>"
    );
    let bytes = edit(&bytes, "word/document.xml", words, &better);
    let back = review::read(&bytes).unwrap();
    let taken = p.take_review(&es, R1, &back, "Guido").unwrap();
    assert_eq!((taken.changed, taken.first), (1, Some(one)));
    assert_eq!(marked(&p, one), "Uno{+ solo+}[-.-]");
    let tracked = p.segment(one, &es).unwrap().tracked.unwrap();
    assert_eq!(tracked.changes()[0].by, "Rita");
    let colours = p.highlights(&es).unwrap().remove(&one).unwrap();
    assert_eq!((colours.len(), colours[0].colour), (1, 1));
    // the same file again changes nothing, since it is older now
    let again = p.take_review(&es, R1, &back, "Guido").unwrap();
    assert_eq!((again.changed, again.newer.len()), (0, 0));
    p.undo().unwrap();
    assert_eq!(marked(&p, one), "Uno.");
    // and what somebody changed here meanwhile is not written over
    p.keep_draft(one, &es, T, &"Uno, mío.".into()).unwrap();
    let taken = p.take_review(&es, R1, &back, "Guido").unwrap();
    assert_eq!(taken.newer, [("a.po".to_owned(), 2)]);
    assert_eq!(marked(&p, one), "Uno, mío.");

    // Excel says only what is there now; a comment more is taken once
    let bytes = p
        .review("a.po", &[1], &es, None, options(Kind::Excel))
        .unwrap();
    let bytes = edit(&bytes, "xl/worksheets/sheet1.xml", ">Dos.<", ">Las dos.<");
    let sheet = "xl/worksheets/sheet1.xml";
    let bytes = edit(&bytes, sheet, "Ana: Right?", "Ana: Right?\nYes, both");
    let back = review::read(&bytes).unwrap();
    let taken = p.take_review(&es, R1, &back, "Rita").unwrap();
    assert_eq!((taken.changed, taken.comments), (1, 1));
    assert_eq!(marked(&p, two), "[-Dos-]{+Las dos+}.");
    let comments = p.comments(two, &es).unwrap();
    assert_eq!(
        (comments[1].by.as_str(), comments[1].text.as_str()),
        ("Rita", "Yes, both")
    );

    // XLIFF: the tag comes back, and a state confirms
    let bytes = p
        .review("a.po", &[1], &es, None, options(Kind::Xliff20))
        .unwrap();
    let file = String::from_utf8(bytes).unwrap();
    let target = "<target xml:space=\"preserve\">Copy <ph";
    let at = file.find(target).unwrap();
    let state = file[..at].rfind("state=\"initial\"").unwrap();
    let mut file = file.replacen(target, "<target xml:space=\"preserve\">Copie <ph", 1);
    file.replace_range(state..state + 15, "state=\"translated\"");
    let back = review::read(file.as_bytes()).unwrap();
    let taken = p.take_review(&es, T, &back, "Tom").unwrap();
    assert_eq!((taken.changed, taken.confirmed), (1, 1), "{file}");
    text = Text::from_spelled("Copie %s now.", &text);
    let s = p.segment(copy, &es).unwrap();
    assert_eq!(
        (s.translation, s.confirmed[0].is_some()),
        (Some(text), true)
    );

    // in another project the numbers are other segments
    let other = Folder::new("review-other");
    let mut q = new(&other.project(), &["es"]);
    add(
        &mut q,
        "b.po",
        "msgid \"\"\nmsgstr \"Language: es\\n\"\n\nmsgid \"Other\"\nmsgstr \"Otro\"\n",
    );
    let taken = q.take_review(&es, T, &back, "Tom").unwrap();
    assert_eq!((taken.missing, taken.changed), (taken.rows, 0));
}

#[test]
fn a_view_has_segments_of_several_documents() {
    let f = Folder::new("views");
    let mut p = new(&f.project(), &["es"]);
    let es = lang("es");
    add(&mut p, "a.txt", "Open. Close.\n\nOpen.\n\nNew game\n");
    add(&mut p, "b.txt", "Close.\n\nLast words. The end.\n");
    let all = |p: &Project| -> Vec<Segment> {
        let of = |d| p.segments(d, &es).unwrap();
        of(1).into_iter().chain(of(2)).collect()
    };
    let none = HashSet::new();
    let known = Known {
        role: T,
        rates: &HashMap::new(),
        commented: &none,
        lqa: &none,
        lqa_open: &HashMap::new(),
        highlighted: &none,
        queries: &std::collections::HashMap::new(),
        pictured: &HashSet::new(),
        two: &HashSet::new(),
        found: &none,
        measurer: None,
    };
    let texts = |p: &Project, ids: &[i64]| -> Vec<String> {
        let all = all(p);
        let one = |id: &i64| all.iter().find(|s| s.id == *id).unwrap().source.spelled();
        ids.iter().map(one).collect()
    };
    let choose = |p: &Project, c: &Conditions| c.choose(&all(p), &[], &known).unwrap();
    let glued = choose(&p, &Conditions::default());
    assert_eq!(glued.len(), 7);
    let repeated = Conditions {
        at_least: 2,
        one_of_each: true,
        ..Conditions::default()
    };
    assert_eq!(texts(&p, &choose(&p, &repeated)), ["Open.", "Close."]);
    let last = Conditions {
        filter: Filter {
            order: SortOrder::SourceZa,
            ..Filter::default()
        },
        from: 2,
        to: 4,
        ..Conditions::default()
    };
    let ids = choose(&p, &last);
    assert_eq!(texts(&p, &ids), ["Open.", "New game", "Close."]);

    let id = p.add_view(&es, " Mine ", &last, &ids, 4).unwrap();
    let taken = p.add_view(&es, "mine", &last, &ids, 4).unwrap_err();
    assert_eq!(taken.key, "view.name_taken");
    let error = p.add_view(&es, "", &last, &ids, 4).unwrap_err();
    assert_eq!(error.key, "view.no_name");
    let error = p.add_view(&es, "x", &last, &[], 0).unwrap_err();
    assert_eq!(error.key, "view.empty");

    // joined, split and undone: the view goes along
    let [first, second] = p
        .split(id_of(&all(&p), "New game"), &es, T, "New ".len())
        .unwrap();
    let now = |p: &Project| p.views(&es).unwrap().remove(0);
    assert_eq!(
        texts(&p, &now(&p).segments),
        ["Open.", "New", "game", "Close."]
    );
    p.join(first, &es, T).unwrap();
    assert_eq!(
        texts(&p, &now(&p).segments),
        ["Open.", "New game", "Close."]
    );
    assert!(!now(&p).segments.contains(&second));
    p.undo().unwrap();
    p.undo().unwrap();
    assert_eq!(now(&p).segments, ids);

    p.rename_view(&es, id, "Other").unwrap();
    p.renew_view(id, &glued, 9).unwrap();
    drop(p);
    let mut p = Project::open(&f.project(), "Ana").unwrap();
    let v = now(&p);
    assert_eq!((v.name.as_str(), v.words), ("Other", 9));
    assert_eq!((v.conditions, v.segments), (last, glued));
    p.remove_view(id).unwrap();
    assert!(p.views(&es).unwrap().is_empty());
    p.add_view(&es, "Mine", &repeated, &ids, 1).unwrap();
    p.check().unwrap();
    drop(p);
    // others have their own
    let p = Project::open(&f.project(), "Ben").unwrap();
    assert!(p.views(&es).unwrap().is_empty());
}

fn id_of(all: &[Segment], source: &str) -> i64 {
    all.iter()
        .find(|s| s.source.spelled() == source)
        .unwrap()
        .id
}

#[test]
fn a_tag_changed_inside_goes_out_as_it_is_now() {
    let f = Folder::new("inside");
    let mut p = new(&f.project(), &["es"]);
    let es = lang("es");
    let files = [
        (
            "a.html",
            "<p>Read <a href=\"/en/help\" title=\"Help\">more</a> now<br>.</p>",
            "<a href=\"/es/ayuda\" title=\"Help\">",
            "Leé <a href=\"/es/ayuda\" title=\"Ayuda\">más</a> ahora<br>.",
        ),
        (
            "strings.xml",
            "<resources><string name=\"a\">Read <a href=\"x?a=1&amp;b=2\">more</a> now</string></resources>",
            "<a href=\"y?a=1&amp;b=2\">",
            "Leé <a href=\"y?a=1&amp;b=2\">más</a> ahora",
        ),
    ];
    for (n, (name, text, code, _)) in files.iter().enumerate() {
        add(&mut p, name, text);
        let document = i64::try_from(n).unwrap() + 1;
        let format = p.documents().unwrap()[n].format;
        for s in p.segments(document, &es).unwrap() {
            let text = match s.source.spelled().as_str() {
                "Help" => "Ayuda".into(),
                long => {
                    let long = long.replace("Read", "Leé").replace("more", "más");
                    let new = Text::from_spelled(&long.replace("now", "ahora"), &s.source);
                    let code = format.changed_tag(&s.source.tags()[0], code).unwrap();
                    new.with_code(0, &code)
                }
            };
            p.confirm(s.id, &es, T, Order::SameTime, Some(&text))
                .unwrap();
        }
        let out = p.export(document, &es, Unconfirmed::Translation).unwrap();
        let out = String::from_utf8(out).unwrap();
        assert!(out.contains(files[n].3), "{out}");
    }
    // one that would break the file does not go in, whoever put it there
    let s = p.segments(2, &es).unwrap().remove(0);
    let bad = s.target().unwrap().clone().with_code(0, "<b><c>");
    p.confirm(s.id, &es, T, Order::SameTime, Some(&bad))
        .unwrap();
    let out = p.export(2, &es, Unconfirmed::Translation).unwrap();
    assert!(!String::from_utf8(out).unwrap().contains("<c>"));
}
