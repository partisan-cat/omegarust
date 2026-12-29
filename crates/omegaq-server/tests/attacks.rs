// SPDX-License-Identifier: GPL-3.0-or-later
//! The probes of the audits of 28 October and 3 November 2026 (`attack-probes.py`, `attack-probes_b.py` of the Java
//! version), against this server. What a probe got through there must be refused here, and the server must go on.
//! Who reads and changes what is in `permissions.rs`.
#![allow(clippy::unwrap_used)]

mod common;

use std::{
    io::{Read, Write},
    net::{SocketAddr, TcpStream},
    time::{Duration, Instant},
};

use common::{PASSWORD, World, es, folder, key, options, project, sign_in, world};
use omegaq_core::{
    project::Project,
    wire::{Listed, Part, SignIn},
};
use omegaq_net::{Found, Place, Server, look};
use omegaq_server::{Options, Running, make_admin};
use serde_json::Value;

/// Sends bytes as they are, and gives what comes back; nothing if the server only ends the connection.
fn raw(to: SocketAddr, parts: &[&[u8]]) -> String {
    let mut stream = TcpStream::connect(to).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(60)))
        .unwrap();
    for part in parts {
        // the server may have had enough already
        if stream.write_all(part).is_err() {
            break;
        }
    }
    let mut out = Vec::new();
    let mut room = [0; 4096];
    while let Ok(n @ 1..) = stream.read(&mut room) {
        out.extend_from_slice(&room[..n]);
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// The status of an answer; 0: none.
fn status(answer: &str) -> u16 {
    let first = answer.split(' ').nth(1);
    first.and_then(|s| s.parse().ok()).unwrap_or_default()
}

fn request(line: &str, headers: &str, body: &[u8]) -> Vec<u8> {
    let head = format!(
        "{line} HTTP/1.1\r\nHost: x\r\nConnection: close\r\n{headers}Content-Length: {}\r\n\r\n",
        body.len()
    );
    [head.as_bytes(), body].concat()
}

fn sends(to: SocketAddr, line: &str, headers: &str, body: &[u8]) -> u16 {
    status(&raw(to, &[&request(line, headers, body)]))
}

fn bearer(token: &str) -> String {
    format!("Authorization: Bearer {token}\r\n")
}

const ME: &str = "GET /api/v1/me";
const SIGN_IN: &str = "POST /api/v1/sign-in";

/// The server is still there for everybody.
fn still_there(w: &World) {
    let begun = Instant::now();
    assert!(w.lin1.server.get::<Value>("/me").is_ok());
    sign_in(&w.place, "lin2", PASSWORD).unwrap();
    assert!(
        begun.elapsed() < Duration::from_secs(10),
        "{:?}",
        begun.elapsed()
    );
}

#[test]
fn tokens_that_are_none() {
    let w = world("tokens");
    let to = w.running.address();
    let good = w.lin1.server.token();
    assert_eq!(sends(to, ME, &bearer(good), b""), 200);
    let half = &good[..good.len() / 2];
    let upper = good.to_uppercase();
    for headers in [
        String::new(),
        bearer(""),
        bearer("x"),
        bearer(half),
        bearer(&format!("{good}x")),
        bearer(&upper),
        bearer("' OR 1=1 --"),
        bearer(&"A".repeat(20_000)),
        format!("Authorization: Basic {good}\r\n"),
        format!("Authorization: {good}\r\n"),
        format!("Cookie: token={good}\r\n"),
        format!(
            "X-Forwarded-For: 127.0.0.1\r\nX-User: admin1\r\n{}",
            bearer("x")
        ),
    ] {
        let headers_said: String = headers.chars().take(60).collect();
        assert_eq!(sends(to, ME, &headers, b""), 401, "{headers_said}");
    }
    // in the address it is no way in
    assert_eq!(sends(to, &format!("{ME}?token={good}"), "", b""), 401);
    // ten million characters are not read to the end
    let head = b"GET /api/v1/me HTTP/1.1\r\nHost: x\r\nAuthorization: Bearer ";
    let answer = raw(to, &[head, &vec![b'A'; 10_000_000], b"\r\n\r\n"]);
    assert!([0, 431].contains(&status(&answer)), "{answer}");
    still_there(&w);
}

#[test]
fn sign_ins_that_are_none() {
    let w = world("bodies");
    let to = w.running.address();
    let digits = format!("{{\"user\": {}}}", "9".repeat(900_000));
    let deep = "[".repeat(200_000);
    let deep_objects = "{\"a\":".repeat(100_000);
    for (name, body) in [
        ("deep", deep.as_bytes()),
        ("deep objects", deep_objects.as_bytes()),
        ("a number of 900,000 digits", digits.as_bytes()),
        ("nothing", b""),
        ("no JSON", b"user=admin1&password=x"),
        (
            "a broken escape",
            b"{\"user\": \"\\u12\", \"password\": \"\\uD800\"}",
        ),
        ("not UTF-8", b"{\"user\": \"\xff\xfe\"}"),
        ("a list", b"[1, 2, 3]"),
        (
            "other kinds",
            b"{\"user\": {\"$ne\": null}, \"password\": true}",
        ),
        ("nothing in it", b"{\"user\": null, \"password\": null}"),
    ] {
        assert_eq!(sends(to, SIGN_IN, "", body), 400, "{name}");
    }
    let large = format!("{{\"user\": \"{}\"}}", "a".repeat(1_200_000));
    assert_eq!(sends(to, SIGN_IN, "", large.as_bytes()), 413);
    // says that it is short, or gives no length at all
    let head = b"POST /api/v1/sign-in HTTP/1.1\r\nHost: x\r\nTransfer-Encoding: chunked\r\n\r\n";
    let chunk = [b"10000\r\n".as_slice(), &vec![b'a'; 0x10000], b"\r\n"].concat();
    let mut parts: Vec<&[u8]> = vec![head];
    parts.extend(std::iter::repeat_n(chunk.as_slice(), 20));
    assert_eq!(status(&raw(to, &parts)), 413);
    // a password of a million characters is not worked on
    let begun = Instant::now();
    let long = format!(
        "{{\"user\": \"admin1\", \"password\": \"{}\"}}",
        "a".repeat(1_000_000)
    );
    assert_eq!(sends(to, SIGN_IN, "", long.as_bytes()), 401);
    assert!(begun.elapsed() < Duration::from_secs(5));
    // an unknown name and a wrong password are told in the same words
    let of = |user: &str| {
        let body = format!("{{\"user\": \"{user}\", \"password\": \"x\"}}");
        let answer = raw(to, &[&request(SIGN_IN, "", body.as_bytes())]);
        answer.split_once("\r\n\r\n").unwrap().1.to_owned()
    };
    assert_eq!(of("admin1"), of("nobody"));
    still_there(&w);
}

#[test]
fn heads_without_end() {
    let w = world("heads");
    let to = w.running.address();
    // 200 MB in one line
    let part = vec![b'a'; 1_000_000];
    let mut parts: Vec<&[u8]> = vec![b"GET /api/v1/hello HTTP/1.1\r\nX-Long: "];
    parts.extend(std::iter::repeat_n(part.as_slice(), 200));
    let begun = Instant::now();
    let answer = raw(to, &parts);
    assert!([0, 431].contains(&status(&answer)));
    assert!(begun.elapsed() < Duration::from_secs(20));
    // 60 requests with 5,000 lines each
    let lines: String = (0..5000).map(|i| format!("X-{i}: a\r\n")).collect();
    let all: Vec<_> = (0..60)
        .map(|_| {
            let lines = lines.clone();
            std::thread::spawn(move || sends(to, "GET /api/v1/hello", &lines, b""))
        })
        .collect();
    for one in all {
        assert!([0, 431].contains(&one.join().unwrap()));
    }
    // two lengths, or a length and pieces: what a proxy could read in another way
    for odd in [
        "Content-Length: 5\r\nContent-Length: 6\r\n",
        "Content-Length: -1\r\n",
        "Transfer-Encoding: x\r\n",
    ] {
        let head = format!(
            "POST /api/v1/sign-in HTTP/1.1\r\nHost: x\r\nConnection: close\r\n{odd}\r\n{{}}"
        );
        let got = status(&raw(to, &[head.as_bytes()]));
        assert!([0, 400].contains(&got), "{odd}: {got}");
    }
    still_there(&w);
}

/// 40 requests that send a letter now and then: nobody else waits, and they end.
#[test]
fn slow_requests() {
    let w = world("slow");
    let to = w.running.address();
    let head = "POST /api/v1/sign-in HTTP/1.1\r\nHost: x\r\nConnection: close\r\nContent-Length: 1000\r\n\r\n";
    let mut slow: Vec<TcpStream> = (0..40)
        .map(|i| {
            let mut s = TcpStream::connect(to).unwrap();
            // half of them do not even end their head
            let part = if i % 2 == 0 { head } else { &head[..40] };
            s.write_all(part.as_bytes()).unwrap();
            s
        })
        .collect();
    still_there(&w);
    // the same with an account: it has 32 at a time, and the others have theirs
    let token = bearer(w.pm2.server.token());
    let head =
        format!("POST /api/v1/people HTTP/1.1\r\nHost: x\r\n{token}Content-Length: 1000\r\n\r\n");
    // some more than that: the question whether it is full takes a place itself
    let own: Vec<TcpStream> = (0..40)
        .map(|_| {
            let mut s = TcpStream::connect(to).unwrap();
            s.write_all(head.as_bytes()).unwrap();
            s
        })
        .collect();
    let begun = Instant::now();
    while sends(to, ME, &token, b"") != 429 {
        assert!(
            begun.elapsed() < Duration::from_secs(15),
            "the account has no limit"
        );
    }
    still_there(&w);
    let begun = Instant::now();
    for s in &mut slow {
        s.set_read_timeout(Some(Duration::from_secs(40))).unwrap();
        let mut said = Vec::new();
        let _ = s.read_to_end(&mut said);
        let got = status(&String::from_utf8_lossy(&said));
        assert!([0, 408].contains(&got), "{got}");
    }
    assert!(
        begun.elapsed() < Duration::from_secs(35),
        "{:?}",
        begun.elapsed()
    );
    drop(own);
}

/// 3,000 connections that say nothing: others still come in, and the silent ones are ended. A Mac lets a test open too
/// few.
#[cfg(not(target_os = "macos"))]
#[test]
fn silent_connections() {
    let w = world("silent");
    let to = w.running.address();
    let mut silent = Vec::new();
    for _ in 0..3000 {
        // this computer may allow this test fewer
        let Ok(s) = TcpStream::connect(to) else { break };
        silent.push(s);
    }
    assert!(silent.len() > 400, "{}", silent.len());
    // everybody else is at another address
    #[cfg(target_os = "linux")]
    {
        let of = |a: &str| {
            let socket = std::process::Command::new("curl")
                .args([
                    "-s",
                    "--noproxy",
                    "127.0.0.1",
                    "--max-time",
                    "5",
                    "--interface",
                    a,
                ])
                .arg(format!("http://{to}/api/v1/hello"))
                .output();
            socket.is_ok_and(|o| String::from_utf8_lossy(&o.stdout).contains("OmegaQ"))
        };
        assert!(of("127.0.0.2"));
    }
    // and those from the same address get in when the silent ones have ended
    let begun = Instant::now();
    while w.lin1.server.get::<Value>("/me").is_err() || sign_in(&w.place, "lin2", PASSWORD).is_err()
    {
        assert!(begun.elapsed() < Duration::from_secs(40));
        std::thread::sleep(Duration::from_millis(500));
    }
    still_there(&w);
}

/// Addresses that lead out of the folder, for somebody who may a lot and for somebody who may little.
#[test]
fn ways_out_of_the_folder() {
    let w = world("ways");
    let to = w.running.address();
    w.set_team(|t| t.assignments = vec![w.assignment(&w.lin1, Part::Translator, None, None)]);
    let secret =
        std::fs::read_to_string(w.folder.0.join("server/authority.key")).unwrap_or_default();
    let ways = [
        "/../../../etc/passwd",
        "/..%2f..%2f..%2fetc%2fpasswd",
        "/projects/../server.db",
        "/projects/..%2f..%2fserver.db/file",
        "/projects/%2e%2e/file",
        "/projects/1%00/file",
        "/projects/1.omegaq",
        "/projects/1/documents/..%2f..%2fserver.db/es-419",
        "/projects/1/documents/C:%5cWindows%5cwin.ini/es-419",
        "/projects/1/documents/1/..%2f..%2fetc",
        "/projects/-1/file",
        "/projects/99999999999999999999/file",
        "/projects/1;DROP TABLE people/file",
        "//etc/passwd",
        "/server.db",
        "/%",
    ];
    for who in [&w.admin, &w.lin1] {
        for way in ways {
            for place in ["", "/api/v1"] {
                let line = format!("GET {place}{way}");
                let answer = raw(to, &[&request(&line, &bearer(who.server.token()), b"")]);
                let got = status(&answer);
                assert!([400, 403, 404].contains(&got), "{line}: {got}");
                assert!(
                    !answer.contains("root:") && !answer.contains("SQLite"),
                    "{line}"
                );
                assert!(secret.is_empty() || !answer.contains(&secret));
                assert!(
                    !answer.contains(w.folder.0.to_str().unwrap()),
                    "{line} says where the server is"
                );
            }
        }
    }
    still_there(&w);
}

#[test]
fn many_passwords() {
    let w = world("many");
    let to = w.running.address();
    let try_one = |i: usize| {
        let body = serde_json::to_vec(&SignIn {
            user: format!("user{i}"),
            password: "guess".into(),
            device: String::new(),
        });
        sends(to, SIGN_IN, "", &body.unwrap())
    };
    let got: Vec<u16> = (0..40).map(try_one).collect();
    assert_eq!(got[..30], [401; 30]);
    assert_eq!(got[30..], [429; 10]);
    // even the right password waits then, but whoever is in stays in
    assert_eq!(key(sign_in(&w.place, "lin2", PASSWORD)), "server.wait");
    assert!(w.lin2.server.get::<Value>("/me").is_ok());
    // nobody comes from another address by saying so
    let body = b"{\"user\": \"lin2\", \"password\": \"x\"}";
    assert_eq!(
        sends(to, SIGN_IN, "X-Forwarded-For: 10.1.2.3\r\n", body),
        429
    );
}

/// Files that are no projects, or more than one.
#[test]
fn files_that_are_no_projects() {
    let w = world("files");
    let at = |name: &str| w.folder.0.join(name);
    let send = |name: &str| key(w.pm1.server.send_file::<Listed>("/projects", &at(name)));
    std::fs::write(at("empty"), b"").unwrap();
    std::fs::write(at("text"), "no project ".repeat(1000)).unwrap();
    std::fs::write(at("zip"), b"PK\x03\x04 and so on").unwrap();
    // begins like one
    project(&at("good"));
    let good = std::fs::read(at("good")).unwrap();
    std::fs::write(at("cut"), &good[..good.len() / 2]).unwrap();
    let mut odd = good.clone();
    for byte in odd.iter_mut().skip(5000).step_by(97) {
        *byte ^= 0x5a;
    }
    std::fs::write(at("odd"), odd).unwrap();
    for name in ["empty", "text", "zip", "cut", "odd"] {
        let said = send(name);
        assert!(
            ["project.not_one", "project.damaged", "server.failed"].contains(&said),
            "{name}: {said}"
        );
    }
    // a project with something more in it, which would work when the server opens it
    for (name, sql) in [
        (
            "trigger",
            "CREATE TRIGGER t AFTER INSERT ON history BEGIN DELETE FROM history; END;",
        ),
        ("view", "CREATE VIEW v AS SELECT * FROM people;"),
        ("table", "CREATE TABLE more (a);"),
        ("column", "ALTER TABLE people ADD COLUMN more;"),
        (
            "made column",
            "ALTER TABLE people ADD COLUMN more AS (hex(name));",
        ),
        ("search table", "CREATE VIRTUAL TABLE f USING fts5(a);"),
    ] {
        std::fs::copy(at("good"), at("more")).unwrap();
        let db = rusqlite::Connection::open(at("more")).unwrap();
        db.execute_batch(sql).unwrap();
        drop(db);
        assert_eq!(send("more"), "project.not_one", "{name}");
    }
    // paths of the computer that it came from are forgotten here: they could name anything
    let db = rusqlite::Connection::open(at("good")).unwrap();
    db.execute_batch(
        "INSERT INTO memories (language, path, writes) SELECT id, '/etc/passwd', 1 FROM languages WHERE NOT source; \
         UPDATE project SET value = '../../evil' || char(7) WHERE key = 'name';",
    )
    .unwrap();
    drop(db);
    let listed: Listed = w.pm1.server.send_file("/projects", &at("good")).unwrap();
    assert_eq!(listed.name, "../../evil", "a name is only a name");
    let path = format!("/projects/{}/file", listed.id);
    w.pm1.server.fetch_file(&path, &at("copy")).unwrap();
    let p = Project::open(&at("copy"), "x").unwrap();
    assert!(p.memories(&es()).unwrap().is_empty());
    // nothing of all this is left
    let left = std::fs::read_dir(at("server/arriving")).unwrap().count();
    assert_eq!(left, 0);
    still_there(&w);
}

#[test]
fn files_that_are_too_large_or_never_end() {
    let folder = folder("large");
    let options = Options {
        largest: 100_000,
        ..options(&folder.0)
    };
    let given = make_admin(&options.data, "admin1").unwrap();
    let running = Running::start(&options).unwrap();
    let to = running.address();
    let place = Place {
        address: format!("http://{to}"),
        authority: None,
    };
    let admin = common::first_time(&place, "admin1", &given);
    let token = bearer(admin.server.token());
    assert_eq!(
        sends(to, "POST /api/v1/projects", &token, &vec![0; 200_000]),
        413
    );
    // the connection ends in the middle
    let head = format!(
        "POST /api/v1/projects HTTP/1.1\r\nHost: x\r\n{token}Content-Length: 90000\r\n\r\n"
    );
    let mut s = TcpStream::connect(to).unwrap();
    s.write_all(head.as_bytes()).unwrap();
    s.write_all(&[0; 50_000]).unwrap();
    drop(s);
    // without an account nothing is written at all
    assert_eq!(
        sends(to, "POST /api/v1/projects", "", &vec![0; 50_000]),
        401
    );
    std::thread::sleep(Duration::from_millis(500));
    let left = std::fs::read_dir(options.data.join("arriving"))
        .unwrap()
        .count();
    assert_eq!(left, 0);
}

/// The certificate: what is accepted once is this server, and nobody else is taken for it.
#[test]
fn only_the_server_that_was_accepted() {
    let folder = folder("tls");
    let first = Options {
        plain: false,
        ..options(&folder.0)
    };
    let given = make_admin(&first.data, "admin1").unwrap();
    let running = Running::start(&first).unwrap();
    let address = running.address();
    let Found(place) = look(&address.to_string()).unwrap();
    assert_eq!(place.fingerprint(), running.fingerprint());
    let who = common::first_time(&place, "admin1", &given);
    // by a name as well as by an address
    let named = Place {
        address: format!("https://localhost:{}", address.port()),
        ..place.clone()
    };
    let by_name = Server::new(named, who.server.token()).unwrap();
    assert!(by_name.get::<Value>("/me").is_ok());
    // it starts again and is the same
    running.stop();
    let again = Options {
        address,
        ..first.clone()
    };
    let running = Running::start(&again).unwrap();
    assert!(who.server.get::<Value>("/me").is_ok());
    running.stop();
    // another one in its place: nothing is sent to it, not even who asks
    let other = Options {
        data: folder.0.join("other"),
        ..again
    };
    let running = Running::start(&other).unwrap();
    assert_eq!(key(who.server.get::<Value>("/me")), "server.other");
    assert_eq!(key(sign_in(&place, "admin1", PASSWORD)), "server.other");
    running.stop();
    // a certificate that nobody knows, and that the server does not call its own
    let made = rcgen::generate_simple_self_signed(["localhost".to_owned()]).unwrap();
    let (cert, key_file) = (folder.0.join("c.pem"), folder.0.join("k.pem"));
    std::fs::write(&cert, made.cert.pem()).unwrap();
    std::fs::write(&key_file, made.signing_key.serialize_pem()).unwrap();
    let strange = Options {
        certificate: Some((cert, key_file)),
        ..other
    };
    let running = Running::start(&strange).unwrap();
    let typed = format!("localhost:{}", running.address().port());
    assert_eq!(key(look(&typed)), "server.not_trusted");
    // nobody at all, and no server of ours
    running.stop();
    assert_eq!(key(look(&typed)), "server.away");
    // without HTTPS only this computer
    let open = Options {
        address: "0.0.0.0:0".parse().unwrap(),
        plain: true,
        ..first
    };
    assert_eq!(key(Running::start(&open)), "server.plain");
}
