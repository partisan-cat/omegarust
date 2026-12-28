// SPDX-License-Identifier: GPL-3.0-or-later
//! Plural and gender forms as segments of their own, from the file into a project and back into the file, in many formats
//! and languages.

#![expect(clippy::unwrap_used, reason = "a test")]

use std::path::PathBuf;

use omegaq_core::{
    Language, Text,
    formats::{Options, icu::Message},
    project::{Cutting, Project, Segment, Unconfirmed},
    workflow::{Order, Role, Step},
};

const T: Role = Role::Works(Step::Translator);

struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Self {
        let path = std::env::temp_dir().join(format!("omegaq-forms-{name}-{}", std::process::id()));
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

fn options() -> Options {
    Options {
        forms: true,
        ..Options::default()
    }
}

fn project(folder: &Folder, name: &str, text: &[u8], targets: &[&str]) -> (Project, i64) {
    let targets: Vec<Language> = targets.iter().map(|t| lang(t)).collect();
    let file = folder.0.join(format!("{name}.omegaq"));
    let mut p = Project::create(&file, "Forms", &lang("en"), &targets, "Ana").unwrap();
    let d = p
        .add_document(name, text, &options(), &Cutting::Sentences)
        .unwrap();
    (p, d.id)
}

/// The segments of a language: `count: one | # file`.
fn told(p: &Project, d: i64, language: &str) -> Vec<String> {
    let all = p.segments(d, &lang(language)).unwrap();
    all.iter()
        .map(|s| format!("{} | {}", s.context, s.source.written()))
        .collect()
}

/// Confirms each segment that `new` has a text for.
fn translate(p: &mut Project, d: i64, language: &str, new: impl Fn(&Segment) -> Option<Text>) {
    let language = lang(language);
    for s in p.segments(d, &language).unwrap() {
        if let Some(text) = new(&s) {
            p.confirm(s.id, &language, T, Order::SameTime, Some(&text))
                .unwrap();
        }
    }
}

fn exported(p: &Project, d: i64, language: &str) -> String {
    let bytes = p
        .export(d, &lang(language), Unconfirmed::Translation)
        .unwrap();
    String::from_utf8(bytes).unwrap()
}

/// The name of the form in capitals, before the source: so that each place in the file can be told.
fn stamped(s: &Segment) -> Option<Text> {
    let last = s.context.rsplit(": ").next()?;
    let mut text = Text::from(format!("{}~", last.trim_start_matches('=')).as_str());
    text.push_text(&s.source);
    Some(text)
}

const JSON: &str = r##"{
  "files": "{count, plural, =0 {No files} one {# file} other {# files}}",
  "title": "Just a title",
  "found": "{gender, select, male {He found {n, plural, one {a coin} other {# coins}}} female {She found {n, plural, one {a coin} other {# coins}}} other {They found {n, plural, one {a coin} other {# coins}}}} in {place}.",
  "two": "{a, plural, one {# cat} other {# cats}} and {b, plural, one {# dog} other {# dogs}}",
  "quoted": "{n, plural, one {It''s '{'one'}'} other {They''re '{'#'}'}}"
}
"##;

