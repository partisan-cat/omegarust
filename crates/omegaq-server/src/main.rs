// SPDX-License-Identifier: GPL-3.0-or-later
//! `omegaq-server`: starts the server, and makes the first administrator.

use std::{ffi::OsString, fmt::Display, net::SocketAddr, process::ExitCode, sync::LazyLock};

use omegaq_core::{files, message::Texts};
use omegaq_server::{Options, Running, has_people, make_admin};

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

/// The options, and what else was said.
fn read(args: Vec<OsString>) -> Result<(Options, Vec<String>), String> {
    let own = files::person_folder().unwrap_or_default().join("server");
    let mut options = Options::new(own);
    let mut plain = Vec::new();
    let (mut certificate, mut key) = (None, None);
    let mut args = args.into_iter();
    while let Some(arg) = args.next() {
        let name = arg.to_string_lossy().into_owned();
        let mut next = || {
            args.next()
                .ok_or_else(|| text("no_value", &[&name.as_str()]))
        };
        let odd = |value: &dyn Display| text("odd_value", &[&name.as_str(), value]);
        match name.as_str() {
            "--data" => options.data = next()?.into(),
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
    Ok((options, plain))
}

fn say_password(user: &str, password: &str) {
    println!("{}", text("admin", &[&user]));
    println!("{}", text("password", &[&password]));
    println!("{}", text("password.once", &[]));
}

fn run(args: Vec<OsString>) -> Result<(), String> {
    let (options, plain) = read(args)?;
    let words: Vec<&str> = plain.iter().map(String::as_str).collect();
    match words[..] {
        ["help", ..] => println!("{}", include_str!("../data/usage-en.txt")),
        ["admin", user] => {
            let password = make_admin(&options.data, user).map_err(|e| e.to_string())?;
            say_password(user, &password);
        }
        ["start"] => start(&options)?,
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
    println!("{}", text("until", &[]));
    running.wait();
    running.stop();
    println!("{}", text("stopped", &[]));
    Ok(())
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::{TEXTS, read};

    #[test]
    fn every_text_is_used_and_there() {
        let code = include_str!("main.rs");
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
        let (options, words) =
            of("start --address 10.0.0.1:9000 --only-here --name a.example").unwrap();
        assert_eq!(options.address.to_string(), "127.0.0.1:9000");
        assert_eq!(options.names, ["a.example"]);
        assert_eq!(words, ["start"]);
        assert!(of("start --key k.pem").is_err());
        assert!(of("start --address nonsense").is_err());
        assert!(of("start --what").is_err());
        assert!(of("start --data").is_err());
    }
}
