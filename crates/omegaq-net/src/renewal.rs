// SPDX-License-Identifier: GPL-3.0-or-later
//! A newer version of a program takes the place of the one that runs. How depends on the way that one has come to the
//! computer.

use std::{
    ffi::OsStr,
    path::{Path, PathBuf},
    process::Command,
};

use omegaq_core::{
    Error, Result, files,
    update::{How, Release, system, unzip},
};

use crate::Server;

/// What a file that was replaced is called until the next start: Windows deletes no program that runs.
const OLD: &str = "omegaq-old";

/// How this program has come to this computer, and so how another one takes its place.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Place {
    /// With the installer, which knows the place.
    Installed,
    /// Somebody has unpacked it in this folder.
    Folder(PathBuf),
    /// With `install.sh`, in the person's own programs.
    Own,
    /// It was built here, or somebody else's program sees to it.
    Elsewhere,
}

impl Place {
    fn of(program: &Path, home: Option<&Path>, windows: bool) -> Self {
        let Some(folder) = program.parent() else {
            return Self::Elsewhere;
        };
        let has = |name: &str| folder.join(name).is_file();
        if windows && has("portable.txt") {
            Self::Folder(folder.to_owned())
        } else if windows && has("Uninstall.exe") {
            Self::Installed
        } else if !windows && has("install.sh") {
            Self::Folder(folder.to_owned())
        } else if !windows && home.is_some_and(|h| h.join(".local/bin") == folder) {
            Self::Own
        } else {
            Self::Elsewhere
        }
    }

    fn here() -> Self {
        let home = std::env::var_os("HOME").map(PathBuf::from);
        std::env::current_exe().map_or(Self::Elsewhere, |program| {
            Self::of(&program, home.as_deref(), cfg!(windows))
        })
    }

    fn how(&self) -> Option<How> {
        match self {
            Self::Installed => Some(How::Setup),
            Self::Folder(_) | Self::Own => Some(How::Folder),
            Self::Elsewhere => None,
        }
    }
}

/// Where versions wait until they are in their place.
fn waiting() -> Option<PathBuf> {
    Some(files::person_folder()?.join("newer version"))
}

