// SPDX-License-Identifier: GPL-3.0-or-later
//! The signature of a new version. With the key of whoever makes the programs, the packages of a version become one file
//! that a server hands out, and only editors that know the other half of the key take it.

use std::{
    fs,
    io::{Read as _, Write as _},
    path::{Path, PathBuf},
};

use base64::{Engine, engine::general_purpose::STANDARD};
use omegaq_core::{
    files,
    update::{self, EDITOR, ENDING, How, Package, Release, Signed},
};
use ring::{
    rand::SystemRandom,
    signature::{Ed25519KeyPair, KeyPair as _},
};
use sha2::{Digest as _, Sha256};

use crate::{Result, brand::Brand};

/// Where the public halves are: every editor that is built from then on knows them.
const KEYS: &str = "crates/omegaq-net/data/release-keys.txt";

/// Where the secret half is: among the person's own files, and never in the folder with the source.
pub fn key_file() -> Result<PathBuf> {
    let own = files::person_folder().ok_or("there is no folder for a person's own files here")?;
    Ok(own.join("release.key"))
}

fn read(file: &Path) -> Result<Ed25519KeyPair> {
    let bytes = fs::read(file).map_err(|e| format!("{}: {e}", file.display()))?;
    let pair = Ed25519KeyPair::from_pkcs8(&bytes);
    Ok(pair.map_err(|e| format!("{} is not a key: {e}", file.display()))?)
}

fn write_secret(file: &Path, bytes: &[u8]) -> Result<()> {
    if let Some(folder) = file.parent() {
        fs::create_dir_all(folder)?;
    }
    let mut how = fs::OpenOptions::new();
    // never over another one
    how.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;
        how.mode(0o600);
    }
    let mut to = how.open(file)?;
    to.write_all(bytes)?;
    Ok(to.sync_all()?)
}

/// Makes a key if there is none, and sees to it that the programs know it. `root`: the folder with the source.
pub fn key(root: &Path, file: &Path) -> Result<()> {
    if !file.exists() {
        let made = Ed25519KeyPair::generate_pkcs8(&SystemRandom::new())
            .map_err(|_| "this computer has no random numbers")?;
        write_secret(file, made.as_ref())?;
        println!(
            "Made the key that new versions are signed with: {}",
            file.display()
        );
        println!(
            "KEEP A COPY of this file in a safe place, and give it to nobody. Whoever has it can"
        );
        println!("make updates that every OmegaQ takes; without it, nobody gets updates any more.");
    }
    let public = STANDARD.encode(read(file)?.public_key().as_ref());
    let path = root.join(KEYS);
    let known = fs::read_to_string(&path)?;
    if !known.lines().any(|l| l.trim() == public) {
        fs::write(&path, format!("{}\n{public}\n", known.trim_end()))?;
        println!("Wrote its public half in {KEYS}: commit that file.");
    }
    Ok(())
}

/// What a package is, by its name.
fn kind(name: &str, stem: &str, version: &str) -> Option<(String, How)> {
    let rest = name
        .strip_prefix(stem)?
        .strip_prefix('-')?
        .strip_prefix(version)?;
    match rest {
        "-setup.exe" => Some(("windows-x86_64".into(), How::Setup)),
        "-portable.zip" => Some(("windows-x86_64".into(), How::Folder)),
        _ => {
            let system = rest.strip_prefix('-')?.strip_suffix(".tar.gz")?;
            system
                .starts_with("linux-")
                .then(|| (system.to_owned(), How::Folder))
        }
    }
}

fn sum(path: &Path) -> Result<(u64, String)> {
    let mut from = fs::File::open(path)?;
    let (mut all, mut size, mut room) = (Sha256::new(), 0, vec![0; 1024 * 1024]);
    loop {
        let n = from.read(&mut room)?;
        if n == 0 {
            break;
        }
        all.update(&room[..n]);
        size += n as u64;
    }
    let sum = all.finalize().iter().map(|b| format!("{b:02x}")).collect();
    Ok((size, sum))
}

