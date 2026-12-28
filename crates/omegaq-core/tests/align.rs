// SPDX-License-Identifier: GPL-3.0-or-later
//! Files and their translations become pairs, and the pairs entries of a TM.
#![allow(clippy::unwrap_used)]

use std::path::{Path, PathBuf};

use omegaq_core::{
    Language,
    align::{Alignment, Side, Written},
    tm::Memory,
};

struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Self {
        let path = std::env::temp_dir().join(format!("omegaq-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).unwrap();
        Self(path)
    }

    fn put(&self, name: &str, text: &str) -> PathBuf {
        let path = self.0.join(name);
        std::fs::write(&path, text).unwrap();
        path
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn languages() -> [Language; 2] {
    ["en", "es"].map(|l| l.parse().unwrap())
}

fn of(source: &Path, target: &Path) -> Alignment {
    let [en, es] = languages();
    Alignment::of([source, target], [&en, &es], true).unwrap()
}

fn shape(a: &Alignment) -> Vec<String> {
    let rows = a.rows.iter();
    rows.map(|r| format!("{}:{}", r.source.len(), r.target.len()))
        .collect()
}

#[test]
fn a_document_and_its_translation() {
    let f = Folder::new("align-text");
    let en = "The Lighthouse\n\nThe keeper climbs the 214 steps every evening. He lights the lamp. Then he \
              waits for the ships.\n\nNobody has come for years.\n";
    let es = "El faro\n\nEl farero sube los 214 escalones cada tarde y enciende la lámpara. Después espera a los \
              barcos.\n\nNadie ha venido en años.\n";
    let mut a = of(&f.put("story.txt", en), &f.put("story_es.txt", es));
    assert_eq!(shape(&a), ["1:1", "2:1", "1:1", "1:1"]);
    assert!(!a.by_name && a.rows[1].doubtful && !a.rows[1].take);
    a.take(1, true);
    let [from, to] = languages();
    let mut tm = Memory::create(&f.0.join("old.omegatm"), "Old", &from, &to).unwrap();
    let done = a.put(&mut tm, "Ana", 7).unwrap();
    assert_eq!(
        (done, tm.len().unwrap()),
        (
            Written {
                added: 4,
                ..Written::default()
            },
            4
        )
    );
    // the same again adds nothing
    assert_eq!(a.put(&mut tm, "Ana", 9).unwrap().same, 4);
    let mut other = Memory::temporary(&to, &from).unwrap();
    assert!(a.put(&mut other, "Ana", 9).is_err());
    assert!(a.csv().contains("El faro"));
}

#[test]
fn texts_with_names() {
    let f = Folder::new("align-names");
    let en = "{\"menu\":{\"open\":\"Open\",\"quit\":\"Quit the game. Really?\",\"new\":\"New\"}}";
    let es = "{\"menu\":{\"quit\":\"Salir del juego. ¿En serio?\",\"open\":\"Abrir\",\"old\":\"Viejo\"}}";
    let a = of(&f.put("en.json", en), &f.put("es.json", es));
    assert!(a.by_name);
    assert_eq!(shape(&a), ["1:1", "1:1", "1:1", "1:0", "0:1"]);
    assert_eq!(a.target(0).chars(), "Abrir");
    assert_eq!(a.target(2).chars(), "¿En serio?");
    assert_eq!(a.pieces(Side::Target).len(), 4);
    let entries = a.entries("", 0);
    assert_eq!(entries.len(), 3);
    assert!(entries[0].context.name.contains("open"), "{:?}", entries[0]);
}

#[test]
fn a_file_with_both_languages() {
    let f = Folder::new("align-both");
    let po = "msgid \"\"\nmsgstr \"\"\n\"Content-Type: text/plain; charset=UTF-8\\n\"\n\nmsgid \"Yes, %s\"\nmsgstr \"Sí, \
              %s\"\n\nmsgid \"No\"\nmsgstr \"\"\n";
    let path = f.put("es.po", po);
    let a = of(&path, &path);
    assert_eq!(shape(&a), ["1:1", "1:0"]);
    assert_eq!(a.target(0).spelled(), "Sí, %s");
    let [en, es] = languages();
    let empty = f.put("empty.txt", " ");
    assert!(Alignment::of([&path, &empty], [&en, &es], true).is_err());
}
