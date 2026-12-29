// SPDX-License-Identifier: GPL-3.0-or-later
//! Servers for several customers on one computer. The computer is a folder here, and `systemctl` and the other commands are
//! small scripts that do the same in it; the servers are real ones.
#![cfg(unix)]
#![allow(clippy::unwrap_used)]

use std::{
    fs,
    os::unix::fs::PermissionsExt as _,
    path::{Path, PathBuf},
    process::Command,
    sync::{Mutex, MutexGuard, PoisonError},
};

const SYSTEMCTL: &str = r#"#!/bin/sh
root="$(dirname "$0")/.."
echo "systemctl $*" >> "$root/said"
for name in "$@"; do :; done
name="${name#omegaq@}"; name="${name%.service}"
home="$root/srv/omegaq/customers/$name"
stop() {
    [ -s "$root/$name.pid" ] || return 0
    kill -INT "$(cat "$root/$name.pid")" 2>/dev/null
    while kill -0 "$(cat "$root/$name.pid")" 2>/dev/null; do sleep 0.1; done
    : > "$root/$name.pid"
}
start() {
    if [ -s "$root/fails" ] && readlink "$home/program" | grep -q "$(cat "$root/fails")"; then
        touch "$home/data/half"; echo "it fails" >&2; exit 1
    fi
    "$home/program" start --data "$home/data" >> "$root/$name.log" 2>&1 &
    echo $! > "$root/$name.pid"
}
case "$1" in
    enable | start) start ;;
    disable | stop) stop ;;
esac
"#;

/// One after the other: in truth they are different computers, and here they would take each other's ports.
static ONE: Mutex<()> = Mutex::new(());

