// SPDX-License-Identifier: GPL-3.0-or-later
//! Who may do what, asked of a running server. They follow the Java version's `AccessTest`, `PermissionsTest`,
//! `ServerTest` and `UsersTest`, and the tables of its audits of 28 October and 3 November 2026.
#![allow(clippy::unwrap_used)]

mod common;

use common::{PASSWORD, Who, World, es, first_time, key, pt, sign_in, world};
use omegaq_core::{
    project::Project,
    wire::{
        Assignment, Change, Given, Kind, Line, Listed, NewPassword, Opened, Part, Person, Row,
        Session, Sort, What,
    },
};
use omegaq_server::{Method, Takes, routes::ROUTES};
use serde_json::{Value, json};

/// Who asks, in the order of the table.
const WHO: [&str; 7] = [
    "nobody",
    "forged",
    "linguist without work",
    "linguist",
    "manager of others",
    "manager",
    "admin",
];

/// Who may: "y", or how the others are refused. "4" is 401, "3" is 403, "0" is 404 (it does not exist for them).
const TABLE: [(Method, &str, &str); 79] = [
    (Method::Get, "/hello", "yyyyyyy"),
    (Method::Post, "/sign-in", "yyyyyyy"),
    (Method::Post, "/sign-out", "44yyyyy"),
    (Method::Get, "/me", "44yyyyy"),
    (Method::Post, "/me/password", "44yyyyy"),
    (Method::Get, "/me/sessions", "44yyyyy"),
    (Method::Delete, "/me/sessions/{i}", "44yyyyy"),
    (Method::Get, "/people", "4433yyy"),
    (Method::Post, "/people", "4433yyy"),
    (Method::Put, "/people/{i}", "4433yyy"),
    (Method::Post, "/people/{i}/password", "4433yyy"),
    (Method::Get, "/people/{i}/sessions", "443333y"),
    (Method::Post, "/people/{i}/forget", "4433yyy"),
    (Method::Get, "/book", "443333y"),
    (Method::Get, "/projects", "44yyyyy"),
    (Method::Post, "/projects", "4433yyy"),
    (Method::Get, "/projects/{p}", "440y0yy"),
    (Method::Delete, "/projects/{p}", "44030yy"),
    (Method::Get, "/projects/{p}/file", "44030yy"),
    (Method::Get, "/projects/{p}/team", "44030yy"),
    (Method::Put, "/projects/{p}/team", "44030yy"),
    (
        Method::Post,
        "/projects/{p}/assignments/{i}/deliver",
        "440y0yy",
    ),
    (Method::Get, "/projects/{p}/documents/{d}/{l}", "440y0yy"),
    (
        Method::Post,
        "/projects/{p}/documents/{d}/{l}/{s}",
        "440y0yy",
    ),
    (Method::Get, "/me/assignments", "44yyyyy"),
    (
        Method::Post,
        "/projects/{p}/assignments/{i}/open-again",
        "440y0yy",
    ),
    (Method::Get, "/projects/{p}/languages/{l}/copy", "440y0yy"),
    (Method::Post, "/projects/{p}/languages/{l}/news", "440y0yy"),
    (
        Method::Post,
        "/projects/{p}/languages/{l}/segments",
        "440y0yy",
    ),
    (Method::Post, "/projects/{p}/languages/{l}/work", "440y0yy"),
    (Method::Get, "/projects/{p}/languages/{l}/cuts", "440y0yy"),
    (Method::Post, "/projects/{p}/languages/{l}/deeds", "440y0yy"),
    (
        Method::Get,
        "/projects/{p}/documents/{d}/{l}/export/{how}",
        "440y0yy",
    ),
    (
        Method::Get,
        "/projects/{p}/documents/{d}/export/{how}",
        "44030yy",
    ),
    (Method::Get, "/projects/{p}/documents", "44030yy"),
    (Method::Post, "/projects/{p}/arrivals", "44030yy"),
    (Method::Post, "/projects/{p}/look", "44030yy"),
    (Method::Post, "/projects/{p}/report", "44030yy"),
    (Method::Post, "/projects/{p}/build", "44030yy"),
    (
        Method::Get,
        "/projects/{p}/documents/{d}/versions/{v}",
        "44030yy",
    ),
    (
        Method::Post,
        "/projects/{p}/languages/{l}/pretranslate",
        "44030yy",
    ),
    (Method::Post, "/projects/{p}/languages/{l}/fills", "440y0yy"),
    (Method::Put, "/projects/{p}/settings", "44030yy"),
    (
        Method::Get,
        "/projects/{p}/languages/{l}/settings",
        "440y0yy",
    ),
    (
        Method::Get,
        "/projects/{p}/languages/{l}/pictures",
        "440y0yy",
    ),
    (
        Method::Get,
        "/projects/{p}/languages/{l}/segments/{s}/pictures/{n}",
        "440y0yy",
    ),
    (Method::Get, "/update", "44yyyyy"),
    (Method::Get, "/update/{n}", "44yyyyy"),
    (Method::Post, "/update", "443333y"),
    (Method::Delete, "/update", "443333y"),
    (Method::Get, "/server", "443333y"),
    (Method::Get, "/server/log", "443333y"),
    (Method::Get, "/well", "yyyyyyy"),
    (Method::Post, "/server/backups", "443333y"),
    (Method::Get, "/server/backups/{b}", "443333y"),
    (Method::Post, "/server/backups/{b}/check", "443333y"),
    (Method::Post, "/server/backups/{b}/projects/{i}", "443333y"),
    (Method::Get, "/server/taken-away", "443333y"),
    (Method::Post, "/server/taken-away/projects/{i}", "443333y"),
    (Method::Delete, "/server/taken-away/projects/{i}", "443333y"),
    (Method::Post, "/server/taken-away/library/{i}", "443333y"),
    (Method::Delete, "/server/taken-away/library/{i}", "443333y"),
    (Method::Get, "/library", "4433yyy"),
    (Method::Post, "/library", "4433yyy"),
    (Method::Put, "/library/{r}", "4433yyy"),
    (Method::Delete, "/library/{r}", "4433yyy"),
    (Method::Post, "/library/{r}/bring/{f}", "4433yyy"),
    (Method::Get, "/library/{r}/file/{f}", "4433yyy"),
    (Method::Post, "/library/{r}/look", "4433yyy"),
    (Method::Get, "/library/{r}/versions", "4433yyy"),
    (Method::Post, "/library/{r}/versions/{v}", "4433yyy"),
    (
        Method::Get,
        "/projects/{p}/languages/{l}/library",
        "440y0yy",
    ),
    (
        Method::Put,
        "/projects/{p}/languages/{l}/library/{r}",
        "44030yy",
    ),
    (
        Method::Delete,
        "/projects/{p}/languages/{l}/library/{r}",
        "44030yy",
    ),
    (
        Method::Get,
        "/projects/{p}/languages/{l}/terms/{r}",
        "440y0yy",
    ),
    (Method::Post, "/projects/{p}/languages/{l}/terms", "440y0yy"),
    (Method::Post, "/projects/{p}/languages/{l}/rates", "440y0yy"),
    (
        Method::Post,
        "/projects/{p}/languages/{l}/concordance",
        "440y0yy",
    ),
    (
        Method::Get,
        "/projects/{p}/documents/{d}/{l}/{s}/matches",
        "440y0yy",
    ),
];

