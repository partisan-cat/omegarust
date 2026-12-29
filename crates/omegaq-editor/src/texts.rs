// SPDX-License-Identifier: GPL-3.0-or-later
//! The words of the editor: all of them are in `data/texts-en.txt`.

use std::{fmt::Display, sync::LazyLock};

use omegaq_core::message::Texts;

static TEXTS: LazyLock<Texts> = LazyLock::new(|| Texts::own(include_str!("../data/texts-en.txt")));

/// A text.
pub fn t(key: &str) -> String {
    TEXTS.get(key, &[])
}

/// A text with something put in it.
pub fn tw(key: &str, with: &[&dyn Display]) -> String {
    let with: Vec<String> = with.iter().map(ToString::to_string).collect();
    let with: Vec<&str> = with.iter().map(String::as_str).collect();
    TEXTS.get(key, &with)
}

/// The name of a language in English, with its code: "Spanish (es-AR)"; the code alone when it has no name here.
pub fn language(code: &str) -> String {
    let base = code.split('-').next().unwrap_or(code);
    let key = format!("language.{base}");
    let name = t(&key);
    if name == key {
        code.to_owned()
    } else {
        format!("{name} ({code})")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn languages_have_names() {
        assert_eq!(language("es-AR"), "Spanish (es-AR)");
        assert_eq!(language("tlh"), "tlh");
    }

    /// The second one would be shown in the place of the first.
    #[test]
    fn no_text_is_there_twice() {
        for file in [
            include_str!("../data/texts-en.txt"),
            include_str!("../../omegaq-core/data/texts-en.txt"),
            include_str!("../../omegaq-server/data/texts-en.txt"),
        ] {
            let mut seen = std::collections::HashSet::new();
            for line in file.lines().filter(|l| !l.starts_with('#')) {
                if let Some((key, _)) = line.split_once('=') {
                    assert!(seen.insert(key.trim()), "twice: {key}");
                }
            }
        }
    }

    /// Every text the code asks for is there, and none is left over.
    #[test]
    fn texts_and_code_match() {
        let folder = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut code = String::new();
        for file in std::fs::read_dir(folder).unwrap() {
            code.push_str(&std::fs::read_to_string(file.unwrap().path()).unwrap());
        }
        for part in ["t(\"", "tw(\""].iter().flat_map(|p| code.split(p).skip(1)) {
            let key = part.split('"').next().unwrap();
            // what comes after a dot in the code is put together there
            let word =
                |c: char| c.is_ascii_lowercase() || c == '_' || c == '.' || c.is_ascii_digit();
            if key.contains('.') && key.chars().all(word) && !key.ends_with('.') {
                assert!(TEXTS.keys().any(|k| k == key), "no text: {key}");
            }
        }
        for key in TEXTS.keys() {
            let made = ["command.", "ribbon.", "language."]
                .iter()
                .any(|p| key.starts_with(p));
            let kind = key.strip_prefix("review.kind.");
            let mut kinds = omegaq_core::review::Kind::ALL.iter();
            let made = made || kind.is_some_and(|name| kinds.any(|k| k.name() == name));
            // of these the code, or the core, has only the end
            let core = concat!(
                include_str!("../../omegaq-core/src/formats/marks.rs"),
                include_str!("../../omegaq-core/src/formats/ready.rs"),
                include_str!("../../omegaq-core/src/formats/detect.rs"),
                include_str!("../../omegaq-core/src/pick.rs"),
                include_str!("../../omegaq-core/src/segmentation/own.rs"),
                include_str!("../../omegaq-core/src/limits/mod.rs"),
            );
            let bands = include_str!("../../omegaq-core/src/tm/analysis.rs");
            let terms = include_str!("../../omegaq-core/src/terms/matching.rs");
            let faces = include_str!("../../omegaq-core/src/face.rs");
            let filter = include_str!("../../omegaq-core/src/filter.rs");
            let lists = concat!(
                include_str!("../../omegaq-core/src/tm/list.rs"),
                include_str!("../../omegaq-core/src/terms/list.rs"),
                include_str!("../../omegaq-core/src/terms/import.rs"),
                include_str!("../../omegaq-core/src/library/keeping.rs"),
                include_str!("../../omegaq-core/src/queries/mod.rs"),
            );
            let core = [core, bands, faces, terms, filter, lists].concat();
            let ends = [
                "fill.",
                "marks.",
                "analysis.",
                "concordance.",
                "pseudo.",
                "face.",
                "entry.",
                "qa.",
                "filter.",
                "find.",
                "pick.",
                "limits.",
                "review.",
                "pane.",
                "cut.",
                "details.",
                "project.head.",
                "entries.show.",
                "tm.place.",
                "tm.show.",
                "tm.order.",
                "library.deed.",
                "query_field.",
            ];
            let end = ends.iter().find_map(|p| key.strip_prefix(p));
            let end = end.map(|e| format!("\"{}\"", e.rsplit('.').next().unwrap()));
            assert!(
                made || code.contains(&format!("\"{key}\""))
                    || core.contains(&format!("\"{key}\""))
                    || end.is_some_and(|e| code.contains(&e) || core.contains(&e)),
                "not used: {key}"
            );
        }
        for key in TEXTS.keys().filter_map(|k| k.strip_prefix("ribbon.")) {
            let used = crate::commands::Command::all().any(|c| c.name() == key);
            assert!(used, "not used: ribbon.{key}");
        }
    }
}
