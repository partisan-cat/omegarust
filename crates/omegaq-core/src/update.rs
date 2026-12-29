// SPDX-License-Identifier: GPL-3.0-or-later
//! The file with a new version of a program, for every kind of computer: `OmegaQ-Editor-0.7.0.omegaq-update`. A server
//! hands it out. Whoever makes the programs signs what is in it, and a program takes only what has that signature;
//! that is looked at in `omegaq-net`, and nothing here says that a file is genuine.

use std::{
    fs::File,
    io::{BufReader, Read, Write as _},
    path::Path,
};

use serde::{Deserialize, Serialize};
use zip::{CompressionMethod, ZipArchive, ZipWriter, write::SimpleFileOptions};

use crate::{Error, Result};

pub const ENDING: &str = "omegaq-update";
/// The program that these are for.
pub const EDITOR: &str = "omegaq-editor";
const LIST: &str = "release.json";
const SIGNATURE: &str = "release.sig";
/// The most bytes of the list.
const LIST_SIZE: u64 = 256 * 1024;
/// The most files, and the most bytes of one.
const FILES: usize = 20;
const FILE_SIZE: u64 = 1024 * 1024 * 1024;

/// How a package is put in the place of an old version.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum How {
    /// An installer that is run.
    #[default]
    Setup,
    /// The files of the program's folder, as a zip on Windows and a tar.gz elsewhere.
    Folder,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Package {
    /// "windows-x86_64", as Rust calls them.
    pub system: String,
    pub how: How,
    /// What the file is called.
    pub name: String,
    pub size: u64,
    pub sha256: String,
}

/// A version of a program.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Release {
    pub program: String,
    /// The `id` of the customer whose version it is. Empty: OmegaQ as it is.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub customer: String,
    /// "0.7.0".
    pub version: String,
    /// What is new, for people.
    pub about: String,
    pub packages: Vec<Package>,
}

/// A release as it was signed: byte for byte, since anything else has another signature.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Signed {
    pub release: String,
    /// In Base64.
    pub signature: String,
}

fn odd() -> Error {
    Error::new("update.not_one", &[])
}

/// "0.7.0" as numbers.
fn numbers(version: &str) -> Option<[u32; 3]> {
    let mut parts = version.split('.').map(|p| p.parse().ok());
    let out = [parts.next()??, parts.next()??, parts.next()??];
    parts.next().is_none().then_some(out)
}

/// Whether a version is newer than another one. One that is no version never is.
#[must_use]
pub fn is_newer(version: &str, than: &str) -> bool {
    match (numbers(version), numbers(than)) {
        (Some(a), Some(b)) => a > b,
        _ => false,
    }
}

/// What this computer is called in a release.
#[must_use]
pub fn system() -> String {
    format!("{}-{}", std::env::consts::OS, std::env::consts::ARCH)
}

/// A name that is only the name of a file.
fn is_plain(name: &str) -> bool {
    let fine = |c: char| c.is_ascii_alphanumeric() || " ._-()".contains(c);
    !name.is_empty() && name.len() <= 200 && !name.starts_with('.') && name.chars().all(fine)
}

impl Signed {
    /// What it says. It does not say whether that is genuine.
    ///
    /// # Errors
    /// When it is no release.
    pub fn read(&self) -> Result<Release> {
        let release: Release = serde_json::from_str(&self.release).map_err(|_| odd())?;
        let fine = numbers(&release.version).is_some()
            && release.program == EDITOR
            && (1..=FILES).contains(&release.packages.len())
            && release
                .packages
                .iter()
                .all(|p| is_plain(&p.name) && p.size <= FILE_SIZE);
        if fine { Ok(release) } else { Err(odd()) }
    }
}

impl Release {
    /// Whether it is for this program, and newer: what is made for one customer never takes the place of another one's.
    #[must_use]
    pub fn is_for(&self, customer: &str, version: &str) -> bool {
        self.customer == customer && is_newer(&self.version, version)
    }

    /// The package for a kind of computer.
    #[must_use]
    pub fn package(&self, system: &str, how: How) -> Option<(usize, &Package)> {
        let mut all = self.packages.iter().enumerate();
        all.find(|(_, p)| p.system == system && p.how == how)
    }
}

/// An update file, opened.
pub struct Update {
    pub signed: Signed,
    pub release: Release,
    zip: ZipArchive<BufReader<File>>,
}

impl Update {
    /// # Errors
    /// When it is not such a file.
    pub fn open(path: &Path) -> Result<Self> {
        let file =
            File::open(path).map_err(|e| Error::new("file.not_read", &[&path.display(), &e]))?;
        let mut zip = ZipArchive::new(BufReader::new(file)).map_err(|_| odd())?;
        let mut text = |name: &str| -> Result<String> {
            let part = zip.by_name(name).map_err(|_| odd())?;
            let mut out = String::new();
            part.take(LIST_SIZE)
                .read_to_string(&mut out)
                .map_err(|_| odd())?;
            Ok(out)
        };
        let signed = Signed {
            release: text(LIST)?,
            signature: text(SIGNATURE)?.trim().to_owned(),
        };
        let release = signed.read()?;
        Ok(Self {
            signed,
            release,
            zip,
        })
    }

