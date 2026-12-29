// SPDX-License-Identifier: GPL-3.0-or-later
//! The number of a new version, in every file that has it.

use std::{fs, path::Path};

use omegaq_core::update::is_newer;

use crate::{Result, VERSION};

/// Our own crates in what cargo has written down.
fn in_lock(text: &str, new: &str) -> String {
    let mut own = false;
    let lines = text.lines().map(|line| {
        if let Some(name) = line.strip_prefix("name = ") {
            own = name.starts_with("\"omegaq-");
        }
        if own && line == format!("version = \"{VERSION}\"") {
            format!("version = \"{new}\"")
        } else {
            line.to_owned()
        }
    });
    lines.map(|l| l + "\n").collect()
}

/// Where a crate names itself or one of ours.
fn in_crate(text: &str, new: &str) -> String {
    let old = format!("version = \"{VERSION}\"");
    let lines = text.lines().map(|line| {
        if line == old || line.starts_with("omegaq-") {
            line.replace(&old, &format!("version = \"{new}\""))
        } else {
            line.to_owned()
        }
    });
    lines.map(|l| l + "\n").collect()
}

/// Writes the number of the next version everywhere.
pub fn set(root: &Path, new: &str) -> Result<()> {
    if !is_newer(new, VERSION) {
        return Err(format!(
            "{new} is no version after {VERSION}: give three numbers, such as 0.7.0"
        )
        .into());
    }
    let change = |path: &Path, how: fn(&str, &str) -> String| -> Result<()> {
        let old = fs::read_to_string(path)?;
        let mut text = how(&old, new);
        if old.contains("\r\n") {
            text = text.replace('\n', "\r\n");
        }
        if text != old {
            fs::write(path, text)?;
        }
        Ok(())
    };
    change(&root.join("Cargo.toml"), in_crate)?;
    for entry in fs::read_dir(root.join("crates"))? {
        let path = entry?.path().join("Cargo.toml");
        if path.is_file() {
            change(&path, in_crate)?;
        }
    }
    change(&root.join("Cargo.lock"), in_lock)?;
    println!("The next version is {new}.");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_our_own_numbers_change() {
        let toml = format!(
            "version = \"{VERSION}\"\nomegaq-core = {{ version = \"{VERSION}\", path = \"x\" }}\nother = {{ version = \"{VERSION}\" }}\n"
        );
        let new = in_crate(&toml, "9.0.0");
        assert_eq!(new.matches("9.0.0").count(), 2);
        assert!(new.ends_with(&format!("other = {{ version = \"{VERSION}\" }}\n")));
        let lock = format!(
            "name = \"argon2\"\nversion = \"{VERSION}\"\n\nname = \"omegaq-net\"\nversion = \"{VERSION}\"\n"
        );
        let new = in_lock(&lock, "9.0.0");
        assert_eq!(new.matches("9.0.0").count(), 1);
        assert!(new.ends_with("9.0.0\"\n"));
        assert!(set(Path::new("/nowhere"), VERSION).is_err());
    }
}
