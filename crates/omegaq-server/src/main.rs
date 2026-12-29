// SPDX-License-Identifier: GPL-3.0-or-later
//! `omegaq-server`: starts the server, makes the first administrator, and sets up servers for customers.

#[cfg(unix)]
mod hosting;
mod written;

use std::{
    ffi::OsString, fmt::Display, net::SocketAddr, path::Path, process::ExitCode, sync::LazyLock,
};

use omegaq_core::{files, message::Texts};
use omegaq_server::{
    Looked, Options, Running, Where, check_backup, has_people, make_admin, restore,
};

use written::{SETTINGS, settings_of, write_settings};

static TEXTS: LazyLock<Texts> = LazyLock::new(|| Texts::read(include_str!("../data/texts-en.txt")));

/// A text of the command.
fn text(key: &str, with: &[&dyn Display]) -> String {
    let with: Vec<String> = with.iter().map(ToString::to_string).collect();
    let with: Vec<&str> = with.iter().map(String::as_str).collect();
    TEXTS.get(key, &with)
}

/// The name of the first administrator.
const FIRST: &str = "admin";

fn main() -> ExitCode {
    match run(std::env::args_os().skip(1).collect()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("{}", text("error", &[&e]));
            ExitCode::FAILURE
        }
    }
}

/// "02:30", in minutes.
fn time(value: &str) -> Option<u32> {
    let (h, m) = value.split_once(':')?;
    let (h, m): (u32, u32) = (h.parse().ok()?, m.parse().ok()?);
    (h < 24 && m < 60).then_some(h * 60 + m)
}

/// The options, whether a folder for the data was named, and what else was said.
fn read(args: Vec<OsString>) -> Result<(Options, bool, Vec<String>), String> {
    let own = files::person_folder().unwrap_or_default().join("server");
    let mut options = Options::new(own);
    let mut plain = Vec::new();
    let (mut certificate, mut key, mut named) = (None, None, false);
    let mut args = args.into_iter();
    while let Some(arg) = args.next() {
        let name = arg.to_string_lossy().into_owned();
        let mut next = || {
            args.next()
                .ok_or_else(|| text("no_value", &[&name.as_str()]))
        };
        let odd = |value: &dyn Display| text("odd_value", &[&name.as_str(), value]);
        match name.as_str() {
            "--data" => (options.data, named) = (next()?.into(), true),
            "--backups" => options.backups = Where::Folder(next()?.into()),
            "--no-backups" => options.backups = Where::Nowhere,
            "--backup-at" => {
                let value = next()?.to_string_lossy().into_owned();
                options.backup_at = time(&value).ok_or_else(|| odd(&value))?;
            }
            "--keep" => {
                let value = next()?.to_string_lossy().into_owned();
                let keep = value.parse().ok().filter(|n| *n > 0);
                options.keep = keep.ok_or_else(|| odd(&value))?;
            }
            "--room" => {
                let value = next()?.to_string_lossy().into_owned();
                let gb: u32 = value.parse().map_err(|_| odd(&value))?;
                options.room = u64::from(gb) * 1024 * 1024 * 1024;
            }
            "--certificate" => certificate = Some(next()?.into()),
            "--key" => key = Some(next()?.into()),
            "--name" => options.names.push(next()?.to_string_lossy().into_owned()),
            "--address" => {
                let value = next()?.to_string_lossy().into_owned();
                options.address = value.parse().map_err(|_| odd(&value))?;
            }
            "--largest" => {
                let value = next()?.to_string_lossy().into_owned();
                let mb: u32 = value.parse().map_err(|_| odd(&value))?;
                options.largest = u64::from(mb) * 1024 * 1024;
            }
            "--only-here" => {
                options.address = SocketAddr::from(([127, 0, 0, 1], options.address.port()));
            }
            "--plain" => options.plain = true,
            "--behind-proxy" => options.behind_proxy = true,
            "help" | "--help" | "-h" | "/?" => plain.insert(0, "help".into()),
            _ if name.starts_with('-') => return Err(text("unknown", &[&name])),
            _ => plain.push(name),
        }
    }
    options.certificate = match (certificate, key) {
        (Some(c), Some(k)) => Some((c, k)),
        (None, None) => None,
        (Some(_), None) => return Err(text("no_value", &[&"--key"])),
        (None, Some(_)) => return Err(text("no_value", &[&"--certificate"])),
    };
    Ok((options, named, plain))
}

