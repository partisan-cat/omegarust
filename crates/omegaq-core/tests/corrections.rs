// SPDX-License-Identifier: GPL-3.0-or-later
//! The LQA report, and corrections back into the client's table.
#![allow(clippy::unwrap_used)]

use std::path::{Path, PathBuf};

use omegaq_core::{
    Language, Text,
    formats::{Format, Options},
    project::{
        Cutting, Project, Severity,
        corrections::{Correction, Fit, What},
        lqa::{Answer, Found, Lqa},
    },
    workflow::{Order, Role, Step},
};

const T: Role = Role::Works(Step::Translator);

struct File(PathBuf);

impl Drop for File {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

fn es() -> Language {
    "es".parse().unwrap()
}

const SHEET: &str = "Key,English,Spanish,Note\r\n\
    menu.save,Save the game,,\r\n\
    menu.quit,Quit,,\r\n\
    menu.load,\"Load, now. Please.\",,\r\n\
    menu.new,New game,,\r\n\
    menu.old,Old game,,\r\n";

const TEXTS: [&str; 6] = [
    "Salvar el juego",
    "Salir",
    "Carga ahora.",
    "Por favor.",
    "Juego nuevo",
    "Juego viejo",
];

/// A table that Ana has translated, and LQA has corrected in all strings but one.
fn corrected(name: &str) -> (File, Project, i64) {
    let path =
        std::env::temp_dir().join(format!("omegaq-corr-{name}-{}.omegaq", std::process::id()));
    let _ = std::fs::remove_file(&path);
    let en: Language = "en".parse().unwrap();
    let mut p = Project::create(&path, "Game", &en, &[es()], "Ana").unwrap();
    let options = Options::default();
    let sheet = SHEET.replace("Load, now.", "Load now.");
    let added = p.add_document(
        "strings.csv",
        sheet.as_bytes(),
        &options,
        &Cutting::Sentences,
    );
    let id = added.unwrap().id;
    let segments = p.segments(id, &es()).unwrap();
    assert_eq!(segments.len(), 6);
    for (s, text) in segments.iter().zip(TEXTS) {
        p.confirm(s.id, &es(), T, Order::SameTime, Some(&Text::from(text)))
            .unwrap();
    }
    p.set_lqa(&Lqa {
        corrects: true,
        ..Lqa::default()
    })
    .unwrap();
    let mut right = |at: usize, text: &str| {
        let found = Found {
            category: "Style".into(),
            severity: Severity::Minor,
            note: "Better so <&>".into(),
            proposal: Some(text.into()),
        };
        p.record_lqa(segments[at].id, &es(), Role::Lqa, &found)
            .unwrap();
    };
    right(0, "Guardar la partida");
    right(2, "Cargá ahora.");
    right(4, "Partida nueva");
    right(5, "Partida vieja");
    (File(path), p, id)
}

fn fits(all: &[Correction]) -> Vec<(&str, Fit)> {
    all.iter().map(|c| (c.name.as_str(), c.fit)).collect()
}

#[test]
fn corrections_go_into_the_clients_table() {
    let (_file, mut p, id) = corrected("table");
    // what was delivered, and what the client has done with it since
    let client = "Key,English,Spanish,Note\r\n\
        menu.new,New game!,Juego nuevo,\r\n\
        menu.save,Save the game,Salvar el juego,\"max, 20\"\r\n\
        menu.quit,Quit,Salir,\r\n\
        menu.load,Load now. Please.,Carga ahora. Por favor.,\r\n\
        menu.old,Old game,El juego de antes,\r\n";
    let name = Path::new("delivered.csv");
    let table = p.client_table(name, client.as_bytes().to_vec()).unwrap();
    assert!(table.is_ready(&es()));
    let all = p.corrections(&[id], &es(), What::Lqa, &table).unwrap();
    assert_eq!(
        fits(&all),
        [
            ("menu.save", Fit::Ready),
            ("menu.load", Fit::Ready),
            ("menu.new", Fit::OtherSource),
            ("menu.old", Fit::CellChanged),
        ]
    );
    assert_eq!(all[1].before, "Carga ahora. Por favor.");
    assert_eq!(all[1].after, "Cargá ahora. Por favor.");
    assert_eq!(all[3].cell, "El juego de antes");
    let ready = all.iter().filter(|c| c.fit == Fit::Ready);
    let new = String::from_utf8(table.with(ready).unwrap()).unwrap();
    let expected = client
        .replace("Salvar el juego", "Guardar la partida")
        .replace("Carga ahora", "Cargá ahora");
    assert_eq!(new, expected);
    // again: they are there now
    let table = p.client_table(name, new.into_bytes()).unwrap();
    let all = p.corrections(&[id], &es(), What::Lqa, &table).unwrap();
    assert_eq!(all[0].fit, Fit::There);

    // missing, and twice
    let other = "Key,English,Spanish\r\nmenu.save,Save the game,\r\nmenu.save,Save the game,\r\n";
    let table = p.client_table(name, other.as_bytes().to_vec()).unwrap();
    let all = p.corrections(&[id], &es(), What::Lqa, &table).unwrap();
    assert_eq!((all[0].fit, all[1].fit), (Fit::Twice, Fit::Missing));
    assert_eq!(table.with(&all).unwrap(), other.as_bytes());
    // columns that somebody has chosen are known the next time
    let mut table = p.client_table(name, other.as_bytes().to_vec()).unwrap();
    table.table.sheets[0].columns.retain(|c| c.index != 0);
    p.keep_client_table(&table).unwrap();
    let again = p.client_table(name, other.as_bytes().to_vec()).unwrap();
    assert_eq!(again.table, table.table);
    assert!(p.client_table(Path::new("a.txt"), b"x".to_vec()).is_err());
}

#[test]
fn everything_since_a_moment() {
    let (_file, mut p, id) = corrected("since");
    std::thread::sleep(std::time::Duration::from_millis(5));
    let now = Project::time();
    std::thread::sleep(std::time::Duration::from_millis(5));
    let quit = p.segments(id, &es()).unwrap()[1].id;
    p.confirm(
        quit,
        &es(),
        T,
        Order::SameTime,
        Some(&"Salir del juego".into()),
    )
    .unwrap();
    let client = "Key,English,Spanish\r\nmenu.quit,Quit,Salir\r\n";
    let table = p
        .client_table(Path::new("c.csv"), client.as_bytes().to_vec())
        .unwrap();
    let all = p
        .corrections(&[id], &es(), What::Since(now), &table)
        .unwrap();
    assert_eq!(fits(&all), [("menu.quit", Fit::Ready)]);
    // from the beginning: everything that is translated, into empty cells
    let table = p
        .client_table(Path::new("c.csv"), SHEET.as_bytes().to_vec())
        .unwrap();
    let all = p.corrections(&[id], &es(), What::Since(0), &table).unwrap();
    assert_eq!(all.len(), 5);
    assert_eq!(all[0].fit, Fit::Ready);
    // no LQA error, no correction of LQA
    assert!(
        !p.corrections(&[id], &es(), What::Lqa, &table)
            .unwrap()
            .iter()
            .any(|c| c.name == "menu.quit")
    );
}

#[test]
fn the_report_in_excel() {
    let (_file, mut p, id) = corrected("report");
    let segments = p.segments(id, &es()).unwrap();
    let found = Found {
        category: "Accuracy".into(),
        severity: Severity::Major,
        note: String::new(),
        proposal: None,
    };
    let error = p.record_lqa(segments[1].id, &es(), T, &found).unwrap();
    p.answer_lqa(error, &es(), T, Answer::Reject("It is right"))
        .unwrap();
    // changed by LQA without an error
    p.confirm(
        segments[3].id,
        &es(),
        Role::Lqa,
        Order::SameTime,
        Some(&"Gracias.".into()),
    )
    .unwrap();
    let report = p.lqa_report(&[id], &es()).unwrap();
    assert_eq!((report.lines.len(), report.score.errors), (6, 5));
    let first = &report.lines[0];
    assert_eq!(
        (first.name.as_str(), first.before.chars()),
        ("menu.save", "Salvar el juego")
    );
    assert_eq!(first.after.chars(), "Guardar la partida");
    let alone = &report.lines[3];
    assert_eq!(
        (
            alone.error.as_ref(),
            alone.before.chars(),
            alone.after.chars()
        ),
        (None, "Por favor.", "Gracias.")
    );

    let bytes = report.excel("Spanish", "2026-12-27").unwrap();
    let options = Options {
        whole_file: true,
        ..Options::default()
    };
    let grid = Format::Excel.grid(&bytes, &options).unwrap();
    assert_eq!(grid.sheets.len(), 2);
    let rows = grid.sheets[0].first_rows(20);
    assert_eq!(rows.len(), 7);
    assert_eq!(
        rows[1][2..6],
        [
            "menu.save",
            "Save the game",
            "Salvar el juego",
            "Guardar la partida"
        ]
    );
    assert_eq!(rows[1][8..10], ["Better so <&>", "Corrected"]);
    assert_eq!(rows[2][9..11], ["Rejected", "It is right"]);
    if let Some(to) = std::env::var_os("OMEGAQ_REPORT") {
        std::fs::write(to, &bytes).unwrap();
    }
}
