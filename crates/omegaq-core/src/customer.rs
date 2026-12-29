// SPDX-License-Identifier: GPL-3.0-or-later
//! What makes these programs a customer's: their name, logo, colours, texts, server and default settings. All of it is
//! in one folder, `customers/NAME` (docs/CUSTOMERS.md), which `omegaq-pack --customer` puts beside the programs as one
//! file. There is no other source and no other program for a customer.

use std::{
    collections::HashMap,
    fs::File,
    io::{BufReader, Read as _, Write as _},
    path::{Path, PathBuf},
    sync::LazyLock,
};

use serde_json::Value;
use zip::{CompressionMethod, ZipArchive, ZipWriter, write::SimpleFileOptions};

use crate::{Error, Result, library::Template};

/// The file beside the programs.
pub const FILE: &str = "customer.zip";
/// Names a folder or such a file, to try one without making packages.
const TRY: &str = "OMEGAQ_CUSTOMER";
/// What is in it. Only the first has to be there.
const ABOUT: &str = "customer.txt";
const TEXTS: &str = "texts-en.txt";
const COLOURS: &str = "colours.json";
const SETTINGS_FILE: &str = "settings.json";
const PROJECT: &str = "project.json";
const LOGO: &str = "logo.png";
const PARTS: [&str; 6] = [ABOUT, TEXTS, COLOURS, SETTINGS_FILE, PROJECT, LOGO];
/// The most bytes of one of them.
const SIZE: u64 = 4 * 1024 * 1024;

/// The settings of the editor that a customer can choose. The others are about one person or one computer: whoever makes
/// a customer's folder can give their own `editor.json`, and nothing about them goes out with it.
pub const SETTINGS: [&str; 25] = [
    "dark",
    "text_size",
    "short_tags",
    "faces",
    "arrows",
    "tab",
    "to_unconfirmed",
    "terms_in_matches",
    "only_confirmed",
    "ribbon",
    "side",
    "layout",
    "layouts",
    "match_column",
    "queries",
    "screenshots",
    "keep_pictures",
    "filter",
    "spelling",
    "changes",
    "weights",
    "new_tms",
    "new_terms",
    "cuts",
    "keys",
];

/// Texts that stay as they are: they say where the program comes from, and that it is free.
const OWN: &str = "about.";
const PRODUCT: &str = "OmegaQ";
const EDITOR: &str = "OmegaQ Editor";

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Customer {
    /// Small letters, digits and hyphens: for folders and files, and never another one later.
    pub id: String,
    /// What the program is called.
    pub name: String,
    /// The address of their server. Empty: people type one.
    pub server: String,
    /// Its fingerprint, if no authority has signed its certificate.
    pub fingerprint: String,
    /// Whom to ask, as it is shown.
    pub support: String,
    /// Texts in the place of the usual ones.
    texts: HashMap<String, String>,
    /// "dark" and "light", each with names and colours.
    colours: HashMap<String, HashMap<String, String>>,
    settings: serde_json::Map<String, Value>,
    /// How a new project begins.
    pub project: Option<Template>,
    /// A PNG.
    pub logo: Option<Vec<u8>>,
}

static HERE: LazyLock<Option<Customer>> = LazyLock::new(|| {
    let tried = std::env::var_os(TRY).map(PathBuf::from);
    let beside = || Some(std::env::current_exe().ok()?.parent()?.join(FILE));
    // packages are looked at when they are made; one that is damaged later must not keep anybody from their work
    Customer::open(&tried.or_else(beside)?).ok()
});

/// Whose program this is; `None`: OmegaQ as it is.
#[must_use]
pub fn customer() -> Option<&'static Customer> {
    HERE.as_ref()
}

/// The name for folders and files of this customer; empty for OmegaQ as it is.
#[must_use]
pub fn id() -> &'static str {
    customer().map_or("", |c| &c.id)
}

/// "key = text" for each line.
fn lines(file: &str) -> impl Iterator<Item = (String, String)> {
    let lines = file.trim_start_matches('\u{feff}').lines().map(str::trim);
    lines
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .map(|l| {
            let (key, text) = l.split_once('=').unwrap_or((l, ""));
            (key.trim().to_owned(), text.trim().to_owned())
        })
}

fn json<T: serde::de::DeserializeOwned>(name: &str, bytes: &[u8]) -> Result<T> {
    serde_json::from_slice(bytes).map_err(|e| Error::new("customer.odd_file", &[&name, &e]))
}

