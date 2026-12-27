// SPDX-License-Identifier: GPL-3.0-or-later
//! Builds OmegaQ for people who have no Rust: the installer and the portable version for Windows, the archive for
//! Linux. Each has the licences of everything that is in it.
//!
//! `cargo run -p omegaq-pack --locked -- [--target TRIPLE] [--profile NAME] [--out FOLDER]`

mod notices;

use std::{
    error::Error,
    fs,
    io::Write as _,
    path::{Path, PathBuf},
    process::Command,
};

use serde_json::Value;
use zip::{CompressionMethod, ZipWriter, write::SimpleFileOptions};

type Result<T> = std::result::Result<T, Box<dyn Error>>;

const APP: &str = "OmegaQ Editor";
const VERSION: &str = env!("CARGO_PKG_VERSION");
/// The programs that go out.
const PROGRAMS: [&str; 2] = ["omegaq-editor", "omegaq-cli"];

struct Wanted {
    target: String,
    profile: String,
    out: PathBuf,
}

fn main() -> Result<()> {
    let wanted = wanted()?;
    let about = metadata(&wanted.target)?;
    let root = PathBuf::from(text(&about, "workspace_root"));
    let built = PathBuf::from(text(&about, "target_directory"))
        .join(&wanted.target)
        .join(if wanted.profile == "dev" {
            "debug"
        } else {
            &wanted.profile
        });
    build(&wanted)?;

    let windows = wanted.target.contains("windows");
    let folder = wanted.out.join(if windows { "windows" } else { "linux" });
    if folder.exists() {
        fs::remove_dir_all(&folder)?;
    }
    let files = folder.join(APP);
    fs::create_dir_all(&files)?;
    let here = root.join("crates/omegaq-pack/data");
    let how = fs::read_to_string(here.join(if windows {
        "how-windows.txt"
    } else {
        "how-linux.txt"
    }))?;
    let read_me = fs::read_to_string(here.join("read-me.txt"))?;
    let read_me = read_me.replace("{version}", VERSION);
    let read_me = read_me.replace("{how}", how.trim());
    let licence = fs::read_to_string(root.join("LICENSE"))?;
    let notices = notices::all(&about, &root, &PROGRAMS)?;
    for (name, text) in [
        ("READ ME FIRST.txt", &read_me),
        ("LICENSE.txt", &licence),
        ("THIRD-PARTY.txt", &notices),
    ] {
        fs::write(
            files.join(name),
            if windows { lines(text) } else { text.clone() },
        )?;
    }
    let made = if windows {
        fs::copy(
            built.join("omegaq-editor.exe"),
            files.join(format!("{APP}.exe")),
        )?;
        fs::copy(built.join("omegaq.exe"), files.join("omegaq.exe"))?;
        for_windows(&folder, &files, &here, &root, &wanted.out)?
    } else {
        for name in ["omegaq-editor", "omegaq"] {
            fs::copy(built.join(name), files.join(name))?;
        }
        for name in ["install.sh", "omegaq-editor.desktop", "omegaq.xml"] {
            fs::copy(here.join(name), files.join(name))?;
        }
        may_run(&files.join("install.sh"))?;
        let icon = root.join("crates/omegaq-editor/data/icon.png");
        fs::copy(icon, files.join("omegaq-editor.png"))?;
        for_linux(&folder, &wanted)?
    };
    for path in made {
        let size = fs::metadata(&path)?.len() / 1_000_000;
        println!("Made {} ({size} MB)", path.display());
    }
    Ok(())
}

fn wanted() -> Result<Wanted> {
    let mut out = Wanted {
        target: host()?,
        profile: "release".into(),
        out: "dist".into(),
    };
    let mut args = std::env::args().skip(1);
    while let Some(name) = args.next() {
        let value = args.next().ok_or_else(|| format!("{name} needs a value"))?;
        match name.as_str() {
            "--target" => out.target = value,
            "--profile" => out.profile = value,
            "--out" => out.out = value.into(),
            _ => return Err(format!("unknown: {name}").into()),
        }
    }
    Ok(out)
}

/// This computer's kind.
fn host() -> Result<String> {
    let said = Command::new("rustc").arg("-vV").output()?;
    let said = String::from_utf8(said.stdout)?;
    let host = said.lines().find_map(|l| l.strip_prefix("host: "));
    Ok(host.ok_or("rustc does not say its host")?.to_owned())
}

fn text<'a>(value: &'a Value, key: &str) -> &'a str {
    value[key].as_str().unwrap_or_default()
}

/// What cargo knows about the workspace and its libraries on that kind of computer.
fn metadata(target: &str) -> Result<Value> {
    let said = Command::new(cargo())
        .args([
            "metadata",
            "--format-version=1",
            "--locked",
            "--filter-platform",
            target,
        ])
        .output()?;
    if !said.status.success() {
        return Err(String::from_utf8_lossy(&said.stderr).into_owned().into());
    }
    Ok(serde_json::from_slice(&said.stdout)?)
}

