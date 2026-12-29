// SPDX-License-Identifier: GPL-3.0-or-later
//! Builds OmegaQ for people who have no Rust: the installer and the portable version for Windows, the archive for
//! Linux, and the server. Each has the licences of everything that is in it.
//!
//! `cargo run -p omegaq-pack --locked -- [--target TRIPLE] [--profile NAME] [--out FOLDER] [--customer FOLDER]`
//!
//! With `--customer customers/NAME` they have the name, logo, colours and server of a customer (docs/CUSTOMERS.md).
//!
//! `… -- key` makes the key that new versions are signed with, once. `… -- sign [--out FOLDER] [--version VERSION]
//! [--about FILE] [--customer FOLDER]` makes one file of the packages in a folder, which servers hand out. `… -- number --version VERSION`
//! writes the number of the next version everywhere.

mod brand;
mod notices;
mod numbers;
mod signing;

use std::{
    error::Error,
    fs,
    io::Write as _,
    path::{Path, PathBuf},
    process::Command,
};

use brand::Brand;
use serde_json::Value;
use zip::{CompressionMethod, ZipWriter, write::SimpleFileOptions};

type Result<T> = std::result::Result<T, Box<dyn Error>>;

const VERSION: &str = env!("CARGO_PKG_VERSION");
/// The programs that go out.
const PROGRAMS: [&str; 2] = ["omegaq-editor", "omegaq-cli"];
const SERVER: &str = "OmegaQ Server";

struct Wanted {
    target: String,
    profile: String,
    out: PathBuf,
    version: String,
    /// A file that says what is new.
    about: Option<PathBuf>,
    /// Whose packages these are.
    customer: Option<PathBuf>,
}

fn main() -> Result<()> {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    let what = match args.first() {
        Some(first) if !first.starts_with("--") => args.remove(0),
        _ => String::new(),
    };
    let wanted = wanted(args)?;
    match what.as_str() {
        "" => pack(&wanted),
        "key" => {
            let about = metadata(&wanted.target)?;
            let root = PathBuf::from(text(&about, "workspace_root"));
            signing::key(&root, &signing::key_file()?)
        }
        "sign" => {
            let about = wanted.about.as_ref().map(fs::read_to_string);
            let about = about.transpose()?.unwrap_or_default();
            let key = signing::key_file()?;
            let brand = Brand::new(wanted.customer.as_deref())?;
            let to = signing::sign(&wanted.out, &wanted.version, &about, &key, &brand)?;
            println!("Made {}", to.display());
            Ok(())
        }
        "number" => {
            let about = metadata(&wanted.target)?;
            numbers::set(
                &PathBuf::from(text(&about, "workspace_root")),
                &wanted.version,
            )
        }
        _ => Err(format!("unknown: {what}").into()),
    }
}

