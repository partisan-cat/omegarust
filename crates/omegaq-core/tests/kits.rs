// SPDX-License-Identifier: GPL-3.0-or-later
//! Translation kits, and segments with two versions.
#![allow(clippy::unwrap_used)]

use std::{
    io::{Cursor, Read as _},
    path::{Path, PathBuf},
};

use omegaq_core::{
    Language,
    formats::{Format, Mark, Options},
    kit::{self, Kit, Part, Wish},
    project::{Cutting, Project, progress::Stage, slices::Measure},
    review::Kind,
    terms::{Base, By, Entry as TermEntry, Term},
    tm::{Entry, Memory, tmx},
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
const R1: Role = Role::Works(Step::Reviewer1);

fn lang(code: &str) -> Language {
    code.parse().unwrap()
}

fn project(f: &Folder, texts: &[(&str, &str)]) -> (PathBuf, Project) {
    let path = f.0.join("game.omegaq");
    let mut p = Project::create(&path, "Game", &lang("en"), &[lang("es")], "Ana").unwrap();
    let options = Options {
        marks: vec![Mark::ready("braces").unwrap()],
        ..Options::default()
    };
    for (name, text) in texts {
        p.add_document(name, text.as_bytes(), &options, &Cutting::Paragraphs)
            .unwrap();
    }
    (path, p)
}

fn wish(p: &Project, step: Step, kind: Kind) -> Wish {
    let all = p.documents().unwrap().into_iter();
    Wish {
        person: "Eva".to_owned(),
        step,
        language: lang("es"),
        parts: all
            .map(|d| Part {
                document: d.id,
                name: d.name,
                slice: None,
            })
            .collect(),
        kind,
        lowest: 60,
    }
}

fn make(p: &mut Project, path: &Path, wish: &Wish) -> (Kit, Vec<(String, String)>) {
    let made = p.prepare_kit(path, wish).unwrap();
    let made = made.run(&|| true).unwrap().unwrap();
    p.keep_kit(&made.kit).unwrap();
    let mut zip = zip::ZipArchive::new(Cursor::new(&made.bytes)).unwrap();
    let mut out = Vec::new();
    for i in 0..zip.len() {
        let mut part = zip.by_index(i).unwrap();
        let mut text = String::new();
        part.read_to_string(&mut text).unwrap();
        out.push((part.name().unwrap().into_owned(), text));
    }
    (made.kit, out)
}

fn part<'a>(all: &'a [(String, String)], name: &str) -> &'a str {
    let names: Vec<&String> = all.iter().map(|p| &p.0).collect();
    let found = all.iter().find(|(n, _)| n == name);
    assert!(found.is_some(), "{name}: {names:?}");
    &found.unwrap().1
}

fn state(p: &Project, n: usize) -> (String, [bool; 3]) {
    let id = p.documents().unwrap()[0].id;
    let s = &p.segments(id, &lang("es")).unwrap()[n];
    let text = s.target().map(|t| t.spelled()).unwrap_or_default();
    (text, s.confirmed.each_ref().map(Option::is_some))
}

fn confirm(p: &mut Project, n: usize, text: &str, role: Role) {
    let id = p.documents().unwrap()[0].id;
    let s = p.segments(id, &lang("es")).unwrap()[n].clone();
    let text = omegaq_core::Text::from_spelled(text, &s.source);
    p.confirm(s.id, &lang("es"), role, Order::SameTime, Some(&text))
        .unwrap();
}

/// The same for a source with a tag, of which `begins` is the beginning.
fn translate_from(xliff: &str, begins: &str, target: &str, state: &str) -> String {
    let at = xliff.find(&format!(">{begins}")).unwrap() + 1;
    let end = at + xliff[at..].find("</source>").unwrap();
    translate(xliff, &xliff[at..end], target, state)
}