/// "#3CC3AF" as a number.
#[must_use]
pub fn colour(code: &str) -> Option<u32> {
    let digits = code.strip_prefix('#').filter(|d| d.len() == 6)?;
    u32::from_str_radix(digits, 16).ok()
}

/// What its parts are, by name.
type Parts = HashMap<String, Vec<u8>>;

fn read_folder(folder: &Path) -> Result<Parts> {
    let mut out = Parts::new();
    for name in PARTS {
        let path = folder.join(name);
        if path.is_file() {
            let bytes = std::fs::read(&path)
                .map_err(|e| Error::new("file.not_read", &[&path.display(), &e]))?;
            out.insert(name.to_owned(), bytes);
        }
    }
    Ok(out)
}

fn read_file(file: &Path) -> Result<Parts> {
    let wrong = |e: &dyn std::fmt::Display| Error::new("file.not_read", &[&file.display(), e]);
    let from = File::open(file).map_err(|e| wrong(&e))?;
    let mut zip = ZipArchive::new(BufReader::new(from)).map_err(|e| wrong(&e))?;
    let mut out = Parts::new();
    for name in PARTS {
        if let Ok(part) = zip.by_name(name) {
            let mut bytes = Vec::new();
            part.take(SIZE)
                .read_to_end(&mut bytes)
                .map_err(|e| wrong(&e))?;
            out.insert(name.to_owned(), bytes);
        }
    }
    Ok(out)
}

impl Customer {
    /// Reads a customer's folder, or the file that is made of it.
    ///
    /// # Errors
    /// When something in it cannot be used: whoever has written it is told what.
    pub fn open(path: &Path) -> Result<Self> {
        let parts = if path.is_dir() {
            read_folder(path)?
        } else {
            read_file(path)?
        };
        Self::of(&parts)
    }

    fn of(parts: &Parts) -> Result<Self> {
        let text = |name: &str| parts.get(name).map(|b| String::from_utf8_lossy(b));
        let about = text(ABOUT).ok_or_else(|| Error::new("customer.none", &[&ABOUT]))?;
        let mut out = Self::default();
        for (key, value) in lines(&about) {
            let place = match key.as_str() {
                "id" => &mut out.id,
                "name" => &mut out.name,
                "server" => &mut out.server,
                "fingerprint" => &mut out.fingerprint,
                "support" => &mut out.support,
                _ => return Err(Error::new("customer.odd_line", &[&ABOUT, &key])),
            };
            *place = value;
        }
        let small = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-';
        if !out.id.starts_with(|c: char| c.is_ascii_lowercase())
            || out.id.len() > 20
            || !out.id.chars().all(small)
            // that would be everybody's
            || out.id.starts_with("omegaq")
        {
            return Err(Error::new("customer.odd_id", &[&out.id]));
        }
        // it is the name of folders and files, too
        let fine = |c: char| c.is_alphanumeric() || " .-".contains(c);
        if out.name.is_empty()
            || out.name.chars().count() > 40
            || !out.name.chars().all(fine)
            || out.name.starts_with('.')
            || crate::files::file_name(&out.name) != out.name
        {
            return Err(Error::new("customer.odd_name", &[&out.name]));
        }
        out.texts = text(TEXTS).map(|t| lines(&t).collect()).unwrap_or_default();
        if let Some(bytes) = parts.get(COLOURS) {
            out.colours = json(COLOURS, bytes)?;
        }
        for (theme, all) in &out.colours {
            let odd = all.iter().find(|(_, code)| colour(code).is_none());
            if let Some((name, code)) = odd {
                let place = format!("{theme}, {name}");
                return Err(Error::new("customer.odd_colour", &[&place, code]));
            }
        }
        if let Some(bytes) = parts.get(SETTINGS_FILE) {
            out.settings = json(SETTINGS_FILE, bytes)?;
            out.settings.retain(|k, _| SETTINGS.contains(&k.as_str()));
        }
        out.project = parts.get(PROJECT).map(|b| json(PROJECT, b)).transpose()?;
        out.logo = parts.get(LOGO).cloned();
        if out
            .logo
            .as_ref()
            .is_some_and(|l| !l.starts_with(b"\x89PNG"))
        {
            return Err(Error::new("customer.odd_file", &[&LOGO, &"PNG?"]));
        }
        Ok(out)
    }