#[test]
fn each_language_has_its_own_forms() {
    let f = Folder::new("languages");
    let (p, d) = project(&f, "a.json", JSON.as_bytes(), &["es", "ru", "ja", "ar"]);
    assert_eq!(
        told(&p, d, "es")[..4],
        [
            "count: =0 | No files",
            "count: one | # file",
            "count: other | # files",
            " | Just a title"
        ]
    );
    let of = |l: &str, start: &str| -> Vec<String> {
        let all = told(&p, d, l).into_iter();
        all.filter(|s| s.starts_with(start))
            .map(|s| s[start.len()..].split(" | ").next().unwrap().to_owned())
            .collect()
    };
    assert_eq!(of("ru", "count: "), ["=0", "one", "few", "many", "other"]);
    assert_eq!(of("ja", "count: "), ["=0", "other"]);
    assert_eq!(
        of("ar", "count: "),
        ["=0", "zero", "one", "two", "few", "many", "other"]
    );
    assert_eq!(
        of("ru", "gender: female, n: "),
        ["one", "few", "many", "other"]
    );
    // the whole sentence, with what is around the forms
    assert!(
        told(&p, d, "ja")
            .contains(&"gender: female, n: other | She found # coins in {place}.".to_owned())
    );
    // two plurals beside each other stay one text
    let two = told(&p, d, "es").into_iter().find(|s| s.contains("cats"));
    assert!(two.unwrap().starts_with(" | {a, plural"));
    // brackets that are characters are shown as they are, and the number is a tag
    let all = p.segments(d, &lang("es")).unwrap();
    let last = &all.last().unwrap().source;
    assert_eq!(last.written(), "They're {#}");
    assert_eq!(last.tags().len(), 1);
}

#[test]
fn nothing_changed_is_the_same_file() {
    let f = Folder::new("same");
    let (p, d) = project(&f, "a.json", JSON.as_bytes(), &["es", "ru"]);
    for l in ["es", "ru"] {
        assert_eq!(exported(&p, d, l), JSON);
    }
}

#[test]
fn the_forms_go_back_into_their_message() {
    let f = Folder::new("back");
    let (mut p, d) = project(&f, "a.json", JSON.as_bytes(), &["ru", "ja"]);
    for l in ["ru", "ja"] {
        translate(&mut p, d, l, |s| {
            s.context.starts_with("count").then(|| stamped(s)).flatten()
        });
    }
    let line = |l: &str| exported(&p, d, l).lines().nth(1).unwrap().to_owned();
    assert_eq!(
        line("ru"),
        r##"  "files": "{count, plural, =0 {0~No files} one {one~# file} few {few~# files} many {many~# files} other {other~# files}}","##
    );
    assert_eq!(
        line("ja"),
        r##"  "files": "{count, plural, =0 {0~No files} other {other~# files}}","##
    );
    // the other lines are as they were
    let rest = |s: &str| s.lines().skip(2).map(str::to_owned).collect::<Vec<_>>();
    assert_eq!(rest(&exported(&p, d, "ru")), rest(JSON));
}

#[test]
fn what_is_translated_in_part() {
    let f = Folder::new("part");
    let text = r##"{"a": "You have {n, plural, one {# file} other {# files}}."}"##;
    let (mut p, d) = project(&f, "a.json", text.as_bytes(), &["ru"]);
    // only "other": the numbers that nobody translated get it too, by ICU's own rule
    translate(&mut p, d, "ru", |s| {
        s.context.ends_with("other").then(|| "много".into())
    });
    assert_eq!(
        exported(&p, d, "ru"),
        r##"{"a": "{n, plural, one {You have # file.} other {много}}"}"##
    );
    translate(&mut p, d, "ru", |s| {
        s.context.ends_with("few").then(|| "2".into())
    });
    assert_eq!(
        exported(&p, d, "ru"),
        r##"{"a": "{n, plural, one {You have # file.} few {2} other {много}}"}"##
    );
}