fn pack(wanted: &Wanted) -> Result<()> {
    let about = metadata(&wanted.target)?;
    let root = PathBuf::from(text(&about, "workspace_root"));
    let built = PathBuf::from(text(&about, "target_directory"))
        .join(&wanted.target)
        .join(if wanted.profile == "dev" {
            "debug"
        } else {
            &wanted.profile
        });
    let brand = Brand::new(wanted.customer.as_deref())?;
    brand.look(&root)?;
    let app = brand.app.as_str();
    let windows = wanted.target.contains("windows");
    let system = if windows { "windows" } else { "linux" };
    let folder = wanted.out.join(if brand.is_customer() {
        format!("{}-{system}", brand.id)
    } else {
        system.to_owned()
    });
    if folder.exists() {
        fs::remove_dir_all(&folder)?;
    }
    let files = folder.join(app);
    fs::create_dir_all(&files)?;
    let icons = brand.icons(&root, &std::path::absolute(folder.join("icons"))?)?;
    build(wanted, &brand, &icons.1)?;
    let here = root.join("crates/omegaq-pack/data");
    let how = fs::read_to_string(here.join(if windows {
        "how-windows.txt"
    } else {
        "how-linux.txt"
    }))?;
    let read_me = fs::read_to_string(here.join("read-me.txt"))?;
    let read_me = read_me.replace("{version}", VERSION);
    let read_me = read_me.replace("{made}", &made_with(&brand));
    let read_me = read_me.replace("{how}", how.trim());
    let read_me = read_me
        .replace("{app}", app)
        .replace("{data}", &data_folder(&brand));
    brand.write_customer(&files)?;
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
            files.join(format!("{app}.exe")),
        )?;
        fs::copy(built.join("omegaq.exe"), files.join("omegaq.exe"))?;
        for_windows(&folder, &files, &here, &icons.1, &wanted.out, &brand)?
    } else {
        for name in ["omegaq-editor", "omegaq"] {
            fs::copy(built.join(name), files.join(name))?;
        }
        for name in ["install.sh", "omegaq-editor.desktop", "omegaq.xml"] {
            let text = fs::read_to_string(here.join(name))?;
            let text = text.replace("{app}", app).replace("{id}", &brand.id);
            fs::write(files.join(name), text)?;
        }
        may_run(&files.join("install.sh"))?;
        fs::copy(&icons.0, files.join("omegaq-editor.png"))?;
        for_linux(&folder, app, &brand.stem, wanted)?
    };
    // a customer's server is the same as everybody's
    let server = if brand.is_customer() {
        Vec::new()
    } else {
        server(wanted, &about, &root, &built)?
    };
    for path in made.into_iter().chain(server) {
        let size = fs::metadata(&path)?.len() / 1_000_000;
        println!("Made {} ({size} MB)", path.display());
    }
    Ok(())
}

/// The server: a folder with one program.
fn server(wanted: &Wanted, about: &Value, root: &Path, built: &Path) -> Result<Vec<PathBuf>> {
    let windows = wanted.target.contains("windows");
    let folder = wanted.out.join(if windows {
        "windows-server"
    } else {
        "linux-server"
    });
    if folder.exists() {
        fs::remove_dir_all(&folder)?;
    }
    let files = folder.join(SERVER);
    fs::create_dir_all(&files)?;
    let program = if windows {
        "omegaq-server.exe"
    } else {
        "omegaq-server"
    };
    fs::copy(built.join(program), files.join(program))?;
    let read_me = fs::read_to_string(root.join("crates/omegaq-pack/data/read-me-server.txt"))?;
    for (name, text) in [
        ("READ ME FIRST.txt", read_me.replace("{version}", VERSION)),
        ("LICENSE.txt", fs::read_to_string(root.join("LICENSE"))?),
        (
            "THIRD-PARTY.txt",
            notices::all(about, root, &["omegaq-server"])?,
        ),
        (
            "HOSTING.md",
            fs::read_to_string(root.join("docs/HOSTING.md"))?,
        ),
    ] {
        let text = if windows { lines(&text) } else { text };
        fs::write(files.join(name), text)?;
    }
    if !windows {
        return for_linux(&folder, SERVER, "OmegaQ-Server", wanted);
    }
    let to = wanted
        .out
        .join(format!("OmegaQ-Server-{VERSION}-windows-x86_64.zip"));
    let mut zip = ZipWriter::new(fs::File::create(&to)?);
    pack_folder(&mut zip, &files, SERVER)?;
    zip.finish()?;
    Ok(vec![to])
}

fn wanted(args: Vec<String>) -> Result<Wanted> {
    let mut out = Wanted {
        target: host()?,
        profile: "release".into(),
        out: "dist".into(),
        version: VERSION.into(),
        about: None,
        customer: None,
    };
    let mut args = args.into_iter();
    while let Some(name) = args.next() {
        let value = args.next().ok_or_else(|| format!("{name} needs a value"))?;
        match name.as_str() {
            "--target" => out.target = value,
            "--profile" => out.profile = value,
            "--out" => out.out = value.into(),
            "--version" => out.version = value,
            "--about" => out.about = Some(value.into()),
            "--customer" => out.customer = Some(value.into()),
            _ => return Err(format!("unknown: {name}").into()),
        }
    }
    Ok(out)
}

