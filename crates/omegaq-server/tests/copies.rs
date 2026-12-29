// SPDX-License-Identifier: GPL-3.0-or-later
//! People who work in their copies of a project, asked of a running server.
#![allow(clippy::unwrap_used)]

mod common;

use std::path::PathBuf;

use common::{Who, World, es, key, pt, world};
use omegaq_core::{
    Text,
    formats::Options,
    project::{Aside, Cutting, Origin, Project, SegmentId, Sent, State, Worked, Written},
    wire::{
        Deed, Doing, Doings, Listed, Mine, Near, News, Noted, Opened, Outcome, Part, SEGMENTS,
        Sending, Since, Team, Took, Verdict,
    },
    workflow::{Order, Role, Step},
};
use omegaq_net::{Kept, Of, take_outcome};
use serde_json::Value;

const T: Role = Role::Works(Step::Translator);

fn of(w: &World) -> Of {
    Of {
        project: w.project,
        language: es(),
    }
}

fn file(w: &World, name: &str) -> PathBuf {
    w.folder.0.join(format!("{name}.omegaq"))
}

fn fetch(w: &World, who: &Who, name: &str) -> Project {
    let file = file(w, name);
    let kept = who.server.fetch_copy(&of(w), &who.person, &file).unwrap();
    assert_eq!(kept, None);
    Project::open(&file, &who.person.name).unwrap()
}

/// The segments of a.txt that a copy has.
fn ids(p: &Project) -> Vec<SegmentId> {
    let a = p.document("a.txt").unwrap().unwrap().id;
    p.segments(a, &es()).unwrap().iter().map(|s| s.id).collect()
}

fn confirm(p: &mut Project, id: SegmentId, text: &str) {
    p.confirm(id, &es(), T, Order::SameTime, Some(&text.into()))
        .unwrap();
}

fn step(w: &World, who: &Who, copy: &mut Project) -> Kept {
    who.server.keep_in_step(&of(w), None, copy).unwrap()
}

/// lin1 translates slice 1 and lin2 slice 2; lin3 reviews all of it.
fn team(w: &World) {
    w.set_team(|t| {
        t.assignments = vec![
            w.assignment(&w.lin1, Part::Translator, Some(w.a), Some("1")),
            w.assignment(&w.lin2, Part::Translator, Some(w.a), Some("2")),
            w.assignment(&w.lin3, Part::Reviewer1, Some(w.a), None),
        ];
    });
}

#[test]
fn a_document_is_translated_and_reviewed_in_copies() {
    let w = world("copies");
    team(&w);
    let mut one = fetch(&w, &w.lin1, "one");
    let mut two = fetch(&w, &w.lin2, "two");
    let mut review = fetch(&w, &w.lin3, "review");
    let (first, second) = (ids(&one), ids(&two));
    assert_eq!((first.len(), second.len()), (3, 3));
    assert_eq!(ids(&review), [first.clone(), second.clone()].concat());
    // nothing of the other document is in any of them
    assert_eq!(review.documents().unwrap().len(), 1);

    confirm(&mut one, first[0], "La vaca.");
    confirm(&mut two, second[0], "El perro.");
    two.comment(second[1], &es(), "He or she?").unwrap();
    assert_eq!(step(&w, &w.lin1, &mut one), Kept::default());
    assert_eq!(step(&w, &w.lin2, &mut two), Kept::default());
    assert_eq!(step(&w, &w.lin3, &mut review), Kept::default());
    let seen = review.segment(first[0], &es()).unwrap();
    assert_eq!(seen.translation, Some("La vaca.".into()));
    assert_eq!(seen.confirmed[0].as_ref().unwrap().by, "Linguist One");
    let said = review.comments(second[1], &es()).unwrap();
    assert_eq!(said[0].by, "Linguist Two");
    // the others have no translator's step, whatever they send
    let r1 = Role::Works(Step::Reviewer1);
    let better = Text::from("El can.");
    review
        .confirm(second[0], &es(), r1, Order::SameTime, Some(&better))
        .unwrap();
    confirm(&mut review, first[1], "El cerdo.");
    let kept = step(&w, &w.lin3, &mut review);
    assert_eq!(kept.beside, 1);
    assert_eq!(kept.why.unwrap().key, "server.not_yours");
    step(&w, &w.lin1, &mut one);
    let now = one.segment(first[1], &es()).unwrap();
    assert_eq!(now.target(), None);
    let two_versions = one.two_versions(&es()).unwrap();
    assert_eq!(two_versions[0].waiting.text, "El cerdo.".into());
    step(&w, &w.lin2, &mut two);
    let now = two.segment(second[0], &es()).unwrap();
    assert_eq!(now.translation, Some(better));
    assert_eq!(now.confirmed[1].as_ref().unwrap().by, "Linguist Three");

    // what each has to do, and how far they are
    let mine: Vec<Mine> = w.lin2.server.get("/me/assignments").unwrap();
    assert_eq!(mine.len(), 1);
    assert_eq!((mine[0].segments, mine[0].done), (3, 1));
    assert_eq!(mine[0].documents, [(w.a, "a.txt".to_owned())]);
    assert!(mine[0].closed.is_none());
    let mine: Vec<Mine> = w.pm1.server.get("/me/assignments").unwrap();
    assert!(mine.is_empty());
}

