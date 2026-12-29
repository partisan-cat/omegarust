// SPDX-License-Identifier: GPL-3.0-or-later
//! Servers for several customers on one Linux computer: each has a folder, an account and a service (systemd) of its
//! own, and is reached through Caddy, which has the certificates. `docs/HOSTING.md` says how such a computer is made.

use std::{
    fs,
    io::{Read as _, Write as _},
    net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream},
    path::{Path, PathBuf},
    process::Command,
    time::{Duration, Instant},
};

use omegaq_server::make_admin;

use crate::{FIRST, read, say_password, settings_of, text, write_settings};

type Done<T = ()> = Result<T, String>;

const VERSION: &str = env!("CARGO_PKG_VERSION");
/// The service of every customer: `%i` is the name.
const SERVICE: &str = include_str!("../data/omegaq@.service");
/// Where the servers answer Caddy, one after the other.
const PORTS: std::ops::Range<u16> = 18001..19000;
/// How long a server may take until it answers. One with a larger database is changed at its first start.
const PATIENCE: Duration = Duration::from_mins(2);
/// The folders of the data that an update leaves where they are.
const STAY: [&str; 2] = ["backups", "arriving"];

/// The computer. Everything is under `root`: "/", or a folder to try it in.
pub struct Host {
    root: PathBuf,
}

/// One of the customers.
struct Customer {
    name: String,
    folder: PathBuf,
}

impl Customer {
    fn data(&self) -> PathBuf {
        self.folder.join("data")
    }

    /// The program that this one uses: a link, so that each can have another version.
    fn program(&self) -> PathBuf {
        self.folder.join("program")
    }

    fn account(&self) -> String {
        format!("omegaq-{}", self.name)
    }

    fn service(&self) -> String {
        format!("omegaq@{}.service", self.name)
    }

    fn version(&self) -> Option<String> {
        let program = fs::read_link(self.program()).ok()?;
        Some(program.parent()?.file_name()?.to_str()?.to_owned())
    }

    /// What its settings say of an option.
    fn setting(&self, name: &str) -> Option<String> {
        let all = settings_of(&self.data()).ok()?;
        let mut all = all.iter().map(|a| a.to_string_lossy());
        all.find(|a| a.strip_prefix("--") == Some(name))?;
        all.next().map(Into::into)
    }

    fn port(&self) -> Option<u16> {
        let address: SocketAddr = self.setting("address")?.parse().ok()?;
        Some(address.port())
    }

    fn answers(&self) -> bool {
        self.state() != State::Silent
    }

    fn state(&self) -> State {
        let ask = |what: &str| self.port().and_then(|p| ask(p, what));
        let hello = ask("hello").unwrap_or_default();
        if !hello.contains(r#""program":"OmegaQ""#) {
            return State::Silent;
        }
        // versions that cannot say it yet just run
        match ask("well") {
            Some(said) if said.contains("\"server.unwell\"") => State::Unwell,
            Some(_) => State::Runs,
            None => State::Silent,
        }
    }

    /// Waits until it answers.
    fn is_there(&self) -> bool {
        let begin = Instant::now();
        while begin.elapsed() < PATIENCE {
            if self.answers() {
                return true;
            }
            std::thread::sleep(Duration::from_millis(300));
        }
        false
    }
}

/// How the server of a customer is.
#[derive(Clone, Copy, PartialEq, Eq)]
enum State {
    Runs,
    /// It runs, but somebody should look after it: its tab "Server" says why.
    Unwell,
    Silent,
}

impl State {
    fn said(self) -> String {
        match self {
            Self::Runs => text("answers", &[]),
            Self::Unwell => text("needs_a_look", &[]),
            Self::Silent => text("does_not_answer", &[]),
        }
    }
}

