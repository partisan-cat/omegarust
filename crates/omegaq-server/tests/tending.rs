// SPDX-License-Identifier: GPL-3.0-or-later
//! What administrators do with the server itself: backups, getting back from them, and what was taken away.
#![allow(clippy::unwrap_used)]

mod common;

use std::{path::PathBuf, time::Duration};

use common::{PASSWORD, Who, World, es, key, options, project, sign_in, world};
use omegaq_core::wire::{
    Backup, Gone, Health, Linked, Listed, Part, Resource, Sort, Stores, Thing, What,
};
use omegaq_net::Place;
use omegaq_server::{Options, Running, check_backup, restore};
use serde_json::Value;

fn stores(admin: &Who) -> Stores {
    let health: Health = admin.server.get("/server").unwrap();
    health.backups.unwrap()
}

/// Asks for a backup and waits until it is there.
fn back_up(admin: &Who) -> Vec<Backup> {
    let before = stores(admin).all.len();
    let _: Value = admin.server.post("/server/backups", &()).unwrap();
    let mut now = stores(admin);
    for _ in 0..200 {
        if !now.making && now.all.len() > before {
            return now.all;
        }
        assert_eq!(now.failed, None);
        std::thread::sleep(Duration::from_millis(50));
        now = stores(admin);
    }
    unreachable!("{now:?}")
}

