// SPDX-License-Identifier: GPL-3.0-or-later
//! The project as a whole: later languages, names of documents, taking them out and putting them back.
#![allow(clippy::unwrap_used)]

use std::path::PathBuf;

use omegaq_core::{
    Language, Text,
    formats::Options,
    project::{Cutting, Project, Unconfirmed},
    segmentation::{After, OwnRules, SplitRule},
    workflow::{Order, Role, Step},
};

const T: Role = Role::Works(Step::Translator);

struct File(PathBuf);

impl File {
    fn new(name: &str) -> Self {
        let path =
            std::env::temp_dir().join(format!("omegaq-{name}-{}.omegaq", std::process::id()));
        let out = Self(path);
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
    p.add_document(
        name,
        text.as_bytes(),
        &Options::default(),
        &Cutting::Sentences,
    )
    .unwrap()
    .id
}

/// Source and translation of each segment.
fn list(p: &Project, document: i64, language: &str) -> Vec<(String, String)> {
    let all = p.segments(document, &lang(language)).unwrap();
    let text = |t: Option<&Text>| t.map(Text::spelled).unwrap_or_default();
    all.iter()
        .map(|s| (s.source.spelled(), text(s.target())))
        .collect()
}

fn translate(p: &mut Project, document: i64, language: &str, row: usize, text: &str) {
    let id = p.segments(document, &lang(language)).unwrap()[row].id;
    p.confirm(id, &lang(language), T, Order::SameTime, Some(&text.into()))
        .unwrap();
}

#[test]
fn a_language_that_comes_later() {
    let f = File::new("later");
    let mut p = new(&f, &["es"]);
    let text = add(&mut p, "a.txt", "One. Two.\n\nThree.\n");
    // the column of the only language has no name of its own; the French one was not of the project
    let table = add(
        &mut p,
        "b.csv",
        "ID,English,Spanish,French\nk1,Start,Inicio,\nk2,Stop,,Arrêt\n",
    );
    translate(&mut p, text, "es", 0, "Uno.");
    // one language joins two segments; the others have them as they came
    let ids: Vec<i64> = p
        .segments(text, &lang("es"))
        .unwrap()
        .iter()
        .map(|s| s.id)
        .collect();
    p.join(ids[0], &lang("es"), T).unwrap();
    let before = (list(&p, text, "es"), list(&p, table, "es"));

    let new = p.add_language(&lang("fr")).unwrap();
    assert_eq!((new.language, new.translations), (lang("fr"), 1));
    assert_eq!(before, (list(&p, text, "es"), list(&p, table, "es")));
    assert_eq!(list(&p, text, "fr").len(), 3);
    assert!(list(&p, text, "fr").iter().all(|(_, t)| t.is_empty()));
    assert_eq!(list(&p, table, "fr")[1].1, "Arrêt");
    // each goes in its own column
    translate(&mut p, table, "fr", 0, "Début");
    translate(&mut p, table, "es", 1, "Alto");
    let out = |p: &Project, l: &str| {
        let bytes = p.export(table, &lang(l), Unconfirmed::Translation).unwrap();
        String::from_utf8(bytes).unwrap()
    };
    assert_eq!(
        out(&p, "fr"),
        "ID,English,Spanish,French\nk1,Start,Inicio,Début\nk2,Stop,,Arrêt\n"
    );
    assert_eq!(
        out(&p, "es"),
        "ID,English,Spanish,French\nk1,Start,Inicio,\nk2,Stop,Alto,Arrêt\n"
    );
    // one that the file has no column for gets a new one
    assert_eq!(p.add_language(&lang("it")).unwrap().translations, 0);
    translate(&mut p, table, "it", 0, "Inizio");
    assert!(out(&p, "it").starts_with("ID,English,Spanish,French,it\nk1,Start,Inicio,,Inizio\n"));

    assert!(p.add_language(&lang("fr")).is_err());
    assert!(p.add_language(&lang("en")).is_err());
    drop(p);
    let p = Project::open(&f.0, "Ana").unwrap();
    assert_eq!(p.targets().count(), 3);
    assert_eq!(list(&p, table, "fr")[0].1, "Début");
    p.check().unwrap();
}

#[test]
fn a_column_of_the_only_language_stays_its_own() {
    use omegaq_core::formats::table::{Column, Role as Holds, SheetColumns, Table};
    let f = File::new("only");
    let mut p = new(&f, &["es"]);
    let column = |index, role| Column {
        index,
        role,
        ..Column::default()
    };
    let sheet = SheetColumns {
        columns: vec![column(0, Holds::Source), column(1, Holds::Target)],
        ..SheetColumns::default()
    };
    let options = Options {
        table: Some(Table {
            sheets: vec![sheet],
            separator: Some(','),
        }),
        ..Options::default()
    };
    let csv = b"Text,Translation\nStart,Inicio\n";
    let id = p.add_document("a.csv", csv, &options, &Cutting::Sentences);
    let id = id.unwrap().id;
    p.add_language(&lang("fr")).unwrap();
    assert_eq!(list(&p, id, "fr")[0].1, "");
    translate(&mut p, id, "fr", 0, "Début");
    let out = p.export(id, &lang("fr"), Unconfirmed::Translation).unwrap();
    assert_eq!(out, "Text,Translation,fr\nStart,Inicio,Début\n".as_bytes());
}

#[test]
fn documents_with_another_name_out_and_back() {
    let f = File::new("out");
    let mut p = new(&f, &["es", "fr"]);
    let a = add(&mut p, "a.txt", "One. Two.");
    let b = add(&mut p, "b.txt", "Three.");
    translate(&mut p, a, "es", 0, "Uno.");
    for bad in ["B.TXT", "c.po", "c/d.txt", "c?.txt", " ", "txt"] {
        assert!(p.rename_document(a, bad).is_err(), "{bad}");
    }
    p.rename_document(a, "Início.txt").unwrap();
    assert_eq!(p.documents().unwrap()[0].name, "Início.txt");

    p.remove_document(a).unwrap();
    assert!(p.remove_document(a).is_err());
    assert_eq!(p.documents().unwrap().len(), 1);
    assert_eq!(p.removed_documents().unwrap()[0].name, "Início.txt");
    assert!(!p.can_undo());
    // a new one of that name; the old one cannot come back beside it
    let c = add(&mut p, "Início.txt", "Other.");
    assert!(p.put_back_document(a).is_err());
    p.rename_document(c, "c.txt").unwrap();
    // a language that comes while it is out
    p.add_language(&lang("it")).unwrap();
    p.put_back_document(a).unwrap();
    assert_eq!(list(&p, a, "es")[0].1, "Uno.");
    assert_eq!(list(&p, a, "it").len(), 2);

    // only what is out can be deleted
    assert!(p.delete_document(b).is_err());
    p.remove_document(b).unwrap();
    p.delete_document(b).unwrap();
    assert!(p.removed_documents().unwrap().is_empty());
    p.check().unwrap();
    drop(p);
    let p = Project::open(&f.0, "Ana").unwrap();
    assert_eq!(p.documents().unwrap().len(), 2);
}

#[test]
fn how_far_the_documents_are() {
    let f = File::new("far");
    let mut p = new(&f, &["es", "fr"]);
    let a = add(&mut p, "a.txt", "One two. Three.");
    let b = add(&mut p, "b.txt", "Four.");
    translate(&mut p, a, "es", 0, "Uno dos.");
    let es = p.stands(&lang("es")).unwrap();
    assert_eq!(
        (es[&a].segments, es[&a].translated, es[&a].confirmed),
        (2, 1, [1, 0, 0])
    );
    assert_eq!((es[&a].percent(0), es[&a].percent(1)), (50, 0));
    let mut all = es[&a];
    all.add(&es[&b]);
    assert_eq!((all.segments, all.percent(0)), (3, 33));
    assert_eq!(p.stands(&lang("fr")).unwrap()[&a].translated, 0);
    assert_eq!(p.size_of(a, &lang("fr")).unwrap().words, 3);
}

#[test]
fn documents_cut_by_rules_of_ones_own() {
    let f = File::new("cut");
    let mut p = new(&f, &["es"]);
    let rule = |split, text: &str| SplitRule {
        split,
        after: After::Typed(text.to_owned()),
    };
    let own = OwnRules {
        rules: vec![rule(true, ";"), rule(false, "P.A.N.I.C.")],
        alone: false,
    };
    let po = "msgid \"\"\nmsgstr \"Language: es\\n\"\n\n\
              msgid \"Take it; go. P.A.N.I.C. Now.\"\nmsgstr \"Tómalo; ve. P.A.N.I.C. Ya.\"\n";
    let id = p.add_document(
        "a.po",
        po.as_bytes(),
        &Options::default(),
        &Cutting::Own(own),
    );
    let id = id.unwrap().id;
    // the translations of the file are cut in the same places
    let there = list(&p, id, "es");
    let there: Vec<(&str, &str)> = there
        .iter()
        .map(|(a, b)| (a.as_str(), b.as_str()))
        .collect();
    let wanted = [
        ("Take it;", "Tómalo;"),
        ("go.", "ve."),
        ("P.A.N.I.C. Now.", "P.A.N.I.C. Ya."),
    ];
    assert_eq!(there[there.len() - 3..], wanted);
    translate(&mut p, id, "es", there.len() - 2, "vete.");
    let out = p.export(id, &lang("es"), Unconfirmed::Translation).unwrap();
    let out = String::from_utf8(out).unwrap();
    assert!(
        out.contains("msgstr \"Tómalo; vete. P.A.N.I.C. Ya.\""),
        "{out}"
    );
}

#[test]
fn drafts_are_taken_back_like_any_other_change() {
    let f = File::new("drafts");
    let mut p = new(&f, &["es"]);
    let id = add(&mut p, "a.txt", "One. Two.");
    let es = lang("es");
    let ids: Vec<i64> = p.segments(id, &es).unwrap().iter().map(|s| s.id).collect();
    translate(&mut p, id, "es", 0, "Uno.");
    // saved twice while somebody types: one change
    p.keep_draft(ids[1], &es, T, &"D".into()).unwrap();
    p.keep_draft(ids[1], &es, T, &"Dos.".into()).unwrap();
    p.draft_done();
    p.keep_draft(ids[1], &es, T, &"Dos!".into()).unwrap();
    p.keep_draft(ids[0], &es, T, &"Una.".into()).unwrap();
    let now = |p: &Project| {
        let all = list(p, id, "es").into_iter().map(|(_, t)| t);
        all.collect::<Vec<_>>().join(" ")
    };
    assert_eq!(now(&p), "Una. Dos!");
    for (segment, text) in [
        (ids[0], "Uno. Dos!"),
        (ids[1], "Uno. Dos."),
        (ids[1], "Uno. "),
    ] {
        assert_eq!(p.undo().unwrap(), Some(segment));
        assert_eq!(now(&p), text);
    }
    // typed and rubbed out again: nothing to take back
    p.keep_draft(ids[1], &es, T, &"X".into()).unwrap();
    p.keep_draft(ids[1], &es, T, &"".into()).unwrap();
    // the draft left the confirmation as it was, and the history does not tell of it
    assert!(p.segments(id, &es).unwrap()[0].confirmed[0].is_some());
    assert!(p.history(ids[1], &es).unwrap().is_empty());
    p.undo().unwrap();
    assert_eq!(now(&p), " ");
    assert_eq!(p.undo().unwrap(), None);
}

#[test]
fn an_earlier_role_may_change_what_a_later_one_confirmed_if_the_project_says_so() {
    let f = File::new("open");
    let mut p = new(&f, &["es"]);
    let id = add(&mut p, "a.txt", "One.");
    let es = lang("es");
    translate(&mut p, id, "es", 0, "Uno.");
    let one = p.segments(id, &es).unwrap()[0].id;
    let r2 = Role::Works(Step::Reviewer2);
    p.confirm(one, &es, r2, Order::SameTime, None).unwrap();
    let text = "Una.".into();
    assert!(
        p.confirm(one, &es, T, Order::SameTime, Some(&text))
            .is_err()
    );
    p.set_open_to_earlier(true).unwrap();
    drop(p);
    let mut p = Project::open(&f.0, "Ana").unwrap();
    assert!(p.open_to_earlier());
    p.confirm(one, &es, T, Order::SameTime, Some(&text))
        .unwrap();
    let s = p.segments(id, &es).unwrap().remove(0);
    assert!(s.confirmed[0].is_some() && s.confirmed[2].is_none());
}

#[test]
fn a_project_has_its_platforms() {
    use omegaq_core::terms::Platform;
    let f = File::new("platforms");
    let mut p = new(&f, &["es"]);
    assert!(p.platforms().unwrap().is_empty());
    let mut all = Platform::usual();
    all.push(Platform::default());
    p.set_platforms(&all).unwrap();
    drop(p);
    let p = Project::open(&f.0, "Ana").unwrap();
    assert_eq!(p.platforms().unwrap(), Platform::usual());
}

#[test]
fn a_segment_in_the_other_languages() {
    use omegaq_core::workflow::{Role, Step};
    let f = File::new("elsewhere");
    let mut p = new(&f, &["es", "fr", "pt"]);
    let d = add(&mut p, "a.txt", "One is here. Two is there.");
    let [es, fr, pt] = ["es", "fr", "pt"].map(lang);
    let all = p.segments(d, &es).unwrap();
    let role = Role::Works(Step::Translator);
    let text = "Un.".into();
    p.confirm(all[0].id, &fr, role, Order::SameTime, Some(&text))
        .unwrap();
    // French has both in one segment
    p.join(all[0].id, &fr, role).unwrap();
    let there = p.elsewhere(all[1].id, &es).unwrap();
    assert_eq!(there.iter().map(|(l, _)| l).collect::<Vec<_>>(), [&fr, &pt]);
    assert_eq!(there[0].1.len(), 1);
    assert_eq!(there[0].1[0].source.chars(), "One is here. Two is there.");
    assert_eq!(there[1].1[0].id, all[1].id);
    let joined = there[0].1[0].id;
    assert_eq!(p.elsewhere(joined, &fr).unwrap()[0].1.len(), 2);
}

#[test]
fn how_far_a_project_is() {
    use omegaq_core::project::Overview;
    let f = File::new("overview");
    let mut p = new(&f, &["es", "fr"]);
    let a = add(
        &mut p,
        "a.txt",
        "One two three. Four five.\n\nSix <b>seven</b> %s",
    );
    let b = add(&mut p, "b.txt", "Eight nine ten");
    let es = lang("es");
    let first = p.segments(a, &es).unwrap()[0].id;
    p.confirm(first, &es, T, Order::SameTime, Some(&"Uno.".into()))
        .unwrap();
    p.set_deadline(Some(5000)).unwrap();
    let o = p.overview().unwrap();
    let words = |p: &Project, d| p.size_of(d, &es).unwrap().words;
    let all = words(&p, a) + words(&p, b);
    assert!(all >= 10);
    assert_eq!(
        (o.documents, o.deadline, o.source.as_str()),
        (2, Some(5000), "en")
    );
    assert_eq!((o.growth.start, o.growth.now), (all, all));
    let of = &o.languages[0];
    assert_eq!((of.words, of.translated, of.confirmed), (all, 3, [3, 0, 0]));
    assert_eq!((o.languages[1].words, o.languages[1].translated), (all, 0));
    assert_eq!(o.sum().words, 2 * all);
    assert!(o.worked_at > 0 && o.growth.changes.is_empty());

    // from now on
    p.count_from_now().unwrap();
    std::thread::sleep(std::time::Duration::from_millis(5));
    add(&mut p, "c.txt", "Eleven twelve");
    p.remove_document(b).unwrap();
    p.delete_document(b).unwrap();
    let g = p.overview().unwrap().growth;
    assert_eq!((g.start, g.now), (all, all - 3 + 2));
    let told: Vec<(&str, usize, bool)> = g
        .changes
        .iter()
        .map(|c| (c.document.as_str(), c.words, c.gone))
        .collect();
    assert_eq!(told, [("c.txt", 2, false), ("b.txt", 3, true)]);

    // somebody has it open
    let own = p.overview().unwrap();
    assert_eq!(
        Overview::read(&f.0).unwrap_err().key,
        "project.open_elsewhere"
    );
    drop(p);
    assert_eq!(Overview::read(&f.0).unwrap(), own);
    assert!(Project::open(&f.0, "Ana").is_ok());
}
