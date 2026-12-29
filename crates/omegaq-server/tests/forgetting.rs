// SPDX-License-Identifier: GPL-3.0-or-later
//! Somebody who has worked here is forgotten: the work stays, and no file of the server has the name any more. Also what
//! the server says about itself: its log, and whether it is well.
#![allow(clippy::unwrap_used)]

mod common;

use std::{path::Path, time::Duration};

use common::{PASSWORD, Who, World, key, options, sign_in, world};
use omegaq_core::wire::{
    Backup, Change, Forget, Given, Happened, Health, Line, Listed, Part, Person, Rows, Sort, What,
};
use omegaq_net::Place;
use omegaq_server::{Options, Running};
use serde_json::Value;

/// The files of a folder that have a word somewhere, except in what is in `but`.
fn with_word(folder: &Path, word: &str, but: &str) -> Vec<String> {
    let mut out = Vec::new();
    for entry in std::fs::read_dir(folder).unwrap() {
        let path = entry.unwrap().path();
        if path.file_name().is_some_and(|n| n == but) {
            continue;
        }
        if path.is_dir() {
            out.extend(with_word(&path, word, but));
        } else {
            let bytes = std::fs::read(&path).unwrap();
            if bytes.windows(word.len()).any(|w| w == word.as_bytes()) {
                out.push(path.display().to_string());
            }
        }
    }
    out
}

/// The people that a project knows.
fn people_in(data: &Path, project: i64) -> Vec<String> {
    let file = data.join(format!("projects/{project}.omegaq"));
    let db = rusqlite::Connection::open(file).unwrap();
    let mut q = db.prepare("SELECT name FROM people").unwrap();
    let names = q.query_map([], |r| r.get(0)).unwrap();
    names.map(Result::unwrap).collect()
}

fn health(admin: &Who) -> Health {
    admin.server.get("/server").unwrap()
}

fn does(w: &World, who: &Who, what: What, text: &str) {
    let path = format!("/projects/{}/documents/{}/es-419", w.project, w.a);
    let rows: Rows = who.server.get(&path).unwrap();
    let change = Change {
        what,
        text: Some(text.into()),
        version: rows.rows[0].version,
        part: None,
    };
    let path = format!("{path}/{}", rows.rows[0].id);
    let _: Value = who.server.post(&path, &change).unwrap();
}

fn forget(who: &Who, other: &Person, user: &str) -> &'static str {
    let path = format!("/people/{}/forget", other.id);
    key(who
        .server
        .post::<Person>(&path, &Forget { user: user.into() }))
}

fn back_up(admin: &Who) -> Backup {
    let _: Value = admin.server.post("/server/backups", &()).unwrap();
    for _ in 0..200 {
        std::thread::sleep(Duration::from_millis(50));
        let now = health(admin).backups.unwrap();
        if !now.making && !now.all.is_empty() {
            return now.all[0].clone();
        }
    }
    unreachable!()
}