/// Each file with a message of the same kind, and the message as it is written there in Polish, with all forms
/// translated.
#[test]
fn many_formats() {
    let message = "{n, plural, one {# file} other {# files}}";
    let polish =
        "{n, plural, one {one~# file} few {few~# files} many {many~# files} other {other~# files}}";
    let files = [
        (
            "a.json",
            "{\"a\": {\"b\": \"MESSAGE\"}, \"c\": \"Other\"}\n",
        ),
        ("b.properties", "a.b=MESSAGE\n# note\nc=Other\n"),
        ("c.yml", "en:\n  a: \"MESSAGE\"\n  c: Other\n"),
        (
            "d.po",
            "msgid \"\"\nmsgstr \"\"\n\"Content-Type: text/plain; charset=UTF-8\\n\"\n\nmsgid \"MESSAGE\"\nmsgstr \"\"\n\nmsgid \"Other\"\nmsgstr \"\"\n",
        ),
        (
            "e.xliff",
            "<?xml version=\"1.0\"?>\n<xliff version=\"1.2\" xmlns=\"urn:oasis:names:tc:xliff:document:1.2\"><file original=\"x\" source-language=\"en\" target-language=\"pl\" datatype=\"plaintext\"><body><trans-unit id=\"1\"><source>MESSAGE</source></trans-unit></body></file></xliff>\n",
        ),
        (
            "f.xlf",
            "<?xml version=\"1.0\"?>\n<xliff version=\"2.0\" srcLang=\"en\" trgLang=\"pl\" xmlns=\"urn:oasis:names:tc:xliff:document:2.0\"><file id=\"f\"><unit id=\"1\"><segment><source>MESSAGE</source></segment></unit></file></xliff>\n",
        ),
        (
            "g.resx",
            "<?xml version=\"1.0\"?>\n<root>\n  <data name=\"a\" xml:space=\"preserve\"><value>MESSAGE</value></data>\n</root>\n",
        ),
        ("h.csv", "id,en,pl\na,\"MESSAGE\",\nb,Other,\n"),
        (
            "i.arb",
            "{\n  \"@@locale\": \"en\",\n  \"a\": \"MESSAGE\",\n  \"@a\": {\"description\": \"x\"}\n}\n",
        ),
    ];
    let f = Folder::new("formats");
    for (name, text) in files {
        if name == "i.arb" {
            continue;
        }
        let text = text.replace("MESSAGE", message);
        let (mut p, d) = project(&f, name, text.as_bytes(), &["pl"]);
        let forms = told(&p, d, "pl");
        let forms = forms.iter().filter(|s| s.starts_with("n: ")).count();
        assert_eq!(forms, 4, "{name}: {:?}", told(&p, d, "pl"));
        assert_eq!(exported(&p, d, "pl"), text, "{name}");
        translate(&mut p, d, "pl", |s| {
            s.context.contains("n: ").then(|| stamped(s)).flatten()
        });
        let out = exported(&p, d, "pl");
        assert!(out.contains(polish), "{name}: {out}");
        // and what was written is read as the same translations
        if ["d.po", "e.xliff", "f.xlf", "h.csv"].contains(&name) {
            let (p, d) = project(&f, &format!("again-{name}"), out.as_bytes(), &["pl"]);
            let all = p.segments(d, &lang("pl")).unwrap();
            let done = all.iter().filter(|s| s.context.contains("n: "));
            let texts: Vec<String> = done
                .map(|s| s.target().map(Text::written).unwrap_or_default())
                .collect();
            assert_eq!(
                texts,
                ["one~# file", "few~# files", "many~# files", "other~# files"],
                "{name}"
            );
            // nothing was done to them: the same file
            assert_eq!(exported(&p, d, "pl"), out, "{name}");
        }
    }
}

#[test]
fn one_form_of_a_translated_file_is_changed() {
    let f = Folder::new("changed");
    let text = "msgid \"{n, plural, one {# file} other {# files}}\"\nmsgstr \"{n, plural, one {# archivo} many {# de archivos} other {# archivos}}\"\n";
    let (mut p, d) = project(&f, "a.po", text.as_bytes(), &["es"]);
    // the file has "many", which Spanish needs only for whole millions: it is there to see
    let all = p.segments(d, &lang("es")).unwrap();
    let texts: Vec<String> = all.iter().map(|s| s.target().unwrap().written()).collect();
    assert_eq!(texts, ["# archivo", "# de archivos", "# archivos"]);
    translate(&mut p, d, "es", |s| {
        s.context.ends_with("one").then(|| "un archivo".into())
    });
    assert_eq!(
        exported(&p, d, "es"),
        "msgid \"{n, plural, one {# file} other {# files}}\"\nmsgstr \"{n, plural, one {un archivo} many {# de archivos} other {# archivos}}\"\n"
    );
}

