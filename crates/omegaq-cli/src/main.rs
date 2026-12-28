// SPDX-License-Identifier: GPL-3.0-or-later
//! `omegaq`: OmegaQ's work without a window.

mod actions;
mod args;
mod commands;
mod gathering;
mod kits;
mod lqa;
mod memories;
mod quality;
mod reading;
mod reviewing;
mod updating;

use std::{process::ExitCode, sync::LazyLock};

use omegaq_core::message::Texts;

static TEXTS: LazyLock<Texts> = LazyLock::new(|| Texts::read(include_str!("../data/texts-en.txt")));

/// A text of the command.
fn text(key: &str, with: &[&dyn std::fmt::Display]) -> String {
    let with: Vec<String> = with.iter().map(ToString::to_string).collect();
    let with: Vec<&str> = with.iter().map(String::as_str).collect();
    TEXTS.get(key, &with)
}

fn main() -> ExitCode {
    match commands::run(std::env::args_os().skip(1)) {
        Ok(code) => code,
        Err(e) => {
            eprintln!("{}", text("error", &[&e]));
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_text_is_used_and_there() {
        let code = concat!(
            include_str!("actions.rs"),
            include_str!("commands.rs"),
            include_str!("gathering.rs"),
            include_str!("kits.rs"),
            include_str!("lqa.rs"),
            include_str!("memories.rs"),
            include_str!("quality.rs"),
            include_str!("reading.rs"),
            include_str!("reviewing.rs"),
            include_str!("updating.rs"),
            include_str!("args.rs"),
            include_str!("main.rs")
        );
        for key in TEXTS.keys() {
            // the heads of the analysis are asked for by the core
            let head = key.strip_prefix("analyse.").unwrap_or(key);
            let analysis = include_str!("../../omegaq-core/src/tm/analysis.rs");
            let used = |text: &str, key: &str| text.contains(&format!("\"{key}\""));
            assert!(used(code, key) || used(analysis, head), "not used: {key}");
        }
        for part in code
            .split("text(\"")
            .skip(1)
            .chain(code.split("fail(\"").skip(1))
        {
            let key = part.split('"').next().unwrap();
            assert!(
                key.is_empty() || TEXTS.keys().any(|k| k == key),
                "no text: {key}"
            );
        }
    }
}