#[test]
fn the_same_segment_from_two_copies() {
    let w = world("copies-conflict");
    w.set_team(|t| {
        t.assignments = vec![
            w.assignment(&w.lin1, Part::Translator, Some(w.a), None),
            w.assignment(&w.lin2, Part::Translator, Some(w.a), None),
        ];
    });
    let mut one = fetch(&w, &w.lin1, "one");
    let mut two = fetch(&w, &w.lin2, "two");
    let id = ids(&one)[0];
    // both without the server for a while
    confirm(&mut one, id, "La vaca.");
    confirm(&mut two, id, "Una vaca.");
    assert_eq!(step(&w, &w.lin1, &mut one).beside, 0);
    let kept = step(&w, &w.lin2, &mut two);
    assert_eq!(kept.beside, 1);
    assert_eq!(kept.why.unwrap().key, "server.changed");
    // the manager has both, and decides
    let mut manager = fetch(&w, &w.pm1, "manager");
    let waiting = manager.two_versions(&es()).unwrap();
    assert_eq!(waiting.len(), 1);
    assert_eq!(waiting[0].waiting.by, "Linguist Two");
    let these = [waiting[0].waiting.clone()];
    manager.choose(&these, true).unwrap();
    assert_eq!(step(&w, &w.pm1, &mut manager).beside, 0);
    for (who, copy) in [(&w.lin1, &mut one), (&w.lin2, &mut two)] {
        step(&w, who, copy);
        let now = copy.segment(id, &es()).unwrap();
        assert_eq!(now.translation, Some("Una vaca.".into()));
        // it is still the work of whoever wrote it, and confirmed
        let by = now.confirmed[0].as_ref().map(|c| c.by.as_str());
        assert_eq!(by, Some("Linguist Two"));
        assert!(copy.two_versions(&es()).unwrap().is_empty());
        assert_eq!(copy.count_unsent().unwrap(), 0);
    }
}

#[test]
fn an_answer_that_is_lost_does_no_harm() {
    let w = world("copies-lost");
    team(&w);
    let mut one = fetch(&w, &w.lin1, "one");
    let first = ids(&one);
    confirm(&mut one, first[0], "La vaca.");
    one.comment(first[0], &es(), "Only once").unwrap();
    let sent: Vec<Sent> = one
        .unsent(None, 9)
        .unwrap()
        .into_iter()
        .map(|s| s.0)
        .collect();
    // the server gets it, and the copy never knows
    w.lin1
        .server
        .exchange(&of(&w), None, &sent, Since::default())
        .unwrap();
    assert_eq!(step(&w, &w.lin1, &mut one).beside, 0);
    let there = fetch(&w, &w.pm1, "manager");
    assert_eq!(there.comments(first[0], &es()).unwrap().len(), 1);
    assert!(there.two_versions(&es()).unwrap().is_empty());
}

