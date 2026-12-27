// SPDX-License-Identifier: GPL-3.0-or-later
//! What the audit of module 7 found, first and second part (2026-12-27). Each test fails on the files as they were
//! then, and says which finding of the report it is.
#![allow(clippy::unwrap_used)]

use std::path::PathBuf;

use omegaq_core::{
    Language, Text,
    formats::Options,
    library::{Library, Template},
    project::{Cutting, Project},
    review::{self, Kind},
    workflow::{Order, Role, Step},
};

const T: Role = Role::Works(Step::Translator);

/// A folder that goes away with the test.
struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Self {
        let path =
            std::env::temp_dir().join(format!("omegaq-audit7-{name}-{}", std::process::id()));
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

/// A project from English into Spanish with one document of two sentences, translated.
fn project(folder: &Folder) -> (Project, i64) {
    let path = folder.0.join("p.omegaq");
    let mut p = Project::create(&path, "Audit", &lang("en"), &[lang("es")], "Ana").unwrap();
    let text = "Open the door.\n\nClose it.\n";
    let added = p.add_document(
        "a.txt",
        text.as_bytes(),
        &Options::default(),
        &Cutting::Sentences,
    );
    let document = added.unwrap().id;
    for s in p.segments(document, &lang("es")).unwrap() {
        let text = Text::from(format!("Hola {}", s.source.spelled()).as_str());
        p.confirm(s.id, &lang("es"), T, Order::SameTime, Some(&text))
            .unwrap();
    }
    (p, document)
}

/// Finding 1. A template says from which match on segments are filled and confirmed. The command line takes 50 to
/// 102 and the form offers 60 to 102. A template file is not checked: with 1 and 1 a new project filled, confirmed
/// and locked "Keep all files on the server now." with the translation of "Delete all files from the server now."
#[test]
fn a_template_fills_from_no_less_than_the_program_allows() {
    let folder = Folder::new("rates");
    let file = folder.0.join("t.json");
    let json = r#"{"name":"Fast","pretranslate":{"lowest":1,"confirm_from":1,"lock":true}}"#;
    std::fs::write(&file, json).unwrap();
    // refused, or brought into what is allowed: either is fine
    if let Ok(template) = Template::read(&file)
        && let Some(how) = template.pretranslate
    {
        let filling = how.filling();
        assert!(filling.lowest >= 50, "fills from {}%", filling.lowest);
        assert!(
            filling.sure_from >= 50,
            "confirms from {}%",
            filling.sure_from
        );
    }
}

/// Finding 2. Several languages are added at once, as the editor and the command line do it, and one of them is
/// refused. None is added to the file, which is right. But the open project went on saying that it had the ones
/// before the refused one: with no segments in them, and it could not be given them again.
#[test]
fn languages_that_were_refused_together_are_not_there() {
    let folder = Folder::new("languages");
    let (mut p, document) = project(&folder);
    for refused in ["en", "es"] {
        let all = [lang("fr"), lang(refused)];
        let done = p.together(|p| all.iter().try_for_each(|l| p.add_language(l).map(|_| ())));
        assert!(done.is_err());
        let now: Vec<String> = p.targets().map(ToString::to_string).collect();
        assert_eq!(now, ["es"], "after fr and {refused} were refused");
    }
    // and then it can come by itself
    p.add_language(&lang("fr")).unwrap();
    assert_eq!(p.segments(document, &lang("fr")).unwrap().len(), 2);
}

/// Finding 3. A review file comes back after its document was removed from the project. It said "2 changed", and
/// the changes went into the removed document, where nobody sees them.
#[test]
fn a_review_file_of_a_removed_document_changes_nothing() {
    let folder = Folder::new("removed");
    let (mut p, document) = project(&folder);
    let es = lang("es");
    let options = review::Options {
        kind: Kind::Xliff20,
        names: true,
        protect: false,
    };
    let file = p.review("a.txt", &[document], &es, None, options).unwrap();
    let file = String::from_utf8(file).unwrap().replace("Hola", "Saludos");
    p.remove_document(document).unwrap();

    // refused, or its rows counted as not there: either is fine
    if let Ok(back) = review::read(file.as_bytes())
        && let Ok(taken) = p.take_review(&es, T, &back, "Eva")
    {
        assert_eq!(taken.changed, 0);
    }
    p.put_back_document(document).unwrap();
    for s in p.segments(document, &es).unwrap() {
        let now = s.target().map(Text::spelled).unwrap_or_default();
        assert!(now.starts_with("Hola"), "it is now {now:?}");
    }
}

/// Finding 6. A document that came in with an SRX file of the person's (`omegaq import --rules`) says of itself
/// that it was cut by the usual sentence rules. A template made from the project then has those, and the next
/// project is cut in another way.
#[test]
fn a_document_cut_by_an_srx_file_does_not_say_the_usual_rules() {
    let folder = Folder::new("srx");
    let (mut p, usual) = project(&folder);
    let srx = "<?xml version=\"1.0\"?><srx xmlns=\"http://www.lisa.org/srx20\" version=\"2.0\">\
        <header segmentsubflows=\"yes\" cascade=\"no\"/><body><languagerules><languagerule languagerulename=\"x\">\
        <rule break=\"yes\"><beforebreak>;</beforebreak><afterbreak> </afterbreak></rule></languagerule>\
        </languagerules><maprules><languagemap languagepattern=\".*\" languagerulename=\"x\"/></maprules></body></srx>";
    let cutting = Cutting::Rules {
        name: "mine".to_owned(),
        srx: srx.to_owned(),
    };
    let text = "One; two. Three; four.\n";
    let own = p.add_document("b.txt", text.as_bytes(), &Options::default(), &cutting);
    let own = own.unwrap().id;
    assert_eq!(p.segments(own, &lang("es")).unwrap().len(), 3);
    // an error, or something that is not the usual rules: either is fine
    assert_ne!(p.cutting(own).ok(), p.cutting(usual).ok());
}

/// Finding 5. Templates are files in a folder that may be shared, and are listed by the name inside them. One that
/// somebody put there under another file name could not be deleted, and saving one of its name made a second one
/// of that name.
#[test]
fn a_template_is_deleted_whatever_its_file_is_called() {
    let folder = Folder::new("templates");
    let library = Library::new(folder.0.clone());
    let templates = folder.0.join("templates");
    std::fs::create_dir_all(&templates).unwrap();
    let json = r#"{"name":"House style","source":"en","targets":["es"]}"#;
    std::fs::write(templates.join("from-a-colleague.json"), json).unwrap();
    let names = |library: &Library| -> Vec<String> {
        let all = library.templates().unwrap();
        all.into_iter().map(|t| t.name).collect()
    };
    assert_eq!(names(&library), ["House style"]);

    let again = Template {
        name: "House style".to_owned(),
        ..Template::default()
    };
    library.save_template(&again).unwrap();
    assert_eq!(names(&library), ["House style"], "saved under its name");
    library.delete_template("House style").unwrap();
    assert_eq!(names(&library), [""; 0], "deleted");
}

/// Finding 5, second part. Three names that are one file name: each one saved took the place of the one before,
/// and nothing said so.
#[test]
fn two_templates_do_not_share_a_file() {
    let folder = Folder::new("names");
    let library = Library::new(folder.0.clone());
    let mut saved = Vec::new();
    for name in ["Games: mobile", "Games/ mobile", "Games? mobile"] {
        let template = Template {
            name: name.to_owned(),
            ..Template::default()
        };
        // refused, or kept beside the others: either is fine
        if library.save_template(&template).is_ok() {
            saved.push(name.to_owned());
        }
    }
    let mut listed: Vec<String> = library
        .templates()
        .unwrap()
        .into_iter()
        .map(|t| t.name)
        .collect();
    listed.sort();
    assert_eq!(listed, saved);
}

/// Small note. Progress is asked for the documents of the project. A removed one was still in the answer; the
/// editor leaves it out by itself, the next one who adds the numbers up may not.
#[test]
fn progress_is_of_the_documents_that_are_there() {
    let folder = Folder::new("progress");
    let (mut p, document) = project(&folder);
    assert!(p.stands(&lang("es")).unwrap().contains_key(&document));
    p.remove_document(document).unwrap();
    assert!(!p.stands(&lang("es")).unwrap().contains_key(&document));
}

/// Small note. A new name for a document, and a document that is put back, are refused when another document has
/// that name in other capitals. A document that comes in is not: "b.txt" and "B.TXT" are one file on Windows, and
/// the second export wrote over the first.
#[test]
fn a_new_document_is_refused_like_a_new_name() {
    let folder = Folder::new("capitals");
    let (mut p, document) = project(&folder);
    assert!(p.rename_document(document, "A.TXT").is_ok());
    let twice = p.add_document(
        "a.txt",
        b"Other.\n",
        &Options::default(),
        &Cutting::Sentences,
    );
    assert!(twice.is_err(), "a.txt came in beside A.TXT");
}