fn code(who: Option<&str>, method: Method, url: &str, takes: Takes) -> u16 {
    let method = match method {
        Method::Get => "GET",
        Method::Post => "POST",
        Method::Put => "PUT",
        Method::Delete => "DELETE",
    };
    let mut request = ureq::http::Request::builder().method(method).uri(url);
    if let Some(token) = who {
        request = request.header("Authorization", format!("Bearer {token}"));
    }
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .http_status_as_error(false)
        .proxy(None)
        .build()
        .into();
    let body = if takes == Takes::Nothing {
        ""
    } else {
        "nonsense"
    };
    agent
        .run(request.body(body).unwrap())
        .unwrap()
        .status()
        .as_u16()
}

/// Every request, by everybody. A request that is not in the table fails the test, so that nobody forgets a new one.
#[test]
fn every_request_by_everybody() {
    let w = world("table");
    let team = w.set_team(|t| {
        t.assignments = vec![w.assignment(&w.lin1, Part::Translator, Some(w.a), None)];
    });
    let segment = w.rows(&w.lin1, w.a, &es()).unwrap().rows[0].id;
    let terms = w.resource(Sort::Terms, "Farm words");
    w.link(&terms, true);
    assert_eq!(ROUTES.len(), TABLE.len());
    for route in ROUTES {
        let row = TABLE
            .iter()
            .find(|(m, p, _)| *m == route.method && *p == route.path);
        let (.., expected) =
            row.unwrap_or_else(|| unreachable!("not in the table: {}", route.path));
        let number = if route.path.contains("assignments") {
            team.assignments[0].id
        } else {
            w.lin3.person.id
        };
        let path = route
            .path
            .replace("{p}", &w.project.to_string())
            .replace("{d}", &w.a.to_string())
            .replace("{l}", "es-419")
            .replace("{s}", &segment.to_string())
            .replace("{i}", &number.to_string())
            .replace("{r}", &terms.id.to_string())
            .replace("{how}", "all")
            .replace("{n}", "0")
            .replace("{b}", "0")
            .replace("{f}", "tsv");
        let url = format!("{}/api/v1{path}", w.place.address);
        for (name, expected) in WHO.iter().zip(expected.chars()) {
            // the ones that would change the world for the others are left to whoever is refused
            let changes = ["/sign-out", "/people/{i}/password", "/people/{i}/forget"].contains(&route.path)
                // there is none: see the tests of the settings
                || route.path.ends_with("pictures/{n}")
                || route.path.contains("{v}")
                // see the tests of what administrators do there
                || route.path.contains("{b}")
                || route.path.contains("taken-away/")
                // nothing is handed out: see the tests of the updates
                || route.path == "/update/{n}"
                || route.method == Method::Delete
                // a text file has no place for all languages: see the tests of the copies
                || route.path.ends_with("{d}/export/{how}")
                // any file may wait there
                || route.path.ends_with("arrivals")
                || route.path.ends_with("deliver")
                || route.path.ends_with("open-again");
            if expected == 'y' && changes {
                continue;
            }
            let who: Option<&Who> = match *name {
                "linguist without work" => Some(&w.lin2),
                "linguist" => Some(&w.lin1),
                "manager of others" => Some(&w.pm2),
                "manager" => Some(&w.pm1),
                "admin" => Some(&w.admin),
                _ => None,
            };
            let token = match who {
                Some(who) => Some(who.server.token()),
                None if *name == "forged" => Some("aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"),
                None => None,
            };
            let got = code(token, route.method, &url, route.takes);
            let fits = match expected {
                '4' => got == 401,
                '3' => got == 403,
                '0' => got == 404,
                // let in; what they have sent is nonsense where something is wanted
                _ => {
                    got == if route.takes == Takes::Nothing {
                        200
                    } else {
                        400
                    }
                }
            };
            assert!(fits, "{} {} by {name}: {got}", route.path, expected);
        }
    }
}