#[test]
fn work_that_was_given_to_somebody_else_is_not_lost() {
    let w = world("copies-moved");
    team(&w);
    let mut one = fetch(&w, &w.lin1, "one");
    let first = ids(&one);
    confirm(&mut one, first[0], "La vaca.");
    // meanwhile she gets the other slice instead
    w.set_team(|t| t.assignments[0].slice = Some("2".into()));
    let kept = step(&w, &w.lin1, &mut one);
    assert!(kept.other);
    assert_eq!(kept.why.unwrap().key, "server.no_segment");
    assert_eq!(one.count_unsent().unwrap(), 1);
    drop(one);
    let place = file(&w, "one");
    let left = w
        .lin1
        .server
        .fetch_copy(&of(&w), &w.lin1.person, &place)
        .unwrap();
    let (n, old) = left.unwrap();
    assert_eq!(n, 1);
    let old = Project::open(&old, "x").unwrap();
    assert_eq!(
        old.segment(first[0], &es()).unwrap().translation,
        Some("La vaca.".into())
    );
    let new = Project::open(&place, "x").unwrap();
    assert_ne!(ids(&new), first);
    // nothing of it came to the server
    let there = fetch(&w, &w.pm1, "manager");
    assert_eq!(there.segment(first[0], &es()).unwrap().target(), None);

    // with nothing left to do there, there is no copy any more, and the old one stays
    w.set_team(|t| t.assignments.clear());
    drop(new);
    let gone = w.lin1.server.fetch_copy(&of(&w), &w.lin1.person, &place);
    assert_eq!(key(gone), "server.no_project");
    assert!(Project::open(&place, "x").is_ok());
}

/// Each request by itself, by somebody who has a program of their own.
#[test]
fn nobody_gets_or_changes_more_than_their_part() {
    let w = world("copies-attack");
    team(&w);
    let manager = fetch(&w, &w.pm1, "manager");
    let all = ids(&manager);
    let secret = manager.document("b.txt").unwrap().unwrap().id;
    let secret = manager.segments(secret, &es()).unwrap()[0].id;
    let there = |id: SegmentId, who: &Who| -> Vec<State> {
        let path = format!("{}/segments", w.language("es-419"));
        who.server.post(&path, &[id]).unwrap()
    };
    assert_eq!(there(all[0], &w.lin1).len(), 1);
    // of the other slice, of the other document
    assert_eq!(there(all[3], &w.lin1), []);
    assert_eq!(there(secret, &w.lin1), []);
    assert_eq!(there(secret, &w.lin3), []);
    // the other language
    for (end, body) in [("news", "{}"), ("segments", "[1]"), ("work", "{}")] {
        let path = format!("{}/{end}", w.language("pt-BR"));
        let body: Value = serde_json::from_str(body).unwrap();
        let asked: omegaq_core::Result<Value> = w.lin1.server.post(&path, &body);
        assert_eq!(key(asked), "server.no_language", "{end}");
    }
    // which segments somebody has touched is not said either
    let mut pm = manager;
    confirm(&mut pm, all[3], "El perro.");
    confirm(&mut pm, secret, "Secreto.");
    step(&w, &w.pm1, &mut pm);
    let news = |who: &Who, since: Since| -> News {
        let path = format!("{}/news", w.language("es-419"));
        who.server.post(&path, &since).unwrap()
    };
    assert_eq!(news(&w.lin1, Since::default()).marks, []);
    let two = news(&w.lin2, Since::default());
    assert_eq!(two.marks.len(), 1);
    assert_eq!(two.marks[0].0, all[3]);
    let since = Since {
        epoch: two.epoch,
        now: two.now,
        ..Since::default()
    };
    assert_eq!(news(&w.lin2, since).marks, []);

    // work and comments for a segment that is not theirs change nothing, and leave nothing beside it
    let work = |text: &str| Worked {
        text: Some(Written::of(&text.into())),
        origin: "typed".into(),
        steps: vec![Step::Translator],
        ..Worked::default()
    };
    let send = |who: &Who, part: Option<Part>, all: Vec<Sent>| -> omegaq_core::Result<Vec<Took>> {
        let path = format!("{}/work", w.language("es-419"));
        who.server.post(&path, &Sending { part, all })
    };
    let one = |id: SegmentId, version: i64, text: &str| Sent {
        segment: id,
        version,
        work: Some(work(text)),
        comments: vec![(1, "Was here".into())],
        settled: vec![("Manager One".into(), 1)],
        taken: vec![("Manager One".into(), 1)],
        asides: vec![Aside::Query {
            key: "q".into(),
            on: true,
        }],
    };
    for id in [all[4], secret, 9999] {
        let took = send(&w.lin1, None, vec![one(id, 0, "Mine")]).unwrap();
        let no = took[0].no.as_ref().unwrap();
        assert_eq!(no.key, "server.no_segment");
        assert!(!took[0].kept && took[0].state.is_none());
    }
    // a reviewer who says that they are the translator
    let took = send(
        &w.lin3,
        Some(Part::Translator),
        vec![one(all[4], 0, "Mine")],
    )
    .unwrap();
    assert_eq!(took[0].no.as_ref().unwrap().key, "server.not_yours");
    step(&w, &w.pm1, &mut pm);
    assert_eq!(pm.segment(all[4], &es()).unwrap().target(), None);
    let two = pm.two_versions(&es()).unwrap();
    assert_eq!(two.len(), 1, "of the reviewer, who may read it");
    assert_eq!(two[0].waiting.by, "Linguist Three");
    assert_eq!(pm.comments(secret, &es()).unwrap(), []);
    // a tag that the file does not have
    let hidden = r#"{"segment":0,"work":{"text":["a\ufffcb","[{\"kind\":\"alone\",\"code\":\"<x>\",\"number\":1}]"],"origin":"typed","steps":["translator"]}}"#;
    let mut sly: Sent = serde_json::from_str(hidden).unwrap();
    sly.segment = all[0];
    let took = send(&w.lin1, None, vec![sly]).unwrap();
    assert_eq!(took[0].no.as_ref().unwrap().key, "server.odd_tags");
    assert!(!took[0].kept);
    // more than there may be
    let many = vec![one(all[0], 0, "x"); SEGMENTS + 1];
    assert_eq!(key(send(&w.lin1, None, many)), "server.too_large");
    // the languages of the project are not in the copy either
    let copy = fetch(&w, &w.lin1, "one");
    assert!(copy.targets().all(|l| *l != pt()));
}