#[test]
fn apostrophes_in_flutter_and_elsewhere() {
    let f = Folder::new("apostrophes");
    let arb = "{\n  \"@@locale\": \"en\",\n  \"a\": \"{n, plural, one {# day} other {# days}}\",\n  \"@a\": {}\n}\n";
    for (name, text, wanted) in [
        ("a.json", arb, "one {l'heure d'{n}} other"),
        (
            "b.json",
            &arb.replace("  \"@@locale\": \"en\",\n", "")
                .replace(",\n  \"@a\": {}", ""),
            "one {l'heure d''{n}} other",
        ),
        (
            "c.json",
            "{\"a\": \"{n, plural, one {it''s #} other {# days}}\"}",
            "one {l''heure d''{n}} other",
        ),
    ] {
        let (mut p, d) = project(&f, name, text.as_bytes(), &["fr"]);
        translate(&mut p, d, "fr", |s| {
            s.context.ends_with("one").then(|| {
                let mut t = Text::from("l'heure d'");
                t.push_tag(omegaq_core::text::TagKind::Literal, "{n}");
                t
            })
        });
        let out = exported(&p, d, "fr");
        assert!(out.contains(wanted), "{out}");
    }
}

#[test]
fn languages_that_come_later_and_old_documents() {
    let f = Folder::new("later");
    let (mut p, d) = project(&f, "a.json", JSON.as_bytes(), &["es"]);
    p.add_language(&lang("cy")).unwrap();
    let all = told(&p, d, "cy");
    let forms = all.iter().filter(|s| s.starts_with("count: ")).count();
    assert_eq!(forms, 7);
    translate(&mut p, d, "cy", stamped);
    let out = exported(&p, d, "cy");
    let json: serde_json::Value = serde_json::from_str(&out).unwrap();
    let files = json["files"].as_str().unwrap();
    let read = Message::read(files, false).unwrap();
    assert_eq!(read.forms().iter().filter(|f| f.there).count(), 7);

    // without the option each message is one text, as before
    let file = f.0.join("old.omegaq");
    let mut p = Project::create(&file, "Old", &lang("en"), &[lang("ru")], "Ana").unwrap();
    let d = p
        .add_document(
            "a.json",
            JSON.as_bytes(),
            &Options::default(),
            &Cutting::Sentences,
        )
        .unwrap()
        .id;
    assert!(told(&p, d, "ru").iter().all(|s| s.starts_with(" | ")));
}

#[test]
fn made_up_translations_are_messages_too() {
    use omegaq_core::pseudo::Pseudo;
    let f = Folder::new("pseudo");
    let (p, d) = project(&f, "a.json", JSON.as_bytes(), &["ar"]);
    let (bytes, _) = p.pseudo(d, &[lang("ar")], Pseudo::default()).unwrap();
    let json: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    for name in ["files", "found", "quoted"] {
        let message = json[name].as_str().unwrap();
        let read = Message::read(message, false).unwrap_or_else(|| panic!("{message}"));
        let of = |path: &str| {
            read.forms()
                .iter()
                .any(|f| f.there && f.name().ends_with(path))
        };
        assert!(of("few") && of("two"), "{message}");
    }
}

#[test]
fn the_number_in_a_choice_in_a_plural() {
    let f = Folder::new("number");
    // in the forms of the inner choice "#" is a character for ICU: the number has to be spelled there
    let text = r##"{"a": "{n, plural, one {# day: {who, select, male {he} other {# they}}} other {many}}", "b": "{n, plural, offset:1 other {# and {who, select, male {he} other {they}}}}"}"##;
    let (mut p, d) = project(&f, "a.json", text.as_bytes(), &["de"]);
    let all = told(&p, d, "de");
    assert_eq!(all[0], "n: one, who: male | {n, number} day: he");
    assert_eq!(all[1], "n: one, who: other | {n, number} day: # they");
    // with an offset the number is another one, and there is no other way to say it
    assert!(all.last().unwrap().starts_with(" | {n, plural, offset:1"));
    translate(&mut p, d, "de", |s| {
        s.context.ends_with("male").then(|| s.source.clone())
    });
    let out = exported(&p, d, "de");
    let wanted = "one {{who, select, male {{n, number} day: he} other {{n, number} day: # they}}} other {many}}";
    assert!(out.contains(wanted), "{out}");
}

