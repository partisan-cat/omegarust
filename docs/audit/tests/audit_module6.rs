// SPDX-License-Identifier: GPL-3.0-or-later
//! What the audit of module 6 found (2026-12-26). Each test fails on the files as they were then, and says which
//! finding of the report it is.
#![allow(clippy::unwrap_used)]

use std::{path::PathBuf, time::Instant};

use omegaq_core::{
    Language, TagKind, Text,
    formats::{Format, Options as FileOptions},
    project::{Cutting, Origin, Project, Unconfirmed},
    review::{self, Kind, Options},
    tracked::{Mark, Tracked},
    workflow::{Order, Role, Step},
};

const T: Role = Role::Works(Step::Translator);
const R1: Role = Role::Works(Step::Reviewer1);

/// A new project with one document, in a folder of its own.
fn project(name: &str, file: &str, text: &str, cutting: &Cutting) -> (Project, i64, Language) {
    let folder: PathBuf =
        std::env::temp_dir().join(format!("omegaq-audit6-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).unwrap();
    let (en, es): (Language, Language) = ("en".parse().unwrap(), "es".parse().unwrap());
    let mut p = Project::create(
        &folder.join("p.omegaq"),
        "Audit",
        &en,
        std::slice::from_ref(&es),
        "Ana",
    )
    .unwrap();
    let options = FileOptions::default();
    let document = p
        .add_document(file, text.as_bytes(), &options, cutting)
        .unwrap()
        .id;
    (p, document, es)
}

fn options(kind: Kind) -> Options {
    Options {
        kind,
        names: true,
        protect: true,
    }
}

fn swapped(bytes: &[u8], from: &str, to: &str) -> Vec<u8> {
    String::from_utf8(bytes.to_vec())
        .unwrap()
        .replace(from, to)
        .into_bytes()
}

/// Finding 2. An XLIFF review file comes back with one word changed in a segment that the translator had confirmed.
/// The file's state confirms it for the reviewer, as decided. Undo, once, must bring back what was there: it left
/// the reviewer's text as a draft with tracked changes.
#[test]
fn an_xliff_review_file_is_one_change_to_take_back() {
    for kind in [Kind::Xliff12, Kind::Xliff20, Kind::Xliff22] {
        let (mut p, document, es) = project(
            kind.name(),
            "a.txt",
            "Open the door.\n",
            &Cutting::Sentences,
        );
        let id = p.segments(document, &es).unwrap()[0].id;
        p.confirm(
            id,
            &es,
            T,
            Order::SameTime,
            Some(&Text::from("Abrir la puerta.")),
        )
        .unwrap();
        let before = p.segments(document, &es).unwrap().remove(0);

        let file = p
            .review("a.txt", &[document], &es, None, options(kind))
            .unwrap();
        let back = review::read(&swapped(&file, "Abrir", "Abrí")).unwrap();
        let taken = p.take_review(&es, R1, &back, "Eva").unwrap();
        assert_eq!(taken.changed, 1, "{}", kind.name());

        p.undo().unwrap();
        let after = p.segments(document, &es).unwrap().remove(0);
        assert_eq!(after.target(), before.target(), "{}", kind.name());
        assert_eq!(after.draft, None, "{}: a draft is left", kind.name());
        assert_eq!(
            after.tracked,
            None,
            "{}: tracked changes are left",
            kind.name()
        );
        let by = |s: &omegaq_core::project::Segment| -> Vec<bool> {
            s.confirmed.iter().map(Option::is_some).collect()
        };
        assert_eq!(by(&after), by(&before), "{}", kind.name());
    }
}

/// Finding 5. A review file whose rows were all changed in the project since it was made: nothing is taken, the rows
/// are listed. That must not take four times as long for each doubling of the rows (3,000 rows took 33 seconds,
/// 6,000 took 156).
#[test]
fn a_review_file_whose_rows_are_newer_here_is_read_quickly() {
    let time = |rows: usize| -> f64 {
        let text: String = (0..rows)
            .map(|i| format!("Sentence number {i} here.\n\n"))
            .collect();
        let (mut p, document, es) = project(
            &format!("newer{rows}"),
            "big.txt",
            &text,
            &Cutting::Sentences,
        );
        let segments = p.segments(document, &es).unwrap();
        let all = |p: &mut Project, word: &str| {
            p.together(|p| {
                for s in &segments {
                    let text = Text::from(format!("{word} {}", s.source.spelled()).as_str());
                    p.register(s.id, &es, T, Some(&text), Origin::Typed)?;
                }
                Ok(())
            })
            .unwrap();
        };
        all(&mut p, "Hola");
        let file = p
            .review("big.txt", &[document], &es, None, options(Kind::Xliff20))
            .unwrap();
        // the project goes on, and the reviewer changes every row
        all(&mut p, "Buenas");
        let back = review::read(&swapped(&file, "Hola", "Saludos")).unwrap();
        let start = Instant::now();
        let taken = p.take_review(&es, T, &back, "Eva").unwrap();
        assert_eq!((taken.changed, taken.newer.len()), (0, rows));
        start.elapsed().as_secs_f64()
    };
    let (few, many) = (time(250), time(1000));
    assert!(
        many < few * 8.0 + 0.5,
        "250 rows took {few:.2} s, 1000 rows took {many:.2} s"
    );
}

/// Finding 4. Excel takes 32,767 characters in a cell. A longer translation is cut in the Excel review file, and
/// when that file comes back as it went out, the cut text took the place of the whole one.
#[test]
fn a_long_translation_comes_back_whole_from_excel() {
    let (mut p, document, es) = project(
        "long",
        "a.txt",
        "One long paragraph.\n",
        &Cutting::Paragraphs,
    );
    let id = p.segments(document, &es).unwrap()[0].id;
    let long: String = (0..7000).map(|i| format!("palabra{i} ")).collect();
    let long = Text::from(long.trim());
    p.confirm(id, &es, T, Order::SameTime, Some(&long)).unwrap();

    // not written, or written so that nothing is lost: either is fine
    if let Ok(file) = p.review("a.txt", &[document], &es, None, options(Kind::Excel))
        && let Ok(back) = review::read(&file)
    {
        p.take_review(&es, R1, &back, "Eva").unwrap();
    }
    let now = p.segments(document, &es).unwrap().remove(0);
    assert_eq!(
        now.target().map(|t| t.chars().len()),
        Some(long.chars().len())
    );
}

/// Finding 6. The inside of a tag may be changed "only so that the file stays whole". These six are taken for an
/// Android file and make it one that an XML program refuses: characters that XML does not have, numbers written
/// wrong, a prefix that nothing declares, and a space that is not one of XML's.
#[test]
fn a_changed_tag_keeps_an_android_file_whole() {
    let mut text = Text::default();
    text.push_tag(TagKind::Open, "<a href=\"x\">");
    let link = &text.tags()[0];
    for bad in [
        "<a href=\"&#0;\">",
        "<a href=\"&#xD800;\">",
        "<a href=\"&#+5;\">",
        "<a href=\"&#x+41;\">",
        "<a q:a=\"1\">",
        "<a href=\"y\"\u{2028}id=\"1\">",
    ] {
        assert!(
            Format::Android.changed_tag(link, bad).is_err(),
            "taken: {bad}"
        );
    }
    // and these are fine
    for good in ["<a href=\"y?a=1&amp;b=2\">", "<a href=\"&#233;\" id='1'>"] {
        assert!(
            Format::Android.changed_tag(link, good).is_ok(),
            "refused: {good}"
        );
    }
}

/// Finding 6, second part. In a PO file `%s` may become another placeholder. A text that starts with a backslash is
/// written as it is, as if it were an escape of the file: `msgstr "Copy \ now"`, which gettext refuses.
#[test]
fn a_changed_placeholder_keeps_a_po_file_whole() {
    let po = "msgid \"\"\nmsgstr \"Language: es\\n\"\n\nmsgid \"Copy %s now\"\nmsgstr \"\"\n";
    for new in ["\\", "\\ %s", "\\\\\""] {
        let (mut p, document, es) = project("po", "a.po", po, &Cutting::Sentences);
        let segments = p.segments(document, &es).unwrap();
        let s = segments
            .iter()
            .find(|s| !s.source.tags().is_empty())
            .unwrap();
        let Ok(code) = Format::Po.changed_tag(&s.source.tags()[0], new) else {
            continue;
        };
        let text = s.source.clone().with_code(0, &code);
        p.confirm(s.id, &es, T, Order::SameTime, Some(&text))
            .unwrap();
        let out =
            String::from_utf8(p.export(document, &es, Unconfirmed::Translation).unwrap()).unwrap();
        let line = out
            .lines()
            .rev()
            .find(|l| l.starts_with("msgstr \""))
            .unwrap();
        let inside = line
            .strip_prefix("msgstr \"")
            .and_then(|l| l.strip_suffix('"'));
        let inside = inside.unwrap_or_else(|| panic!("for {new:?} the line is {line}"));
        let mut chars = inside.chars();
        while let Some(c) = chars.next() {
            assert_ne!(c, '"', "for {new:?} the line is {line}");
            if c == '\\' {
                let next = chars.next();
                assert!(
                    next.is_some_and(|n| "\\\"ntrabfv".contains(n)),
                    "for {new:?} the line is {line}"
                );
            }
        }
    }
}

/// Finding 7. Ana added a word, Ben took it out again. "Reject all" must bring back the text as it was before the
/// changes and leave none: it brought back Ana's word, as a change still to decide on. (If that is meant, this
/// test goes; then "Reject in document" needs to say that changes are left.)
#[test]
fn rejecting_all_changes_brings_back_the_text_before() {
    let first = Text::from("Guardar el archivo");
    let mut tracked = Tracked::of(&first);
    let mark = |by: &str, at: i64| Mark {
        by: by.to_owned(),
        at,
    };
    tracked.change(
        &Text::from("Guardar ahora el archivo"),
        Some(&mark("Ana", 1000)),
    );
    tracked.change(
        &Text::from("Guardar el archivo nuevo"),
        Some(&mark("Ben", 2000)),
    );
    assert_eq!(tracked.before(), first);

    tracked.decide(false, |_| true);
    assert_eq!(tracked.text(), first);
    assert!(!tracked.has_changes(), "left: {}", tracked.marked());
}

/// Finding 1. A review file says nowhere that is checked which language it is of. The Spanish file, taken while
/// working on French, must change nothing: it put the Spanish texts in the place of the French ones, as drafts.
#[test]
fn a_review_file_of_another_language_changes_nothing() {
    let folder = std::env::temp_dir().join(format!("omegaq-audit6-{}-two", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).unwrap();
    let languages: Vec<Language> = ["en", "es", "fr"]
        .iter()
        .map(|l| l.parse().unwrap())
        .collect();
    let (en, es, fr) = (&languages[0], &languages[1], &languages[2]);
    let mut p = Project::create(
        &folder.join("p.omegaq"),
        "Audit",
        en,
        &languages[1..],
        "Ana",
    )
    .unwrap();
    let text = "Open the door.\n\nClose it.\n";
    let added = p.add_document(
        "a.txt",
        text.as_bytes(),
        &FileOptions::default(),
        &Cutting::Sentences,
    );
    let document = added.unwrap().id;
    for s in p.segments(document, es).unwrap() {
        let spanish = Text::from(format!("ES {}", s.source.spelled()).as_str());
        let french = Text::from(format!("FR {}", s.source.spelled()).as_str());
        p.confirm(s.id, es, T, Order::SameTime, Some(&spanish))
            .unwrap();
        p.confirm(s.id, fr, T, Order::SameTime, Some(&french))
            .unwrap();
    }
    for kind in Kind::ALL {
        let file = p
            .review("a.txt", &[document], es, None, options(kind))
            .unwrap();
        // refused, or nothing taken: either is fine
        if let Ok(back) = review::read(&file) {
            let _ = p.take_review(fr, R1, &back, "Eva");
        }
        for s in p.segments(document, fr).unwrap() {
            let now = s.target().map(Text::spelled).unwrap_or_default();
            assert!(
                now.starts_with("FR "),
                "{}: French is now {now:?}",
                kind.name()
            );
        }
    }
}

/// Finding 3. A review file is taken, and the change is taken back with Undo: for example because it was taken
/// under the wrong name. Taking the same file again must do what it did the first time. It did nothing: the rows
/// counted as "changed here since the file was made".
#[test]
fn a_review_file_is_taken_again_after_undo() {
    for kind in [Kind::Word, Kind::Excel] {
        let (mut p, document, es) = project(
            &format!("again-{}", kind.name()),
            "a.txt",
            "Open the door.\n",
            &Cutting::Sentences,
        );
        let id = p.segments(document, &es).unwrap()[0].id;
        p.confirm(
            id,
            &es,
            T,
            Order::SameTime,
            Some(&Text::from("Abrir la puerta.")),
        )
        .unwrap();
        let file = p
            .review("a.txt", &[document], &es, None, options(kind))
            .unwrap();

        // the reviewer's word, in the part of the file that has the texts
        let mut from = zip::ZipArchive::new(std::io::Cursor::new(&file)).unwrap();
        let mut to = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        for i in 0..from.len() {
            use std::io::{Read as _, Write as _};
            let mut part = from.by_index(i).unwrap();
            let name = part.name().unwrap().into_owned();
            let mut data = Vec::new();
            part.read_to_end(&mut data).unwrap();
            if name.ends_with(".xml") {
                data = swapped(&data, "Abrir", "Abrí");
            }
            to.start_file(name, zip::write::SimpleFileOptions::default())
                .unwrap();
            to.write_all(&data).unwrap();
        }
        let file = to.finish().unwrap().into_inner();

        let back = review::read(&file).unwrap();
        assert_eq!(
            p.take_review(&es, R1, &back, "Eva").unwrap().changed,
            1,
            "{}",
            kind.name()
        );
        p.undo().unwrap();
        let again = p.take_review(&es, R1, &back, "Eva").unwrap();
        assert_eq!(
            (again.changed, again.newer.len()),
            (1, 0),
            "{}",
            kind.name()
        );
    }
}

/// Small note. A highlight over a part that ends inside a letter (a place that is not between two characters) must
/// be refused, not stop the program. The editor does not ask for such a part; this is for whoever calls it next.
#[test]
fn a_highlight_inside_a_letter() {
    let (mut p, document, es) = project("mark", "a.txt", "One.\n", &Cutting::Paragraphs);
    let id = p.segments(document, &es).unwrap()[0].id;
    let text = Text::from("ñandú es");
    p.confirm(id, &es, T, Order::SameTime, Some(&text)).unwrap();
    p.highlight(id, &es, true, &text, 0..3, Some(1)).unwrap();
    // "ñ" is two bytes: 1 is inside it
    let _ = p.highlight(id, &es, true, &text, 1..2, Some(2));
}
