// SPDX-License-Identifier: GPL-3.0-or-later
//! What the core tells people. The words are in `data/texts-en.txt`, never in the code.

use std::{borrow::Cow, collections::HashMap, fmt, sync::LazyLock};

use crate::customer::customer;

/// The texts of a part of the program, from a file with a line for each: `key = text`.
#[derive(Debug)]
pub struct Texts(HashMap<&'static str, Cow<'static, str>>);

static TEXTS: LazyLock<Texts> = LazyLock::new(|| Texts::own(include_str!("../data/texts-en.txt")));

/// A text of the core.
#[must_use]
pub fn text(key: &str, with: &[&str]) -> String {
    TEXTS.get(key, with)
}

/// An error that another computer has told, in the words of this one. What it does not know is told as it came.
#[must_use]
pub fn told(key: &str, with: Vec<String>) -> Error {
    match TEXTS.0.get_key_value(key) {
        Some((key, _)) => Error { key, with },
        None => Error::new("server.said", &[&key]),
    }
}

impl Texts {
    #[must_use]
    pub fn read(file: &'static str) -> Self {
        Self(
            file.lines()
                .filter(|l| !l.starts_with('#'))
                .filter_map(|l| l.split_once('='))
                .map(|(k, v)| (k.trim(), Cow::Borrowed(v.trim())))
                .collect(),
        )
    }

    /// The same as the customer has them whose program this is.
    #[must_use]
    pub fn own(file: &'static str) -> Self {
        let mut all = Self::read(file);
        if let Some(customer) = customer() {
            for (key, text) in &mut all.0 {
                *text = customer.text(key, text).into();
            }
        }
        all
    }

    pub fn keys(&self) -> impl Iterator<Item = &str> {
        self.0.keys().copied()
    }

    /// The text, with its places filled in; an unknown key is shown as it is.
    #[must_use]
    pub fn get(&self, key: &str, with: &[&str]) -> String {
        let mut out = String::new();
        let mut rest = self.0.get(key).map_or(key, AsRef::as_ref);
        // one pass, so that a file name with "{1}" in it is not taken for a place
        while let Some(at) = rest.find('{') {
            out.push_str(&rest[..at]);
            rest = &rest[at..];
            let place = rest
                .find('}')
                .and_then(|end| Some((end, with.get(rest[1..end].parse::<usize>().ok()?)?)));
            if let Some((end, value)) = place {
                out.push_str(value);
                rest = &rest[end + 1..];
            } else {
                out.push('{');
                rest = &rest[1..];
            }
        }
        out + rest
    }
}

/// Why something could not be done: a message and what is put in it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Error {
    pub key: &'static str,
    pub with: Vec<String>,
}

pub type Result<T> = std::result::Result<T, Error>;

impl Error {
    pub fn new(key: &'static str, with: &[&dyn fmt::Display]) -> Self {
        Self {
            key,
            with: with.iter().map(ToString::to_string).collect(),
        }
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let with: Vec<&str> = self.with.iter().map(String::as_str).collect();
        f.write_str(&text(self.key, &with))
    }
}

impl std::error::Error for Error {}

impl From<rusqlite::Error> for Error {
    fn from(e: rusqlite::Error) -> Self {
        Self::new("project.database", &[&e])
    }
}

impl From<std::io::Error> for Error {
    fn from(e: std::io::Error) -> Self {
        Self::new("file.error", &[&e])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn values_are_put_in_once() {
        assert_eq!(text("{0} and {1}", &["{1}", "b"]), "{1} and b");
        assert_eq!(text("{0} and {7} {", &["a"]), "a and {7} {");
    }

    /// Every key used in the code has a text, and every text is used.
    #[test]
    fn keys_and_texts_match() {
        fn sources(dir: &std::path::Path, out: &mut String) {
            for e in std::fs::read_dir(dir).unwrap() {
                let p = e.unwrap().path();
                if p.is_dir() {
                    sources(&p, out);
                } else {
                    out.push_str(&std::fs::read_to_string(p).unwrap());
                }
            }
        }
        let mut code = String::new();
        // the texts of the small crate beside this one are here too
        for dir in ["src", "../omegaq-net/src", "../omegaq-server/src"] {
            let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(dir);
            sources(&dir, &mut code);
        }
        for key in TEXTS.keys() {
            assert!(code.contains(&format!("\"{key}\"")), "not used: {key}");
        }
        let news = regex::Regex::new(r#"Error::new\(\s*"([^"]+)""#).unwrap();
        for m in news.captures_iter(&code) {
            let key = &m[1];
            assert!(TEXTS.0.contains_key(key), "no text: {key}");
        }
    }
}
