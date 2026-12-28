// SPDX-License-Identifier: GPL-3.0-or-later
//! Query sheets of every kind: read by a format, connected with segments, and written in without breaking them.
#![allow(clippy::unwrap_used)]

use std::path::Path;

use omegaq_core::{
    Text,
    queries::{
        Asked, Cloud, Field, Format, Place, Query, QuerySheet, Service, State, add, connect,
    },
};

fn grid(csv: &str) -> omegaq_core::formats::table::Grid {
    let options = omegaq_core::formats::Options::default();
    omegaq_core::formats::Format::Csv
        .grid(csv.as_bytes(), &options)
        .unwrap()
}

fn guess(csv: &str) -> Format {
    let grid = grid(csv);
    let sheet = &grid.sheets[0];
    let mut out = Format::guess(sheet, Format::heading_row(sheet));
    out.guess_states(&grid);
    out
}

fn fields(f: &Format) -> Vec<Field> {
    f.columns.iter().map(|c| c.field).collect()
}

fn asked() -> Asked {
    Asked {
        segment: 1,
        id: "menu.quit".into(),
        source: "Quit, now".into(),
        question: "Is this a button?".into(),
        language: "es-AR".into(),
        file: "menu.json".into(),
        project: "Zed".into(),
        translation: "Salir".into(),
        screenshot: String::new(),
        by: "Ana".into(),
        on: "2026-12-27".into(),
    }
}

fn with(csv: &str, format: &Format, new: &[Asked]) -> String {
    let out = add(Path::new("q.csv"), csv.as_bytes(), format, new).unwrap();
    String::from_utf8(out).unwrap()
}

const ONE: &str = "Queries of the project,,,,,,,\n\n#,Date,Language,String ID,Source,Question,Client answer,Status\n1,30/11/2026,Spanish (LA),menu.start,Start,Noun or verb?,Verb,Closed\n2,01/12/2026,French,\"shop.a\nshop.b\",Buy,Who speaks?,,Open\n";

#[test]
fn one_team() {
    use Field::{Answer, AskedOn, Id, Language, Number, Question, Source, Status};
    let f = guess(ONE);
    assert_eq!(
        fields(&f),
        [
            Number, AskedOn, Language, Id, Source, Question, Answer, Status
        ]
    );
    assert_eq!(
        (f.open.as_slice(), f.closed.as_slice()),
        (&["Open".to_owned()][..], &["Closed".to_owned()][..])
    );
    let all = f.read(&grid(ONE));
    assert_eq!(all.len(), 2);
    assert_eq!((all[0].state, all[1].state), (State::Closed, State::Open));
    assert_eq!(
        all[0].answers,
        [("Client answer".to_owned(), "Verb".to_owned())]
    );
    assert!(all[0].is_for(&"es-AR".parse().unwrap()) && !all[0].is_for(&"fr".parse().unwrap()));
    assert!(all[1].is_for(&"fr-CA".parse().unwrap()));
    let new = with(ONE, &f, &[asked()]);
    // as the others say the language, the date and the status
    assert_eq!(
        new,
        format!("{ONE}3,27/12/2026,Spanish (LA),menu.quit,\"Quit, now\",Is this a button?,,Open\n")
    );
    // and it is read again
    let again = f.read(&grid(&new));
    assert_eq!(again.len(), 3);
    assert_eq!(again[2].question, "Is this a button?");
    // two at once
    let two = with(ONE, &f, &[asked(), asked()]);
    assert!(two.contains("\n3,27") && two.contains("\n4,27"), "{two}");
}