fn cargo() -> std::ffi::OsString {
    std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into())
}

fn build(wanted: &Wanted) -> Result<()> {
    let mut cargo = Command::new(cargo());
    cargo.args([
        "build",
        "--locked",
        "--profile",
        &wanted.profile,
        "--target",
        &wanted.target,
    ]);
    for program in PROGRAMS {
        cargo.args(["-p", program]);
    }
    if wanted.target.ends_with("windows-msvc") {
        // with Microsoft's C library inside: not every computer has it
        cargo.env("RUSTFLAGS", "-C target-feature=+crt-static");
    }
    run(&mut cargo)
}

fn run(command: &mut Command) -> Result<()> {
    println!("{command:?}");
    let status = command.status()?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("{status}: {command:?}").into())
    }
}

/// Git on Windows does not know which files are programs.
#[cfg(unix)]
fn may_run(path: &Path) -> Result<()> {
    use std::os::unix::fs::PermissionsExt as _;
    Ok(fs::set_permissions(
        path,
        fs::Permissions::from_mode(0o755),
    )?)
}

#[cfg(not(unix))]
fn may_run(_: &Path) -> Result<()> {
    Ok(())
}

/// With the line ends of Windows.
fn lines(text: &str) -> String {
    text.replace("\r\n", "\n").replace('\n', "\r\n")
}

fn for_windows(
    folder: &Path,
    files: &Path,
    data: &Path,
    root: &Path,
    out: &Path,
) -> Result<Vec<PathBuf>> {
    let name = format!("OmegaQ-Editor-{VERSION}");
    let portable = out.join(format!("{name}-portable.zip"));
    let mut zip = ZipWriter::new(fs::File::create(&portable)?);
    let packed = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
    let mut names: Vec<PathBuf> = fs::read_dir(files)?
        .map(|f| Ok(f?.path()))
        .collect::<Result<_>>()?;
    names.sort();
    for path in names {
        let file = path.file_name().unwrap_or_default().to_string_lossy();
        zip.start_file(format!("{APP}/{file}"), packed)?;
        zip.write_all(&fs::read(&path)?)?;
    }
    zip.start_file(format!("{APP}/portable.txt"), packed)?;
    zip.write_all(lines(&fs::read_to_string(data.join("portable.txt"))?).as_bytes())?;
    zip.finish()?;
    let mut made = vec![portable];

    let Some(nsis) = nsis() else {
        println!(
            "NSIS (https://nsis.sourceforge.io) is not on this computer, so there is no installer."
        );
        return Ok(made);
    };
    let whole = |path: &Path| std::path::absolute(path);
    // built here first: half an installer never gets the name
    let setup = whole(folder)?.join("omegaq-installer.exe");
    let icon = whole(&root.join("crates/omegaq-editor/data/icon.ico"))?;
    let sign = if cfg!(windows) { '/' } else { '-' };
    let mut command = Command::new(nsis);
    command.arg(format!("{sign}V2"));
    for (key, value) in [
        ("VERSION", VERSION.to_owned()),
        ("SOURCE", whole(files)?.display().to_string()),
        ("ICON", icon.display().to_string()),
        ("OUT", setup.display().to_string()),
    ] {
        command.arg(format!("{sign}D{key}={value}"));
    }
    run(command.arg(whole(&data.join("windows.nsi"))?))?;
    let to = out.join(format!("{name}-setup.exe"));
    fs::copy(&setup, &to)?;
    fs::remove_file(&setup)?;
    made.push(to);
    Ok(made)
}

/// The program that makes installers.
fn nsis() -> Option<PathBuf> {
    let usual = [
        "makensis",
        "C:/Program Files (x86)/NSIS/makensis.exe",
        "C:/Program Files/NSIS/makensis.exe",
    ];
    let sign = if cfg!(windows) {
        "/VERSION"
    } else {
        "-VERSION"
    };
    let there = |path: &&str| Command::new(path).arg(sign).output().is_ok();
    usual.iter().find(|p| there(p)).map(PathBuf::from)
}

fn for_linux(folder: &Path, wanted: &Wanted) -> Result<Vec<PathBuf>> {
    let kind = wanted.target.split('-').next().unwrap_or_default();
    let to = wanted
        .out
        .join(format!("OmegaQ-Editor-{VERSION}-linux-{kind}.tar.gz"));
    run(Command::new("tar")
        .args(["--owner=0", "--group=0", "-czf"])
        .arg(std::path::absolute(&to)?)
        .arg("-C")
        .arg(folder)
        .arg(APP))?;
    Ok(vec![to])
}