/// What another program does: the first empty target with this source gets a text and a state.
fn translate(xliff: &str, source: &str, target: &str, state: &str) -> String {
    let at = xliff.find(&format!(">{source}</source>")).unwrap();
    let end = at + xliff[at..].find("</source>").unwrap() + "</source>".len();
    let rest = xliff[end..].trim_start();
    let rest = match rest.strip_prefix("<target") {
        Some(old) => &old[old.find("</target>").unwrap() + "</target>".len()..],
        None => rest,
    };
    format!(
        "{}\n<target state=\"{state}\">{target}</target>{rest}",
        &xliff[..end]
    )
}

const TEXT: &str = "Open the door.\n\nHello {name}!\n\nClose it.\n\nRun.";

#[test]
fn a_kit_has_what_a_translator_needs() {
    let f = Folder::new("kit");
    let (path, mut p) = project(&f, &[("a.txt", TEXT)]);
    let (en, es) = (lang("en"), lang("es"));
    let mut tm = Memory::create(&f.0.join("Main.omegatm"), "Main", &en, &es).unwrap();
    for (source, target) in [
        ("Open the door.", "Abre la puerta."),
        ("Hello you!", "¡Hola!"),
    ] {
        tm.add(&Entry {
            source: source.into(),
            target: target.into(),
            ..Entry::default()
        })
        .unwrap();
    }
    drop(tm);
    p.attach(&es, Path::new("Main.omegatm"), true).unwrap();
    let terms = f.0.join("terms.tsv");
    Base::create(&terms).unwrap();
    let mut base = Base::open(&terms, &en, &es).unwrap();
    for (source, target) in [("door", "puerta"), ("window", "ventana")] {
        let entry = TermEntry {
            source: vec![Term::typed(source)],
            target: vec![Term::typed(target)],
            ..TermEntry::default()
        };
        let by = By {
            person: "Ana",
            at: "2026-12-27 10:00",
        };
        base.add(&entry, by).unwrap();
    }
    p.attach_terms(&es, Path::new("terms.tsv"), true).unwrap();

    let w = wish(&p, Step::Translator, Kind::Xliff12);
    let (kit, files) = make(&mut p, &path, &w);
    assert_eq!((kit.segments, kit.person.as_str()), (4, "Eva"));
    let xliff = part(&files, "xliff/a.txt.xlf");
    assert!(xliff.contains("match-quality=\"100\"") && xliff.contains("origin=\"Main\""));
    // it is a good XLIFF file, and the matches are not its translations
    let read = Format::Xliff
        .read(xliff.as_bytes(), &Options::default())
        .unwrap();
    assert_eq!(read.units.len(), 4);
    assert!(read.units.iter().all(|u| u.target.is_none()));
    let mut back = Memory::create(&f.0.join("back.omegatm"), "b", &en, &es).unwrap();
    let count = tmx::import(part(&files, "tm/matches.tmx").as_bytes(), &mut back).unwrap();
    assert!(count.entries >= 1, "{}", count.entries);
    let tbx = f.0.join("back.tbx");
    std::fs::write(&tbx, part(&files, "terms/terms.tbx")).unwrap();
    let known = Base::open(&tbx, &en, &es).unwrap();
    assert!(known.has("door", "puerta") && !known.has("window", "ventana"));
    assert!(part(&files, "terms/terms.csv").contains("door,puerta"));
    assert!(part(&files, "README.txt").contains("Eva"));

    // stopped
    let ready = p.prepare_kit(&path, &w).unwrap();
    assert_eq!(ready.size(), 4);
    assert!(ready.run(&|| false).unwrap().is_none());
}

