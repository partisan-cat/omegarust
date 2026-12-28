// SPDX-License-Identifier: GPL-3.0-or-later
//! LQA: errors, corrections, and what becomes of them.
#![allow(clippy::unwrap_used)]

use std::path::PathBuf;

use omegaq_core::{
    Language, Text,
    formats::Options,
    project::{
        Cutting, Project, SegmentId, Severity,
        lqa::{Answer, Found, Lqa, State, Who},
    },
    workflow::{Order, Role, Step},
};

const T: Role = Role::Works(Step::Translator);
const R2: Role = Role::Works(Step::Reviewer2);

struct File(PathBuf);

impl Drop for File {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

fn es() -> Language {
    "es".parse().unwrap()
}

/// A project whose two segments the translator and reviewer 2 have confirmed, opened by the LQA person.
fn reviewed(name: &str) -> (File, Project, Vec<SegmentId>) {
    let path =
        std::env::temp_dir().join(format!("omegaq-lqa-{name}-{}.omegaq", std::process::id()));
    let _ = std::fs::remove_file(&path);
    let en: Language = "en".parse().unwrap();
    let mut p = Project::create(&path, "Game", &en, &[es()], "Ana").unwrap();
    let added = p.add_document(
        "menu.txt",
        b"Save the game now.\n\nQuit",
        &Options::default(),
        &Cutting::Paragraphs,
    );
    let segments = p.segments(added.unwrap().id, &es()).unwrap();
    for (s, t) in segments.iter().zip(["Salva el juego ahora.", "Salir"]) {
        for role in [T, R2] {
            let text = Text::from(t);
            p.confirm(s.id, &es(), role, Order::SameTime, Some(&text))
                .unwrap();
        }
    }
    drop(p);
    let p = Project::open(&path, "Eva").unwrap();
    (File(path), p, segments.iter().map(|s| s.id).collect())
}

fn found(proposal: Option<&str>) -> Found {
    Found {
        category: "Terminology".to_owned(),
        severity: Severity::Major,
        note: " \"Partida\", not \"juego\" ".to_owned(),
        proposal: proposal.map(Text::from),
    }
}

#[test]
fn a_correction_is_proposed_and_accepted() {
    let (file, mut p, ids) = reviewed("proposed");
    let right = Text::from("Guarda la partida ahora.");
    let before = Text::from("Salva el juego ahora.");
    // LQA does not change texts here
    let refused = p.keep_draft(ids[0], &es(), Role::Lqa, &right).unwrap_err();
    assert_eq!(refused.key, "workflow.lqa");
    let id = p
        .record_lqa(ids[0], &es(), Role::Lqa, &found(Some(right.chars())))
        .unwrap();
    let s = p.segment(ids[0], &es()).unwrap();
    assert_eq!(s.translation.as_ref(), Some(&before));
    let e = p.lqa_errors(ids[0], &es()).unwrap().remove(0);
    assert_eq!((e.state, e.by.as_str()), (State::Open, "Eva"));
    assert_eq!(e.note, "\"Partida\", not \"juego\"");
    assert_eq!(
        (e.before, e.proposal),
        (Some(before.clone()), Some(right.clone()))
    );
    assert_eq!(p.lqa_open(&es()).unwrap()[&ids[0]], 1);
    let no = p
        .answer_lqa(id, &es(), Role::Lqa, Answer::Accept)
        .unwrap_err();
    assert_eq!(no.key, "lqa.not_answered_by_you");
    drop(p);

    let mut p = Project::open(&file.0, "Ana").unwrap();
    p.answer_lqa(id, &es(), T, Answer::Accept).unwrap();
    let s = p.segment(ids[0], &es()).unwrap();
    assert_eq!(s.translation.as_ref(), Some(&right));
    // nobody has to confirm it again, and one sees what LQA changed
    assert!(s.confirmed[0].is_some() && s.confirmed[2].is_some());
    let tracked = s.tracked.unwrap();
    assert!(tracked.has_changes() && tracked.to_json().contains("Eva"));
    let e = p.lqa_errors(ids[0], &es()).unwrap().remove(0);
    assert_eq!((e.state, e.answered_by.as_str()), (State::Corrected, "Ana"));
    let last = p.history(ids[0], &es()).unwrap().pop().unwrap();
    assert!(last.lqa && last.by == "Eva" && last.text == Some(right));

    // back: the text and the error
    assert_eq!(p.undo().unwrap(), Some(ids[0]));
    let s = p.segment(ids[0], &es()).unwrap();
    assert_eq!(s.translation, Some(before));
    assert!(s.confirmed[2].is_some());
    assert_eq!(p.lqa_errors(ids[0], &es()).unwrap()[0].state, State::Open);
}

#[test]
fn rejected_changed_and_removed() {
    let (_file, mut p, ids) = reviewed("rejected");
    let id = p
        .record_lqa(ids[0], &es(), Role::Lqa, &found(None))
        .unwrap();
    let (score, all) = p.lqa_score(&[1], &es()).unwrap();
    assert_eq!((score.open, score.words, all[0].number), (1, 5, 1));
    assert!(!score.passed);
    p.answer_lqa(id, &es(), R2, Answer::Reject("The client wants it so. "))
        .unwrap();
    let e = p.lqa_errors(ids[0], &es()).unwrap().remove(0);
    assert_eq!(
        (e.state, e.answer.as_str()),
        (State::Rejected, "The client wants it so.")
    );
    assert!(p.lqa_score(&[1], &es()).unwrap().0.passed);
    // only an open one is changed
    let new = Found {
        severity: Severity::Minor,
        ..found(Some("Guarda."))
    };
    let not_open = p.change_lqa(id, &es(), Role::Lqa, &new).unwrap_err();
    assert_eq!(not_open.key, "lqa.not_open");
    p.answer_lqa(id, &es(), Role::Lqa, Answer::Open).unwrap();
    p.change_lqa(id, &es(), Role::Lqa, &new).unwrap();
    let e = p.lqa_errors(ids[0], &es()).unwrap().remove(0);
    assert_eq!((e.severity, e.answer.as_str()), (Severity::Minor, ""));
    p.remove_lqa(id, &es(), Role::Lqa).unwrap();
    assert!(p.lqa_errors(ids[0], &es()).unwrap().is_empty());
    assert_eq!(p.undo().unwrap(), Some(ids[0]));
    assert_eq!(p.lqa_errors(ids[0], &es()).unwrap().len(), 1);
    // the same text is no proposal
    p.record_lqa(ids[1], &es(), Role::Lqa, &found(Some("Salir")))
        .unwrap();
    assert_eq!(p.lqa_errors(ids[1], &es()).unwrap()[0].proposal, None);
}

#[test]
fn where_lqa_corrects_the_texts() {
    let (file, mut p, ids) = reviewed("corrects");
    let lqa = Lqa {
        corrects: true,
        who: Who::Lqa,
        ..Lqa::default()
    };
    p.set_lqa(&lqa).unwrap();
    drop(p);
    let mut p = Project::open(&file.0, "Eva").unwrap();
    assert_eq!(p.lqa(), &lqa);
    let not_you = p.record_lqa(ids[0], &es(), T, &found(None)).unwrap_err();
    assert_eq!(not_you.key, "lqa.not_you");
    // with an error: at once
    p.record_lqa(
        ids[0],
        &es(),
        Role::Lqa,
        &found(Some("Guarda la partida ahora.")),
    )
    .unwrap();
    let s = p.segment(ids[0], &es()).unwrap();
    assert_eq!(s.translation.unwrap().chars(), "Guarda la partida ahora.");
    let e = p.lqa_errors(ids[0], &es()).unwrap().remove(0);
    assert_eq!(
        (e.state, e.before.unwrap().chars()),
        (State::Corrected, "Salva el juego ahora.")
    );
    // and in the segment itself: it confirms nothing, and takes nothing back
    let text = Text::from("Salir del juego");
    p.confirm(ids[1], &es(), Role::Lqa, Order::SameTime, Some(&text))
        .unwrap();
    let s = p.segment(ids[1], &es()).unwrap();
    assert_eq!(s.translation, Some(text));
    assert!(s.confirmed[0].is_some() && s.confirmed[1].is_none() && s.confirmed[2].is_some());
    assert!(s.tracked.is_some());
    let last = p.history(ids[1], &es()).unwrap().pop().unwrap();
    assert!(last.lqa && last.what == "text" && last.step.is_none());
    let no = p.take_back(ids[1], &es(), Role::Lqa).unwrap_err();
    assert_eq!(no.key, "workflow.lqa.confirms");
}
