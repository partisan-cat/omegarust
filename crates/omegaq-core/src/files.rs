// SPDX-License-Identifier: GPL-3.0-or-later
//! Writing files without ever leaving half of one behind.

use std::path::{Path, PathBuf};

use crate::{Error, Result, customer::customer};

/// Writes a file whole or not at all; what was there stays until the new one is.
///
/// # Errors
/// When it cannot be written.
pub fn write_whole(to: &Path, bytes: &[u8]) -> Result<()> {
    let wrong = |e: std::io::Error| Error::new("file.not_written", &[&to.display(), &e]);
    if let Some(folder) = to.parent() {
        std::fs::create_dir_all(folder).map_err(wrong)?;
    }
    let mut other = to.as_os_str().to_owned();
    other.push(".new");
    std::fs::write(&other, bytes).map_err(wrong)?;
    std::fs::rename(&other, to).map_err(|e| {
        let _ = std::fs::remove_file(&other);
        wrong(e)
    })
}

/// A name that any system takes for a file, without its ending.
#[must_use]
pub fn file_name(name: &str) -> String {
    let odd = |c: char| c.is_control() || "<>:\"/\\|?*".contains(c);
    let clean = name.trim().replace(odd, "_");
    // Windows drops a last dot
    let clean = clean.trim_end_matches(['.', ' ']);
    let first = clean.split('.').next().unwrap_or_default().to_uppercase();
    let numbered = |of: &str| {
        let number = first.strip_prefix(of).unwrap_or_default();
        number.len() == 1 && number.starts_with(|c: char| ('1'..='9').contains(&c))
    };
    let kept = ["CON", "PRN", "AUX", "NUL"].contains(&first.as_str());
    if clean.is_empty() || kept || numbered("COM") || numbered("LPT") {
        return format!("_{clean}");
    }
    clean.to_owned()
}

/// The folder of the person's settings, dictionaries and words on this computer; not that of the Java version, which
/// stays as it is.
#[must_use]
pub fn person_folder() -> Option<PathBuf> {
    // for tests, a file of settings elsewhere
    if let Some(file) = std::env::var_os("OMEGAQ_SETTINGS") {
        return Path::new(&file).parent().map(Path::to_owned);
    }
    // the portable version keeps all of it beside the program
    if let Some(folder) = portable_folder(&std::env::current_exe().ok()?) {
        return Some(folder);
    }
    let folder = std::env::var_os("APPDATA").map(PathBuf::from).or_else(|| {
        let home = PathBuf::from(std::env::var_os("HOME")?);
        Some(home.join(".config"))
    })?;
    // several customers' programs can be on one computer; and a program can get another name
    Some(folder.join(customer().map_or("OmegaQ Rust", |c| &c.id)))
}

/// What the portable version calls its folder.
const PORTABLE: &str = "OmegaQ data";

/// Where the portable version keeps what is the person's: the file `portable.txt` beside a program makes it one.
fn portable_folder(program: &Path) -> Option<PathBuf> {
    let folder = program.parent()?;
    let marked = folder.join("portable.txt").is_file();
    marked.then(|| {
        let own = customer().map(|c| format!("{} data", c.id));
        folder.join(own.as_deref().unwrap_or(PORTABLE))
    })
}

/// A text as a cell of a CSV, which a spreadsheet never takes for a formula.
#[must_use]
pub fn csv_cell(s: &str) -> String {
    let s = if s.starts_with(['=', '+', '-', '@']) {
        format!("'{s}")
    } else {
        s.to_owned()
    };
    if s.contains([',', '"', '\n', '\r']) {
        format!("\"{}\"", s.replace('"', "\"\""))
    } else {
        s
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_that_can_be_files() {
        for (name, file) in [
            (" a: b/c? ", "a_ b_c_"),
            ("Juego 2.", "Juego 2"),
            ("...", "_"),
            ("", "_"),
            ("con.tm", "_con.tm"),
            ("COM1", "_COM1"),
            ("Como", "Como"),
        ] {
            assert_eq!(file_name(name), file);
        }
    }

    #[test]
    fn a_portable_program_keeps_all_beside_it() {
        let folder = std::env::temp_dir().join(format!("omegaq-portable-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let program = folder.join("omegaq");
        assert_eq!(portable_folder(&program), None);
        std::fs::write(folder.join("portable.txt"), "").unwrap();
        assert_eq!(portable_folder(&program), Some(folder.join("OmegaQ data")));
        std::fs::remove_dir_all(folder).unwrap();
    }
}