fn say_password(user: &str, password: &str) {
    println!("{}", text("admin", &[&user]));
    println!("{}", text("password", &[&password]));
    println!("{}", text("password.once", &[]));
}

fn say_backup(l: &Looked) {
    println!("{}", text("backup", &[&l.made, &l.files, &l.projects]));
}

/// The options of a server that starts: what is written in its folder, and then what was typed.
fn written(args: Vec<OsString>, options: Options) -> Result<Options, String> {
    let mut all = settings_of(&options.data)?;
    if all.is_empty() {
        return Ok(options);
    }
    all.extend(args);
    let data = options.data;
    // the folder is the one where they are written
    Ok(Options {
        data,
        ..read(all)?.0
    })
}

/// Sets up a server in a folder: its options, and the first administrator.
fn set_up(data: &Path, args: &[OsString]) -> Result<(), String> {
    if data.join(SETTINGS).exists() || has_people(data).unwrap_or(true) {
        return Err(text("is_set_up", &[&data.display()]));
    }
    let mut args = args.iter().map(|a| a.to_string_lossy().into_owned());
    let mut own = Vec::new();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "setup" => {}
            "--data" => {
                args.next();
            }
            _ => own.push(arg),
        }
    }
    let password = make_admin(data, FIRST).map_err(|e| e.to_string())?;
    write_settings(data, &own)?;
    println!("{}", text("set_up", &[&data.display()]));
    say_password(FIRST, &password);
    Ok(())
}

#[cfg(unix)]
fn customers(args: &[OsString]) -> Result<(), String> {
    let mut words: Vec<String> = args[1..]
        .iter()
        .map(|a| a.to_string_lossy().into_owned())
        .collect();
    // to try it, without being anybody special
    let root = words.iter().position(|w| w == "--root").and_then(|i| {
        let mut both = words.splice(i..(i + 2).min(words.len()), []);
        both.nth(1)
    });
    let host = hosting::Host::new(root.map(Into::into))?;
    let all: Vec<&str> = words.iter().map(String::as_str).collect();
    match all[..] {
        ["add", name, ..] if !name.starts_with('-') => host.add(name, &words[2..]),
        ["update", "--all"] => host.update(None),
        ["update", name] => host.update(Some(name)),
        ["remove", name] => host.remove(name),
        ["check"] => host.check(),
        ["list"] => {
            host.list();
            Ok(())
        }
        _ => Err(text("no_command", &[])),
    }
}

#[cfg(not(unix))]
fn customers(_: &[OsString]) -> Result<(), String> {
    Err(text("only_linux", &[]))
}