/// What a server on this computer answers, if there is one.
fn ask(port: u16, what: &str) -> Option<String> {
    let at = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
    let ask = || -> std::io::Result<String> {
        let mut to = TcpStream::connect_timeout(&at, Duration::from_secs(2))?;
        to.set_read_timeout(Some(Duration::from_secs(5)))?;
        let begin = format!("GET /api/v1/{what} HTTP/1.1");
        to.write_all(
            format!("{begin}\r\nHost: localhost\r\nConnection: close\r\n\r\n").as_bytes(),
        )?;
        let mut said = Vec::new();
        to.take(64 * 1024).read_to_end(&mut said)?;
        Ok(String::from_utf8_lossy(&said).into_owned())
    };
    ask().ok()
}

fn wrong(path: &Path) -> impl Fn(std::io::Error) -> String {
    move |e| text("wrong", &[&path.display(), &e])
}

fn write(path: &Path, what: &str) -> Done {
    if let Some(folder) = path.parent() {
        fs::create_dir_all(folder).map_err(wrong(folder))?;
    }
    fs::write(path, what).map_err(wrong(path))
}

fn mode(path: &Path, mode: u32) -> Done {
    use std::os::unix::fs::PermissionsExt as _;
    fs::set_permissions(path, fs::Permissions::from_mode(mode)).map_err(wrong(path))
}

/// Runs a command of the computer.
fn run(command: &str, args: &[&str]) -> Done {
    let done = Command::new(command).args(args).output();
    let done = done.map_err(|e| text("command", &[&command, &e]))?;
    if done.status.success() {
        return Ok(());
    }
    let said = String::from_utf8_lossy(&done.stderr).trim().to_owned();
    let whole = format!("{command} {}", args.join(" "));
    Err(text("command", &[&whole, &said]))
}

/// Copies a folder, without what an update leaves where it is.
fn copy(from: &Path, to: &Path) -> Done {
    fs::create_dir_all(to).map_err(wrong(to))?;
    mode(to, 0o700)?;
    for entry in fs::read_dir(from).map_err(wrong(from))? {
        let entry = entry.map_err(wrong(from))?;
        let (path, to) = (entry.path(), to.join(entry.file_name()));
        if STAY.iter().any(|s| entry.file_name() == *s) {
            continue;
        }
        if path.is_dir() {
            copy(&path, &to)?;
        } else {
            fs::copy(&path, &to).map_err(wrong(&path))?;
        }
    }
    Ok(())
}

impl Host {
    /// # Errors
    /// When the person may not change the computer, or it has no systemd.
    pub fn new(root: Option<PathBuf>) -> Done<Self> {
        let own = root.unwrap_or_else(|| "/".into());
        if own == Path::new("/") {
            let who = Command::new("id").arg("-u").output();
            if !who.is_ok_and(|w| w.stdout.trim_ascii() == b"0") {
                return Err(text("not_root", &[]));
            }
        }
        run("systemctl", &["--version"])?;
        Ok(Self { root: own })
    }

    fn at(&self, path: &str) -> PathBuf {
        self.root.join(path)
    }

    fn customers(&self) -> PathBuf {
        self.at("srv/omegaq/customers")
    }

    fn customer(&self, name: &str) -> Done<Customer> {
        let fine = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-';
        if !name.starts_with(|c: char| c.is_ascii_lowercase())
            || name.len() > 20
            || !name.chars().all(fine)
        {
            return Err(text("odd_customer", &[&name]));
        }
        Ok(Customer {
            name: name.to_owned(),
            folder: self.customers().join(name),
        })
    }

    fn there(&self, name: &str) -> Done<Customer> {
        let one = self.customer(name)?;
        if one.folder.is_dir() {
            Ok(one)
        } else {
            Err(text("no_customer", &[&name]))
        }
    }

    fn all(&self) -> Vec<Customer> {
        let there = fs::read_dir(self.customers()).into_iter().flatten();
        let mut names: Vec<_> = there
            .flatten()
            .filter_map(|e| e.file_name().into_string().ok())
            .collect();
        names.sort();
        names
            .iter()
            .filter_map(|n| self.customer(n).ok())
            .filter(|c| c.data().is_dir())
            .collect()
    }