#[test]
fn it_comes_back_as_the_persons_work() {
    let f = Folder::new("kit-back");
    let (path, mut p) = project(&f, &[("a.txt", TEXT)]);
    confirm(&mut p, 3, "Corre.", T);
    let w = wish(&p, Step::Translator, Kind::Xliff12);
    let (kit, files) = make(&mut p, &path, &w);
    let xliff = part(&files, "xliff/a.txt.xlf").to_owned();
    assert!(xliff.contains("state=\"translated\">Corre."), "{xliff}");
    // one that nobody has touched has nothing to take
    assert_eq!(kit::read(xliff.as_bytes()).unwrap().kit.unwrap(), kit.id);
    let done = translate(&xliff, "Open the door.", "Abre.", "translated");
    let done = translate(&done, "Close it.", "Ciérrala.", "new");
    // the tag as the other program gives it back, without its name
    let hello = "¡Hola <ph id=\"t1\"/>!";
    let done = translate_from(&done, "Hello ", hello, "new");
    let back = kit::read(done.as_bytes()).unwrap();
    let (kit, taken) = p.take_kit(&kit, &back.rows).unwrap();
    assert_eq!((taken.changed, taken.confirmed), (3, 1));
    assert_eq!(state(&p, 1).0, "¡Hola {name}!");
    assert_eq!(state(&p, 0), ("Abre.".to_owned(), [true, false, false]));
    assert_eq!(state(&p, 2), ("Ciérrala.".to_owned(), [false; 3]));
    let id = p.documents().unwrap()[0].id;
    let first = p.segments(id, &lang("es")).unwrap()[0].clone();
    assert_eq!(first.confirmed[0].as_ref().unwrap().by, "Eva");
    assert!(first.draft.is_none());
    assert_eq!(p.person(), "Ana");
    assert_eq!(p.kits().unwrap(), std::slice::from_ref(&kit));
    assert_eq!(kit.back.unwrap().changed, 3);

    // again, with a correction: it is her own text that is corrected
    let again = translate(&done, "Open the door.", "Abran.", "translated");
    let back = kit::read(again.as_bytes()).unwrap();
    let (_, taken) = p.take_kit(&kit, &back.rows).unwrap();
    assert_eq!((taken.changed, taken.newer.len()), (1, 0));
    assert_eq!(state(&p, 0).0, "Abran.");
    // as one change
    p.undo().unwrap();
    assert_eq!(state(&p, 0).0, "Abre.");
}

#[test]
fn a_zip_comes_back_whatever_else_is_in_it() {
    let f = Folder::new("kit-zip");
    let (path, mut p) = project(&f, &[("a.txt", TEXT), ("b.txt", "Wait.")]);
    for kind in [Kind::Xliff12, Kind::Xliff20] {
        let w = wish(&p, Step::Translator, kind);
        let made = p
            .prepare_kit(&path, &w)
            .unwrap()
            .run(&|| true)
            .unwrap()
            .unwrap();
        // nothing translated: nothing to take
        assert_eq!(kit::read(&made.bytes).unwrap_err().key, "kit.not_one");
    }
    let w = wish(&p, Step::Translator, Kind::Xliff20);
    let (kit, files) = make(&mut p, &path, &w);
    let xliff = part(&files, "xliff/b.txt.xlf");
    let xliff = xliff
        .replace("state=\"initial\"", "state=\"translated\"")
        .replace("Wait.</source>", "Wait.</source><target>Espera.</target>");
    let mut out = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let plain = zip::write::SimpleFileOptions::default();
    for (name, text) in [
        ("Back/__MACOSX/._b.txt.xlf", "\u{0}"),
        ("Back/xliff/b.txt.xlf", &xliff),
        ("Back/notes.txt", "Hello"),
    ] {
        out.start_file(name, plain).unwrap();
        std::io::Write::write_all(&mut out, text.as_bytes()).unwrap();
    }
    let bytes = out.finish().unwrap().into_inner();
    let back = kit::read(&bytes).unwrap();
    assert_eq!(back.kit.as_deref(), Some(kit.id.as_str()));
    let (_, taken) = p.take_kit(&kit, &back.rows).unwrap();
    assert_eq!((taken.rows, taken.confirmed), (1, 1));
}