fn check(admin: &Who, one: &Backup) -> Backup {
    let path = format!("/server/backups/{}/check", one.made);
    let _: Value = admin.server.post(&path, &()).unwrap();
    for _ in 0..200 {
        let now = stores(admin);
        if !now.checking {
            return now.all.into_iter().find(|b| b.made == one.made).unwrap();
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    unreachable!()
}

/// The folders of the backups, the oldest first.
fn folders(o: &Options) -> Vec<PathBuf> {
    let all = std::fs::read_dir(o.data.join("backups")).unwrap();
    let mut all: Vec<_> = all.map(|e| e.unwrap().path()).collect();
    all.sort();
    all
}

fn given(w: &World) {
    w.set_team(|t| {
        t.assignments = vec![
            w.assignment(&w.lin1, Part::Translator, Some(w.a), None),
            w.assignment(&w.lin2, Part::Reviewer1, Some(w.a), None),
        ];
    });
}

fn says(w: &World, project: i64, text: &str) {
    let path = format!("/projects/{project}/documents/{}/es-419", w.a);
    let rows: omegaq_core::wire::Rows = w.lin1.server.get(&path).unwrap();
    let change = omegaq_core::wire::Change {
        what: What::Draft,
        text: Some(text.into()),
        version: rows.rows[0].version,
        part: None,
    };
    let path = format!("{path}/{}", rows.rows[0].id);
    let _: Value = w.lin1.server.post(&path, &change).unwrap();
}

fn first(who: &Who, project: i64, document: i64) -> Option<String> {
    let path = format!("/projects/{project}/documents/{document}/es-419");
    let rows: omegaq_core::wire::Rows = who.server.get(&path).unwrap();
    rows.rows[0].target.clone()
}

#[test]
fn a_backup_becomes_a_server_again() {
    let w = world("backup");
    given(&w);
    let terms = w.resource(Sort::Terms, "Farm words");
    let tm = w.resource(Sort::Tm, "Farm");
    w.link(&terms, true);
    w.link(&tm, true);
    says(&w, w.project, "La vaca.");
    let all = back_up(&w.admin);
    let [one] = &all[..] else {
        unreachable!("{all:?}")
    };
    assert_eq!(one.projects, 1);
    assert_eq!(one.trouble, [""; 0]);
    assert!(one.new == one.size && one.size > 0);
    // while it was made and after it, people go on
    says(&w, w.project, "Una vaca.");
    let of = options(&w.folder.0);
    let from = folders(&of).remove(0);
    let looked = check_backup(&from).unwrap();
    assert_eq!((looked.projects, looked.wrong.len()), (1, 0));

    // not over something that is there
    assert_eq!(key(restore(&from, &of.data)), "server.not_empty");
    assert_eq!(
        key(restore(&of.data, &w.folder.0.join("x"))),
        "server.no_backup"
    );
    let new = w.folder.0.join("new");
    let options = Options {
        data: new.clone(),
        ..of
    };
    restore(&from, &new).unwrap();
    let running = Running::start(&options).unwrap();
    let place = Place {
        address: format!("http://{}", running.address()),
        authority: None,
    };
    // whoever was signed in at the old one is not here
    let mut before = omegaq_net::Server::new(place.clone(), w.lin1.server.token()).unwrap();
    assert_eq!(key(before.get::<Value>("/me")), "server.sign_in");
    before = sign_in(&place, "lin1", PASSWORD).unwrap().server;
    let who = Who {
        server: before,
        person: w.lin1.person.clone(),
    };
    assert_eq!(first(&who, w.project, w.a).as_deref(), Some("La vaca."));
    let path = format!("/projects/{}/languages/es-419/library", w.project);
    let uses: Vec<Linked> = who.server.get(&path).unwrap();
    assert_eq!(uses.len(), 2);
    let path = format!(
        "/projects/{}/languages/es-419/terms/{}",
        w.project, terms.id
    );
    who.server
        .fetch_file(&path, &w.folder.0.join("terms.tsv"))
        .unwrap();
}

#[test]
fn what_nobody_has_changed_takes_up_no_room_again() {
    let w = world("backup-same");
    let tm = w.resource(Sort::Tm, "Farm");
    w.link(&tm, true);
    let options = options(&w.folder.0);
    w.running.stop();
    let running = Running::start(&options).unwrap();
    let place = Place {
        address: format!("http://{}", running.address()),
        authority: None,
    };
    let admin = sign_in(&place, "admin1", PASSWORD).unwrap();
    back_up(&admin);
    let project = |f: &PathBuf| f.join(format!("projects/{}.omegaq", w.project));
    let two = back_up(&admin);
    assert!(two[0].new < two[0].size, "{two:?}");
    let list = |f: &PathBuf| -> Value {
        serde_json::from_slice(&std::fs::read(f.join("backup.json")).unwrap()).unwrap()
    };
    let all = folders(&options);
    let now = list(&all[1]);
    for (name, file) in now["files"].as_object().unwrap() {
        assert_eq!(
            file["new"].as_bool().unwrap(),
            name == "server.db",
            "{name}"
        );
    }

    // a damaged one is found, and the next backup does not have the same file again
    std::fs::write(project(&all[1]), b"nothing").unwrap();
    let found = check(&admin, &two[0]);
    assert_eq!(found.damaged, [format!("projects/{}.omegaq", w.project)]);
    assert_eq!(
        key(restore(&all[1], &w.folder.0.join("new"))),
        "server.backup_damaged"
    );
    back_up(&admin);
    let last = folders(&options).pop().unwrap();
    assert_eq!(check_backup(&last).unwrap().wrong.len(), 0);

    // only so many stay
    drop(running);
    let options = Options { keep: 2, ..options };
    let running = Running::start(&options).unwrap();
    let place = Place {
        address: format!("http://{}", running.address()),
        authority: None,
    };
    let admin = sign_in(&place, "admin1", PASSWORD).unwrap();
    let _: Value = admin.server.post("/server/backups", &()).unwrap();
    for _ in 0..200 {
        std::thread::sleep(Duration::from_millis(50));
        if !stores(&admin).making {
            break;
        }
    }
    assert_eq!(folders(&options).len(), 2);
    // a file that cannot be read does not keep the others from being there, and pushes no older one out
    let file = options.data.join(format!("projects/{}.omegaq", w.project));
    std::fs::write(&file, b"nothing").unwrap();
    let all = back_up(&admin);
    assert_eq!(all.len(), 3);
    assert_eq!(all[0].trouble, [format!("projects/{}.omegaq", w.project)]);
    assert!(all[0].files > 1);
}

#[test]
fn a_project_comes_back_beside_the_other_one() {
    let w = world("backup-one");
    given(&w);
    says(&w, w.project, "La vaca.");
    let made = back_up(&w.admin)[0].made;
    says(&w, w.project, "All wrong.");
    let path = format!("/server/backups/{made}");
    let all: Vec<Gone> = w.admin.server.get(&path).unwrap();
    assert_eq!(all.len(), 1);
    assert_eq!((all[0].id, all[0].name.as_str()), (w.project, "Farm"));
    assert!(all[0].size > 0);
    let path = format!("{path}/projects/{}", w.project);
    let new: Listed = w.admin.server.post(&path, &()).unwrap();
    assert!(new.id != w.project && new.name.starts_with("Farm (20"));
    // those who work in it see it at once
    assert_eq!(first(&w.lin1, new.id, w.a).as_deref(), Some("La vaca."));
    let there = first(&w.lin1, w.project, w.a);
    assert_eq!(there.as_deref(), Some("All wrong."));
    says(&w, new.id, "La vaca, 2.");

    let none = format!("/server/backups/{made}/projects/99");
    assert_eq!(
        key(w.admin.server.post::<Value>(&none, &())),
        "server.no_project"
    );
    assert_eq!(
        key(w.admin.server.get::<Value>("/server/backups/5")),
        "server.no_backup"
    );
}

#[test]
fn what_was_taken_away_comes_back_or_goes_for_good() {
    let w = world("taken-away");
    given(&w);
    let of = options(&w.folder.0);
    let file = of.data.join(format!("projects/{}.omegaq", w.project));
    let taken = || -> Vec<Gone> { w.admin.server.get("/server/taken-away").unwrap() };
    let one = format!("/projects/{}", w.project);
    let there = format!("/server/taken-away/projects/{}", w.project);
    // not while it is in use
    assert_eq!(key(w.admin.server.delete(&there)), "server.not_taken_away");
    says(&w, w.project, "La vaca.");
    w.pm1.server.delete(&one).unwrap();
    let all = taken();
    assert_eq!(all.len(), 1);
    assert_eq!((all[0].thing, all[0].id), (Thing::Project, w.project));
    assert!(all[0].size > 0 && all[0].removed.is_some());
    let _: Value = w.admin.server.post(&there, &()).unwrap();
    assert_eq!(first(&w.lin1, w.project, w.a).as_deref(), Some("La vaca."));
    w.pm1.server.delete(&one).unwrap();
    w.admin.server.delete(&there).unwrap();
    assert!(!file.exists());
    assert_eq!(taken(), []);
    assert_eq!(
        key(w.admin.server.post::<Value>(&there, &())),
        "server.not_taken_away"
    );

    for sort in [Sort::Tm, Sort::Terms] {
        let r: Resource = w.resource(sort, "Farm");
        let path = format!("/library/{}", r.id);
        let there = format!("/server/taken-away/library/{}", r.id);
        assert_eq!(key(w.admin.server.delete(&there)), "server.not_taken_away");
        w.pm1.server.delete(&path).unwrap();
        assert_eq!(taken().len(), 1);
        // there is another one of the name now
        let other = w.resource(sort, "farm");
        assert_eq!(
            key(w.admin.server.post::<Value>(&there, &())),
            "server.resource_taken"
        );
        w.pm1
            .server
            .delete(&format!("/library/{}", other.id))
            .unwrap();
        let _: Value = w.admin.server.post(&there, &()).unwrap();
        let ending = if sort == Sort::Tm { "omegatm" } else { "tsv" };
        let to = w.folder.0.join(format!("back.{ending}"));
        w.pm1
            .server
            .fetch_file(&format!("{path}/file/{ending}"), &to)
            .unwrap();
        w.pm1.server.delete(&path).unwrap();
        for id in [r.id, other.id] {
            let there = format!("/server/taken-away/library/{id}");
            w.admin.server.delete(&there).unwrap();
        }
        assert_eq!(taken(), []);
    }
    let left = |folder: PathBuf| -> usize {
        let all = std::fs::read_dir(folder).into_iter().flatten();
        all.count()
    };
    for folder in ["tm", "terms", "deleted/tm", "deleted/terms"] {
        assert_eq!(left(of.data.join("library").join(folder)), 0, "{folder}");
    }
}

#[test]
fn a_full_disk_takes_nothing_large() {
    let w = world("full");
    given(&w);
    let options = Options {
        room: u64::MAX,
        ..options(&w.folder.0)
    };
    let document = w.document(w.a, &es());
    w.running.stop();
    let running = Running::start(&options).unwrap();
    let place = Place {
        address: format!("http://{}", running.address()),
        authority: None,
    };
    let pm = sign_in(&place, "pm1", PASSWORD).unwrap();
    let file = w.folder.0.join("more.omegaq");
    project(&file);
    assert_eq!(
        key(pm.server.send_file::<Listed>("/projects", &file)),
        "server.full"
    );
    // people go on
    let lin1 = sign_in(&place, "lin1", PASSWORD).unwrap();
    let rows: omegaq_core::wire::Rows = lin1.server.get(&document).unwrap();
    let change = omegaq_core::wire::Change {
        text: Some("La vaca.".into()),
        version: rows.rows[0].version,
        ..Default::default()
    };
    let path = format!("{document}/{}", rows.rows[0].id);
    let _: Value = lin1.server.post(&path, &change).unwrap();
    // and the backup says why there is none
    let admin = sign_in(&place, "admin1", PASSWORD).unwrap();
    let _: Value = admin.server.post("/server/backups", &()).unwrap();
    for _ in 0..200 {
        std::thread::sleep(Duration::from_millis(50));
        if let Some((_, no)) = stores(&admin).failed {
            assert_eq!(no.key, "server.full");
            return;
        }
    }
    unreachable!("it was made, or nobody knows")
}