#[test]
fn delivering_and_opening_again() {
    let w = world("copies-deliver");
    let team = w.set_team(|t| {
        t.assignments = vec![
            w.assignment(&w.lin1, Part::Translator, Some(w.a), None),
            w.assignment(&w.lin3, Part::Reviewer1, Some(w.a), None),
        ];
        t.rules.in_turn = true;
    });
    let id = |part: Part| {
        let mut all = team.assignments.iter();
        all.find(|a| a.part == part).unwrap().id
    };
    let ask = |who: &Who, part: Part, what: &str| {
        let path = format!("/projects/{}/assignments/{}/{what}", w.project, id(part));
        key(who.server.post::<Value>(&path, &()))
    };
    let mut one = fetch(&w, &w.lin1, "one");
    let first = ids(&one);
    confirm(&mut one, first[0], "La vaca.");
    step(&w, &w.lin1, &mut one);
    assert_eq!(
        ask(&w.lin1, Part::Translator, "open-again"),
        "server.not_delivered"
    );
    assert_eq!(ask(&w.lin3, Part::Reviewer1, "deliver"), "server.turn");
    assert_eq!(ask(&w.lin1, Part::Translator, "deliver"), "done");
    let mine: Vec<Mine> = w.lin1.server.get("/me/assignments").unwrap();
    assert_eq!(mine[0].closed.as_ref().unwrap().key, "server.delivered");
    assert!(mine[0].assignment.delivered.is_some());

    // what comes late waits beside the segment
    confirm(&mut one, first[0], "Tarde.");
    let kept = step(&w, &w.lin1, &mut one);
    assert_eq!(kept.beside, 1);
    assert_eq!(kept.why.unwrap().key, "server.delivered");
    let now = one.segment(first[0], &es()).unwrap();
    assert_eq!(now.translation, Some("La vaca.".into()));

    // nobody opens the work of somebody else again
    assert_eq!(
        ask(&w.lin2, Part::Translator, "open-again"),
        "server.no_project"
    );
    assert_eq!(
        ask(&w.lin3, Part::Translator, "open-again"),
        "server.no_assignment"
    );
    assert_eq!(ask(&w.lin1, Part::Translator, "open-again"), "done");
    one.register(first[1], &es(), T, Some(&"El cerdo.".into()), Origin::Typed)
        .unwrap();
    assert_eq!(step(&w, &w.lin1, &mut one).beside, 0);
    assert_eq!(ask(&w.lin1, Part::Translator, "deliver"), "done");
    assert_eq!(ask(&w.lin3, Part::Reviewer1, "deliver"), "done");
    // the review was made from it
    assert_eq!(
        ask(&w.lin1, Part::Translator, "open-again"),
        "server.delivered_later"
    );
    assert_eq!(ask(&w.pm1, Part::Reviewer1, "open-again"), "done");
    assert_eq!(ask(&w.lin1, Part::Translator, "open-again"), "done");
}