fn change(what: What, text: &str, row: &Row) -> Change {
    Change {
        what,
        text: (!text.is_empty()).then(|| text.into()),
        version: row.version,
        part: None,
    }
}

fn send(
    w: &World,
    who: &Who,
    document: i64,
    row: &Row,
    change: &Change,
) -> omegaq_core::Result<Row> {
    let path = format!("{}/{}", w.document(document, &es()), row.id);
    who.server.post(&path, change)
}

fn sources(rows: &[Row]) -> Vec<&str> {
    rows.iter().map(|r| r.source.as_str()).collect()
}

/// Probe B1 of October: the translator of a slice asked for other languages, documents and slices.
#[test]
fn nobody_reads_what_they_were_not_given() {
    let w = world("given");
    w.set_team(|t| {
        t.assignments = vec![
            w.assignment(&w.lin1, Part::Translator, Some(w.a), Some("2")),
            w.assignment(&w.lin2, Part::Translator, Some(w.a), Some("1")),
        ];
    });
    let all = w.rows(&w.pm1, w.a, &es()).unwrap().rows;
    assert_eq!(all.len(), 6);
    let own = w.rows(&w.lin1, w.a, &es()).unwrap().rows;
    assert_eq!(sources(&own), ["The dog.", "The cat.", "The goat."]);
    assert_eq!(own[0].number, 4, "the number that it has in the document");
    assert_eq!(key(w.rows(&w.lin1, w.a, &pt())), "server.no_document");
    assert_eq!(key(w.rows(&w.lin1, w.b, &es())), "server.no_document");
    assert_eq!(key(w.rows(&w.lin1, 999, &es())), "server.no_document");

    let opened: Opened = w
        .lin1
        .server
        .get(&format!("/projects/{}", w.project))
        .unwrap();
    assert_eq!(opened.about.targets, [es()]);
    assert!(!opened.about.manager && opened.slices.is_empty());
    let [work] = &opened.work[..] else {
        unreachable!("{:?}", opened.work)
    };
    assert_eq!((work.name.as_str(), work.segments), ("a.txt", 3));
    assert_eq!(work.slices, ["2"]);

    // a segment of the other slice, of the other document, and through another document's address
    let theirs = &all[0];
    let draft = |row: &Row| change(What::Draft, "x", row);
    assert_eq!(
        key(send(&w, &w.lin1, w.a, theirs, &draft(theirs))),
        "server.no_segment"
    );
    let secret = &w.rows(&w.pm1, w.b, &es()).unwrap().rows[0];
    assert_eq!(
        key(send(&w, &w.lin1, w.b, secret, &draft(secret))),
        "server.no_document"
    );
    assert_eq!(
        key(send(&w, &w.lin1, w.a, secret, &draft(secret))),
        "server.no_segment"
    );
    assert!(send(&w, &w.lin1, w.a, &own[0], &draft(&own[0])).is_ok());
    assert_eq!(w.rows(&w.pm1, w.a, &es()).unwrap().rows[0].target, None);

    // the slices are gone: what was given does not exist any more, and becomes nothing else
    let list: Vec<Listed> = w.lin3.server.get("/projects").unwrap();
    assert_eq!(list, []);
}