#[test]
fn a_reviewers_kit_says_what_is_to_be_reviewed() {
    let f = Folder::new("kit-review");
    let (path, mut p) = project(&f, &[("a.txt", TEXT)]);
    confirm(&mut p, 0, "Abre.", T);
    confirm(&mut p, 2, "Ciérrala.", T);
    confirm(&mut p, 2, "Ciérrala.", R1);
    let w = wish(&p, Step::Reviewer1, Kind::Xliff12);
    let (kit, files) = make(&mut p, &path, &w);
    let xliff = part(&files, "xliff/a.txt.xlf");
    assert!(xliff.contains("state=\"new\">Abre."), "{xliff}");
    assert!(xliff.contains("state=\"signed-off\">Ciérrala."), "{xliff}");
    // confirmed without changing it
    let done = xliff.replace("state=\"new\">Abre.", "state=\"translated\">Abre.");
    let back = kit::read(done.as_bytes()).unwrap();
    let (_, taken) = p.take_kit(&kit, &back.rows).unwrap();
    assert_eq!((taken.changed, taken.confirmed), (0, 1));
    assert_eq!(state(&p, 0).1, [true, true, false]);
}

#[test]
fn newer_work_stays_and_a_person_chooses() {
    let f = Folder::new("two");
    let (path, mut p) = project(&f, &[("a.txt", TEXT)]);
    let es = lang("es");
    let w = wish(&p, Step::Translator, Kind::Xliff12);
    let (kit, files) = make(&mut p, &path, &w);
    let mut done = part(&files, "xliff/a.txt.xlf").to_owned();
    for (source, target) in [
        ("Open the door.", "Abre."),
        ("Close it.", "Ciérrala."),
        ("Run.", "Corre."),
    ] {
        done = translate(&done, source, target, "translated");
    }
    // meanwhile
    confirm(&mut p, 0, "Abrid.", T);
    confirm(&mut p, 0, "Abrid.", R1);
    confirm(&mut p, 2, "Cerrad.", T);
    let back = kit::read(done.as_bytes()).unwrap();
    let (_, taken) = p.take_kit(&kit, &back.rows).unwrap();
    assert_eq!((taken.changed, taken.newer.len()), (1, 2));
    assert_eq!(state(&p, 0).0, "Abrid.");
    let two = p.two_versions(&es).unwrap();
    let texts: Vec<_> = two.iter().map(|t| t.waiting.text.chars()).collect();
    assert_eq!(texts, ["Abre.", "Ciérrala."]);
    assert_eq!(two[1].here.as_ref().unwrap().1, 3);
    // the same file again adds nothing
    p.take_kit(&kit, &back.rows).unwrap();
    assert_eq!(p.two_versions(&es).unwrap().len(), 2);

    // theirs: the reviewer has to look at it again
    let (left, why) = p.choose(&[two[0].waiting.clone()], true).unwrap();
    assert!(left == 0 && why.is_none());
    assert_eq!(state(&p, 0), ("Abre.".to_owned(), [true, false, false]));
    let id = p.documents().unwrap()[0].id;
    let first = p.segments(id, &es).unwrap()[0].clone();
    assert_eq!(first.confirmed[0].as_ref().unwrap().by, "Eva");
    p.undo().unwrap();
    assert_eq!(state(&p, 0), ("Abrid.".to_owned(), [true, true, false]));
    // ours
    p.choose(&[two[1].waiting.clone()], false).unwrap();
    assert_eq!(state(&p, 2).0, "Cerrad.");
    assert!(p.two_versions(&es).unwrap().is_empty());
}