struct Computer(PathBuf, #[allow(dead_code)] MutexGuard<'static, ()>);

impl Computer {
    fn new(name: &str) -> Self {
        let one = ONE.lock().unwrap_or_else(PoisonError::into_inner);
        let root = std::env::temp_dir().join(format!("omegaq-host-{name}-{}", std::process::id()));
        fs::create_dir_all(root.join("bin")).unwrap();
        fs::create_dir_all(root.join("etc/caddy")).unwrap();
        fs::write(
            root.join("etc/caddy/Caddyfile"),
            "{\n\temail me@example.com\n}\n",
        )
        .unwrap();
        let record = "#!/bin/sh\necho \"$(basename \"$0\") $*\" >> \"$(dirname \"$0\")/../said\"\n";
        for (name, script) in [
            ("systemctl", SYSTEMCTL),
            ("chown", record),
            ("useradd", record),
            ("userdel", record),
        ] {
            let path = root.join("bin").join(name);
            fs::write(&path, script).unwrap();
            fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
        }
        Self(root, one)
    }

    /// Whether it worked, and what it said.
    fn customer(&self, args: &[&str]) -> (bool, String) {
        let path = std::env::var("PATH").unwrap();
        let done = Command::new(env!("CARGO_BIN_EXE_omegaq-server"))
            .arg("customer")
            .args(args)
            .arg("--root")
            .arg(&self.0)
            .env("PATH", format!("{}/bin:{path}", self.0.display()))
            .output()
            .unwrap();
        let said = [done.stdout, done.stderr].concat();
        (done.status.success(), String::from_utf8(said).unwrap())
    }

    fn read(&self, path: &str) -> String {
        fs::read_to_string(self.0.join(path)).unwrap()
    }

    fn data(&self, name: &str) -> PathBuf {
        self.0.join("srv/omegaq/customers").join(name).join("data")
    }

    /// Versions for which the service does not start.
    fn fails(&self, which: &str) {
        fs::write(self.0.join("fails"), which).unwrap();
    }

    /// Who is there, each with its version and whether it runs.
    fn list(&self) -> Vec<String> {
        let said = self.customer(&["list"]).1;
        said.lines().map(str::to_owned).collect()
    }
}

impl Drop for Computer {
    fn drop(&mut self) {
        for entry in fs::read_dir(&self.0).unwrap().flatten() {
            if entry.path().extension().is_some_and(|e| e == "pid") {
                let pid = fs::read_to_string(entry.path()).unwrap();
                if !pid.trim().is_empty() {
                    let _ = Command::new("kill").arg(pid.trim()).status();
                }
            }
        }
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn mode(path: &Path) -> u32 {
    fs::metadata(path).unwrap().permissions().mode() & 0o777
}

const VERSION: &str = env!("CARGO_PKG_VERSION");

#[test]
fn a_customer_is_set_up_and_taken_away() {
    let c = Computer::new("life");
    let backups = c.0.join("other disk").display().to_string();
    let (fine, said) = c.customer(&[
        "add",
        "acme",
        "--name",
        "acme.example",
        "--backups",
        &backups,
        "--keep",
        "30",
    ]);
    assert!(fine, "{said}");
    assert!(said.contains("acme.example:443"), "{said}");
    assert!(said.contains("assword"), "{said}");

    let conf = c.read("srv/omegaq/customers/acme/data/server.conf");
    for line in ["plain", "behind-proxy", "keep = 30", "name = acme.example"] {
        assert!(conf.lines().any(|l| l == line), "{line}: {conf}");
    }
    assert!(!conf.contains("assword"));
    assert_eq!(mode(&c.data("acme")), 0o700);
    let main = c.read("etc/caddy/Caddyfile");
    assert!(main.ends_with("\n\nimport sites/*.caddy\n"), "{main}");
    let site = c.read("etc/caddy/sites/acme.caddy");
    assert!(
        site.starts_with("acme.example {\n\treverse_proxy 127.0.0.1:18"),
        "{site}"
    );
    let own = c.read("etc/systemd/system/omegaq@acme.service.d/backups.conf");
    assert!(own.contains(&backups), "{own}");
    let service = c.read("etc/systemd/system/omegaq@.service");
    assert!(!service.contains('{'), "{service}");

    // another one has a port of its own; the line in Caddy's file is there once
    let (fine, said) = c.customer(&["add", "beta", "--name", "beta.example"]);
    assert!(fine, "{said}");
    let port = |site: &str| site.split_once("127.0.0.1:").unwrap().1.to_owned();
    assert_ne!(port(&c.read("etc/caddy/sites/beta.caddy")), port(&site));
    let main = c.read("etc/caddy/Caddyfile");
    assert_eq!(main.matches("import").count(), 1);
    // not twice
    assert!(!c.customer(&["add", "beta", "--name", "beta.example"]).0);
    let list = c.list();
    assert_eq!(list.len(), 2, "{list:?}");
    let runs = |l: &String| l.contains(" runs ") && l.contains(VERSION);
    assert!(list.iter().all(runs), "{list:?}");

    let (fine, said) = c.customer(&["check"]);
    assert!(fine && said.contains("All is well. Servers: 2"), "{said}");

    // one that has no room on its disk, and one that has ended
    let (fine, said) = c.customer(&["add", "full", "--name", "x.example", "--room", "4000000"]);
    assert!(fine, "{said}");
    let (fine, said) = c.customer(&["check"]);
    assert!(
        !fine && said.contains("Error: full: needs a look."),
        "{said}"
    );
    let pid = c.read("full.pid");
    let _ = Command::new("kill").arg(pid.trim()).status();
    let gone = (0..50).any(|_| {
        std::thread::sleep(std::time::Duration::from_millis(100));
        c.list().iter().any(|l| l.contains(" does not answer "))
    });
    assert!(gone);
    let (fine, said) = c.customer(&["check"]);
    assert!(!fine && said.contains("full: does not answer"), "{said}");
    fs::write(c.0.join("full.pid"), "").unwrap();
    assert!(c.customer(&["remove", "full"]).0);

    let (fine, said) = c.customer(&["remove", "acme"]);
    assert!(fine, "{said}");
    assert!(
        c.0.join("srv/omegaq/removed/acme-1/data/server.db")
            .exists()
    );
    assert!(!c.0.join("etc/caddy/sites/acme.caddy").exists());
    assert_eq!(c.read("acme.pid"), "");
    assert_eq!(c.list().len(), 1);
    let said = c.read("said");
    for line in [
        "useradd --system",
        "userdel omegaq-acme",
        "chown -R root:root",
    ] {
        assert!(said.lines().any(|l| l.starts_with(line)), "{line}: {said}");
    }
}

#[test]
fn an_update_that_does_not_work_changes_nothing() {
    let c = Computer::new("update");
    for name in ["acme", "beta"] {
        let (fine, said) = c.customer(&["add", name, "--name", "x.example"]);
        assert!(fine, "{said}");
    }
    // the same program under an older number
    let programs = c.0.join("opt/omegaq");
    let old = programs.join("0.0.1/omegaq-server");
    fs::create_dir_all(old.parent().unwrap()).unwrap();
    fs::copy(programs.join(VERSION).join("omegaq-server"), &old).unwrap();
    for name in ["acme", "beta"] {
        let folder = c.0.join("srv/omegaq/customers").join(name);
        std::os::unix::fs::symlink(&old, folder.join("other")).unwrap();
        fs::rename(folder.join("other"), folder.join("program")).unwrap();
    }
    let all_run = |version: &str| {
        let list = c.list();
        let runs = |l: &String| l.contains(" runs ") && l.contains(version);
        assert!(list.len() == 2 && list.iter().all(runs), "{list:?}");
    };
    all_run("0.0.1");

    c.fails(VERSION);
    let (fine, said) = c.customer(&["update", "acme"]);
    assert!(
        !fine && said.contains("0.0.1") && said.contains("it fails"),
        "{said}"
    );
    // not what the new one has begun with
    assert!(!c.data("acme").join("half").exists());
    assert!(c.data("acme").join("server.db").exists());
    all_run("0.0.1");
    // the others are left alone then
    let (fine, said) = c.customer(&["update", "--all"]);
    assert!(!fine && !said.contains("beta"), "{said}");

    c.fails("");
    let (fine, said) = c.customer(&["update", "--all"]);
    assert!(fine, "{said}");
    all_run(VERSION);
    let left = c.data("acme").with_file_name("data.before");
    assert!(!left.exists());
    let (fine, said) = c.customer(&["update", "acme"]);
    assert!(fine && said.contains("already"), "{said}");
}

#[test]
fn half_a_customer_is_none() {
    let c = Computer::new("half");
    for odd in [
        &["add", "../x", "--name", "x.example"][..],
        &["add", "Acme", "--name", "x.example"],
        &["add", "acme"],
        &["add", "acme", "--name", "x.example { respond hello }"],
        &["add", "acme", "--name", "x.example", "--what"],
        &["add", "acme", "--name", "x.example", "--data", "/x"],
        &[
            "add",
            "acme",
            "--name",
            "x.example",
            "--address",
            "0.0.0.0:80",
        ],
        &["add", "acme", "--name", "x.example", "--backups", "there"],
        &["remove", "acme"],
        &["update", "acme"],
        &["update"],
        &[],
    ] {
        let (fine, said) = c.customer(odd);
        assert!(!fine && said.contains("Error"), "{odd:?}: {said}");
        assert!(!c.data("acme").exists(), "{odd:?}");
    }
    // the service does not start
    c.fails(".");
    let (fine, said) = c.customer(&["add", "acme", "--name", "x.example"]);
    assert!(!fine && said.contains("it fails"), "{said}");
    assert!(!c.data("acme").parent().unwrap().exists());
    c.fails("");
    let (fine, said) = c.customer(&["add", "acme", "--name", "x.example"]);
    assert!(fine, "{said}");
}

#[test]
fn a_server_reads_its_options_from_its_folder() {
    let folder = std::env::temp_dir().join(format!("omegaq-setup-{}", std::process::id()));
    let run = |args: &[&str]| {
        let done = Command::new(env!("CARGO_BIN_EXE_omegaq-server"))
            .args(args)
            .arg("--data")
            .arg(&folder)
            .output()
            .unwrap();
        let said = [done.stdout, done.stderr].concat();
        (done.status.success(), String::from_utf8(said).unwrap())
    };
    let (fine, said) = run(&["setup", "--only-here", "--keep", "3"]);
    assert!(fine && said.contains("assword"), "{said}");
    let conf = fs::read_to_string(folder.join("server.conf")).unwrap();
    assert!(conf.ends_with("only-here\nkeep = 3\n"), "{conf}");
    // not twice
    assert!(!run(&["setup"]).0);
    // a line that is no option keeps it from starting, and it says which
    fs::write(folder.join("server.conf"), "kep = 3\n").unwrap();
    let (fine, said) = run(&["start"]);
    assert!(!fine && said.contains("--kep"), "{said}");
    fs::remove_dir_all(&folder).unwrap();
}