fn run(args: Vec<OsString>) -> Result<(), String> {
    if args.first().is_some_and(|a| a == "customer") {
        return customers(&args);
    }
    let typed = args.clone();
    let (options, named, plain) = read(args)?;
    let words: Vec<&str> = plain.iter().map(String::as_str).collect();
    match words[..] {
        ["help", ..] => println!("{}", include_str!("../data/usage-en.txt")),
        ["admin", user] => {
            let password = make_admin(&options.data, user).map_err(|e| e.to_string())?;
            say_password(user, &password);
        }
        ["start"] => start(&written(typed, options)?)?,
        ["setup"] if !named => return Err(text("no_new_folder", &[])),
        ["setup"] => set_up(&options.data, &typed)?,
        ["check-backup", from] => {
            let looked = check_backup(Path::new(from)).map_err(|e| e.to_string())?;
            say_backup(&looked);
            if !looked.wrong.is_empty() {
                return Err(text("backup.wrong", &[&looked.wrong.join(", ")]));
            }
            println!("{}", text("backup.good", &[]));
        }
        ["restore", _] if !named => return Err(text("no_new_folder", &[])),
        ["restore", from] => {
            let looked = restore(Path::new(from), &options.data).map_err(|e| e.to_string())?;
            say_backup(&looked);
            if !looked.wrong.is_empty() {
                println!("{}", text("backup.wrong", &[&looked.wrong.join(", ")]));
            }
            println!("{}", text("restored", &[&options.data.display()]));
        }
        [] => return Err(text("no_command", &[])),
        [other, ..] => return Err(text("unknown", &[&other])),
    }
    Ok(())
}

fn start(options: &Options) -> Result<(), String> {
    if !has_people(&options.data).map_err(|e| e.to_string())? {
        let password = make_admin(&options.data, FIRST).map_err(|e| e.to_string())?;
        println!("{}", text("first", &[]));
        say_password(FIRST, &password);
        println!();
    }
    let running = Running::start(options).map_err(|e| e.to_string())?;
    println!(
        "{}",
        text("runs", &[&running.address(), &options.data.display()])
    );
    match running.fingerprint() {
        Some(own) => println!("{}\n{own}", text("fingerprint", &[])),
        None if options.plain => println!("{}", text("plain", &[])),
        None => println!("{}", text("authority", &[])),
    }
    let at = format!(
        "{:02}:{:02}",
        options.backup_at / 60,
        options.backup_at % 60
    );
    match &options.backups {
        Where::Nowhere => println!("{}", text("backups.none", &[])),
        Where::Folder(own) => println!("{}", text("backups", &[&at, &own.display()])),
        Where::Beside => {
            let own = options.data.join("backups");
            println!("{}", text("backups", &[&at, &own.display()]));
            println!("{}", text("backups.beside", &[]));
        }
    }
    println!("{}", text("until", &[]));
    running.wait();
    running.stop();
    println!("{}", text("stopped", &[]));
    Ok(())
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::{TEXTS, Where, read};

    #[test]
    fn every_text_is_used_and_there() {
        let code = [
            include_str!("main.rs"),
            include_str!("hosting.rs"),
            include_str!("written.rs"),
        ]
        .concat();
        for key in TEXTS.keys() {
            assert!(code.contains(&format!("text(\"{key}\"")), "not used: {key}");
        }
        for part in code.split("text(\"").skip(1) {
            let key = part.split('"').next().unwrap();
            assert!(
                key == "{key}\\" || TEXTS.keys().any(|k| k == key),
                "no text: {key}"
            );
        }
    }

    #[test]
    fn options_are_read() {
        let of = |args: &str| read(args.split(' ').map(Into::into).collect());
        let (options, named, words) =
            of("start --address 10.0.0.1:9000 --only-here --name a.example").unwrap();
        assert!(!named);
        assert_eq!(options.address.to_string(), "127.0.0.1:9000");
        assert_eq!(options.names, ["a.example"]);
        assert_eq!(words, ["start"]);
        assert!(of("start --key k.pem").is_err());
        let (options, ..) =
            of("start --backups b --backup-at 23:15 --keep 3 --room 0 --data d").unwrap();
        assert_eq!(options.backups, Where::Folder("b".into()));
        assert_eq!((options.backup_at, options.keep), (23 * 60 + 15, 3));
        assert_eq!(options.room, 0);
        for odd in ["--backup-at 24:00", "--backup-at 5", "--keep 0", "--room x"] {
            assert!(of(&format!("start {odd}")).is_err(), "{odd}");
        }
        assert!(of("start --address nonsense").is_err());
        assert!(of("start --what").is_err());
        assert!(of("start --data").is_err());
    }
}