#[test]
fn a_linguist_named_manager_is_not_one() {
    let w = world("named");
    let mut team = w.team();
    team.managers.push(w.lin1.person.id);
    let path = format!("/projects/{}/team", w.project);
    let asked: omegaq_core::Result<Value> = w.pm1.server.put(&path, &team);
    assert_eq!(key(asked), "server.no_manager");
    // a manager who becomes a linguist is none any more, whatever the project says
    w.set_team(|t| t.managers.push(w.pm2.person.id));
    assert!(
        w.pm2
            .server
            .get::<Opened>(&format!("/projects/{}", w.project))
            .is_ok()
    );
    let less = Person {
        kind: Kind::Linguist,
        ..w.pm2.person.clone()
    };
    let _: Person = w
        .admin
        .server
        .put(&format!("/people/{}", less.id), &less)
        .unwrap();
    assert_eq!(
        key(w.pm2.server.get::<Value>("/me")),
        "server.sign_in",
        "and is signed out"
    );
    let again = sign_in(&w.place, "pm2", PASSWORD).unwrap();
    let opened = again
        .server
        .get::<Opened>(&format!("/projects/{}", w.project));
    assert_eq!(key(opened), "server.no_project");
}

/// The server says who did it: nothing that a program sends can say another name.
#[test]
fn the_server_says_who_did_it() {
    let w = world("authors");
    w.set_team(|t| {
        t.assignments = vec![
            w.assignment(&w.lin1, Part::Translator, Some(w.a), None),
            w.assignment(&w.lin2, Part::Reviewer1, Some(w.a), None),
        ];
    });
    let rows = w.rows(&w.lin1, w.a, &es()).unwrap().rows;
    let path = format!("{}/{}", w.document(w.a, &es()), rows[0].id);
    let asked = json!({"what": "confirm", "text": "La vaca.", "version": rows[0].version,
        "by": "Manager One", "person": w.pm1.person.id, "at": 5, "locked": true});
    let row: Row = w.lin1.server.post(&path, &asked).unwrap();
    assert_eq!(row.confirmed, [true, false, false]);
    assert!(!row.locked);
    let row = send(&w, &w.lin2, w.a, &row, &change(What::Confirm, "", &row)).unwrap();
    assert_eq!(row.confirmed, [true, true, false]);
    // as something that the person is not
    let as_reviewer = Change {
        part: Some(Part::Reviewer2),
        ..change(What::Confirm, "x", &row)
    };
    assert_eq!(
        key(send(&w, &w.lin1, w.a, &row, &as_reviewer)),
        "server.not_yours"
    );

    let copy = w.folder.0.join("copy.omegaq");
    w.pm1
        .server
        .fetch_file(&format!("/projects/{}/file", w.project), &copy)
        .unwrap();
    let p = Project::open(&copy, "me").unwrap();
    let s = p.segment(row.id, &es()).unwrap();
    let by: Vec<_> = s
        .confirmed
        .iter()
        .flatten()
        .map(|c| c.by.as_str())
        .collect();
    assert_eq!(by, ["Linguist One", "Linguist Two"]);
}

