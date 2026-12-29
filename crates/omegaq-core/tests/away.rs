// SPDX-License-Identifier: GPL-3.0-or-later
//! A copy of what somebody has to do in a project, and how the two keep in step.
#![allow(clippy::unwrap_used)]

mod common;

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
};

use omegaq_core::{
    Language, Tag, TagKind, Text,
    formats::Options,
    project::{
        Aside, Away, Cutting, Details, Mark, Origin, Project, SegmentId, Sent, Severity, State,
        Touched, Worked, Written,
        lqa::{Answer, Found},
    },
    qa::{Check, Finding},
    queries::QuerySheet,
    screenshots::{ByHand, Picture},
    workflow::{Order, Role, Step},
};

struct Folder(PathBuf);

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn folder(name: &str) -> Folder {
    let path = std::env::temp_dir().join(format!("omegaq-away-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&path);
    std::fs::create_dir_all(&path).unwrap();
    Folder(path)
}

fn es() -> Language {
    "es-419".parse().unwrap()
}

fn pt() -> Language {
    "pt-BR".parse().unwrap()
}

const T: Role = Role::Works(Step::Translator);
const R1: Role = Role::Works(Step::Reviewer1);

/// a.html has four paragraphs; b.txt is for nobody but the manager.
fn whole(at: &Path) -> (Project, Vec<SegmentId>) {
    let en = "en".parse().unwrap();
    let mut p = Project::create(at, "Farm", &en, &[es(), pt()], "Manager").unwrap();
    let a = "<html><body><p>The <a href=\"x\">cow</a>.</p><p>The pig.</p><p>The hen.</p><p>Hidden dog.</p></body></html>";
    for (name, text) in [("a.html", a), ("b.txt", "Secret one.\n")] {
        p.add_document(
            name,
            text.as_bytes(),
            &Options::default(),
            &Cutting::Paragraphs,
        )
        .unwrap();
    }
    let a = p.document("a.html").unwrap().unwrap().id;
    let ids: Vec<_> = p.segments(a, &es()).unwrap().iter().map(|s| s.id).collect();
    p.register(
        ids[1],
        &pt(),
        T,
        Some(&"Porco secreto".into()),
        Origin::Typed,
    )
    .unwrap();
    p.confirm(ids[1], &es(), T, Order::SameTime, Some(&"El cerdo.".into()))
        .unwrap();
    p.comment(ids[1], &es(), "Which pig?").unwrap();
    p.comment(ids[3], &es(), "Between managers").unwrap();
    p.set_deadline(Some(5)).unwrap();
    p.set_details(&Details {
        client: "Zed and sons".into(),
        subject: "Farming".into(),
        ..Details::default()
    })
    .unwrap();
    (p, ids)
}

fn copy(p: &Project, at: &Path, seen: &[SegmentId], person: &str) -> Project {
    let ground = p.structure().unwrap().0;
    let shape = Project::shape_of(ground, seen);
    p.copy_for(at, &es(), seen, ground, false).unwrap();
    Project::vouch(at).unwrap();
    let mut copy = Project::open(at, person).unwrap();
    copy.belongs_to(Away {
        server: "https://x".into(),
        project: 1,
        user: person.into(),
        name: person.into(),
    })
    .unwrap();
    assert_eq!(copy.away_shape().unwrap(), shape);
    copy
}

/// What the server does with what comes: the rights are checked there before.
fn take(p: &mut Project, person: &str, sent: &Sent, role: Role) -> (State, bool) {
    p.work_as(person);
    let mut aside = false;
    if let Some(work) = &sent.work {
        let id = sent.segment;
        let version = p.segment(id, &es()).unwrap().version;
        let step = role.step().unwrap();
        if version == sent.version {
            p.do_work(id, &es(), role, Order::SameTime, work).unwrap();
        } else if !p.has_work(id, &es(), work).unwrap() {
            p.put_beside(id, &es(), step, work).unwrap();
            aside = true;
        }
    }
    for (at, text) in &sent.comments {
        p.comment_from(sent.segment, &es(), *at, text).unwrap();
    }
    p.settle_versions(sent.segment, &es(), &sent.settled)
        .unwrap();
    for aside in &sent.asides {
        p.take_aside(sent.segment, &es(), aside).unwrap();
    }
    let state = p.states(&es(), &[sent.segment]).unwrap().remove(0);
    (state, aside)
}

/// Sends all, and takes what is new. How many were kept beside a segment.
fn exchange(p: &mut Project, copy: &mut Project, role: Role) -> usize {
    let mut asides = 0;
    let person = copy.person().to_owned();
    for (sent, here) in copy.unsent(None, 100).unwrap() {
        // as it goes over the wire
        let sent: Sent = serde_json::from_str(&serde_json::to_string(&sent).unwrap()).unwrap();
        let (state, aside) = take(p, &person, &sent, role);
        copy.was_sent(&sent, here, &state).unwrap();
        asides += usize::from(aside);
    }
    let seen: Vec<SegmentId> = {
        let a = copy.documents().unwrap()[0].id;
        let all = copy.segments(a, &es()).unwrap();
        all.iter().map(|s| s.id).collect()
    };
    let marks = p.marks_of(&es()).unwrap();
    let marks: Vec<_> = marks
        .into_iter()
        .filter(|(id, _)| seen.contains(id))
        .collect();
    let stale = copy.stale(&marks, true).unwrap().unwrap();
    for state in p.states(&es(), &stale).unwrap() {
        copy.take_state(&state).unwrap();
    }
    assert_eq!(copy.stale(&marks, true).unwrap(), Some(Vec::new()));
    asides
}

/// What a server knows of a language that it looks at now and then.
struct Known(Language, i64, HashMap<SegmentId, Mark>);

impl Known {
    fn new(p: &Project, language: Language) -> Self {
        let (at, all) = p.touched(&language, None).unwrap();
        assert_eq!(all, Touched::All);
        let marks = p.marks_of(&language).unwrap();
        Self(language, at, marks)
    }

    /// Looks only at what was touched. What it knows then is what it would know if it looked at everything.
    fn look(&mut self, p: &Project, expected: &[SegmentId]) {
        let (at, touched) = p.touched(&self.0, Some(self.1)).unwrap();
        self.1 = at;
        match touched {
            Touched::These(ids) => {
                assert_eq!(ids, expected);
                let mut now = p.marks_among(&self.0, &ids).unwrap();
                for id in ids {
                    match now.remove(&id) {
                        Some(mark) => self.2.insert(id, mark),
                        None => self.2.remove(&id),
                    };
                }
                assert!(now.is_empty());
            }
            Touched::All => {
                assert_eq!(expected, [0]);
                self.2 = p.marks_of(&self.0).unwrap();
            }
        }
        assert_eq!(self.2, p.marks_of(&self.0).unwrap());
    }
}

#[test]
fn only_what_was_touched_is_looked_at() {
    let folder = folder("touched");
    let (mut p, ids) = whole(&folder.0.join("whole.omegaq"));
    p.watch().unwrap();
    let (mut spanish, mut other) = (Known::new(&p, es()), Known::new(&p, pt()));
    spanish.look(&p, &[]);
    p.register(ids[2], &es(), T, Some(&"La gallina.".into()), Origin::Typed)
        .unwrap();
    spanish.look(&p, &[ids[2]]);
    other.look(&p, &[]);
    spanish.look(&p, &[]);
    p.comment(ids[0], &es(), "Which cow?").unwrap();
    spanish.look(&p, &[ids[0]]);
    let finding = Aside::Ignored {
        finding: (Check::ALL[0].name().into(), "gallina".into(), 5),
        on: true,
    };
    p.take_aside(ids[2], &es(), &finding).unwrap();
    spanish.look(&p, &[ids[2]]);
    let work = Worked {
        text: Some(Written::of(&"El chancho.".into())),
        ..Worked::default()
    };
    p.put_beside(ids[1], &es(), Step::Translator, &work)
        .unwrap();
    // these are kept together for all segments
    spanish.look(&p, &[0]);
    other.look(&p, &[0]);
    p.add_language(&"fr".parse().unwrap()).unwrap();
    spanish.look(&p, &[0]);
    other.look(&p, &[0]);
}

#[test]
fn a_copy_has_only_what_the_person_may_read() {
    let folder = folder("only");
    let (p, ids) = whole(&folder.0.join("whole.omegaq"));
    let at = folder.0.join("copy.omegaq");
    let c = copy(&p, &at, &ids[..3], "Ana");
    assert_eq!(c.targets().collect::<Vec<_>>(), [&es()]);
    let documents = c.documents().unwrap();
    assert_eq!(documents.len(), 1);
    let segments = c.segments(documents[0].id, &es()).unwrap();
    let now: Vec<_> = segments.iter().map(|s| s.id).collect();
    assert_eq!(now, ids[..3]);
    // the same in everything
    let there = p.segments(documents[0].id, &es()).unwrap();
    assert_eq!(segments, there[..3]);
    assert_eq!(
        c.history(ids[1], &es()).unwrap(),
        p.history(ids[1], &es()).unwrap()
    );
    assert_eq!(c.comments(ids[1], &es()).unwrap().len(), 1);
    assert_eq!(c.deadline().unwrap(), Some(5));
    assert_eq!(c.details().unwrap().subject, "Farming");
    assert_eq!(c.count_unsent().unwrap(), 0);
    drop(c);
    // nothing else is anywhere in the file, not even where nothing points to
    let bytes = std::fs::read(&at).unwrap();
    for hidden in [
        "Secret",
        "secreto",
        "b.txt",
        "Hidden",
        "Between managers",
        "pt-BR",
        "<html>",
        "Zed and sons",
    ] {
        let found = bytes.windows(hidden.len()).any(|w| w == hidden.as_bytes());
        assert!(!found, "{hidden}");
    }
}

#[test]
fn what_is_done_in_a_copy_goes_to_the_project_and_back() {
    let folder = folder("exchange");
    let (mut p, ids) = whole(&folder.0.join("whole.omegaq"));
    let mut ana = copy(&p, &folder.0.join("ana.omegaq"), &ids[..3], "Ana");
    let mut bo = copy(&p, &folder.0.join("bo.omegaq"), &ids, "Bo");
    let source = ana.segment(ids[0], &es()).unwrap().source;
    let cow = Text::from_spelled(&source.spelled().replace("cow", "vaca"), &source);
    ana.confirm(ids[0], &es(), T, Order::SameTime, Some(&cow))
        .unwrap();
    ana.keep_draft(ids[2], &es(), T, &"La gall".into()).unwrap();
    ana.comment(ids[1], &es(), "The pink one").unwrap();
    assert_eq!(ana.count_unsent().unwrap(), 3);
    assert_eq!(exchange(&mut p, &mut ana, T), 0);
    assert_eq!(ana.count_unsent().unwrap(), 0);

    let there = p.segment(ids[0], &es()).unwrap();
    assert_eq!(there.translation, Some(cow.clone()));
    assert_eq!(there.confirmed[0].as_ref().unwrap().by, "Ana");
    assert_eq!(
        p.segment(ids[2], &es()).unwrap().draft,
        Some("La gall".into())
    );
    let said = |p: &Project| -> Vec<(String, String)> {
        let all = p.comments(ids[1], &es()).unwrap().into_iter();
        all.map(|c| (c.by, c.text)).collect()
    };
    assert_eq!(said(&p).len(), 2);
    assert_eq!(said(&p)[1], ("Ana".into(), "The pink one".into()));
    assert_eq!(said(&ana), said(&p));

    // the reviewer gets it, and confirms the next step with another text
    exchange(&mut p, &mut bo, R1);
    let seen = bo.segment(ids[0], &es()).unwrap();
    assert_eq!(seen.translation, Some(cow));
    assert_eq!(seen.confirmed[0].as_ref().unwrap().by, "Ana");
    bo.confirm(
        ids[1],
        &es(),
        R1,
        Order::SameTime,
        Some(&"El puerco.".into()),
    )
    .unwrap();
    exchange(&mut p, &mut bo, R1);
    exchange(&mut p, &mut ana, T);
    let seen = ana.segment(ids[1], &es()).unwrap();
    assert_eq!(seen.translation, Some("El puerco.".into()));
    assert_eq!(seen.confirmed[1].as_ref().unwrap().by, "Bo");
    assert_eq!(
        ana.history(ids[1], &es()).unwrap(),
        p.history(ids[1], &es()).unwrap()
    );

    // taking back goes there too, and so does an empty segment
    ana.take_back(ids[0], &es(), T).unwrap();
    ana.register(ids[2], &es(), T, None, Origin::Typed).unwrap();
    exchange(&mut p, &mut ana, T);
    assert_eq!(p.segment(ids[0], &es()).unwrap().confirmed[0], None);
    assert_eq!(p.segment(ids[2], &es()).unwrap().target(), None);
    // going back in the copy is a change like any other
    ana.undo().unwrap();
    ana.undo().unwrap();
    exchange(&mut p, &mut ana, T);
    assert_eq!(
        p.segment(ids[2], &es()).unwrap().draft,
        Some("La gall".into())
    );
    assert!(p.segment(ids[0], &es()).unwrap().confirmed[0].is_some());
}

#[test]
fn two_who_change_the_same_segment_lose_nothing() {
    let folder = folder("conflict");
    let (mut p, ids) = whole(&folder.0.join("whole.omegaq"));
    let mut ana = copy(&p, &folder.0.join("ana.omegaq"), &ids[..3], "Ana");
    let mut bo = copy(&p, &folder.0.join("bo.omegaq"), &ids, "Bo");
    let confirm = |c: &mut Project, text: &str| {
        c.confirm(ids[2], &es(), T, Order::SameTime, Some(&text.into()))
            .unwrap();
    };
    confirm(&mut ana, "La gallina.");
    confirm(&mut bo, "La pollita.");
    assert_eq!(exchange(&mut p, &mut ana, T), 0);
    assert_eq!(exchange(&mut p, &mut bo, T), 1);
    // the first one stays, and the other one waits beside it, for all
    for c in [&p, &bo] {
        let now = c.segment(ids[2], &es()).unwrap();
        assert_eq!(now.translation, Some("La gallina.".into()));
        let two = c.two_versions(&es()).unwrap();
        assert_eq!(two.len(), 1);
        assert_eq!(two[0].waiting.text, "La pollita.".into());
        assert_eq!(two[0].waiting.by, "Bo");
    }
    exchange(&mut p, &mut ana, T);
    assert_eq!(ana.two_versions(&es()).unwrap().len(), 1);

    // somebody decides in their copy
    let waiting: Vec<_> = bo.two_versions(&es()).unwrap();
    let waiting: Vec<_> = waiting.into_iter().map(|t| t.waiting).collect();
    bo.choose(&waiting, true).unwrap();
    exchange(&mut p, &mut bo, T);
    exchange(&mut p, &mut ana, T);
    for c in [&p, &bo, &ana] {
        let now = c.segment(ids[2], &es()).unwrap();
        assert_eq!(now.translation, Some("La pollita.".into()));
        assert!(c.two_versions(&es()).unwrap().is_empty());
    }

    // the same twice is no conflict
    confirm(&mut ana, "La gallina.");
    confirm(&mut bo, "La gallina.");
    exchange(&mut p, &mut ana, T);
    assert_eq!(exchange(&mut p, &mut bo, T), 0);
}

#[test]
fn a_newer_copy_keeps_what_was_not_sent() {
    let folder = folder("newer");
    let (mut p, ids) = whole(&folder.0.join("whole.omegaq"));
    let mut old = copy(&p, &folder.0.join("1.omegaq"), &ids[..3], "Ana");
    old.confirm(ids[0], &es(), T, Order::SameTime, Some(&"Vaca.".into()))
        .unwrap();
    old.keep_draft(ids[2], &es(), T, &"Mi gallina".into())
        .unwrap();
    old.comment(ids[0], &es(), "Not sent").unwrap();
    // meanwhile somebody changes one of them
    p.confirm(ids[2], &es(), T, Order::SameTime, Some(&"Otra.".into()))
        .unwrap();
    // she has only the last two now
    let mut new = copy(&p, &folder.0.join("2.omegaq"), &ids[1..], "Ana");
    assert_eq!(new.carry_over(&old).unwrap(), 1);
    assert_eq!(
        new.segment(ids[2], &es()).unwrap().draft,
        Some("Mi gallina".into())
    );
    assert_eq!(exchange(&mut p, &mut new, T), 1);
    assert_eq!(
        p.segment(ids[2], &es()).unwrap().translation,
        Some("Otra.".into())
    );
    assert_eq!(
        p.two_versions(&es()).unwrap()[0].waiting.text,
        "Mi gallina".into()
    );

    let mut all = copy(&p, &folder.0.join("3.omegaq"), &ids, "Ana");
    assert_eq!(all.carry_over(&old).unwrap(), 0);
    exchange(&mut p, &mut all, T);
    let now = p.segment(ids[0], &es()).unwrap();
    assert_eq!(now.translation, Some("Vaca.".into()));
    assert!(now.confirmed[0].is_some());
    assert_eq!(
        p.comments(ids[0], &es()).unwrap()[0].text,
        "Not sent".to_owned()
    );
}

#[test]
fn a_copy_cannot_put_anything_into_the_file() {
    let folder = folder("tags");
    let (mut p, ids) = whole(&folder.0.join("whole.omegaq"));
    let tag = |code: &str| Tag {
        kind: TagKind::Alone,
        code: code.into(),
        number: 1,
    };
    let odd = Text::from_parts("Hola \u{fffc}".into(), vec![tag("<script src=evil>")]).unwrap();
    let work = |text: &Text| Worked {
        text: Some(Written::of(text)),
        origin: "typed".into(),
        steps: vec![Step::Translator],
        ..Worked::default()
    };
    let done = p.do_work(ids[0], &es(), T, Order::SameTime, &work(&odd));
    assert_eq!(done.unwrap_err().key, "server.odd_tags");
    let done = p.put_beside(ids[0], &es(), Step::Translator, &work(&odd));
    assert_eq!(done.unwrap_err().key, "server.odd_tags");
    // nor by way of what somebody "took out"
    let hidden = r#"[{"t":"Hola","g":[]},{"t":"￼","g":[{"kind":"alone","code":"<script>","number":1}],"d":{"by":"Bo","at":1}}]"#;
    let sly = Worked {
        tracked: Some(hidden.into()),
        ..work(&"Hola".into())
    };
    let done = p.do_work(ids[0], &es(), T, Order::SameTime, &sly);
    assert_eq!(done.unwrap_err().key, "server.odd_tags");
    assert_eq!(p.segment(ids[0], &es()).unwrap().target(), None);
}

#[test]
fn what_needs_the_whole_project_is_not_done_in_a_copy() {
    let folder = folder("not");
    let (p, ids) = whole(&folder.0.join("whole.omegaq"));
    let mut c = copy(&p, &folder.0.join("copy.omegaq"), &ids, "Ana");
    let a = c.documents().unwrap()[0].id;
    let key = |r: omegaq_core::Result<()>| r.unwrap_err().key;
    assert_eq!(key(c.set_locked(ids[0], &es(), true)), "project.of_server");
    assert_eq!(key(c.remove_document(a)), "project.of_server");
    assert_eq!(key(c.set_open_to_earlier(true)), "project.of_server");
    assert_eq!(key(c.add_language(&pt()).map(|_| ())), "project.of_server");
    assert_eq!(
        key(c
            .export(a, &es(), omegaq_core::project::Unconfirmed::Translation)
            .map(|_| ())),
        "project.of_server"
    );
}

/// a.html again, with a paragraph of three sentences.
fn sentences(at: &Path) -> (Project, Vec<SegmentId>) {
    let en = "en".parse().unwrap();
    let mut p = Project::create(at, "Farm", &en, &[es(), pt()], "Manager").unwrap();
    let text = "The cow eats. The pig sleeps. The hen walks.\n\nThe dog.\n";
    p.add_document(
        "a.txt",
        text.as_bytes(),
        &Options::default(),
        &Cutting::Paragraphs,
    )
    .unwrap();
    let a = p.document("a.txt").unwrap().unwrap().id;
    let first = p.segments(a, &es()).unwrap()[0].id;
    let [_, rest] = p.split(first, &es(), T, 14).unwrap();
    p.split(rest, &es(), T, 16).unwrap();
    let ids = p.segments(a, &es()).unwrap().iter().map(|s| s.id).collect();
    (p, ids)
}

/// The copy follows the cuts of the project, without being made again.
fn follow(p: &mut Project, copy: &mut Project) -> Vec<SegmentId> {
    let ids: Vec<SegmentId> = {
        let a = p.document("a.txt").unwrap().unwrap().id;
        let all = p.segments(a, &es()).unwrap();
        all.iter().map(|s| s.id).collect()
    };
    let ground = p.structure().unwrap().0;
    let shape = Project::shape_of(ground, &ids);
    assert!(copy.has_ground(ground).unwrap());
    copy.take_cuts(&p.recut_units(&es()).unwrap()).unwrap();
    assert!(copy.has_shape(ground, shape).unwrap());
    assert_eq!(copy.away_shape().unwrap(), shape);
    ids
}

#[test]
fn copies_follow_when_segments_are_joined_and_split() {
    let folder = folder("recut");
    let (mut p, ids) = sentences(&folder.0.join("whole.omegaq"));
    assert_eq!(ids.len(), 4);
    let mut ana = copy(&p, &folder.0.join("ana.omegaq"), &ids, "Ana");
    // she has written something for both, and nobody has it yet
    ana.confirm(
        ids[0],
        &es(),
        T,
        Order::SameTime,
        Some(&"La vaca come.".into()),
    )
    .unwrap();
    ana.keep_draft(ids[1], &es(), T, &"El cerdo".into())
        .unwrap();
    ana.comment(ids[1], &es(), "Really?").unwrap();
    p.comment(ids[1], &es(), "Yes").unwrap();
    p.work_as("Manager");
    let joined = p.join(ids[0], &es(), T).unwrap();
    let now = follow(&mut p, &mut ana);
    assert_eq!(now, [joined, ids[2], ids[3]]);
    let there = ana.segment(joined, &es()).unwrap();
    assert_eq!(there.source, "The cow eats. The pig sleeps.".into());
    // both of her texts wait beside the new one
    assert_eq!(exchange(&mut p, &mut ana, T), 1);
    assert_eq!(ana.count_unsent().unwrap(), 0);
    let comments = p.comments(joined, &es()).unwrap();
    assert_eq!(comments.len(), 2);
    assert_eq!(ana.comments(joined, &es()).unwrap(), comments);
    let waiting = p.two_versions(&es()).unwrap();
    assert_eq!(waiting.len(), 1);
    assert_eq!(waiting[0].waiting.by, "Ana");
    assert_eq!(waiting[0].waiting.text, "La vaca come. El cerdo".into());
    // what she did before can be taken back only where the segments are still there
    assert_eq!(ana.undo().unwrap(), None);

    // split again somewhere else, and that back
    let [x, y] = p.split(joined, &es(), T, 7).unwrap();
    assert_eq!(follow(&mut p, &mut ana), [x, y, ids[2], ids[3]]);
    let versions = |p: &Project| [x, y].map(|id| (id, p.segment(id, &es()).unwrap().version));
    let before = versions(&p);
    // somebody works elsewhere meanwhile, which stays
    p.confirm(ids[3], &es(), T, Order::SameTime, Some(&"El perro.".into()))
        .unwrap();
    p.undo_cut(&before, &es(), T).unwrap();
    assert_eq!(follow(&mut p, &mut ana), [joined, ids[2], ids[3]]);
    exchange(&mut p, &mut ana, T);
    let dog = ana.segment(ids[3], &es()).unwrap();
    assert_eq!(dog.translation, Some("El perro.".into()));
    // too late once somebody has worked on it
    let [x, y] = p.split(joined, &es(), T, 7).unwrap();
    let before = [x, y].map(|id| (id, p.segment(id, &es()).unwrap().version));
    p.register(x, &es(), T, Some(&"La".into()), Origin::Typed)
        .unwrap();
    let late = p.undo_cut(&before, &es(), T);
    assert_eq!(late.unwrap_err().key, "cut.too_late");
    // other settings need no other copy, and other documents do
    p.set_open_to_earlier(true).unwrap();
    assert!(ana.has_ground(p.structure().unwrap().0).unwrap());
    let first = p.documents().unwrap().remove(0);
    p.rename_document(first.id, &format!("other {}", first.name))
        .unwrap();
    assert!(!ana.has_ground(p.structure().unwrap().0).unwrap());
}

#[test]
fn a_newer_copy_has_the_texts_for_segments_that_were_joined() {
    let folder = folder("recut-newer");
    let (mut p, ids) = sentences(&folder.0.join("whole.omegaq"));
    let mut old = copy(&p, &folder.0.join("1.omegaq"), &ids, "Ana");
    old.confirm(ids[1], &es(), T, Order::SameTime, Some(&"El cerdo.".into()))
        .unwrap();
    let joined = p.join(ids[0], &es(), T).unwrap();
    let mut new = copy(
        &p,
        &folder.0.join("2.omegaq"),
        &[joined, ids[2], ids[3]],
        "Ana",
    );
    assert_eq!(new.carry_over(&old).unwrap(), 0);
    let (sent, here) = new.unsent(None, 9).unwrap().remove(0);
    let (state, aside) = take(&mut p, "Ana", &sent, T);
    assert!(aside);
    new.was_sent(&sent, here, &state).unwrap();
    assert_eq!(new.count_unsent().unwrap(), 0);
    let two = new.two_versions(&es()).unwrap();
    assert_eq!(two[0].waiting.text, "El cerdo.".into());
}

#[test]
fn lqa_errors_are_in_the_copies() {
    let folder = folder("lqa");
    let (mut p, ids) = whole(&folder.0.join("whole.omegaq"));
    let mut ana = copy(&p, &folder.0.join("ana.omegaq"), &ids[..3], "Ana");
    let found = Found {
        category: "Style".into(),
        severity: Severity::Minor,
        note: "Too short".into(),
        proposal: Some("El cerdo rosa.".into()),
    };
    p.work_as("Lola");
    let error = p.record_lqa(ids[1], &es(), Role::Lqa, &found).unwrap();
    exchange(&mut p, &mut ana, T);
    let there = ana.lqa_errors(ids[1], &es()).unwrap();
    assert_eq!(there, p.lqa_errors(ids[1], &es()).unwrap());
    assert_eq!((there.len(), there[0].id), (1, error));
    p.work_as("Ana");
    p.answer_lqa(error, &es(), T, Answer::Accept).unwrap();
    exchange(&mut p, &mut ana, T);
    let there = ana.lqa_errors(ids[1], &es()).unwrap();
    assert_eq!(there, p.lqa_errors(ids[1], &es()).unwrap());
    let now = ana.segment(ids[1], &es()).unwrap();
    assert_eq!(now.translation, Some("El cerdo rosa.".into()));
    p.remove_lqa(error, &es(), Role::Lqa).unwrap();
    exchange(&mut p, &mut ana, T);
    assert!(ana.lqa_errors(ids[1], &es()).unwrap().is_empty());
}

#[test]
fn what_was_confirmed_after_a_split_is_taken_back() {
    let folder = folder("split-back");
    let (mut p, ids) = sentences(&folder.0.join("whole.omegaq"));
    p.register(ids[0], &es(), T, Some(&"La vaca.".into()), Origin::Typed)
        .unwrap();
    let mut ana = copy(&p, &folder.0.join("ana.omegaq"), &ids, "Ana");
    let [x, _] = p.split(ids[0], &es(), T, 7).unwrap();
    follow(&mut p, &mut ana);
    exchange(&mut p, &mut ana, T);
    ana.confirm(x, &es(), T, Order::SameTime, Some(&"La vaca.".into()))
        .unwrap();
    exchange(&mut p, &mut ana, T);
    assert!(p.segment(x, &es()).unwrap().confirmed[0].is_some());
    assert_eq!(ana.undo().unwrap(), Some(x));
    assert_eq!(ana.count_unsent().unwrap(), 1);
    exchange(&mut p, &mut ana, T);
    assert!(p.segment(x, &es()).unwrap().confirmed[0].is_none());
}

fn finding(segment: SegmentId) -> Finding {
    Finding {
        segment,
        check: Check::Spelling,
        severity: omegaq_core::qa::Severity::Warning,
        detail: "cerdo".into(),
        document: 0,
        row: 0,
        message: String::new(),
    }
}

fn shot(name: &str) -> ByHand {
    ByHand {
        with: vec![Picture::File(name.into())],
        without: Vec::new(),
    }
}

#[test]
fn what_is_said_about_segments_goes_to_everybody() {
    let folder = folder("asides");
    let (mut p, ids) = whole(&folder.0.join("whole.omegaq"));
    p.set_screenshots_by_hand(&HashMap::from([
        (ids[0], shot("cow.png")),
        (ids[3], shot("hidden.png")),
    ]))
    .unwrap();
    p.set_linked_queries(&HashMap::from([
        ("old".into(), ids[1]),
        ("hidden".into(), ids[3]),
    ]))
    .unwrap();
    let mut ana = copy(&p, &folder.0.join("ana.omegaq"), &ids[..3], "Ana");
    let mut bo = copy(&p, &folder.0.join("bo.omegaq"), &ids[..3], "Bo");
    assert_eq!(ana.screenshots_by_hand().unwrap().len(), 1);
    assert_eq!(ana.linked_queries().unwrap().len(), 1);
    assert_eq!(ana.count_unsent().unwrap(), 0);

    let pig = Text::from("El cerdo.");
    let found = finding(ids[1]);
    ana.ignore(&es(), &[(&found, Some(&pig))], true).unwrap();
    // a query goes to another segment, and one is new
    ana.set_linked_queries(&HashMap::from([
        ("old".into(), ids[2]),
        ("new".into(), ids[0]),
    ]))
    .unwrap();
    ana.set_screenshots_by_hand(&HashMap::from([(ids[2], shot("hen.png"))]))
        .unwrap();
    assert_eq!(ana.count_unsent().unwrap(), 3);
    exchange(&mut p, &mut ana, T);
    assert_eq!(ana.count_unsent().unwrap(), 0);
    exchange(&mut p, &mut bo, T);
    for who in [&p, &ana, &bo] {
        assert!(who.ignored(&es()).unwrap().has(&found, Some(&pig)));
        let shown = who.screenshots_by_hand().unwrap();
        assert_eq!(shown.get(&ids[0]), None);
        assert_eq!(shown[&ids[2]], shot("hen.png"));
        let linked = who.linked_queries().unwrap();
        assert_eq!((linked["old"], linked["new"]), (ids[2], ids[0]));
    }
    // what Ana may not see is as it was
    assert_eq!(
        p.screenshots_by_hand().unwrap()[&ids[3]],
        shot("hidden.png")
    );
    assert_eq!(p.linked_queries().unwrap()["hidden"], ids[3]);

    // and back
    bo.ignore(&es(), &[(&found, Some(&pig))], false).unwrap();
    bo.set_linked_queries(&HashMap::new()).unwrap();
    bo.set_screenshots_by_hand(&HashMap::new()).unwrap();
    exchange(&mut p, &mut bo, T);
    exchange(&mut p, &mut ana, T);
    assert!(!ana.ignored(&es()).unwrap().has(&found, Some(&pig)));
    assert!(ana.linked_queries().unwrap().is_empty());
    assert!(ana.screenshots_by_hand().unwrap().is_empty());
    assert_eq!(p.linked_queries().unwrap().len(), 1);
}

#[test]
fn what_was_said_since_it_was_sent_stays() {
    let folder = folder("asides-late");
    let (mut p, ids) = whole(&folder.0.join("whole.omegaq"));
    let mut ana = copy(&p, &folder.0.join("ana.omegaq"), &ids, "Ana");
    ana.set_screenshots_by_hand(&HashMap::from([(ids[0], shot("one.png"))]))
        .unwrap();
    let (sent, here) = ana.unsent(None, 9).unwrap().remove(0);
    let (state, _) = take(&mut p, "Ana", &sent, T);
    ana.set_screenshots_by_hand(&HashMap::from([(ids[0], shot("two.png"))]))
        .unwrap();
    ana.was_sent(&sent, here, &state).unwrap();
    assert_eq!(ana.screenshots_by_hand().unwrap()[&ids[0]], shot("two.png"));
    assert_eq!(ana.count_unsent().unwrap(), 1);
    // it also comes along when the copy is made again, with a question that waits for the sheet
    ana.set_waiting_queries(&[Default::default()]).unwrap();
    let mut new = copy(&p, &folder.0.join("new.omegaq"), &ids, "Ana");
    assert_eq!(new.carry_over(&ana).unwrap(), 0);
    assert_eq!(new.waiting_queries().unwrap().len(), 1);
    exchange(&mut p, &mut new, T);
    assert_eq!(p.screenshots_by_hand().unwrap()[&ids[0]], shot("two.png"));
}

/// The programs of the others open what a screenshot is called.
#[test]
fn a_screenshot_is_in_the_folder_or_on_the_web() {
    let folder = folder("asides-odd");
    let (mut p, ids) = whole(&folder.0.join("whole.omegaq"));
    let file = |f: &str| Picture::File(f.into());
    let link = |l: &str| Picture::Link(l.into());
    let said = ByHand {
        with: vec![
            file("menu/start.png"),
            file("../secret.png"),
            file("/etc/x.png"),
            file("\\\\evil\\share\\x.png"),
            file("C:/x.png"),
            link("https://example.com/a.png"),
            link("file:///c:/x.png"),
        ],
        without: vec![file("a/../../x.png")],
    };
    p.take_aside(ids[0], &es(), &Aside::Shots(said)).unwrap();
    let kept = &p.screenshots_by_hand().unwrap()[&ids[0]];
    assert_eq!(
        kept.with,
        [file("menu/start.png"), link("https://example.com/a.png")]
    );
    assert!(kept.without.is_empty());
    let odd = Aside::Ignored {
        finding: ("no such check".into(), String::new(), 1),
        on: true,
    };
    p.take_aside(ids[0], &es(), &odd).unwrap();
    let kept = p.states(&es(), &ids[..1]).unwrap();
    assert!(kept[0].asides.ignored.is_empty());
}

#[test]
fn managers_change_the_settings_in_their_copies() {
    let folder = folder("settings");
    let (mut p, ids) = whole(&folder.0.join("whole.omegaq"));
    let mut ana = copy(&p, &folder.0.join("ana.omegaq"), &ids[..3], "Ana");
    let at = folder.0.join("petra.omegaq");
    let ground = p.structure().unwrap().0;
    p.copy_for(&at, &es(), &ids, ground, true).unwrap();
    let mut petra = Project::open(&at, "Petra").unwrap();
    petra.belongs_to(ana.away().unwrap().clone()).unwrap();
    assert_eq!(petra.details().unwrap().client, "Zed and sons");
    // the same settings have the same number
    let there = |p: &Project, manager| p.settings_number(&es(), manager).unwrap();
    assert!(!ana.has_other_settings(there(&p, false)).unwrap());
    assert!(!petra.has_other_settings(there(&p, true)).unwrap());
    assert!(ana.has_other_settings(there(&p, true)).unwrap());

    for copy in [&mut ana, &mut petra] {
        let no = copy.set_deadline(None).unwrap_err();
        assert_eq!(no.key, "project.of_server");
    }
    petra.manage(true);
    petra.set_deadline(Some(9)).unwrap();
    petra.set_open_to_earlier(true).unwrap();
    petra.set_tracks(Step::Translator, true).unwrap();
    petra.ignore_kind(&es(), "spelling:vaca", true).unwrap();
    let mut qa = petra.profiles().unwrap();
    qa.all.check_on_confirm = !qa.all.check_on_confirm;
    petra.set_profiles(&qa).unwrap();
    let sheet = QuerySheet {
        file: "G:/Farm/queries.xlsx".into(),
        ..QuerySheet::default()
    };
    petra.set_query_sheet(Some(&sheet)).unwrap();
    // what is not sent yet is not taken away
    assert!(!petra.has_other_settings(there(&p, true)).unwrap());
    let sent = petra.unsent_settings().unwrap();
    assert_eq!(sent.len(), 6);
    for (key, value) in &sent {
        p.change_setting(key, value).unwrap();
    }
    petra.set_deadline(Some(10)).unwrap();
    petra.settings_sent(&sent).unwrap();
    let left = petra.unsent_settings().unwrap();
    assert_eq!(left, [("deadline".to_owned(), "10".to_owned())]);
    // it also comes along when the copy is made again
    let new_at = folder.0.join("petra again.omegaq");
    p.copy_for(&new_at, &es(), &ids, ground, true).unwrap();
    let mut again = Project::open(&new_at, "Petra").unwrap();
    again.belongs_to(ana.away().unwrap().clone()).unwrap();
    again.carry_over(&petra).unwrap();
    assert_eq!(again.unsent_settings().unwrap(), left);
    assert_eq!(again.deadline().unwrap(), Some(10));
    petra.settings_sent(&left).unwrap();

    let all = p.settings(&es(), false).unwrap();
    assert!(all.iter().all(|(key, _)| key != "client"));
    let changed = ana.take_settings(&all).unwrap();
    assert_eq!(changed.len(), 6, "{changed:?}");
    assert!(!ana.has_other_settings(there(&p, false)).unwrap());
    assert_eq!(ana.deadline().unwrap(), Some(9));
    assert!(ana.open_to_earlier() && ana.tracks(T));
    assert_eq!(ana.profiles().unwrap(), qa);
    assert_eq!(ana.query_sheet().unwrap(), Some(sheet));
    assert!(ana.ignored(&es()).unwrap().kinds.contains("spelling:vaca"));
    // nobody looks for this again
    assert!(ana.take_settings(&all).unwrap().is_empty());
    // whoever does not manage it any more does not keep what is for managers
    petra.take_settings(&all).unwrap();
    assert_eq!(petra.details().unwrap().client, "");
}

#[test]
fn odd_settings_are_not_taken() {
    let folder = folder("settings-odd");
    let (mut p, _) = whole(&folder.0.join("whole.omegaq"));
    let before = p.settings(&es(), true).unwrap();
    let long = "x".repeat(600_000);
    for (key, value) in [
        ("created", "1"),
        ("name", "x"),
        ("away", "{}"),
        ("slices", "[]"),
        ("qa.kinds.fr", "[]"),
        ("qa.kinds.es-419", "{}"),
        ("deadline", "soon"),
        ("lqa", "nonsense"),
        ("queries", "[1]"),
        ("subject", &long),
    ] {
        let no = p.change_setting(key, value).unwrap_err();
        assert_eq!(no.key, "server.odd_setting", "{key}");
    }
    // a rule that is no regular expression
    let qa = r#"{"all":{"customRules":[{"name":"x","source":"(","target":"y"}]}}"#;
    assert!(p.change_setting("qa", qa).is_err());
    assert_eq!(p.settings(&es(), true).unwrap(), before);
}

/// The rules for tags are others when the text of somebody arrives that was written before.
#[test]
fn a_text_gets_the_tags_that_the_rules_mark_now() {
    let folder = folder("marks");
    let en = "en".parse().unwrap();
    let mut p = Project::create(
        &folder.0.join("whole.omegaq"),
        "Shop",
        &en,
        &[es()],
        "Manager",
    )
    .unwrap();
    let text = b"Hello {name}.\n\nBye {name}.\n";
    p.add_document("a.txt", text, &Options::default(), &Cutting::Paragraphs)
        .unwrap();
    let a = p.documents().unwrap()[0].id;
    let ids: Vec<_> = p.segments(a, &es()).unwrap().iter().map(|s| s.id).collect();
    let mut ana = copy(&p, &folder.0.join("ana.omegaq"), &ids, "Ana");
    ana.confirm(
        ids[0],
        &es(),
        T,
        Order::SameTime,
        Some(&"Hola {name}.".into()),
    )
    .unwrap();
    let rules = [omegaq_core::formats::Mark::own(r"\{\w+\}").unwrap()];
    p.set_marks(a, &rules).unwrap();
    let marked = p.segment(ids[0], &es()).unwrap().source;
    assert_eq!(marked.tags().len(), 1);
    for (sent, _) in ana.unsent(None, 9).unwrap() {
        take(&mut p, "Ana", &sent, T);
    }
    let now = p.segment(ids[0], &es()).unwrap().translation.unwrap();
    assert_eq!(now.tags(), marked.tags());
    // and none of the rules that are gone
    let mut bo = copy(&p, &folder.0.join("bo.omegaq"), &ids, "Bo");
    let source = bo.segment(ids[1], &es()).unwrap().source;
    let bye = Text::from_spelled(&source.spelled().replace("Bye", "Chao"), &source);
    bo.confirm(ids[1], &es(), T, Order::SameTime, Some(&bye))
        .unwrap();
    p.set_marks(a, &[]).unwrap();
    for (sent, _) in bo.unsent(None, 9).unwrap() {
        take(&mut p, "Bo", &sent, T);
    }
    let now = p.segment(ids[1], &es()).unwrap().translation.unwrap();
    assert_eq!(now, "Chao {name}.".into());
}

/// Before, what somebody ignored stayed in the copy.
#[test]
fn what_was_ignored_in_an_older_copy_is_sent() {
    let folder = folder("asides-older");
    let (mut p, ids) = whole(&folder.0.join("whole.omegaq"));
    let at = folder.0.join("ana.omegaq");
    let mut ana = copy(&p, &at, &ids, "Ana");
    let pig = Text::from("El cerdo.");
    let found = finding(ids[1]);
    ana.ignore(&es(), &[(&found, Some(&pig))], true).unwrap();
    drop(ana);
    let db = rusqlite::Connection::open(&at).unwrap();
    db.execute("DELETE FROM project WHERE key = 'away_aside'", [])
        .unwrap();
    db.close().unwrap();
    let old = Project::open(&at, "Ana").unwrap();
    let mut new = copy(&p, &folder.0.join("new.omegaq"), &ids, "Ana");
    assert_eq!(new.carry_over(&old).unwrap(), 0);
    assert_eq!(new.count_unsent().unwrap(), 1);
    exchange(&mut p, &mut new, T);
    assert!(p.ignored(&es()).unwrap().has(&found, Some(&pig)));
}

/// A segment goes away while something is said about it.
#[test]
fn what_is_said_about_a_segment_that_is_split_goes_to_the_new_one() {
    let folder = folder("asides-split");
    let (mut p, ids) = sentences(&folder.0.join("whole.omegaq"));
    let mut ana = copy(&p, &folder.0.join("ana.omegaq"), &ids, "Ana");
    ana.set_linked_queries(&HashMap::from([("q".into(), ids[0])]))
        .unwrap();
    let found = finding(ids[0]);
    ana.ignore(&es(), &[(&found, None)], true).unwrap();
    let [x, _] = p.split(ids[0], &es(), T, 7).unwrap();
    follow(&mut p, &mut ana);
    exchange(&mut p, &mut ana, T);
    assert_eq!(p.linked_queries().unwrap()["q"], x);
    assert_eq!(ana.linked_queries().unwrap()["q"], x);
    assert_eq!(ana.count_unsent().unwrap(), 0);
}