/// 300 messages by chance, with everything that ICU allows in each other. What comes out was read and filled in with
/// ICU itself (its Python version, 10 numbers and 3 genders for each): the same texts as from the original.
#[test]
fn as_icu_itself_read_them() {
    use omegaq_core::pseudo::Pseudo;
    let f = Folder::new("icu");
    let messages = include_bytes!("data/icu-messages.json");
    let (p, d) = project(&f, "icu.json", messages, &["en-GB"]);
    let how = Pseudo {
        longer: 0,
        brackets: false,
        ..Pseudo::default()
    };
    let (bytes, _) = p.pseudo(d, &[lang("en-GB")], how).unwrap();
    let wanted = include_str!("data/icu-messages-made-up.json");
    let out = String::from_utf8(bytes).unwrap();
    for (a, b) in out.lines().zip(wanted.lines()) {
        assert_eq!(a, b);
    }
    assert_eq!(out.len(), wanted.len());
}

const PGS: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<xliff xmlns="urn:oasis:names:tc:xliff:document:2.2" xmlns:pgs="urn:oasis:names:tc:xliff:pgs:1.0" version="2.2" srcLang="en" trgLang="pl">
  <file id="f1">
    <unit id="tu1" name="file_deleted" pgs:switch="plural:file_count">
      <segment id="s0" pgs:case="0">
        <source>You deleted no file.</source>
      </segment>
      <segment id="s1" pgs:case="one">
        <source>You deleted one file.</source>
      </segment>
      <segment id="s2" pgs:case="other">
        <source>You deleted <ph id="1" disp="file_count"/> files. Well done.</source>
      </segment>
    </unit>
    <unit id="tu2" pgs:switch="gender:host plural:n">
      <segment id="a" pgs:case="feminine other"><source>She has {n} guests</source></segment>
      <segment id="b" pgs:case="other other"><source>They have {n} guests</source></segment>
    </unit>
    <unit id="tu3"><segment id="c"><source>Plain</source></segment></unit>
  </file>
</xliff>
"#;

#[test]
fn forms_of_xliff_2_2() {
    let f = Folder::new("xliff22");
    let (mut p, d) = project(&f, "a.xlf", PGS.as_bytes(), &["pl"]);
    assert_eq!(
        told(&p, d, "pl"),
        [
            "file_deleted · file_count: 0 | You deleted no file.",
            "file_deleted · file_count: one | You deleted one file.",
            "file_deleted · file_count: few | You deleted <ph id=\"1\" disp=\"file_count\"/> files. Well done.",
            "file_deleted · file_count: many | You deleted <ph id=\"1\" disp=\"file_count\"/> files. Well done.",
            "file_deleted · file_count: other | You deleted <ph id=\"1\" disp=\"file_count\"/> files. Well done.",
            "host: feminine, n: one | She has {n} guests",
            "host: feminine, n: few | She has {n} guests",
            "host: feminine, n: many | She has {n} guests",
            "host: feminine, n: other | She has {n} guests",
            "host: other, n: one | They have {n} guests",
            "host: other, n: few | They have {n} guests",
            "host: other, n: many | They have {n} guests",
            "host: other, n: other | They have {n} guests",
            " | Plain",
        ]
    );
    assert_eq!(exported(&p, d, "pl"), PGS);
    translate(&mut p, d, "pl", |s| {
        (s.context.contains("file_count") && !s.context.ends_with("many")).then(|| stamped(s))?
    });
    let out = exported(&p, d, "pl");
    let few = r#"      <segment id="s2-few" pgs:case="few" state="translated">
        <source>You deleted <ph id="1-few" disp="file_count"/> files. Well done.</source>
        <target>few~You deleted <ph id="1-few" disp="file_count"/> files. Well done.</target>
      </segment>
      <segment id="s2" pgs:case="other" state="translated">
        <source>You deleted <ph id="1" disp="file_count"/> files. Well done.</source>
        <target>other~You deleted <ph id="1" disp="file_count"/> files. Well done.</target>
      </segment>
    </unit>
    <unit id="tu2""#;
    assert!(out.contains(few), "{out}");
    // all else is as it was
    assert!(
        out.ends_with(PGS.split_once("<unit id=\"tu2\"").unwrap().1),
        "{out}"
    );
    // and it is read again as what was written
    let (p, d) = project(&f, "b.xlf", out.as_bytes(), &["pl"]);
    let all = p.segments(d, &lang("pl")).unwrap();
    let done = all
        .iter()
        .filter_map(|s| s.target().map(|t| (s.context.as_str(), t.written())));
    let done: Vec<_> = done.map(|(c, _)| c.rsplit(' ').next().unwrap()).collect();
    assert_eq!(done, ["0", "one", "few", "other"]);
    assert_eq!(exported(&p, d, "pl"), out);
}

