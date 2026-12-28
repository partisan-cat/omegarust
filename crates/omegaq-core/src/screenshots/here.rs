// SPDX-License-Identifier: GPL-3.0-or-later
//! Where a folder that a team shares is on this computer. A cloud's program gives it another letter or another place on
//! each: `G:\Shared drives\Zed` here may be `H:\Shared drives\Zed` there.

use std::path::{Path, PathBuf};

/// The start of a path as somebody else has it, and what it is here.
pub type Moved = (String, String);

/// The parts of a path, of Windows or of any other system. The first one of a whole path is its root.
fn parts(path: &str) -> Vec<&str> {
    let all = path.split(['/', '\\']);
    let mut out: Vec<&str> = all.filter(|p| !p.is_empty()).collect();
    if path.starts_with(['/', '\\']) {
        out.insert(0, "");
    }
    out
}

fn same(a: &str, b: &str) -> bool {
    a.to_lowercase() == b.to_lowercase()
}

/// What is different between the place that a project says and the one that a person has shown.
#[must_use]
pub fn moved(said: &str, here: &str) -> Moved {
    let (a, b) = (parts(said), parts(here));
    let end = a.iter().rev().zip(b.iter().rev());
    let mut alike = end.take_while(|(a, b)| same(a, b)).count();
    // the start that is left has to be something
    alike = alike
        .min(a.len().saturating_sub(1))
        .min(b.len().saturating_sub(1));
    // as it is written: the letter of a drive has nothing after it otherwise
    let cut = |path: &str, all: &[&str]| {
        let kept = &all[..all.len() - alike];
        let separator = if path.contains('\\') { "\\" } else { "/" };
        kept.join(separator)
    };
    (cut(said, &a), cut(here, &b))
}

/// The place on this computer: as it is said if it is there, or else by what a person has shown before.
#[must_use]
pub fn here(said: &Path, known: &[Moved]) -> PathBuf {
    if said.exists() {
        return said.to_owned();
    }
    let text = said.to_string_lossy();
    let all = parts(&text);
    for (from, to) in known {
        let from = parts(from);
        let starts = from.len() <= all.len() && from.iter().zip(&all).all(|(a, b)| same(a, b));
        if starts {
            let separator = if to.contains('\\') { "\\" } else { "/" };
            let rest = &all[from.len()..];
            let mut place = to.clone();
            for part in rest {
                place.push_str(separator);
                place.push_str(part);
            }
            let place = PathBuf::from(place);
            if place.exists() {
                return place;
            }
        }
    }
    said.to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn another_letter() {
        let pair = |a: &str, b: &str| (a.to_owned(), b.to_owned());
        assert_eq!(
            moved(
                "G:\\Shared drives\\Zed\\Shots",
                "H:\\Shared drives\\Zed\\Shots"
            ),
            pair("G:", "H:")
        );
        assert_eq!(
            moved(
                "G:\\My Drive\\Zed\\Shots",
                "C:\\Users\\Ana\\Drive\\zed\\shots"
            ),
            pair("G:\\My Drive", "C:\\Users\\Ana\\Drive")
        );
        assert_eq!(moved("G:\\A", "H:\\B"), pair("G:\\A", "H:\\B"));
        assert_eq!(moved("G:\\", "H:\\"), pair("G:", "H:"));
    }

    #[test]
    fn here_it_is() {
        let root = std::env::temp_dir().join(format!("omegaq-here-{}", std::process::id()));
        let there = root.join("Drive/Zed/Shots");
        std::fs::create_dir_all(&there).ok();
        let known = [moved("G:\\Shared\\Zed\\Shots", &there.to_string_lossy())];
        let other = root.join("Drive/Zed");
        assert_eq!(
            parts(&here(Path::new("G:\\shared\\Zed"), &known).to_string_lossy()),
            parts(&other.to_string_lossy())
        );
        // what is there needs nothing, and what is nowhere stays as it is said
        assert_eq!(here(&other, &known), other);
        let nowhere = Path::new("G:\\Shared\\None");
        assert_eq!(here(nowhere, &known), nowhere);
        std::fs::remove_dir_all(&root).ok();
    }
}