    /// Writes the file that goes beside the programs. `folder`: what [`Customer::open`] has read. Of the settings only
    /// those go in that a customer can choose.
    ///
    /// # Errors
    /// When it cannot be read or written.
    pub fn write(folder: &Path, to: &Path) -> Result<()> {
        let mut parts = read_folder(folder)?;
        let this = Self::of(&parts)?;
        if parts.contains_key(SETTINGS_FILE) {
            let settings = Value::Object(this.settings).to_string();
            parts.insert(SETTINGS_FILE.to_owned(), settings.into_bytes());
        }
        let wrong = |e: &dyn std::fmt::Display| Error::new("file.not_written", &[&to.display(), e]);
        let mut zip = ZipWriter::new(File::create(to).map_err(|e| wrong(&e))?);
        let packed = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
        for name in PARTS {
            if let Some(bytes) = parts.get(name) {
                zip.start_file(name, packed).map_err(|e| wrong(&e))?;
                zip.write_all(bytes).map_err(|e| wrong(&e))?;
            }
        }
        zip.finish().map_err(|e| wrong(&e))?;
        Ok(())
    }

    /// Whether a fingerprint is that of their server, however it was copied.
    #[must_use]
    pub fn knows(&self, fingerprint: &str) -> bool {
        let plain = |s: &str| {
            let digits = s.chars().filter(char::is_ascii_hexdigit);
            digits.collect::<String>().to_uppercase()
        };
        !self.fingerprint.is_empty() && plain(&self.fingerprint) == plain(fingerprint)
    }

    /// The colours that are not the usual ones: theme, name, and code.
    pub fn colours(&self) -> impl Iterator<Item = (&str, &str, &str)> {
        self.colours.iter().flat_map(|(theme, all)| {
            let all = all.iter();
            all.map(move |(name, code)| (theme.as_str(), name.as_str(), code.as_str()))
        })
    }

    /// One of them.
    #[must_use]
    pub fn colour(&self, theme: &str, name: &str) -> Option<u32> {
        colour(self.colours.get(theme)?.get(name)?)
    }

    /// The keys of its own texts.
    pub fn texts(&self) -> impl Iterator<Item = &str> {
        self.texts.keys().map(String::as_str)
    }

    /// A text of the program as this customer has it.
    #[must_use]
    pub fn text(&self, key: &str, usual: &str) -> String {
        if key.starts_with(OWN) {
            return usual.to_owned();
        }
        let own = self.texts.get(key);
        own.cloned().unwrap_or_else(|| {
            let named = usual.replace(EDITOR, &self.name);
            named.replace(PRODUCT, &self.name)
        })
    }