#[test]
fn locks_versions_and_later_steps_hold() {
    let w = world("locks");
    // a lock comes with the project
    let file = w.folder.0.join("locked.omegaq");
    common::project(&file);
    let mut p = Project::open(&file, "x").unwrap();
    let a = p.document("a.txt").unwrap().unwrap().id;
    let locked = p.segments(a, &es()).unwrap()[1].id;
    p.set_locked(locked, &es(), true).unwrap();
    p.settle().unwrap();
    drop(p);
    let listed: Listed = w.pm1.server.send_file("/projects", &file).unwrap();
    let w = World {
        project: listed.id,
        a,
        ..w
    };
    w.set_team(|t| {
        t.assignments = vec![
            w.assignment(&w.lin1, Part::Translator, None, None),
            w.assignment(&w.lin2, Part::Reviewer1, None, None),
        ];
    });
    let rows = w.rows(&w.lin1, w.a, &es()).unwrap().rows;
    assert!(rows[1].locked);
    let draft = change(What::Draft, "x", &rows[1]);
    assert_eq!(
        key(send(&w, &w.lin1, w.a, &rows[1], &draft)),
        "segment.locked"
    );
    assert_eq!(
        key(send(&w, &w.pm1, w.a, &rows[1], &draft)),
        "segment.locked"
    );
    // somebody else was faster
    let first = send(
        &w,
        &w.lin1,
        w.a,
        &rows[0],
        &change(What::Draft, "La vaca", &rows[0]),
    )
    .unwrap();
    let late = change(What::Draft, "Una vaca", &rows[0]);
    assert_eq!(
        key(send(&w, &w.lin2, w.a, &rows[0], &late)),
        "server.changed"
    );
    // the reviewer has confirmed: the translator cannot change it
    let done = send(
        &w,
        &w.lin2,
        w.a,
        &first,
        &change(What::Confirm, "La vaca.", &first),
    )
    .unwrap();
    let after = change(What::Draft, "Otra", &done);
    assert_eq!(key(send(&w, &w.lin1, w.a, &done, &after)), "workflow.later");
    assert_eq!(
        key(send(
            &w,
            &w.lin1,
            w.a,
            &done,
            &change(What::Reopen, "", &done)
        )),
        "workflow.later"
    );
}

fn deliver(w: &World, who: &Who, a: &Assignment) -> omegaq_core::Result<Value> {
    let path = format!("/projects/{}/assignments/{}/deliver", w.project, a.id);
    who.server.post(&path, &json!({}))
}