    /// Puts this program among the ones of the computer, and gives its place.
    fn install(&self) -> Done<PathBuf> {
        let to = self.at("opt/omegaq").join(VERSION).join("omegaq-server");
        let own = std::env::current_exe().map_err(|e| e.to_string())?;
        if own.canonicalize().ok() == to.canonicalize().ok() && to.exists() {
            return Ok(to);
        }
        let folder = to.parent().unwrap_or(&self.root);
        fs::create_dir_all(folder).map_err(wrong(folder))?;
        // a program that runs cannot be written to, but another one can take its place
        let new = to.with_extension("new");
        fs::copy(&own, &new).map_err(wrong(&new))?;
        mode(&new, 0o755)?;
        fs::rename(&new, &to).map_err(wrong(&to))?;
        Ok(to)
    }

    fn services(&self) -> PathBuf {
        self.at("etc/systemd/system")
    }

    /// The service of all customers, and what this one needs besides.
    fn write_service(&self, one: &Customer) -> Done {
        let customers = self.customers().display().to_string();
        let service = SERVICE.replace("{customers}", &customers);
        write(&self.services().join("omegaq@.service"), &service)?;
        let own = self.services().join(format!("{}.d", one.service()));
        match one.setting("backups") {
            Some(folder) => write(
                &own.join("backups.conf"),
                // "%" means something there
                &format!(
                    "[Service]\nReadWritePaths=\"{}\"\n",
                    folder.replace('%', "%%")
                ),
            )?,
            None => {
                let _ = fs::remove_dir_all(&own);
            }
        }
        run("systemctl", &["daemon-reload"])
    }

    fn link(one: &Customer, program: &Path) -> Done {
        let new = one.folder.join("program.new");
        let _ = fs::remove_file(&new);
        std::os::unix::fs::symlink(program, &new).map_err(wrong(&new))?;
        fs::rename(&new, one.program()).map_err(wrong(&one.program()))
    }

    fn give(one: &Customer, path: &Path) -> Done {
        let who = format!("{0}:{0}", one.account());
        run("chown", &["-R", &who, &path.display().to_string()])
    }

    fn site(&self, one: &Customer) -> PathBuf {
        let sites = self.at("etc/caddy/sites");
        sites.join(format!("{}.caddy", one.name))
    }

    /// Tells Caddy about the customer. `false`: there is no Caddy here.
    fn publish(&self, one: &Customer, host: &str, port: u16) -> Done<bool> {
        let main = self.at("etc/caddy/Caddyfile");
        let Ok(says) = fs::read_to_string(&main) else {
            return Ok(false);
        };
        let site = format!("{host} {{\n\treverse_proxy 127.0.0.1:{port}\n}}\n");
        write(&self.site(one), &site)?;
        let import = "import sites/*.caddy";
        if !says.lines().any(|l| l.trim() == import) {
            write(&main, &format!("{}\n\n{import}\n", says.trim_end()))?;
        }
        run("systemctl", &["reload", "caddy"])?;
        Ok(true)
    }

    fn free_port(&self) -> Done<u16> {
        let taken: Vec<_> = self.all().iter().filter_map(Customer::port).collect();
        PORTS
            .filter(|p| !taken.contains(p))
            .find(|p| TcpListener::bind((Ipv4Addr::LOCALHOST, *p)).is_ok())
            .ok_or_else(|| text("no_port", &[]))
    }