/// Where the portable version keeps what is the person's (`files.rs` of the core).
fn data_folder(brand: &Brand) -> String {
    let own = if brand.is_customer() {
        &brand.id
    } else {
        "OmegaQ"
    };
    format!("{own} data")
}

/// A customer's program says what it is.
fn made_with(brand: &Brand) -> String {
    if brand.is_customer() {
        format!(
            "\nIt is made with OmegaQ. Its source: {}\n",
            env!("CARGO_PKG_REPOSITORY")
        )
    } else {
        String::new()
    }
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

fn build(wanted: &Wanted, brand: &Brand, icon: &Path) -> Result<()> {
    let mut cargo = Command::new(cargo());
    if brand.is_customer() {
        // what Windows shows of the program file itself; everything else is beside it
        cargo.env("OMEGAQ_NAME", &brand.app);
        cargo.env("OMEGAQ_ICON", icon);
    }
    cargo.args([
        "build",
        "--locked",
        "--profile",
        &wanted.profile,
        "--target",
        &wanted.target,
    ]);
    for program in PROGRAMS.into_iter().chain(["omegaq-server"]) {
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

fn packed() -> SimpleFileOptions {
    SimpleFileOptions::default().compression_method(CompressionMethod::Deflated)
}

fn pack_folder(zip: &mut ZipWriter<fs::File>, files: &Path, name: &str) -> Result<()> {
    let mut names: Vec<PathBuf> = fs::read_dir(files)?
        .map(|f| Ok(f?.path()))
        .collect::<Result<_>>()?;
    names.sort();
    for path in names {
        let file = path.file_name().unwrap_or_default().to_string_lossy();
        zip.start_file(format!("{name}/{file}"), packed())?;
        zip.write_all(&fs::read(&path)?)?;
    }
    Ok(())
}

fn for_windows(
    folder: &Path,
    files: &Path,
    data: &Path,
    icon: &Path,
    out: &Path,
    brand: &Brand,
) -> Result<Vec<PathBuf>> {
    let app = brand.app.as_str();
    let name = format!("{}-{VERSION}", brand.stem);
    let portable = out.join(format!("{name}-portable.zip"));
    let mut zip = ZipWriter::new(fs::File::create(&portable)?);
    pack_folder(&mut zip, files, app)?;
    zip.start_file(format!("{app}/portable.txt"), packed())?;
    let portable_text = fs::read_to_string(data.join("portable.txt"))?;
    let portable_text = portable_text.replace("{data}", &data_folder(brand));
    zip.write_all(lines(&portable_text).as_bytes())?;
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
    let icon = whole(icon)?;
    let sign = if cfg!(windows) { '/' } else { '-' };
    let mut command = Command::new(nsis);
    command.arg(format!("{sign}V2"));
    for (key, value) in [
        ("VERSION", VERSION.to_owned()),
        ("APP", app.to_owned()),
        ("CLASS", format!("{}.Project", brand.class())),
        ("SOURCE", whole(files)?.display().to_string()),
        ("ICON", icon.display().to_string()),
        ("OUT", setup.display().to_string()),
    ] {
        command.arg(format!("{sign}D{key}={value}"));
    }
    if brand.is_customer() {
        command.arg(format!("{sign}DCUSTOMER"));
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

fn for_linux(folder: &Path, app: &str, stem: &str, wanted: &Wanted) -> Result<Vec<PathBuf>> {
    let kind = wanted.target.split('-').next().unwrap_or_default();
    let to = wanted
        .out
        .join(format!("{stem}-{VERSION}-linux-{kind}.tar.gz"));
    run(Command::new("tar")
        .args(["--owner=0", "--group=0", "-czf"])
        .arg(std::path::absolute(&to)?)
        .arg("-C")
        .arg(folder)
        .arg(app))?;
    Ok(vec![to])
}