#[test]
fn in_turn_and_after_delivering() {
    let w = world("turn");
    let team = w.set_team(|t| {
        t.rules.in_turn = true;
        t.assignments = vec![
            w.assignment(&w.lin1, Part::Translator, Some(w.a), None),
            w.assignment(&w.lin2, Part::Reviewer1, Some(w.a), None),
            w.assignment(&w.lin3, Part::Lqa, Some(w.a), None),
        ];
    });
    let [translator, reviewer, lqa] = &team.assignments[..] else {
        unreachable!()
    };
    let row = w.rows(&w.lin2, w.a, &es()).unwrap().rows.remove(0);
    let draft = change(What::Draft, "x", &row);
    assert_eq!(
        key(send(&w, &w.lin2, w.a, &row, &draft)),
        "server.turn",
        "they may read meanwhile"
    );
    assert_eq!(key(deliver(&w, &w.lin2, reviewer)), "server.turn");
    // somebody else's work, and that of nobody
    assert_eq!(
        key(deliver(&w, &w.lin2, translator)),
        "server.no_assignment"
    );
    assert_eq!(key(deliver(&w, &w.lin1, translator)), "done");
    assert_eq!(key(deliver(&w, &w.lin1, translator)), "server.delivered");
    assert_eq!(
        key(send(&w, &w.lin1, w.a, &row, &draft)),
        "server.delivered"
    );
    let row = send(&w, &w.lin2, w.a, &row, &draft).unwrap();
    assert_eq!(key(deliver(&w, &w.lin2, reviewer)), "done");
    // LQA records; it does not write in this project
    let draft = change(What::Draft, "y", &row);
    assert_eq!(key(send(&w, &w.lin3, w.a, &row, &draft)), "workflow.lqa");
    assert_eq!(key(deliver(&w, &w.lin3, lqa)), "done");
    let opened: Opened = w
        .lin1
        .server
        .get(&format!("/projects/{}", w.project))
        .unwrap();
    assert_eq!(
        opened.work[0].closed.as_ref().unwrap().key,
        "server.delivered"
    );
}

#[test]
fn access_can_end_with_the_deadline() {
    let w = world("deadline");
    let team = w.set_team(|t| {
        let mut one = w.assignment(&w.lin1, Part::Translator, Some(w.a), None);
        one.deadline = Some(1000);
        t.assignments = vec![one];
    });
    assert!(w.rows(&w.lin1, w.a, &es()).is_ok(), "late is not out");
    w.set_team(|t| t.rules.ends_at_deadline = true);
    assert_eq!(key(w.rows(&w.lin1, w.a, &es())), "server.no_project");
    assert_eq!(
        key(deliver(&w, &w.lin1, &team.assignments[0])),
        "server.no_project"
    );
    assert_eq!(w.lin1.server.get::<Vec<Listed>>("/projects").unwrap(), []);
}

#[test]
fn a_team_is_of_people_and_places_that_are_there() {
    let w = world("team");
    let path = format!("/projects/{}/team", w.project);
    let good = w.assignment(&w.lin1, Part::Translator, Some(w.a), Some("1"));
    let odd = [
        Assignment {
            person: 999,
            ..good.clone()
        },
        Assignment {
            document: Some(999),
            ..good.clone()
        },
        Assignment {
            slice: Some("7".into()),
            ..good.clone()
        },
        Assignment {
            document: None,
            ..good.clone()
        },
        Assignment {
            language: "fr".parse().unwrap(),
            ..good.clone()
        },
    ];
    for one in odd {
        let mut team = w.team();
        team.assignments = vec![one];
        let asked: omegaq_core::Result<Value> = w.pm1.server.put(&path, &team);
        assert_eq!(key(asked), "server.odd_assignment");
    }
    // two managers at once: the second one sees first what the other has done
    let old = w.team();
    w.set_team(|t| t.assignments = vec![good]);
    let asked: omegaq_core::Result<Value> = w.pm1.server.put(&path, &old);
    assert_eq!(key(asked), "server.changed");
    // an id of another project is nobody's here
    let id = w.team().assignments[0].id;
    let file = w.folder.0.join("other.omegaq");
    common::project(&file);
    let other: Listed = w.pm2.server.send_file("/projects", &file).unwrap();
    let path = format!("/projects/{}/team", other.id);
    let mut team: omegaq_core::wire::Team = w.pm2.server.get(&path).unwrap();
    let mut mine = w.assignment(&w.lin3, Part::Translator, None, None);
    mine.id = id;
    team.assignments = vec![mine];
    let team: omegaq_core::wire::Team = w.pm2.server.put(&path, &team).unwrap();
    assert_ne!(team.assignments[0].id, id);
    assert_eq!(w.team().assignments[0].person, w.lin1.person.id);
}