#[test]
fn what_waits_is_never_lost() {
    let f = Folder::new("lost");
    let (path, mut p) = project(&f, &[("a.txt", "One. Two.\n\nThree.")]);
    let es = lang("es");
    let w = wish(&p, Step::Translator, Kind::Xliff12);
    let (kit, files) = make(&mut p, &path, &w);
    let done = translate(
        part(&files, "xliff/a.txt.xlf"),
        "One. Two.",
        "Uno. Dos.",
        "translated",
    );
    confirm(&mut p, 0, "UNO. DOS.", T);
    let back = kit::read(done.as_bytes()).unwrap();
    p.take_kit(&kit, &back.rows).unwrap();
    let id = p.documents().unwrap()[0].id;
    let first = p.segments(id, &es).unwrap()[0].id;
    p.set_locked(first, &es, true).unwrap();
    let all = vec![p.two_versions(&es).unwrap()[0].waiting.clone()];
    let (left, why) = p.choose(&all, true).unwrap();
    assert_eq!((left, why.unwrap().key), (1, "segment.locked"));
    p.set_locked(first, &es, false).unwrap();
    // its segment is another one now
    p.split(first, &es, T, 5).unwrap();
    let two = p.two_versions(&es).unwrap();
    assert!(two[0].here.is_none());
    assert_eq!(
        (two[0].waiting.text.chars(), two[0].waiting.source.as_str()),
        ("Uno. Dos.", "One. Two.")
    );
    let (left, why) = p.choose(&all, true).unwrap();
    assert_eq!((left, why.unwrap().key), (1, "segment.missing"));
    // and there again
    p.undo().unwrap();
    assert!(p.two_versions(&es).unwrap()[0].here.is_some());
}

#[test]
fn a_kit_of_a_slice() {
    let f = Folder::new("kit-slice");
    let (path, mut p) = project(&f, &[("a.txt", TEXT)]);
    let id = p.documents().unwrap()[0].id;
    let mut slicing = p.slicing(id, &lang("es")).unwrap();
    slicing.cut(2, Measure::Segments);
    p.set_slicing(id, &slicing).unwrap();
    let mut w = wish(&p, Step::Translator, Kind::Xliff12);
    w.parts[0].slice = Some("2".to_owned());
    let (kit, files) = make(&mut p, &path, &w);
    assert_eq!(kit.segments, 2);
    let xliff = part(&files, "xliff/a.txt (2).xlf");
    assert!(xliff.contains("Close it.") && !xliff.contains("Open the door."));
    w.parts[0].slice = Some("7".to_owned());
    assert_eq!(p.prepare_kit(&path, &w).unwrap_err().key, "kit.no_slice");
}

#[test]
fn a_report_says_who_has_what() {
    let f = Folder::new("progress");
    let (path, mut p) = project(&f, &[("a.txt", TEXT), ("b & c.txt", "One two three four.")]);
    let day = |_: i64| "today".to_owned();
    let report = p.progress_report(&day).unwrap();
    assert_eq!((report.lines.len(), report.steps), (2, 1));
    assert_eq!(report.total.all, 11);
    assert!(report.lines.iter().all(|l| l.stage == Stage::NotBegun));
    for (n, text) in ["Abre.", "¡Hola, {name}!", "Cierra.", "Corre."]
        .into_iter()
        .enumerate()
    {
        confirm(&mut p, n, text, T);
    }
    let mut w = wish(&p, Step::Translator, Kind::Xliff12);
    w.parts.remove(0);
    make(&mut p, &path, &w);
    let report = p.progress_report(&day).unwrap();
    assert_eq!(report.lines[0].stage, Stage::Done);
    assert_eq!(report.lines[1].people.len(), 1);
    assert!(report.lines[1].people[0].contains("Eva"));
    assert_eq!(report.percents(&report.total), [63, 63]);
    // a reviewer has begun: then that is a step
    confirm(&mut p, 0, "Abre.", R1);
    let id = p.documents().unwrap()[0].id;
    let mut slicing = p.slicing(id, &lang("es")).unwrap();
    slicing.cut(2, Measure::Segments);
    slicing.parts[0]
        .people
        .insert("es".to_owned(), "Leo".to_owned());
    p.set_slicing(id, &slicing).unwrap();
    let report = p.progress_report(&day).unwrap();
    let stages: Vec<Stage> = report.lines.iter().map(|l| l.stage).collect();
    assert_eq!(stages, [Stage::Review1, Stage::Review1, Stage::NotBegun]);
    assert_eq!(report.lines[0].people, ["Leo"]);
    let name = |l: &Language| l.to_string();
    let html = report.html("now", "", &name);
    assert!(html.contains("b &amp; c.txt") && html.contains("a.txt [1/2]"));
    let csv = report.csv(&name);
    assert_eq!(csv.lines().count(), 5);
}