fn deeds(
    w: &World,
    who: &Who,
    part: Option<Part>,
    all: Vec<(SegmentId, Deed)>,
) -> omegaq_core::Result<Outcome> {
    let all = all.into_iter();
    let all = all.map(|(segment, deed)| Doing { segment, deed }).collect();
    who.server.deeds(&of(w), &Doings { part, all })
}

fn note(text: Option<&str>) -> Noted {
    Noted {
        category: "Style".into(),
        severity: "minor".into(),
        note: "Hm".into(),
        proposal: text.map(|t| Written::of(&t.into())),
    }
}

/// A paragraph of two sentences for everybody: c.txt.
fn with_two_sentences(w: &World) -> (i64, SegmentId) {
    // the first segment of a.txt is one word; it has enough in it to be split
    let copy = fetch(w, &w.pm1, "look");
    let id = ids(&copy)[0];
    let at = copy
        .segment(id, &es())
        .unwrap()
        .source
        .chars()
        .find(' ')
        .unwrap();
    (i64::try_from(at).unwrap(), id)
}

#[test]
fn segments_are_split_and_joined_there() {
    let w = world("copies-cuts");
    team(&w);
    let (at, id) = with_two_sentences(&w);
    let at = usize::try_from(at).unwrap();
    let mut one = fetch(&w, &w.lin1, "one");
    let mut review = fetch(&w, &w.lin3, "review");
    let mut other = fetch(&w, &w.lin2, "two");
    let before = other.away_shape().unwrap();
    let split = || vec![(id, Deed::Split { at })];
    // only managers, unless the project says something else
    assert_eq!(
        key(deeds(&w, &w.lin1, None, split())),
        "server.cuts_by_manager"
    );
    w.set_team(|t| t.rules.all_cut = true);
    // and still not in somebody else's slice
    assert_eq!(key(deeds(&w, &w.lin2, None, split())), "server.no_segment");
    let done = deeds(&w, &w.lin1, None, split()).unwrap();
    assert!(take_outcome(&mut one, &done).unwrap());
    let now = ids(&one);
    assert_eq!(now.len(), 4);
    confirm(&mut one, now[0], "La");
    step(&w, &w.lin1, &mut one);
    // the reviewer's copy follows, and is not fetched again; nothing has changed for the other slice
    let kept = step(&w, &w.lin3, &mut review);
    assert!(!kept.other);
    assert_eq!(ids(&review)[..4], now);
    assert_eq!(
        review.segment(now[0], &es()).unwrap().target(),
        Some(&"La".into())
    );
    assert!(!step(&w, &w.lin2, &mut other).other);
    assert_eq!(other.away_shape().unwrap(), before);

    // back, but not after somebody has worked on it
    let versions = |p: &Project| -> Vec<(i64, i64)> {
        let all = p.states(&es(), &now[..2]).unwrap();
        all.iter().map(|s| (s.segment, s.version)).collect()
    };
    let server_side = |ids: &[i64]| -> Vec<(i64, i64)> {
        let all = w.lin1.server.states(&of(&w), ids).unwrap();
        all.iter().map(|s| (s.segment, s.version)).collect()
    };
    let there = server_side(&now[..2]);
    // not with a segment of somebody else in it, and nobody hears of paragraphs that are not theirs
    let foreign = vec![there[0], (ids(&other)[0], 0)];
    let foreign = vec![(now[0], Deed::Uncut { now: foreign })];
    assert_eq!(key(deeds(&w, &w.lin1, None, foreign)), "server.no_segment");
    assert_eq!(w.lin2.server.cuts(&of(&w)).unwrap(), []);
    assert_eq!(w.lin3.server.cuts(&of(&w)).unwrap().len(), 1);
    assert_eq!(versions(&one).len(), 2);
    let mut late = there.clone();
    late[0].1 -= 1;
    let back = |now: Vec<(i64, i64)>| vec![(now[0].0, Deed::Uncut { now })];
    assert_eq!(key(deeds(&w, &w.lin1, None, back(late))), "cut.too_late");
    let done = deeds(&w, &w.lin1, None, back(there)).unwrap();
    assert!(take_outcome(&mut one, &done).unwrap());
    assert_eq!(ids(&one)[0], id);
    // joined by the manager while the translator has something that was not sent
    let done = deeds(&w, &w.pm1, None, split()).unwrap();
    let parts: Vec<i64> = done.cuts[0].segments.iter().map(|(id, ..)| *id).collect();
    step(&w, &w.lin1, &mut one);
    confirm(&mut one, parts[1], "vaca");
    let done = deeds(&w, &w.pm1, None, vec![(parts[0], Deed::Join)]).unwrap();
    let joined = done.cuts[0].segments[0].0;
    let kept = step(&w, &w.lin1, &mut one);
    assert!(!kept.other);
    assert_eq!(one.count_unsent().unwrap(), 0);
    step(&w, &w.lin1, &mut one);
    let two = one.two_versions(&es()).unwrap();
    assert_eq!((two.len(), two[0].waiting.segment), (1, joined));
    assert_eq!(two[0].waiting.text, "vaca".into());
}