/// Makes the update file of all packages of a version that are in a folder.
pub fn sign(
    folder: &Path,
    version: &str,
    about: &str,
    key: &Path,
    brand: &Brand,
) -> Result<PathBuf> {
    let pair = read(key)?;
    let mut packages = Vec::new();
    for entry in fs::read_dir(folder)? {
        let entry = entry?;
        let name = entry.file_name().to_string_lossy().into_owned();
        if let Some((system, how)) = kind(&name, &brand.stem, version) {
            let (size, sha256) = sum(&entry.path())?;
            packages.push(Package {
                system,
                how,
                name,
                size,
                sha256,
            });
        }
    }
    if packages.is_empty() {
        return Err(format!("there is no package of {version} in {}", folder.display()).into());
    }
    packages.sort_by(|a, b| a.name.cmp(&b.name));
    let release = Release {
        program: EDITOR.into(),
        customer: brand.id.clone(),
        version: version.into(),
        about: about.trim().into(),
        packages,
    };
    let release = serde_json::to_string_pretty(&release)?;
    let signature = STANDARD.encode(pair.sign(release.as_bytes()));
    let to = folder.join(format!("{}-{version}.{ENDING}", brand.stem));
    let signed = Signed { release, signature };
    update::write(&to, &signed, folder).map_err(|e| e.to_string())?;
    Ok(to)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn a_version_is_signed_with_the_key() {
        let folder = std::env::temp_dir().join(format!("omegaq-sign-{}", std::process::id()));
        let keys = folder.join(KEYS);
        fs::create_dir_all(keys.parent().unwrap()).unwrap();
        fs::write(&keys, "# keys\n").unwrap();
        let secret = folder.join("own/release.key");
        key(&folder, &secret).unwrap();
        let made = fs::read(&secret).unwrap();
        // the same one again, and it is written once
        key(&folder, &secret).unwrap();
        assert_eq!(fs::read(&secret).unwrap(), made);
        let known = fs::read_to_string(&keys).unwrap();
        assert_eq!(known.lines().count(), 2);

        let brand = Brand::new(None).unwrap();
        assert!(sign(&folder, "0.7.0", "", &secret, &brand).is_err());
        for name in [
            "OmegaQ-Editor-0.7.0-setup.exe",
            "OmegaQ-Editor-0.7.0-portable.zip",
            "OmegaQ-Editor-0.7.0-linux-x86_64.tar.gz",
            "OmegaQ-Editor-0.6.0-setup.exe",
            "OmegaQ-Server-0.7.0-linux-x86_64.tar.gz",
            "acme-0.7.0-setup.exe",
        ] {
            fs::write(folder.join(name), name).unwrap();
        }
        let sign = |brand| sign(&folder, "0.7.0", "New.\n", &secret, brand).unwrap();
        let file = sign(&brand);
        // once more, with the file of the last time there
        assert_eq!(sign(&brand), file);
        let update = update::Update::open(&file).unwrap();
        assert_eq!(update.release.packages.len(), 3);
        assert_eq!(update.release.about, "New.");
        assert!(update.release.is_for("", "0.6.0"));
        // and a customer's are only theirs
        let own = folder.join("acme");
        fs::create_dir_all(&own).unwrap();
        fs::write(own.join("customer.txt"), "id = acme\nname = Acme\n").unwrap();
        let acme = update::Update::open(&sign(&Brand::new(Some(&own)).unwrap())).unwrap();
        assert_eq!(acme.release.packages.len(), 1);
        assert!(acme.release.is_for("acme", "0.6.0") && !acme.release.is_for("", "0.6.0"));
        let public = STANDARD.decode(known.lines().last().unwrap()).unwrap();
        let public = ring::signature::UnparsedPublicKey::new(&ring::signature::ED25519, public);
        let signature = STANDARD.decode(&update.signed.signature).unwrap();
        public
            .verify(update.signed.release.as_bytes(), &signature)
            .unwrap();
        fs::remove_dir_all(&folder).unwrap();
    }
}