#[test]
fn accounts_and_who_may_change_them() {
    let w = world("accounts");
    let of = |p: &Person| format!("/people/{}", p.id);
    let new = |user: &str, kind| Person {
        user: user.into(),
        kind,
        ..Person::default()
    };
    // a project manager makes linguists, and changes nobody else
    let given: Given = w
        .pm1
        .server
        .post("/people", &new("ana", Kind::Linguist))
        .unwrap();
    assert_eq!(
        (given.person.name.as_str(), given.person.new_password),
        ("ana", true)
    );
    for kind in [Kind::Manager, Kind::Admin] {
        assert_eq!(
            key(w.pm1.server.post::<Value>("/people", &new("x", kind))),
            "server.not_allowed"
        );
    }
    let up = Person {
        kind: Kind::Manager,
        ..given.person.clone()
    };
    assert_eq!(
        key(w.pm1.server.put::<Value>(&of(&up), &up)),
        "server.not_allowed"
    );
    for other in [&w.pm2, &w.admin, &w.pm1] {
        let p = Person {
            name: "Me".into(),
            ..other.person.clone()
        };
        assert_eq!(
            key(w.pm1.server.put::<Value>(&of(&p), &p)),
            "server.not_allowed"
        );
        let path = format!("{}/password", of(&p));
        assert_eq!(
            key(w.pm1.server.post::<Value>(&path, &json!({}))),
            "server.not_allowed"
        );
    }
    // names
    for odd in [
        "",
        "a b",
        "<script>",
        "a\u{7}",
        "ana\u{202e}x",
        &"a".repeat(51),
    ] {
        assert_eq!(
            key(w
                .admin
                .server
                .post::<Value>("/people", &new(odd, Kind::Linguist))),
            "server.odd_user"
        );
    }
    let long = Person {
        name: "a".repeat(900_000),
        ..new("long", Kind::Linguist)
    };
    assert_eq!(
        key(w.admin.server.post::<Value>("/people", &long)),
        "server.odd_name"
    );
    let mail = Person {
        email: "<b>@x.y".into(),
        ..new("mail", Kind::Linguist)
    };
    assert_eq!(
        key(w.admin.server.post::<Value>("/people", &mail)),
        "server.odd_email"
    );
    let same = Person {
        name: "LINGUIST one".into(),
        ..new("other", Kind::Linguist)
    };
    assert_eq!(
        key(w.admin.server.post::<Value>("/people", &same)),
        "server.user_taken"
    );
    assert_eq!(
        key(w
            .admin
            .server
            .post::<Value>("/people", &new("ANA", Kind::Linguist))),
        "server.user_taken"
    );

    // with a password from somebody else nothing works but choosing another one
    let ana = sign_in(&w.place, "ana", &given.password).unwrap();
    assert_eq!(
        key(ana.server.get::<Value>("/projects")),
        "server.new_password"
    );
    let choose = |old: &str, new: &str| {
        let asked = NewPassword {
            old: old.into(),
            new: new.into(),
        };
        key(ana.server.post::<Value>("/me/password", &asked))
    };
    assert_eq!(choose("wrong", PASSWORD), "server.wrong_old");
    assert_eq!(choose(&given.password, "short"), "server.password_length");
    assert_eq!(
        choose(&given.password, "aaaaaaaaaaaa"),
        "server.password_easy"
    );
    assert_eq!(
        choose(&given.password, "I am Ana, hello"),
        "server.password_easy"
    );
    assert_eq!(
        choose(&given.password, &given.password),
        "server.password_same"
    );
    let ana = first_time(&w.place, "ana", &given.password);

    // a new password signs the person out everywhere
    let second = sign_in(&w.place, "Ana", PASSWORD).unwrap();
    let path = format!("{}/password", of(&ana.person));
    let _: Given = w.pm1.server.post(&path, &json!({})).unwrap();
    for who in [&ana, &second] {
        assert_eq!(key(who.server.get::<Value>("/me")), "server.sign_in");
    }
    assert_eq!(key(sign_in(&w.place, "ana", PASSWORD)), "server.wrong");
    // and so does an account that is not in use any more
    let out = Person {
        active: false,
        ..w.lin1.person.clone()
    };
    let _: Person = w.pm1.server.put(&of(&out), &out).unwrap();
    assert_eq!(key(w.lin1.server.get::<Value>("/me")), "server.sign_in");
    assert_eq!(key(sign_in(&w.place, "lin1", PASSWORD)), "server.wrong");

    // the last administrator stays
    for p in [
        Person {
            active: false,
            ..w.admin.person.clone()
        },
        Person {
            kind: Kind::Manager,
            ..w.admin.person.clone()
        },
    ] {
        assert_eq!(
            key(w.admin.server.put::<Value>(&of(&p), &p)),
            "server.last_admin"
        );
    }
    assert!(w.admin.server.get::<Value>("/me").is_ok());
    let own = format!("{}/password", of(&w.admin.person));
    assert_eq!(
        key(w.admin.server.post::<Value>(&own, &json!({}))),
        "server.own_password"
    );
}