#[test]
fn locks_and_lqa_errors_are_made_there() {
    let w = world("copies-lqa");
    w.set_team(|t| {
        t.assignments = vec![
            w.assignment(&w.lin1, Part::Translator, Some(w.a), None),
            w.assignment(&w.lin3, Part::Lqa, Some(w.a), None),
        ];
    });
    let mut one = fetch(&w, &w.lin1, "one");
    let mut lqa = fetch(&w, &w.lin3, "lqa");
    let all = ids(&one);
    confirm(&mut one, all[0], "La vaca.");
    step(&w, &w.lin1, &mut one);
    // locking
    let lock = |on| vec![(all[1], Deed::Lock { on }), (all[2], Deed::Lock { on })];
    assert_eq!(
        key(deeds(&w, &w.lin1, None, lock(true))),
        "server.not_allowed"
    );
    let done = deeds(&w, &w.pm1, None, lock(true)).unwrap();
    assert_eq!(done.states.iter().filter(|s| s.locked).count(), 2);
    step(&w, &w.lin1, &mut one);
    assert!(one.segment(all[1], &es()).unwrap().locked);
    // nobody splits it now, not even a manager
    let split = vec![(all[1], Deed::Split { at: 4 })];
    assert_eq!(key(deeds(&w, &w.pm1, None, split)), "segment.locked");
    // one of them does not go: none is done
    let half = vec![
        (all[1], Deed::Lock { on: false }),
        (all[2], Deed::Unrecord { error: 77 }),
    ];
    assert_eq!(key(deeds(&w, &w.pm1, None, half)), "lqa.gone");
    step(&w, &w.pm1, &mut fetch(&w, &w.pm1, "pm"));
    assert!(w.pm1.server.states(&of(&w), &[all[1]]).unwrap()[0].locked);

    // an error, with a better text
    let record = |id, text| {
        vec![(
            id,
            Deed::Record {
                error: None,
                noted: note(text),
            },
        )]
    };
    let done = deeds(&w, &w.lin3, None, record(all[0], Some("La vaca roja."))).unwrap();
    assert!(take_outcome(&mut lqa, &done).unwrap());
    let error = lqa.lqa_errors(all[0], &es()).unwrap().remove(0);
    assert_eq!(error.by, "Linguist Three");
    step(&w, &w.lin1, &mut one);
    assert_eq!(
        one.lqa_errors(all[0], &es()).unwrap(),
        std::slice::from_ref(&error)
    );
    // the translator has delivered, and still says what becomes of it; but takes no error of others away
    let delivered = w.set_team(|t| t.assignments[0].delivered = Some(1));
    assert!(delivered.assignments[0].delivered.is_some());
    let away = |error| vec![(all[0], Deed::Unrecord { error })];
    assert_eq!(
        key(deeds(&w, &w.lin1, None, away(error.id))),
        "server.not_yours"
    );
    // not by way of another segment either
    let sly = vec![(all[1], Deed::Unrecord { error: error.id })];
    assert_eq!(key(deeds(&w, &w.lin3, None, sly)), "lqa.gone");
    let accept = Deed::Answer {
        error: error.id,
        verdict: Verdict::Accept,
        why: String::new(),
    };
    assert_eq!(
        key(deeds(&w, &w.lin3, None, vec![(all[0], accept.clone())])),
        "lqa.not_answered_by_you"
    );
    let sly = vec![(all[1], accept.clone())];
    assert_eq!(key(deeds(&w, &w.lin1, None, sly)), "lqa.gone");
    let done = deeds(&w, &w.lin1, None, vec![(all[0], accept)]).unwrap();
    take_outcome(&mut one, &done).unwrap();
    let now = one.segment(all[0], &es()).unwrap();
    assert_eq!(now.translation, Some("La vaca roja.".into()));
    step(&w, &w.lin3, &mut lqa);
    let there = lqa.lqa_errors(all[0], &es()).unwrap().remove(0);
    assert_eq!(there.answered_by, "Linguist One");
    let done = deeds(&w, &w.lin3, None, away(error.id)).unwrap();
    assert!(done.states[0].errors.is_empty());
    // a tag that the file does not have
    let hidden: Written = serde_json::from_str(
        r#"["a\ufffcb","[{\"kind\":\"alone\",\"code\":\"<x>\",\"number\":1}]"]"#,
    )
    .unwrap();
    let mut odd = note(None);
    odd.proposal = Some(hidden);
    let odd = Deed::Record {
        error: None,
        noted: odd,
    };
    assert_eq!(
        key(deeds(&w, &w.lin3, None, vec![(all[0], odd)])),
        "server.odd_tags"
    );
}