/// Deletes what the last change of versions has left.
pub fn tidy() {
    if let Some(folder) = waiting() {
        let _ = std::fs::remove_dir_all(folder);
    }
    let program = std::env::current_exe().ok();
    let folder = program.as_deref().and_then(Path::parent);
    for entry in folder
        .and_then(|f| f.read_dir().ok())
        .into_iter()
        .flatten()
        .flatten()
    {
        if entry.path().extension() == Some(OsStr::new(OLD)) {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

fn odd(path: &Path, e: &std::io::Error) -> Error {
    Error::new("file.not_written", &[&path.display(), e])
}

/// Puts files in the place of those of the same names, and those back if one of them cannot be put there.
fn replace(from: &Path, to: &Path) -> Result<()> {
    let old = |path: &Path| {
        let mut name = path.as_os_str().to_owned();
        name.push(".");
        name.push(OLD);
        PathBuf::from(name)
    };
    let mut done: Vec<PathBuf> = Vec::new();
    let mut put = || -> Result<()> {
        let all = from.read_dir().map_err(|e| odd(from, &e))?;
        for entry in all {
            let entry = entry.map_err(|e| odd(from, &e))?;
            let path = to.join(entry.file_name());
            if path.exists() {
                std::fs::rename(&path, old(&path)).map_err(|e| odd(&path, &e))?;
            }
            done.push(path.clone());
            // it can be another disk
            std::fs::copy(entry.path(), &path).map_err(|e| odd(&path, &e))?;
        }
        Ok(())
    };
    let put = put();
    if put.is_err() {
        for path in done.iter().rev() {
            if old(path).exists() {
                let _ = std::fs::remove_file(path);
                let _ = std::fs::rename(old(path), path);
            }
        }
    }
    put
}

/// Runs a command that puts files somewhere.
fn run(command: &mut Command) -> Result<()> {
    let no = |e: &dyn std::fmt::Display| Error::new("update.not_there", &[e]);
    let done = command.output().map_err(|e| no(&e))?;
    if done.status.success() {
        Ok(())
    } else {
        Err(no(&String::from_utf8_lossy(&done.stderr).trim()))
    }
}

/// The only folder in a folder: that is how the packages are made.
fn only_folder(of: &Path) -> Result<PathBuf> {
    let all = of.read_dir().map_err(|e| odd(of, &e))?;
    let mut all = all.flatten().map(|e| e.path()).filter(|p| p.is_dir());
    all.next().ok_or_else(|| Error::new("update.not_one", &[]))
}

/// Puts a package in its place. What is given back is to be started when this program ends.
fn put(package: &Path, place: &Place, program: PathBuf, windows: bool) -> Result<Command> {
    if *place == Place::Installed {
        // it waits until this program has ended, and starts the new one
        let mut setup = Command::new(package);
        setup.args(["/S", "/UPDATE"]);
        return Ok(setup);
    }
    let inside = package.with_file_name("unpacked");
    std::fs::create_dir_all(&inside).map_err(|e| odd(&inside, &e))?;
    if windows {
        unzip(package, &inside)?;
    } else {
        run(Command::new("tar")
            .arg("-xzf")
            .arg(package)
            .arg("-C")
            .arg(&inside))?;
    }
    let files = only_folder(&inside)?;
    match place {
        Place::Folder(folder) => replace(&files, folder)?,
        _ => run(Command::new("sh").arg(files.join("install.sh")))?,
    }
    Ok(Command::new(program))
}

/// Whether a release has something for this program on this computer.
#[must_use]
pub fn fits(release: &Release) -> bool {
    let how = Place::here().how();
    how.is_some_and(|how| release.package(&system(), how).is_some())
}

/// Starts what [`renew`] gives back. This program ends right after it.
///
/// # Errors
/// When it does not start.
pub fn start(mut next: Command) -> Result<()> {
    let started = next.spawn();
    started
        .map(|_| ())
        .map_err(|e| Error::new("update.not_there", &[&e]))
}

/// Fetches a version and puts it in its place.
///
/// # Errors
/// When there is nothing for this computer, it is not genuine, or it cannot be put there. Then everything is as before.
pub fn renew(server: &Server, release: &Release) -> Result<Command> {
    let place = Place::here();
    let none = || Error::new("update.not_here", &[]);
    let how = place.how().ok_or_else(none)?;
    let (n, package) = release.package(&system(), how).ok_or_else(none)?;
    let folder = waiting().ok_or_else(none)?;
    std::fs::create_dir_all(&folder).map_err(|e| odd(&folder, &e))?;
    let file = folder.join(&package.name);
    server.fetch_package(release, n, &file)?;
    let program = std::env::current_exe().map_err(|e| odd(&folder, &e))?;
    put(&file, &place, program, cfg!(windows))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use std::fs;

    use super::{OLD, Place, put, replace};

    fn folder(name: &str) -> std::path::PathBuf {
        let folder = std::env::temp_dir().join(format!("omegaq-{name}-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        folder
    }

    #[test]
    fn a_program_knows_how_it_came() {
        let home = folder("place");
        let at = |file: &str| {
            let path = home.join(file);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(&path, "").unwrap();
        };
        let of = |program: &str, windows| Place::of(&home.join(program), Some(&home), windows);
        at("target/release/omegaq-editor");
        assert_eq!(of("target/release/omegaq-editor", true), Place::Elsewhere);
        assert_eq!(of("target/release/omegaq-editor", false), Place::Elsewhere);
        assert_eq!(of(".local/bin/omegaq-editor", false), Place::Own);
        at("setup/Uninstall.exe");
        assert_eq!(of("setup/x.exe", true), Place::Installed);
        at("own/portable.txt");
        at("own/install.sh");
        for windows in [true, false] {
            assert_eq!(of("own/x", windows), Place::Folder(home.join("own")));
        }
        fs::remove_dir_all(&home).unwrap();
    }

    #[test]
    fn files_take_the_place_of_the_old_ones_or_none_does() {
        let all = folder("replace");
        let (from, to) = (all.join("from"), all.join("to"));
        for f in [&from, &to] {
            fs::create_dir_all(f).unwrap();
        }
        fs::write(from.join("a"), "new").unwrap();
        fs::write(from.join("b"), "new").unwrap();
        fs::write(to.join("a"), "old").unwrap();
        fs::write(to.join("own"), "own").unwrap();
        replace(&from, &to).unwrap();
        let read = |name: &str| fs::read_to_string(to.join(name)).unwrap();
        assert_eq!(
            (read("a"), read("b"), read("own")),
            ("new".into(), "new".into(), "own".into())
        );
        assert_eq!(read(&format!("a.{OLD}")), "old");
        // a folder cannot be copied like a file: what was there is there again
        fs::write(from.join("a"), "newer").unwrap();
        fs::create_dir_all(from.join("c")).unwrap();
        assert!(replace(&from, &to).is_err());
        assert_eq!(read("a"), "new");
        fs::remove_dir_all(&all).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn a_package_for_linux_is_unpacked_into_its_folder() {
        let all = folder("package");
        let (made, to) = (all.join("made/OmegaQ Editor"), all.join("to"));
        for f in [&made, &to] {
            fs::create_dir_all(f).unwrap();
        }
        fs::write(made.join("omegaq-editor"), "new").unwrap();
        fs::write(to.join("omegaq-editor"), "old").unwrap();
        let package = all.join("x.tar.gz");
        let packed = std::process::Command::new("tar")
            .arg("-czf")
            .arg(&package)
            .arg("-C")
            .arg(all.join("made"))
            .arg("OmegaQ Editor")
            .status();
        assert!(packed.unwrap().success());
        let program = to.join("omegaq-editor");
        let next = put(&package, &Place::Folder(to), program.clone(), false).unwrap();
        assert_eq!(next.get_program(), program.as_os_str());
        assert_eq!(fs::read_to_string(&program).unwrap(), "new");
        fs::remove_dir_all(&all).unwrap();
    }
}