#[test]
fn another_team() {
    // other words, another order, two who answer, something that is always the same, columns that nobody knows
    let csv = "Juego;Clave;Texto original;Duda;Respuesta PM;Respuesta cliente;Captura;Resuelto\nZed;menu.start;Start;¿Verbo?;;Sí, verbo;x.png;FALSE\n";
    let mut f = guess(csv);
    assert_eq!(f.columns[3].field, Field::Question);
    assert_eq!(f.columns[4].field, Field::Answer);
    assert_eq!(f.columns[5].field, Field::Answer);
    assert_eq!(f.columns[6].field, Field::Screenshot);
    assert_eq!(f.columns[7].field, Field::Status);
    f.columns[0].field = Field::Above;
    let all = f.read(&grid(csv));
    // the status says that it is still open, whatever was answered
    assert_eq!(all[0].state, State::Open);
    assert_eq!(
        with(csv, &f, &[asked()]),
        format!("{csv}Zed;menu.quit;Quit, now;Is this a button?;;;;FALSE\n")
    );
}

#[test]
fn a_sheet_without_headings_or_with_moved_columns() {
    let f = Format {
        headings: false,
        ..guess("Question,Source\nq,s\n")
    };
    let csv = "Why?,Start\n";
    assert_eq!(f.read(&grid(csv)).len(), 1);
    assert_eq!(
        with(csv, &f, &[asked()]),
        "Why?,Start\nIs this a button?,\"Quit, now\"\n"
    );
    // the headings say where the columns are, wherever they went
    let f = guess("Question,Source,Answer\nq,s,a\n");
    let moved = "Notes\n\nAnswer , New ,SOURCE,question\na,n,s,q\n";
    let all = f.read(&grid(moved));
    assert_eq!(
        (all[0].question.as_str(), all[0].source.as_str(), all[0].row),
        ("q", "s", 3)
    );
    assert!(f.fits(&grid(moved)));
    assert!(!f.fits(&grid("Answer,Source\na,s\n")));
    assert_eq!(f.missing(&grid("Question,Source\nq,s\n")), ["Answer"]);
    let e = add(Path::new("q.csv"), b"Answer,Source\na,s\n", &f, &[asked()]).unwrap_err();
    assert_eq!(e.key, "queries.no_columns");
}

#[test]
fn what_a_query_is_about() {
    let q = |id: &str, source: &str, file: &str| Query {
        id: id.into(),
        source: source.into(),
        file: file.into(),
        question: "?".into(),
        ..Query::default()
    };
    let texts: Vec<Text> = ["Start", "Buy", "Buy", "The End"].map(Text::from).to_vec();
    let names = ["menu.start", "shop.a", "shop.b", "end"];
    let segments = || {
        texts
            .iter()
            .zip(names)
            .enumerate()
            .map(|(i, (source, name))| Place {
                segment: i64::try_from(i).unwrap(),
                document: if i < 2 { "a/menu.json" } else { "b.json" },
                name,
                context: "Screen",
                source,
            })
    };
    let queries = [
        q("MENU.start", "", ""),
        q("shop.a\nshop.b, other", "", ""),
        q("", " the  end ", ""),
        q("", "Buy", ""),
        q("", "Buy", "b.json"),
        q("gone", "Start", ""),
        q("gone", "nothing", ""),
        // the ID says it, though the source has changed since
        q("end", "The end!", ""),
    ];
    let found = connect(&queries, segments());
    assert_eq!(
        found,
        [
            vec![0],
            vec![1, 2],
            vec![3],
            vec![1, 2],
            vec![2],
            vec![0],
            vec![],
            vec![3]
        ]
    );
}

#[test]
fn news() {
    let f = guess(ONE);
    let before = f.read(&grid(ONE));
    // rows above it do not make it another one, an answer is news
    let after = f.read(&grid(
        &ONE.replace("Who speaks?,,Open", "Who speaks?,The king,Open")
            .replace(
                "1,30/11/2026,Spanish (LA),menu.start,Start,Noun or verb?,Verb,Closed\n",
                "",
            ),
    ));
    assert_eq!(after.len(), 1);
    assert_eq!(after[0].key(), before[1].key());
    assert_ne!(after[0].news(), before[1].news());
}

