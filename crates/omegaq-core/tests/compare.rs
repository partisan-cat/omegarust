// SPDX-License-Identifier: GPL-3.0-or-later
//! Translations as they are now against earlier ones.
#![allow(clippy::unwrap_used)]

use std::time::{Duration, SystemTime, UNIX_EPOCH};

use omegaq_core::{
    Language, Text,
    formats::Options,
    project::{
        Cutting, Project,
        compare::{Against, Comparison},
    },
    tm::delta::Part,
    workflow::{Order, Role, Step},
};

const T: Role = Role::Works(Step::Translator);
const R1: Role = Role::Works(Step::Reviewer1);

fn now() -> i64 {
    std::thread::sleep(Duration::from_millis(4));
    let since = SystemTime::now().duration_since(UNIX_EPOCH).unwrap();
    let now = i64::try_from(since.as_millis()).unwrap();
    std::thread::sleep(Duration::from_millis(4));
    now
}

#[test]
fn what_the_reviewer_changed() {
    let path = std::env::temp_dir().join(format!("omegaq-compare-{}.omegaq", std::process::id()));
    let _ = std::fs::remove_file(&path);
    let es: Language = "es".parse().unwrap();
    let en: Language = "en".parse().unwrap();
    let mut p = Project::create(&path, "Game", &en, std::slice::from_ref(&es), "Ana").unwrap();
    let options = Options::default();
    let text = "Save the game.\n\nOpen the door.\n\nRun!\n\nQuit";
    let a = p.add_document("menu.txt", text.as_bytes(), &options, &Cutting::Paragraphs);
    let a = a.unwrap().id;
    // this one comes with its translations
    let po = "msgid \"\"\nmsgstr \"\"\n\"Content-Type: text/plain; charset=UTF-8\\n\"\n\nmsgid \"Yes\"\nmsgstr \"Si\"\n\n\
              msgid \"No\"\nmsgstr \"No\"\n";
    let b = p.add_document("words.po", po.as_bytes(), &options, &Cutting::Paragraphs);
    let b = b.unwrap().id;
    let before_all = now();
    let segments = p.segments(a, &es).unwrap();
    for (s, t) in segments
        .iter()
        .zip(["Guarda la partida.", "Abre la puerta.", "¡Corre!"])
    {
        p.confirm(s.id, &es, T, Order::SameTime, Some(&Text::from(t)))
            .unwrap();
    }
    let then = now();
    drop(p);

    let mut p = Project::open(&path, "Beto").unwrap();
    p.confirm(
        segments[0].id,
        &es,
        R1,
        Order::SameTime,
        Some(&Text::from("Guardá la partida.")),
    )
    .unwrap();
    p.confirm(
        segments[1].id,
        &es,
        R1,
        Order::SameTime,
        Some(&Text::from("Abre la puerta.")),
    )
    .unwrap();
    let yes = p
        .segments(b, &es)
        .unwrap()
        .into_iter()
        .find(|s| s.source.chars() == "Yes");
    p.confirm(
        yes.unwrap().id,
        &es,
        R1,
        Order::SameTime,
        Some(&Text::from("Sí")),
    )
    .unwrap();

    let against = |against| p.compare(&[a, b], &es, against).unwrap();
    let all = |c: &Comparison| -> Vec<(String, String)> {
        let lines = c.lines.iter();
        lines
            .map(|l| (l.before.chars().to_owned(), l.after.chars().to_owned()))
            .collect()
    };
    let c = against(Against::Step(Step::Translator));
    let pair = |a: &str, b: &str| (a.to_owned(), b.to_owned());
    let changed = [
        pair("Guarda la partida.", "Guardá la partida."),
        pair("Si", "Sí"),
    ];
    assert_eq!((c.compared, all(&c)), (5, changed.to_vec()));
    let line = &c.lines[0];
    assert_eq!((line.number, line.characters, line.percent), (1, 1, 6));
    assert_eq!(
        (line.before_by.as_str(), line.after_by.as_str()),
        ("Ana", "Beto")
    );
    assert_eq!(line.pieces[0], (Part::Same, Text::from("Guard")));
    assert_eq!(
        (c.people.len(), c.people[0].segments, c.people[0].percent()),
        (1, 2, 28)
    );
    assert_eq!(all(&against(Against::Moment(then))), changed);
    // before anybody had written: only what came with the document
    let first = against(Against::Moment(before_all));
    assert_eq!((first.compared, all(&first)), (2, vec![pair("Si", "Sí")]));
    assert!(against(Against::Moment(now())).lines.is_empty());

    assert_eq!(c.summary().len(), 2);
    let csv = c.csv();
    assert!(csv.contains("Guard{-a-}{+á+} la partida."), "{csv}");
    let page = c.html("a & b");
    assert!(page.contains("Guard<del>a</del><ins>á</ins> la partida."));
    assert!(page.contains("a &amp; b") && !page.contains("{0}"));
    drop(p);
    std::fs::remove_file(&path).unwrap();
}
