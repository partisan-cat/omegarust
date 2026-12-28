// SPDX-License-Identifier: GPL-3.0-or-later
//! The words after `omegaq`.

use std::{collections::HashMap, ffi::OsString, path::PathBuf};

use crate::{commands::Failure, text};

/// Options with a value after them.
const WITH_VALUE: [&str; 50] = [
    "from",
    "to",
    "name",
    "rules",
    "split",
    "weights",
    "template",
    "library",
    "split-after",
    "never-after",
    "longer",
    "as",
    "out",
    "person",
    "tags",
    "tag-rules",
    "tag",
    "lowest",
    "confirm",
    "csv",
    "profile",
    "languagetool",
    "overwrite",
    "columns",
    "fields",
    "record",
    "encoding",
    "kind",
    "by",
    "document",
    "revision",
    "status",
    "run",
    "for",
    "slice",
    "kit",
    "html",
    "times",
    "words",
    "letters",
    "add-to",
    "no-term",
    "tm",
    "since",
    "report",
    "corrects",
    "severity",
    "category",
    "note",
    "reject",
];

#[derive(Debug, Default)]
pub struct Args {
    command: String,
    plain: std::collections::VecDeque<OsString>,
    values: HashMap<String, OsString>,
    flags: Vec<String>,
}

impl Args {
    pub fn new(mut words: impl Iterator<Item = OsString>) -> Result<Self, Failure> {
        let mut out = Self {
            command: words
                .next()
                .map(|w| w.to_string_lossy().into_owned())
                .unwrap_or_default(),
            ..Self::default()
        };
        let mut options = true;
        while let Some(word) = words.next() {
            let name = word.to_str().and_then(|w| w.strip_prefix("--"));
            match name {
                // what follows is no option, even if it starts with "--"
                Some("") if options => options = false,
                Some(name) if options && WITH_VALUE.contains(&name) => {
                    let value = words
                        .next()
                        .ok_or_else(|| Failure(text("option.value", &[&format!("--{name}")])))?;
                    out.values.insert(name.to_owned(), value);
                }
                Some(name) if options => out.flags.push(name.to_owned()),
                _ => out.plain.push_back(word),
            }
        }
        Ok(out)
    }

    pub fn command(&self) -> &str {
        &self.command
    }

    /// The next word that is no option, if there is one.
    pub fn next(&mut self) -> Option<OsString> {
        self.plain.pop_front()
    }

    /// The next word, which must be there. `what` is what the usage calls it.
    pub fn need(&mut self, what: &str) -> Result<OsString, Failure> {
        self.next()
            .ok_or_else(|| Failure(text("missing", &[&self.command, &what])))
    }

    pub fn path(&mut self, what: &str) -> Result<PathBuf, Failure> {
        self.need(what).map(PathBuf::from)
    }

    pub fn words(&mut self, what: &str) -> Result<String, Failure> {
        Ok(self.need(what)?.to_string_lossy().into_owned())
    }

    pub fn flag(&mut self, name: &str) -> bool {
        let before = self.flags.len();
        self.flags.retain(|f| f != name);
        self.flags.len() < before
    }

    pub fn value(&mut self, name: &str) -> Option<String> {
        self.values
            .remove(name)
            .map(|v| v.to_string_lossy().into_owned())
    }

    /// To be called once a command took what it knows: an option left over is a mistake.
    pub fn end(&self) -> Result<(), Failure> {
        match self.flags.first().or_else(|| self.values.keys().next()) {
            Some(o) => Err(Failure(text(
                "option.unknown",
                &[&self.command, &format!("--{o}")],
            ))),
            None => Ok(()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_and_options() {
        let words = "export p.omegaq --to es --replace a.po -- --b";
        let mut a = Args::new(words.split(' ').map(OsString::from)).unwrap();
        assert_eq!(a.command(), "export");
        assert_eq!(a.value("to").as_deref(), Some("es"));
        assert!(a.end().is_err());
        assert!(a.flag("replace") && !a.flag("replace"));
        assert!(a.end().is_ok());
        assert_eq!(a.words("PROJECT").unwrap(), "p.omegaq");
        assert_eq!(
            (a.next(), a.next()),
            (Some("a.po".into()), Some("--b".into()))
        );
        assert!(a.path("FILE").is_err());
        assert!(Args::new(["x", "--to"].map(OsString::from).into_iter()).is_err());
    }

    /// Otherwise the command would say that it has no such option.
    #[test]
    fn options_with_a_value_are_in_the_list() {
        let folder = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut seen = 0;
        for file in std::fs::read_dir(folder).unwrap() {
            let source = std::fs::read_to_string(file.unwrap().path()).unwrap();
            for asked in source.split(".value(\"").skip(1) {
                let name = asked.split('"').next().unwrap();
                if name.chars().all(|c| c.is_ascii_lowercase() || c == '-') && !name.is_empty() {
                    assert!(WITH_VALUE.contains(&name), "--{name}");
                    seen += 1;
                }
            }
        }
        assert!(seen > 20);
    }
}