#[test]
fn an_excel_file_with_tables() {
    let bytes = include_bytes!("data/queries.xlsx");
    let kind = omegaq_core::formats::Format::Excel;
    let read = |b: &[u8]| {
        kind.grid(b, &omegaq_core::formats::Options::default())
            .unwrap()
    };
    let grid = read(bytes);
    let sheet = &grid.sheets[1];
    let mut f = Format::guess(sheet, Format::heading_row(sheet));
    f.by_sheet = true;
    f.guess_states(&grid);
    assert!(f.is_enough(), "{f:?}");
    assert_eq!(f.new, "Open");
    let all = f.read(&grid);
    assert_eq!(all.len(), 3);
    assert_eq!(
        (all[0].asked_on.as_str(), all[0].language.as_str()),
        ("2026-12-01", "es-AR")
    );
    assert_eq!(
        all[2].answers,
        [("PM answer".to_owned(), "The big one".to_owned())]
    );
    let french = Asked {
        language: "fr".into(),
        question: "=Pourquoi ?".into(),
        ..asked()
    };
    let out = add(Path::new("q.xlsx"), bytes, &f, &[asked(), french, asked()]).unwrap();
    if let Ok(to) = std::env::var("OMEGAQ_KEEP") {
        std::fs::write(to, &out).unwrap();
    }
    let new = f.read(&read(&out));
    assert_eq!(new.len(), 6);
    let last = &new[3];
    assert_eq!(
        (last.row, last.asked_on.as_str(), last.state),
        (6, "2026-12-27", State::Open)
    );
    assert_eq!(
        (last.id.as_str(), last.asked_by.as_str()),
        ("menu.quit", "Ana")
    );
    assert_eq!(new[5].question, "=Pourquoi ?");
    let none = Asked {
        language: "de".into(),
        ..asked()
    };
    let e = add(Path::new("q.xlsx"), bytes, &f, &[none]).unwrap_err();
    assert_eq!(e.key, "queries.no_sheet");
}

#[test]
fn a_sheet_with_other_words() {
    use Field::{Answer, AskedOn, Language, Question, Source, Status};
    let csv = "Fecha;Idioma;Texto en inglés;Duda;¿Resuelta?;Respuesta del cliente\r\n05/12/2026;es-AR;Settings;¿Del juego?;no;\r\n05/12/2026;todos;Quit;¿Sale?;sí;Sí\r\n";
    let f = guess(csv);
    assert_eq!(
        fields(&f),
        [AskedOn, Language, Source, Question, Status, Answer]
    );
    assert_eq!(f.state_of("no"), Some(State::Open));
    assert_eq!(f.state_of("sí"), Some(State::Closed));
    let mut new = asked();
    new.question = "¿Con; \"todo\"?".into();
    let out = with(csv, &f, &[new]);
    assert_eq!(
        out.strip_prefix(csv).unwrap(),
        "27/12/2026;es-AR;Quit, now;\"¿Con; \"\"todo\"\"?\";no;\r\n"
    );
}

#[test]
fn what_a_project_keeps_of_a_sheet_that_is_no_file() {
    let sheet = QuerySheet {
        cloud: Some(Cloud {
            service: Service::Google,
            id: "1aB".into(),
            name: "Queries".into(),
            link: String::new(),
        }),
        ..QuerySheet::default()
    };
    let kept = serde_json::to_string(&sheet).unwrap();
    assert!(kept.contains(r#""service":"google""#));
    let read: QuerySheet = serde_json::from_str(&kept).unwrap();
    assert_eq!(read, sheet);
    // projects from before, and those of a newer version
    let read: QuerySheet = serde_json::from_str(r#"{"file":"q.xlsx"}"#).unwrap();
    assert_eq!((read.file.as_str(), read.cloud), ("q.xlsx", None));
    let newer = kept.replace("google", "somebody_else");
    let read: QuerySheet = serde_json::from_str(&newer).unwrap();
    assert_eq!(read.cloud.unwrap().service, Service::Unknown);
}
