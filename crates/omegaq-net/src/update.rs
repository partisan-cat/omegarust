// SPDX-License-Identifier: GPL-3.0-or-later
//! New versions of the editor from a server. The server only passes them on: what counts is the signature of whoever
//! makes the programs, so that nobody who gets into a server gets into the computers of those who use it.

use std::{fs::File, io::Read as _, path::Path};

use base64::{Engine, engine::general_purpose::STANDARD};
use omegaq_core::{
    Error, Result, customer,
    update::{Package, Release, Signed, Update},
};
use ring::signature::{ED25519, UnparsedPublicKey};
use sha2::{Digest, Sha256};

use crate::Server;

/// The public halves of the keys that releases are signed with, one per line, in Base64. `omegaq-pack key` makes one.
/// As long as there is none, no update is genuine.
const KEYS: &str = include_str!("../data/release-keys.txt");

fn keys() -> Vec<Vec<u8>> {
    let lines = KEYS.lines().map(str::trim);
    lines
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .filter_map(|l| STANDARD.decode(l).ok())
        .collect()
}

/// Whether this program knows any key at all.
#[must_use]
pub fn takes_updates() -> bool {
    !keys().is_empty()
}

fn genuine_with(signed: &Signed, keys: &[Vec<u8>]) -> Result<Release> {
    let no = || Error::new("update.not_genuine", &[]);
    let signature = STANDARD.decode(&signed.signature).map_err(|_| no())?;
    let bytes = signed.release.as_bytes();
    let fits = |key: &Vec<u8>| {
        let key = UnparsedPublicKey::new(&ED25519, key);
        key.verify(bytes, &signature).is_ok()
    };
    if keys.iter().any(fits) {
        // nothing of it is read before
        signed.read()
    } else {
        Err(no())
    }
}

/// What a release says, if whoever makes the programs has signed it.
///
/// # Errors
/// When nobody has, or somebody else.
pub fn genuine(signed: &Signed) -> Result<Release> {
    if !takes_updates() {
        return Err(Error::new("update.no_key", &[]));
    }
    genuine_with(signed, &keys())
}

/// Whether a file is what the release says.
///
/// # Errors
/// When it is not, or cannot be read.
pub fn is_as_signed(package: &Package, file: &Path) -> Result<()> {
    let wrong = |e: std::io::Error| Error::new("file.not_read", &[&file.display(), &e]);
    let mut from = File::open(file).map_err(wrong)?;
    let (mut sum, mut size, mut room) = (Sha256::new(), 0_u64, vec![0; 1024 * 1024]);
    loop {
        let n = from.read(&mut room).map_err(wrong)?;
        if n == 0 {
            break;
        }
        sum.update(&room[..n]);
        size += n as u64;
    }
    let sum = sum.finalize();
    let same = package.sha256.len() == sum.len() * 2
        && (sum.iter().enumerate())
            .all(|(i, b)| package.sha256.get(i * 2..i * 2 + 2) == Some(&format!("{b:02x}")));
    if same && size == package.size {
        Ok(())
    } else {
        Err(Error::new("update.not_genuine", &[]))
    }
}

/// Reads an update file that somebody wants to put on a server. A wrong one is told here, and not by everybody's editor.
///
/// # Errors
/// When it is none, or not genuine, or this is a customer's program and it is for somebody else.
pub fn look_at(file: &Path) -> Result<Release> {
    let release = genuine(&Update::open(file)?.signed)?;
    let own = customer::id();
    // whoever makes all of them may use OmegaQ as it is, and puts them where they belong
    if own.is_empty() || release.customer == own {
        Ok(release)
    } else {
        Err(Error::new("update.for_others", &[]))
    }
}

impl Server {
    /// The version that the server hands out, if it does and it is genuine.
    ///
    /// # Errors
    /// When the server is away or says no, or it is not genuine.
    pub fn update(&self) -> Result<Option<Release>> {
        let signed: Option<Signed> = self.get("/update")?;
        signed.map(|s| genuine(&s)).transpose()
    }

    /// Fetches one of its packages. It is there only if it is the one that was signed.
    ///
    /// # Errors
    /// When the server is away or says no, or it is another file.
    pub fn fetch_package(&self, release: &Release, package: usize, to: &Path) -> Result<()> {
        let wanted = release.packages.get(package);
        let wanted = wanted.ok_or_else(|| Error::new("update.not_one", &[]))?;
        self.fetch_file(&format!("/update/{package}"), to)?;
        is_as_signed(wanted, to).inspect_err(|_| {
            let _ = std::fs::remove_file(to);
        })
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use omegaq_core::update::EDITOR;
    use ring::{
        rand::SystemRandom,
        signature::{Ed25519KeyPair, KeyPair as _},
    };

    use super::*;

    fn pair() -> Ed25519KeyPair {
        let made = Ed25519KeyPair::generate_pkcs8(&SystemRandom::new()).unwrap();
        Ed25519KeyPair::from_pkcs8(made.as_ref()).unwrap()
    }

    #[test]
    fn only_what_the_maker_has_signed_is_genuine() {
        let (own, other) = (pair(), pair());
        let release = Release {
            program: EDITOR.into(),
            version: "0.7.0".into(),
            packages: vec![Package {
                name: "a".into(),
                ..Package::default()
            }],
            ..Release::default()
        };
        let release = serde_json::to_string(&release).unwrap();
        let sign = |with: &Ed25519KeyPair| Signed {
            release: release.clone(),
            signature: STANDARD.encode(with.sign(release.as_bytes())),
        };
        let keys = [own.public_key().as_ref().to_vec()];
        assert_eq!(genuine_with(&sign(&own), &keys).unwrap().version, "0.7.0");
        let no = |s: &Signed, keys: &[Vec<u8>]| genuine_with(s, keys).unwrap_err().key;
        assert_eq!(no(&sign(&other), &keys), "update.not_genuine");
        assert_eq!(no(&sign(&own), &[]), "update.not_genuine");
        let mut changed = sign(&own);
        changed.release = changed.release.replace("0.7.0", "0.8.0");
        assert_eq!(no(&changed, &keys), "update.not_genuine");
        changed.signature.clear();
        assert_eq!(no(&changed, &keys), "update.not_genuine");
        // with the old key and the new one, while people change from one to the other
        let both = [
            other.public_key().as_ref().to_vec(),
            own.public_key().as_ref().to_vec(),
        ];
        assert!(genuine_with(&sign(&own), &both).is_ok());
    }

    #[test]
    fn a_package_is_the_one_that_was_signed() {
        let file = std::env::temp_dir().join(format!("omegaq-package-{}", std::process::id()));
        std::fs::write(&file, b"abc").unwrap();
        let mut package = Package {
            size: 3,
            sha256: "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad".into(),
            ..Package::default()
        };
        is_as_signed(&package, &file).unwrap();
        std::fs::write(&file, b"abd").unwrap();
        assert!(is_as_signed(&package, &file).is_err());
        package.sha256.clear();
        assert!(is_as_signed(&package, &file).is_err());
        std::fs::remove_file(&file).unwrap();
    }

    #[test]
    fn the_keys_of_this_program_can_be_read() {
        let lines = KEYS
            .lines()
            .filter(|l| !l.is_empty() && !l.starts_with('#'));
        assert_eq!(lines.count(), keys().len());
        assert!(keys().iter().all(|k| k.len() == 32));
    }
}