    /// Sets up a customer: folder, account, settings, the first administrator, service, and the name in Caddy.
    /// `more`: options of the server, as they are typed.
    pub fn add(&self, name: &str, more: &[String]) -> Done {
        let one = self.customer(name)?;
        if one.folder.exists() {
            return Err(text("is_customer", &[&name]));
        }
        // nothing is written for something that could not start
        let (options, named, words) = read(more.iter().map(Into::into).collect())?;
        let host = options.names.first().cloned();
        let fine = |c: char| c.is_ascii_alphanumeric() || c == '.' || c == '-';
        let host = host.filter(|h| h.chars().all(fine));
        let host = host.ok_or_else(|| text("no_host", &[]))?;
        let own = ["--address", "--only-here", "--plain", "--behind-proxy"];
        if named || !words.is_empty() || more.iter().any(|m| own.contains(&m.as_str())) {
            return Err(text("not_for_customers", &[&own.join(", ")]));
        }
        let port = self.free_port()?;
        let made = self.make(&one, &host, port, more);
        let (password, published) = made.inspect_err(|_| {
            // half a customer is none
            let _ = self.stop(&one);
            let _ = fs::remove_dir_all(&one.folder);
            let _ = run("userdel", &[&one.account()]);
        })?;
        println!("{}", text("customer.runs", &[&name, &VERSION, &port]));
        println!("{}", text("customer.folder", &[&one.folder.display()]));
        if published {
            println!("{}", text("customer.address", &[&host]));
        } else {
            println!("{}", text("no_caddy", &[&host, &port]));
        }
        say_password(FIRST, &password);
        Ok(())
    }

    fn make(&self, one: &Customer, host: &str, port: u16, more: &[String]) -> Done<(String, bool)> {
        let program = self.install()?;
        let data = one.data();
        fs::create_dir_all(&data).map_err(wrong(&data))?;
        mode(&data, 0o700)?;
        Self::link(one, &program)?;
        let mut settings = vec!["--address".to_owned(), format!("127.0.0.1:{port}")];
        settings.extend(["--plain".into(), "--behind-proxy".into()]);
        settings.extend(more.iter().cloned());
        write_settings(&data, &settings)?;
        let password = make_admin(&data, FIRST).map_err(|e| e.to_string())?;

        let no_login = [
            "--system",
            "--no-create-home",
            "--shell",
            "/usr/sbin/nologin",
        ];
        let account = one.account();
        run(
            "useradd",
            &[&no_login[..], &["--user-group", &account]].concat(),
        )?;
        Self::give(one, &data)?;
        if let Some(folder) = one.setting("backups") {
            let folder = PathBuf::from(folder);
            if !folder.is_absolute() {
                return Err(text("not_whole", &[&folder.display()]));
            }
            fs::create_dir_all(&folder).map_err(wrong(&folder))?;
            Self::give(one, &folder)?;
        }
        self.write_service(one)?;
        run("systemctl", &["enable", "--now", &one.service()])?;
        if !one.is_there() {
            return Err(text("no_answer", &[&one.service()]));
        }
        Ok((password, self.publish(one, host, port)?))
    }

    /// The service ends and does not start again, and nobody reaches it.
    fn stop(&self, one: &Customer) -> Done {
        run("systemctl", &["disable", "--now", &one.service()])?;
        let own = self.services().join(format!("{}.d", one.service()));
        let _ = fs::remove_dir_all(own);
        if fs::remove_file(self.site(one)).is_ok() {
            run("systemctl", &["reload", "caddy"])?;
        }
        Ok(())
    }

    /// Takes a customer away. The folder is put aside: deleting it is for a person to decide.
    pub fn remove(&self, name: &str) -> Done {
        let one = self.there(name)?;
        self.stop(&one)?;
        let aside = self.at("srv/omegaq/removed");
        fs::create_dir_all(&aside).map_err(wrong(&aside))?;
        mode(&aside, 0o700)?;
        let to = (1..)
            .map(|n| aside.join(format!("{name}-{n}")))
            .find(|p| !p.exists())
            .unwrap_or_else(|| aside.join(name));
        fs::rename(&one.folder, &to).map_err(wrong(&to))?;
        // whoever gets the number of the account next must not get the files with it
        run("chown", &["-R", "root:root", &to.display().to_string()])?;
        run("userdel", &[&one.account()])?;
        println!("{}", text("customer.removed", &[&name, &to.display()]));
        Ok(())
    }