#[test]
fn a_language_without_a_form_that_the_file_has() {
    let f = Folder::new("xliff22ja");
    let text = PGS.replace("trgLang=\"pl\"", "trgLang=\"ja\"");
    let (mut p, d) = project(&f, "a.xlf", text.as_bytes(), &["ja"]);
    let all = told(&p, d, "ja");
    assert_eq!(all.iter().filter(|s| s.contains("file_count: ")).count(), 2);
    translate(&mut p, d, "ja", |s| {
        s.context.contains("host").then(|| stamped(s))?
    });
    translate(&mut p, d, "ja", |s| {
        s.context.contains("file_count: other").then(|| "多".into())
    });
    let out = exported(&p, d, "ja");
    // Japanese has no "one", but the file has a place for it
    assert!(
        out.contains("<source>You deleted one file.</source>\n        <target>多</target>"),
        "{out}"
    );
    assert_eq!(
        out.matches("<segment").count(),
        text.matches("<segment").count()
    );
}

#[test]
fn qa_knows_the_forms() {
    use omegaq_core::{
        qa::{Check, Checker, Item, Profile},
        terms::Glossary,
    };
    let f = Folder::new("qa");
    let text = r##"{"a": "{n, plural, =0 {# files} one {# file} other {# files}}", "b": "{n, plural, one {# file} other {# files}}"}"##;
    let (mut p, d) = project(&f, "a.json", text.as_bytes(), &["es", "ru"]);
    for l in ["es", "ru"] {
        // no form says its number, and each has another word
        translate(&mut p, d, l, |s| {
            let word = s.context.rsplit(' ').next()?.trim_start_matches('=');
            Some(Text::from(word))
        });
    }
    let found = |l: &str, check: Check| -> Vec<String> {
        let language = lang(l);
        let all = p.segments(d, &language).unwrap();
        let items: Vec<Item> = all
            .iter()
            .enumerate()
            .map(|(i, s)| Item::of(s, 0, i, false))
            .collect();
        let (none, _) = Glossary::open(&lang("en"), &language, &[]);
        let profile = Profile::default();
        let found = Checker::new(&profile, &language).all(&items, &none, |_| true);
        let rows = found.unwrap().into_iter().filter(|f| f.check == check);
        rows.map(|f| all[f.row].context.clone()).collect()
    };
    // "one" is only 1 in Spanish; in Russian it is 21 too, and then the number has to be there
    assert_eq!(found("es", Check::MissingTags), ["n: other", "n: other"]);
    assert_eq!(
        found("ru", Check::MissingTags),
        [
            "n: one", "n: few", "n: many", "n: other", "n: one", "n: few", "n: many", "n: other"
        ]
    );
    // the same source with other translations, but in other forms
    assert!(found("ru", Check::SameSource).is_empty());
}