#[test]
fn who_is_where() {
    let w = world("copies-near");
    team(&w);
    let all = ids(&fetch(&w, &w.pm1, "manager"));
    let ask = |who: &Who, at: Option<i64>, typing: bool| -> Vec<Near> {
        let since = Since {
            at,
            typing,
            ..Since::default()
        };
        who.server
            .exchange(&of(&w), None, &[], since)
            .unwrap()
            .1
            .near
    };
    let near = |name: &str, segment, typing| Near {
        name: name.into(),
        segment,
        typing,
    };
    assert_eq!(ask(&w.lin1, Some(all[0]), true), []);
    assert_eq!(
        ask(&w.lin3, Some(all[4]), false),
        [near("Linguist One", all[0], true)]
    );
    // the reviewer is in the other slice: that is nothing for this one
    assert_eq!(ask(&w.lin1, Some(all[1]), false), []);
    assert_eq!(
        ask(&w.lin2, None, false),
        [near("Linguist Three", all[4], false)]
    );
    // nobody says that they are where they may not be
    assert_eq!(
        ask(&w.lin2, Some(all[0]), true),
        [near("Linguist Three", all[4], false)]
    );
    assert_eq!(
        ask(&w.lin3, None, false),
        [near("Linguist One", all[1], false)]
    );
    assert_eq!(ask(&w.lin1, None, false), []);
    assert_eq!(ask(&w.lin3, None, false), []);
}