    /// Gives a customer the version of this program, and the old one back if the new one does not start.
    fn update_one(&self, one: &Customer, program: &Path) -> Done {
        let name = &one.name;
        let old = one.version().unwrap_or_default();
        if old == VERSION {
            println!("{}", text("customer.has", &[name, &VERSION]));
            return Ok(());
        }
        let before = fs::read_link(one.program()).map_err(wrong(&one.program()))?;
        let (data, kept) = (one.data(), one.folder.join("data.before"));
        // left over from one that was cut off: the data itself is what counts
        let _ = fs::remove_dir_all(&kept);
        run("systemctl", &["stop", &one.service()])?;
        let ready = copy(&data, &kept).and_then(|()| Self::link(one, program));
        let ready = ready.and_then(|()| self.write_service(one));
        let begun = ready.and_then(|()| run("systemctl", &["start", &one.service()]));
        let why = match begun {
            Ok(()) if one.is_there() => {
                let _ = fs::remove_dir_all(&kept);
                println!("{}", text("customer.updated", &[name, &old, &VERSION]));
                return Ok(());
            }
            Ok(()) => text("no_answer", &[&one.service()]),
            Err(e) => e,
        };
        let back = self.go_back(one, &before, &kept);
        Err(match back {
            Ok(()) => text("customer.back", &[name, &VERSION, &old, &why]),
            Err(e) => text("customer.stuck", &[name, &why, &e, &kept.display()]),
        })
    }

    fn go_back(&self, one: &Customer, before: &Path, kept: &Path) -> Done {
        // one that cannot be stopped does not run
        let _ = run("systemctl", &["stop", &one.service()]);
        let data = one.data();
        let failed = one.folder.join("data.failed");
        let _ = fs::remove_dir_all(&failed);
        if one.version().as_deref() == Some(VERSION) {
            fs::rename(&data, &failed).map_err(wrong(&data))?;
            fs::rename(kept, &data).map_err(wrong(kept))?;
            for name in STAY {
                let from = failed.join(name);
                if from.exists() {
                    fs::rename(&from, data.join(name)).map_err(wrong(&from))?;
                }
            }
            Self::give(one, &data)?;
            Self::link(one, before)?;
        }
        run("systemctl", &["start", &one.service()])?;
        if one.is_there() {
            Ok(())
        } else {
            Err(text("no_answer", &[&one.service()]))
        }
    }

    /// The same for one customer or all of them. After the first that does not work the others keep what they have.
    pub fn update(&self, name: Option<&str>) -> Done {
        let these = match name {
            Some(name) => vec![self.there(name)?],
            None => self.all(),
        };
        let program = self.install()?;
        for one in these {
            self.update_one(&one, &program)?;
        }
        Ok(())
    }

    /// Whether all servers are well; for a person, or for a program that looks every few minutes.
    ///
    /// # Errors
    /// Those that are not, and why.
    pub fn check(&self) -> Done {
        let all = self.all();
        let bad: Vec<String> = all
            .iter()
            .map(|one| (one, one.state()))
            .filter(|(_, state)| *state != State::Runs)
            .map(|(one, state)| format!("{}: {}", one.name, state.said()))
            .collect();
        if bad.is_empty() {
            println!("{}", text("all_well", &[&all.len()]));
            return Ok(());
        }
        Err(text("not_well", &[&bad.join("; ")]))
    }

    pub fn list(&self) {
        let all = self.all();
        if all.is_empty() {
            println!("{}", text("no_customers", &[]));
        }
        for one in all {
            let host = one.setting("name").unwrap_or_default();
            let version = one.version().unwrap_or_default();
            let state = one.state().said();
            println!("{:<20} {version:<8} {state:<16} {host}", one.name);
        }
    }
}