#[test]
fn a_person_is_forgotten_and_the_work_stays() {
    let w = world("forget");
    w.set_team(|t| {
        t.assignments = vec![
            w.assignment(&w.lin1, Part::Translator, Some(w.a), None),
            w.assignment(&w.lin2, Part::Reviewer1, Some(w.a), None),
        ];
    });
    let tm = w.resource(Sort::Tm, "Farm");
    w.link(&tm, true);
    let name = w.lin1.person.name.clone();
    does(&w, &w.lin1, What::Confirm, "La vaca.");
    // she had another name before
    let renamed = Person {
        name: "Ana Segunda".into(),
        ..w.lin1.person.clone()
    };
    let path = format!("/people/{}", renamed.id);
    let _: Person = w.admin.server.put(&path, &renamed).unwrap();
    does(&w, &w.lin1, What::Confirm, "La vaca roja.");
    let data = options(&w.folder.0).data;
    assert!(!with_word(&data, &name, "backups").is_empty());
    let backup = back_up(&w.admin);

    // who may, and only on purpose
    assert_eq!(
        forget(&w.lin2, &w.lin1.person, "lin1"),
        "server.not_allowed"
    );
    assert_eq!(forget(&w.pm1, &w.pm2.person, "pm2"), "server.not_allowed");
    assert_eq!(forget(&w.pm1, &w.lin1.person, "lin2"), "server.other_name");
    assert_eq!(
        forget(&w.admin, &w.admin.person, "admin1"),
        "server.not_yourself"
    );
    assert_eq!(forget(&w.pm1, &w.lin1.person, " LIN1 "), "done");
    assert_eq!(key(w.lin1.server.get::<Value>("/me")), "server.sign_in");

    let mut left = Vec::new();
    for _ in 0..200 {
        left = [name.as_str(), "Ana Segunda"]
            .iter()
            .flat_map(|n| with_word(&data, n, "backups"))
            .collect();
        if left.is_empty() {
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    assert_eq!(left, [""; 0]);
    let people: Vec<Person> = w.admin.server.get("/people").unwrap();
    let gone = people.iter().find(|p| p.id == w.lin1.person.id).unwrap();
    assert!(gone.forgotten && !gone.active && gone.email.is_empty());
    assert!(gone.name.starts_with("person-") && gone.name == gone.user);
    assert_eq!(health(&w.admin).trouble, [""; 0]);

    // what she did is there, under the other name
    let path = format!("/projects/{}/documents/{}/es-419", w.project, w.a);
    let rows: Rows = w.lin2.server.get(&path).unwrap();
    assert_eq!(rows.rows[0].target.as_deref(), Some("La vaca roja."));
    let book: Vec<Line> = w.admin.server.get("/book").unwrap();
    let own = |l: &&Line| l.person == Some(gone.id);
    assert!(book.iter().filter(own).count() > 0);
    assert!(book.iter().filter(own).all(|l| l.address.is_empty()));

    // she is not there for anybody, and the name to sign in with is free
    assert_eq!(forget(&w.admin, gone, &gone.name), "server.no_person");
    let again = Person {
        user: "lin1".into(),
        name: "Another Ana".into(),
        ..Person::default()
    };
    let _: Given = w.admin.server.post("/people", &again).unwrap();

    // a project out of an older backup does not bring the name back
    let path = format!("/server/backups/{}/projects/{}", backup.made, w.project);
    let back: Listed = w.admin.server.post(&path, &()).unwrap();
    w.running.stop();
    for project in [w.project, back.id] {
        assert!(people_in(&data, project).contains(&gone.name));
    }
    assert_eq!(with_word(&data, &name, "backups"), [""; 0]);
}

#[test]
fn a_server_says_whether_it_is_well_and_what_went_wrong() {
    let w = world("well");
    let well = |place: &Place| {
        let nobody = omegaq_net::Server::new(place.clone(), "").unwrap();
        key(nobody.get::<Value>("/well"))
    };
    assert_eq!(well(&w.place), "done");
    let now = health(&w.admin);
    assert_eq!(now.trouble, [""; 0]);
    assert!(now.signed_in >= 1);
    let log = |who: &Who| -> Vec<Happened> { who.server.get("/server/log").unwrap() };
    assert_eq!(log(&w.admin), []);

    // a file that is damaged is in the log, by its number
    let options = options(&w.folder.0);
    let project = w.project;
    w.running.stop();
    let file = options.data.join(format!("projects/{project}.omegaq"));
    std::fs::write(&file, b"nothing").unwrap();
    let options = Options {
        room: u64::MAX,
        ..options
    };
    let running = Running::start(&options).unwrap();
    let place = Place {
        address: format!("http://{}", running.address()),
        authority: None,
    };
    let admin = sign_in(&place, "admin1", PASSWORD).unwrap();
    let path = format!("/projects/{project}");
    assert_eq!(key(admin.server.get::<Value>(&path)), "server.failed");
    let all = log(&admin);
    assert!(
        all[0].text.contains(&format!("GET /api/v1{path}: ")),
        "{all:?}"
    );
    // and with hardly any room on the disk somebody should look after it
    assert_eq!(well(&place), "server.unwell");
    assert_eq!(health(&admin).trouble, ["disk"]);
    drop(running);
    let logs = std::fs::read_dir(options.data.join("logs")).unwrap();
    let log = std::fs::read_to_string(logs.last().unwrap().unwrap().path()).unwrap();
    assert!(
        log.contains(" begins at ") && log.contains(" ends\n"),
        "{log}"
    );
    assert!(!log.contains("Farm") && !log.contains("admin1"), "{log}");
}