#[test]
fn sign_ins_can_be_seen_and_ended() {
    let w = world("sessions");
    let other = sign_in(&w.place, "lin1", PASSWORD).unwrap();
    let all: Vec<Session> = w.lin1.server.get("/me/sessions").unwrap();
    // choosing a password keeps the sign-in that did it
    assert_eq!(all.len(), 2);
    let that = all.iter().find(|s| !s.this).unwrap();
    // somebody else's cannot be ended
    let path = format!("/me/sessions/{}", that.id);
    assert_eq!(key(w.lin2.server.delete(&path)), "server.no_session");
    w.lin1.server.delete(&path).unwrap();
    assert_eq!(key(other.server.get::<Value>("/me")), "server.sign_in");
    let _: Value = w.lin1.server.post("/sign-out", &json!({})).unwrap();
    assert_eq!(key(w.lin1.server.get::<Value>("/me")), "server.sign_in");

    // the book says who came and who did not, and never what was typed in place of a name
    assert_eq!(key(sign_in(&w.place, "my password", "x")), "server.wrong");
    let book: Vec<Line> = w.admin.server.get("/book").unwrap();
    assert_eq!(
        (book[0].what.as_str(), book[0].about.as_str()),
        ("refused", "(not an account)")
    );
    assert!(
        book.iter()
            .all(|l| l.about != "my password" && !l.about.contains(PASSWORD))
    );
}

/// What is taken away is gone for everybody, and a server that starts again knows what it knew.
#[test]
fn a_project_goes_and_the_rest_stays() {
    let w = world("again");
    w.set_team(|t| t.assignments = vec![w.assignment(&w.lin1, Part::Translator, None, None)]);
    let row = w.rows(&w.lin1, w.a, &es()).unwrap().rows.remove(0);
    send(
        &w,
        &w.lin1,
        w.a,
        &row,
        &change(What::Confirm, "La vaca.", &row),
    )
    .unwrap();
    let World {
        running,
        folder,
        lin1,
        pm1,
        project,
        a,
        ..
    } = w;
    let address = running.address();
    running.stop();
    let options = omegaq_server::Options {
        address,
        ..common::options(&folder.0)
    };
    let running = omegaq_server::Running::start(&options).unwrap();
    let path = format!("/projects/{project}/documents/{a}/es-419");
    let rows: omegaq_core::wire::Rows = lin1.server.get(&path).unwrap();
    assert_eq!(rows.rows[0].target.as_deref(), Some("La vaca."));
    // only one server at a time has the files
    assert_eq!(
        key(omegaq_server::Running::start(&options)),
        "server.runs_already"
    );
    pm1.server.delete(&format!("/projects/{project}")).unwrap();
    assert_eq!(
        key(pm1.server.get::<Value>(&format!("/projects/{project}"))),
        "server.no_project"
    );
    assert_eq!(key(lin1.server.get::<Value>(&path)), "server.no_project");
    running.stop();
}
