// SPDX-License-Identifier: GPL-3.0-or-later
//! Writing files without ever leaving half of one behind.

use std::path::{Path, PathBuf};

use crate::{Error, Result};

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

/// The folder of the person's settings, dictionaries and words on this computer; not that of the Java version, which
/// stays as it is.
#[must_use]
pub fn person_folder() -> Option<PathBuf> {
    // for tests, a file of settings elsewhere
    if let Some(file) = std::env::var_os("OMEGAQ_SETTINGS") {
        return Path::new(&file).parent().map(Path::to_owned);
    }
    let folder = std::env::var_os("APPDATA").map(PathBuf::from).or_else(|| {
        let home = PathBuf::from(std::env::var_os("HOME")?);
        Some(home.join(".config"))
    })?;
    Some(folder.join("OmegaQ Rust"))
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
