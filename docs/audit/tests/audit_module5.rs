// SPDX-License-Identifier: GPL-3.0-or-later
//! What the audit of module 5 found (2026-12-26). Each test fails on the files as they were then, and says which
//! finding of the report it is.
#![allow(clippy::unwrap_used)]

use omegaq_core::{Language, Text, grammar, spelling::Speller};

/// Finding 2. LanguageTool says where a problem is with two numbers. With numbers as big as they can be, adding them
/// stopped the program where additions are checked (`cargo test`, `cargo run` without `--release`).
#[test]
fn a_grammar_answer_with_numbers_too_big() {
    let json = format!(
        r#"{{"matches":[{{"message":"m","replacements":[{{"value":"r"}}],"offset":{0},"length":{0},
        "rule":{{"id":"R","category":{{"id":"GRAMMAR"}}}}}}]}}"#,
        u64::MAX
    );
    let target = Text::from("Guardar el archivo");
    // refused, or a place inside the text: either is fine
    if let Ok(problems) = grammar::answer(&json, &target, true) {
        for p in problems {
            assert!(p.range.end <= target.chars().len());
        }
    }
}

/// Finding 5. Spanish of Argentina: the forms of "vos" after "no" and with a pronoun at the end are words. These
/// are all from Mozilla's translation of Firefox for iOS into es-AR, where QA called them spelling mistakes.
#[test]
fn spanish_of_argentina_knows_the_forms_of_vos() {
    let language: Language = "es-AR".parse().unwrap();
    let speller = Speller::open(&language, None).unwrap().unwrap();
    let unknown: Vec<&str> = [
        "guardés",
        "volvás",
        "cambiés",
        "dejés",
        "iniciés",
        "navegués",
        "visités",
        "sincronicés",
        "reutilicés",
        "autenticate",
        "activalos",
    ]
    .into_iter()
    .filter(|w| !speller.knows(w))
    .collect();
    assert!(unknown.is_empty(), "not known: {}", unknown.join(", "));
}