#[test]
fn a_document_is_exported_there() {
    let w = world("copies-export");
    team(&w);
    let mut review = fetch(&w, &w.pm1, "manager");
    let all = ids(&review);
    confirm(&mut review, all[0], "La vaca.");
    review
        .keep_draft(all[1], &es(), T, &"Borrador".into())
        .unwrap();
    step(&w, &w.pm1, &mut review);
    let to = w.folder.0.join("out.txt");
    let get = |who: &Who, document, language, only| {
        let done = who.server.export(w.project, document, language, only, &to);
        done.map(|()| std::fs::read_to_string(&to).unwrap())
    };
    let (es, pt) = (es(), pt());
    let text = get(&w.lin3, w.a, Some(&es), false).unwrap();
    assert!(text.contains("La vaca.") && text.contains("Borrador"));
    let text = get(&w.pm1, w.a, Some(&es), true).unwrap();
    assert!(text.contains("La vaca.") && !text.contains("Borrador"));
    // of a slice there is no document; and nothing of what is not theirs
    assert_eq!(
        key(get(&w.lin1, w.a, Some(&es), false)),
        "server.export_by_manager"
    );
    assert_eq!(
        key(get(&w.lin3, w.a, Some(&pt), false)),
        "server.no_document"
    );
    let b = w
        .pm1
        .server
        .get::<omegaq_core::wire::Opened>(&format!("/projects/{}", w.project));
    let b = b
        .unwrap()
        .work
        .iter()
        .find(|x| x.name == "b.txt")
        .unwrap()
        .document;
    assert_eq!(key(get(&w.lin3, b, Some(&es), false)), "server.no_document");
    // a text file has no place for all languages
    assert_eq!(key(get(&w.pm1, w.a, None, false)), "export.one");
    assert_eq!(key(get(&w.pm1, 999, None, false)), "server.no_document");
}

#[test]
fn a_confirmation_is_taken_back() {
    let w = world("copies-back");
    team(&w);
    let mut one = fetch(&w, &w.lin1, "one");
    let id = ids(&one)[0];
    confirm(&mut one, id, "La vaca.");
    step(&w, &w.lin1, &mut one);
    // the text stays as it is
    one.take_back(id, &es(), T).unwrap();
    step(&w, &w.lin1, &mut one);
    let there = w.lin1.server.states(&of(&w), &[id]).unwrap().remove(0);
    assert_eq!(there.confirmed, [None, None, None]);
    assert!(there.text.is_some());
    assert_eq!(one.count_unsent().unwrap(), 0);
    // and by the key that takes the last change back
    confirm(&mut one, id, "La vaca.");
    step(&w, &w.lin1, &mut one);
    assert_eq!(one.undo().unwrap(), Some(id));
    step(&w, &w.lin1, &mut one);
    let there = w.lin1.server.states(&of(&w), &[id]).unwrap().remove(0);
    assert_eq!(there.confirmed, [None, None, None]);
}

/// In a table with a column for each language are the translations of everybody.
#[test]
fn a_table_of_all_languages_is_for_managers() {
    let w = world("copies-table");
    let file = w.folder.0.join("table.omegaq");
    let en = "en".parse().unwrap();
    let mut p = Project::create(&file, "Table", &en, &[es(), pt()], "Me").unwrap();
    let table = "ID,en,es-419,pt-BR\n1,cow,vaca,segredo\n2,pig,,porco\n";
    p.add_document(
        "table.csv",
        table.as_bytes(),
        &Options::default(),
        &Cutting::Paragraphs,
    )
    .unwrap();
    p.settle().unwrap();
    drop(p);
    let listed: Listed = w.pm1.server.send_file("/projects", &file).unwrap();
    let opened: Opened = w
        .pm1
        .server
        .get(&format!("/projects/{}", listed.id))
        .unwrap();
    let document = opened.work[0].document;
    let team = format!("/projects/{}/team", listed.id);
    let mut all: Team = w.pm1.server.get(&team).unwrap();
    all.assignments = vec![w.assignment(&w.lin1, Part::Translator, Some(document), None)];
    let _: Team = w.pm1.server.put(&team, &all).unwrap();
    let to = w.folder.0.join("out.csv");
    let get = |who: &Who, language| {
        let done = who.server.export(listed.id, document, language, false, &to);
        done.map(|()| std::fs::read_to_string(&to).unwrap())
    };
    let es = es();
    assert_eq!(key(get(&w.lin1, Some(&es))), "server.export_by_manager");
    // a linguist is no manager: for them there is no such request
    assert_eq!(key(get(&w.lin1, None)), "server.not_allowed");
    assert!(get(&w.pm1, Some(&es)).unwrap().contains("vaca"));
    assert!(get(&w.pm1, None).unwrap().contains("segredo"));
}