    /// Settings of a program with those of the customer below them: what somebody has chosen counts. One that the program
    /// cannot read is left out. `usual`: all settings as they are at first; `chosen`: the file of the person, if there is
    /// one.
    #[must_use]
    pub fn settings<T: serde::Serialize + serde::de::DeserializeOwned>(
        &self,
        usual: &T,
        chosen: Option<Value>,
    ) -> Option<T> {
        let Value::Object(mut all) = serde_json::to_value(usual).ok()? else {
            return None;
        };
        for (key, value) in &self.settings {
            let before = all.insert(key.clone(), value.clone());
            if serde_json::from_value::<T>(Value::Object(all.clone())).is_err() {
                match before {
                    Some(before) => all.insert(key.clone(), before),
                    None => all.remove(key),
                };
            }
        }
        if let Some(Value::Object(chosen)) = chosen {
            all.extend(chosen);
        }
        serde_json::from_value(Value::Object(all)).ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn of(parts: &[(&str, &str)]) -> Result<Customer> {
        let parts = parts
            .iter()
            .map(|(name, text)| ((*name).to_owned(), text.as_bytes().to_vec()));
        Customer::of(&parts.collect())
    }

    const PLAIN: &str = "# who\nid = acme-2\nname = Ácme Translate\nserver = t.acme.example\n";

    #[test]
    fn a_customer_is_read() {
        let one = of(&[
            (ABOUT, PLAIN),
            (TEXTS, "app.title = Translate!\nabout.made_with = Nobody\n"),
            (COLOURS, r##"{"dark":{"accent":"#112233"}}"##),
            (
                SETTINGS_FILE,
                r#"{"dark":false,"text_size":"no","name":"me"}"#,
            ),
            (PROJECT, r#"{"source":"en","whole":true}"#),
        ])
        .unwrap();
        assert_eq!(
            (one.id.as_str(), one.name.as_str()),
            ("acme-2", "Ácme Translate")
        );
        assert_eq!(one.colour("dark", "accent"), Some(0x11_22_33));
        assert_eq!(one.colour("light", "accent"), None);
        assert!(one.project.as_ref().is_some_and(|p| p.whole));

        let one = Customer {
            fingerprint: "ab:cd 12".into(),
            ..one
        };
        assert!(one.knows("ABCD 12") && !one.knows("ABCD 13"));
        assert!(!Customer::default().knows(""));

        // texts: their own; the name in the others; and where it comes from stays
        assert_eq!(one.text("app.title", "OmegaQ Editor"), "Translate!");
        assert_eq!(
            one.text("x", "OmegaQ Editor, or OmegaQ, reads .omegaq files"),
            "Ácme Translate, or Ácme Translate, reads .omegaq files"
        );
        assert_eq!(
            one.text("about.made_with", "Made with OmegaQ"),
            "Made with OmegaQ"
        );

        // settings: the person's before the customer's before the usual ones; none that is about a person
        let usual = serde_json::json!({"dark":true,"text_size":14.0,"name":"","ribbon":true});
        let now: Value = one.settings(&usual, None).unwrap();
        assert_eq!((&now["dark"], &now["name"]), (&false.into(), &"".into()));
        let chosen = serde_json::json!({"dark":true});
        let now: Value = one.settings(&usual, Some(chosen)).unwrap();
        assert_eq!(now["dark"], true);
    }

    #[test]
    fn what_a_program_cannot_read_is_left_out_of_the_settings() {
        #[derive(serde::Serialize, serde::Deserialize)]
        struct Own {
            dark: bool,
            text_size: f32,
        }
        let one = of(&[
            (ABOUT, PLAIN),
            (SETTINGS_FILE, r#"{"dark":false,"text_size":"no"}"#),
        ]);
        let usual = Own {
            dark: true,
            text_size: 14.,
        };
        let now = one.unwrap().settings(&usual, None).unwrap();
        assert!(!now.dark && (now.text_size - 14.).abs() < f32::EPSILON);
    }

    #[test]
    fn what_is_wrong_is_said() {
        let no = |parts: &[(&str, &str)]| of(parts).unwrap_err().key;
        assert_eq!(no(&[]), "customer.none");
        assert_eq!(no(&[(ABOUT, "id = a\nnme = B")]), "customer.odd_line");
        for id in ["", "Acme", "2a", "a b", "../a", "omegaq"] {
            let about = format!("id = {id}\nname = A");
            assert_eq!(no(&[(ABOUT, &about)]), "customer.odd_id", "{id}");
        }
        for name in ["", "a/b", "a\"b", "..", "a.", "CON", "$INSTDIR", "a & b"] {
            let about = format!("id = a\nname = {name}");
            assert_eq!(no(&[(ABOUT, &about)]), "customer.odd_name", "{name}");
        }
        let odd = r#"{"dark":{"accent":"red"}}"#;
        assert_eq!(no(&[(ABOUT, PLAIN), (COLOURS, odd)]), "customer.odd_colour");
        assert_eq!(no(&[(ABOUT, PLAIN), (PROJECT, "{")]), "customer.odd_file");
        assert_eq!(no(&[(ABOUT, PLAIN), (LOGO, "GIF")]), "customer.odd_file");
    }

    #[test]
    fn a_folder_becomes_a_file() {
        let folder = std::env::temp_dir().join(format!("omegaq-customer-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        for (name, text) in [
            (ABOUT, PLAIN),
            (
                SETTINGS_FILE,
                r#"{"dark":false,"name":"me","recent":["/secret"]}"#,
            ),
            ("notes.txt", "not for others"),
        ] {
            std::fs::write(folder.join(name), text).unwrap();
        }
        let file = folder.join(FILE);
        Customer::write(&folder, &file).unwrap();
        assert_eq!(
            Customer::open(&file).unwrap(),
            Customer::open(&folder).unwrap()
        );
        let parts = read_file(&file).unwrap();
        assert_eq!(parts[SETTINGS_FILE], br#"{"dark":false}"#);
        let zip = ZipArchive::new(File::open(&file).unwrap()).unwrap();
        assert_eq!(zip.len(), 2);
        std::fs::remove_dir_all(&folder).unwrap();
    }
}