    /// Writes one of its packages to a file.
    ///
    /// # Errors
    /// When it is not there or not as large as it says, or cannot be written.
    pub fn take(&mut self, package: usize, to: &Path) -> Result<()> {
        let wrong = |e: &dyn std::fmt::Display| Error::new("file.not_written", &[&to.display(), e]);
        let package = self.release.packages.get(package).ok_or_else(odd)?;
        let from = self.zip.by_name(&package.name).map_err(|_| odd())?;
        let mut file = File::create(to).map_err(|e| wrong(&e))?;
        // no more than that, whatever the archive becomes when it is unpacked
        let written = std::io::copy(&mut from.take(package.size + 1), &mut file);
        let written = written.map_err(|e| wrong(&e))?;
        file.sync_all().map_err(|e| wrong(&e))?;
        if written == package.size {
            Ok(())
        } else {
            Err(odd())
        }
    }
}

/// Unpacks a zip into a folder, which has to be there.
///
/// # Errors
/// When it is none, or names something outside the folder, or a file cannot be written.
pub fn unzip(file: &Path, to: &Path) -> Result<()> {
    let wrong = |e: &dyn std::fmt::Display| Error::new("file.not_written", &[&to.display(), e]);
    let from = File::open(file).map_err(|e| Error::new("file.not_read", &[&file.display(), &e]))?;
    let mut zip = ZipArchive::new(BufReader::new(from)).map_err(|_| odd())?;
    for i in 0..zip.len() {
        let mut one = zip.by_index(i).map_err(|e| wrong(&e))?;
        let path = to.join(one.enclosed_name().ok_or_else(odd)?);
        if one.is_dir() {
            std::fs::create_dir_all(&path).map_err(|e| wrong(&e))?;
            continue;
        }
        if let Some(folder) = path.parent() {
            std::fs::create_dir_all(folder).map_err(|e| wrong(&e))?;
        }
        let mut file = File::create(&path).map_err(|e| wrong(&e))?;
        std::io::copy(&mut one, &mut file).map_err(|e| wrong(&e))?;
    }
    Ok(())
}

/// Writes an update file. `folder`: where the packages are, by the names in the release.
///
/// # Errors
/// When a package cannot be read or the file cannot be written.
pub fn write(to: &Path, signed: &Signed, folder: &Path) -> Result<()> {
    let wrong = |e: &dyn std::fmt::Display| Error::new("file.not_written", &[&to.display(), e]);
    let mut zip = ZipWriter::new(File::create(to).map_err(|e| wrong(&e))?);
    let small = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
    for (name, text) in [(LIST, &signed.release), (SIGNATURE, &signed.signature)] {
        zip.start_file(name, small).map_err(|e| wrong(&e))?;
        zip.write_all(text.as_bytes()).map_err(|e| wrong(&e))?;
    }
    // they are packed already
    let as_is = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
    for package in signed.read()?.packages {
        let path = folder.join(&package.name);
        let mut from =
            File::open(&path).map_err(|e| Error::new("file.not_read", &[&path.display(), &e]))?;
        zip.start_file(&package.name, as_is)
            .map_err(|e| wrong(&e))?;
        std::io::copy(&mut from, &mut zip).map_err(|e| wrong(&e))?;
    }
    zip.finish().map_err(|e| wrong(&e))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn versions_are_compared_as_numbers() {
        assert!(is_newer("0.10.0", "0.9.9"));
        assert!(!is_newer("0.6.0", "0.6.0"));
        for odd in ["", "1", "1.2", "1.2.3.4", "1.2.x", "-1.0.0", "9.9.9-beta"] {
            assert!(!is_newer(odd, "0.0.1"), "{odd}");
        }
    }

    #[test]
    fn everybody_gets_their_own_version() {
        let of = |customer: &str| Release {
            customer: customer.into(),
            version: "0.7.0".into(),
            ..Release::default()
        };
        assert!(of("").is_for("", "0.6.0") && of("acme").is_for("acme", "0.6.0"));
        assert!(!of("acme").is_for("acme", "0.7.0"));
        for (release, program) in [("acme", ""), ("", "acme"), ("acme", "beta")] {
            assert!(!of(release).is_for(program, "0.6.0"));
        }
    }

    fn release(name: &str, size: u64) -> Signed {
        let release = Release {
            program: EDITOR.into(),
            version: "0.7.0".into(),
            packages: vec![Package {
                system: "linux-x86_64".into(),
                name: name.into(),
                size,
                ..Package::default()
            }],
            ..Release::default()
        };
        Signed {
            release: serde_json::to_string(&release).unwrap(),
            signature: "x".into(),
        }
    }

    #[test]
    fn a_file_is_written_and_read() {
        let folder = std::env::temp_dir().join(format!("omegaq-update-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("a.tar.gz"), b"program").unwrap();
        let (file, out) = (folder.join("x.omegaq-update"), folder.join("out"));
        let signed = release("a.tar.gz", 7);
        write(&file, &signed, &folder).unwrap();
        let mut update = Update::open(&file).unwrap();
        assert_eq!(update.signed, signed);
        assert!(update.release.package("linux-x86_64", How::Setup).is_some());
        assert!(
            update
                .release
                .package("linux-x86_64", How::Folder)
                .is_none()
        );
        update.take(0, &out).unwrap();
        assert_eq!(std::fs::read(&out).unwrap(), b"program");
        // it is larger or smaller than it says
        for size in [6, 8] {
            write(&file, &release("a.tar.gz", size), &folder).unwrap();
            assert!(Update::open(&file).unwrap().take(0, &out).is_err());
        }
        for name in ["../a", "a/b", "a\\b", "C:a", "", ".hidden"] {
            assert!(release(name, 7).read().is_err(), "{name}");
        }
        assert!(Update::open(&out).is_err());
        std::fs::remove_dir_all(&folder).unwrap();
    }
}
