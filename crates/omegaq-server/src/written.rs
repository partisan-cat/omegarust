// SPDX-License-Identifier: GPL-3.0-or-later
//! The options that a server has written in its own folder, so that they are not typed at each start.

use std::{ffi::OsString, fs, io::ErrorKind, path::Path};

use crate::text;

/// Each line of it is an option without its dashes: "keep = 30", "behind-proxy".
pub use omegaq_server::SETTINGS;

const HEAD: &str = "# The options of this server, as \"omegaq-server help\" lists them. It reads them when it starts.\n";

/// What is written in the folder, as if somebody had typed it.
pub fn settings_of(data: &Path) -> Result<Vec<OsString>, String> {
    let path = data.join(SETTINGS);
    let all = match fs::read_to_string(&path) {
        Ok(all) => all,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(text("wrong", &[&path.display(), &e])),
    };
    let mut out = Vec::new();
    for line in all.trim_start_matches('\u{feff}').lines().map(str::trim) {
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let (name, value) = match line.split_once('=') {
            Some((name, value)) => (name.trim(), Some(value.trim())),
            None => (line, None),
        };
        // the folder is where the file is
        if name == "data" || name.starts_with('-') || name.contains(char::is_whitespace) {
            return Err(text("odd_line", &[&path.display(), &line]));
        }
        out.push(format!("--{name}").into());
        out.extend(value.map(Into::into));
    }
    Ok(out)
}

/// Writes options down that were typed.
pub fn write_settings(data: &Path, options: &[String]) -> Result<(), String> {
    let mut out = HEAD.to_owned();
    let mut options = options.iter().peekable();
    while let Some(name) = options.next() {
        out += name.trim_start_matches('-');
        if let Some(value) = options.next_if(|v| !v.starts_with("--")) {
            out += " = ";
            out += value;
        }
        out.push('\n');
    }
    let path = data.join(SETTINGS);
    fs::write(&path, out).map_err(|e| text("wrong", &[&path.display(), &e]))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn what_was_typed_is_read_again() {
        let folder = std::env::temp_dir().join(format!("omegaq-conf-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        assert_eq!(settings_of(&folder).unwrap(), [""; 0]);
        let typed = [
            "--keep",
            "30",
            "--behind-proxy",
            "--backups",
            "D:\\My backups",
        ];
        write_settings(&folder, &typed.map(String::from)).unwrap();
        assert_eq!(settings_of(&folder).unwrap(), typed);
        for (line, fine) in [
            ("\u{feff}# x\n\n keep=3 ", true),
            ("--keep = 3", false),
            ("data = x", false),
            ("keep 3", false),
        ] {
            fs::write(folder.join(SETTINGS), line).unwrap();
            assert_eq!(settings_of(&folder).is_ok(), fine, "{line}");
        }
        fs::remove_dir_all(&folder).unwrap();
    }
}
