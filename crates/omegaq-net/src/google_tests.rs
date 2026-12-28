// SPDX-License-Identifier: GPL-3.0-or-later
//! Signing in and query sheets, with a stand-in for Google: it answers as Google's documentation says that Google does.
#![allow(clippy::unwrap_used)]

use std::{
    collections::VecDeque,
    net::TcpStream,
    sync::{Arc, Mutex, MutexGuard, atomic::AtomicBool},
    time::Duration,
};

use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use sha2::{Digest as _, Sha256};

use super::*;
use crate::{
    cloud::{Account, Client, needs_sign_in},
    sign_in::SignIn,
    stand_in::{Asking, asked, decoded, format_of, open, serve, value},
};

const EXCEL_FILE: &[u8] = include_bytes!("../../omegaq-core/tests/data/queries.xlsx");
const CSV_FILE: &[u8] =
    b"ID,Question,Answer,Status\nmenu.start,Noun or verb?,Verb,Closed\nshop.a,Who speaks?,,Open\n";

/// What the stand-in has and was asked.
#[derive(Default)]
struct There {
    version: u32,
    bytes: Vec<u8>,
    mime: &'static str,
    /// Of the sign-in that is going on.
    challenge: String,
    /// Tokens that it accepts.
    tokens: Vec<String>,
    refresh_ends: bool,
    /// Answers that come before the real ones, for addresses that have the text.
    before: VecDeque<(&'static str, u16, &'static str)>,
    asked: Vec<String>,
    changes: Vec<Value>,
    /// Somebody writes in it each time that it is read, so many times.
    others: u32,
}

struct StandIn {
    base: String,
    there: Arc<Mutex<There>>,
}

impl There {
    fn answer(&mut self, asking: &Asking, base: &str) -> (u16, String, Vec<u8>) {
        let (line, token, body) = (
            asking.line.as_str(),
            asking.header("authorization"),
            &asking.body[..],
        );
        let plain = |code: u16, v: Value| (code, String::new(), v.to_string().into_bytes());
        if let Some(at) = self.before.iter().position(|(has, ..)| line.contains(has)) {
            let (_, code, said) = self.before.remove(at).unwrap();
            return (code, String::new(), said.as_bytes().to_vec());
        }
        if line.starts_with("POST /token") {
            let body = String::from_utf8(body.to_vec()).unwrap();
            let of = |k: &str| {
                let all = body.split('&').filter_map(|p| p.split_once('='));
                all.filter(|(key, _)| *key == k)
                    .map(|(_, v)| decoded(v))
                    .next()
            };
            assert_eq!(of("client_id").unwrap(), "me.apps");
            let first = of("grant_type").unwrap() == "authorization_code";
            if first {
                assert_eq!(of("code").unwrap(), "the/code");
                let digest = Sha256::digest(of("code_verifier").unwrap().as_bytes());
                assert_eq!(URL_SAFE_NO_PAD.encode(digest), self.challenge);
            } else if self.refresh_ends {
                return plain(400, json!({"error": "invalid_grant"}));
            } else {
                assert_eq!(of("refresh_token").unwrap(), "again");
            }
            let new = format!("token{}", self.tokens.len());
            self.tokens = vec![String::new(); self.tokens.len()];
            self.tokens.push(new.clone());
            let mut out = json!({"access_token": new, "expires_in": 3599, "token_type": "Bearer"});
            if first {
                out["refresh_token"] = "again".into();
            }
            return plain(200, out);
        }
        if !self
            .tokens
            .iter()
            .any(|t| !t.is_empty() && token == format!("Bearer {t}"))
        {
            return plain(
                401,
                json!({"error": {"code": 401, "status": "UNAUTHENTICATED"}}),
            );
        }
        if line.starts_with("GET /drive/about") {
            return plain(
                200,
                json!({"user": {"displayName": "Ana", "emailAddress": "ana@example.com"}}),
            );
        }
        if line.starts_with("PATCH /upload/files/one?uploadType=resumable") {
            return (200, format!("Location: {base}/put?id=7\r\n"), vec![]);
        }
        if line.starts_with("PUT /put?id=7") {
            self.bytes = body.to_vec();
            self.version += 1;
            return plain(200, json!({}));
        }
        if line.starts_with("POST /sheets/one:batchUpdate") {
            self.changes.push(serde_json::from_slice(body).unwrap());
            self.version += 1;
            return plain(200, json!({}));
        }
        if line.starts_with("GET /sheets/one?") {
            let tab = |id: i64, title: &str| {
                json!({"properties": {"sheetId": id, "title": title, "sheetType": "GRID",
                "gridProperties": {"rowCount": 1000}}})
            };
            let grid = read_with_pictures(&PathBuf::from("a.xlsx"), &self.bytes)
                .unwrap()
                .0;
            let names = grid.sheets.iter().zip(100..);
            let mut all: Vec<Value> = names.map(|(s, id)| tab(id, &s.name)).collect();
            all.insert(
                0,
                json!({"properties": {"sheetId": 5, "title": "Chart", "sheetType": "OBJECT"}}),
            );
            return plain(200, json!({ "sheets": all }));
        }
        if line.starts_with("GET /drive/files/one/export?mimeType=application%2Fvnd.openxml")
            || line.starts_with("GET /drive/files/one?alt=media")
        {
            let bytes = self.bytes.clone();
            if self.others > 0 {
                self.others -= 1;
                self.version += 1;
            }
            return (200, String::new(), bytes);
        }
        if line.starts_with("GET /drive/files/one?fields") {
            let name = if self.mime == SHEET {
                "Queries of all"
            } else {
                "queries.csv"
            };
            return plain(
                200,
                json!({"name": name, "mimeType": self.mime, "version": self.version.to_string()}),
            );
        }
        plain(
            404,
            json!({"error": {"code": 404, "message": "File not found"}}),
        )
    }
}

impl StandIn {
    fn new(bytes: &[u8], mime: &'static str) -> Self {
        let there = Arc::new(Mutex::new(There {
            bytes: bytes.to_vec(),
            mime,
            ..There::default()
        }));
        let state = Arc::clone(&there);
        let base = serve(move |asking, base| {
            let mut there = state.lock().unwrap();
            there.asked.push(asking.line.clone());
            there.answer(asking, base)
        });
        Self { base, there }
    }

    fn places(&self) -> Places {
        let at = |p: &str| format!("{}/{p}", self.base);
        Places {
            drive: at("drive"),
            upload: at("upload"),
            sheets: at("sheets"),
        }
    }

    fn there(&self) -> MutexGuard<'_, There> {
        self.there.lock().unwrap()
    }

    /// Somebody who has signed in before.
    fn google(&self) -> Google {
        let kept = br#"{"client":"me.apps","refresh":"again"}"#;
        self.here(Account::from_kept(Service::Google, &client(), kept).unwrap())
    }

    fn here(&self, account: Account) -> Google {
        let Account::Google(mut google) = account else {
            unreachable!()
        };
        google.keys.place = format!("{}/token", self.base);
        google.places = self.places();
        google
    }

    fn sign_in(&self) -> SignIn {
        let mut out = SignIn::begin(Service::Google, &client()).unwrap();
        out.place = Some(format!("{}/token", self.base));
        out
    }
}

fn client() -> Client {
    let file = br#"{"installed":{"client_id":"me.apps","client_secret":"x y"}}"#;
    Client::read("a.json", file).unwrap()
}

fn cloud(id: &str, name: &str) -> Cloud {
    Cloud {
        service: Service::Google,
        id: id.into(),
        name: name.into(),
        link: String::new(),
    }
}

#[test]
fn registrations() {
    assert_eq!(client().client_secret, "x y");
    let wrong = |b: &[u8]| Client::read("a.json", b).unwrap_err().key;
    assert_eq!(wrong(br#"{"web":{"client_id":"me"}}"#), "google.web_client");
    assert_eq!(wrong(b"hello"), "google.no_client");
    assert_eq!(
        wrong(br#"{"installed":{"client_id":""}}"#),
        "google.no_client"
    );
    assert!(
        Account::from_kept(
            Service::Google,
            &client(),
            br#"{"client":"other","refresh":"again"}"#
        )
        .is_none()
    );
    assert!(Account::from_kept(Service::Google, &client(), b"").is_none());
}

#[test]
fn signing_in() {
    let stand_in = StandIn::new(CSV_FILE, CSV);
    let sign_in = stand_in.sign_in();
    let address = sign_in.address(None, None);
    assert_eq!(value(&address, "scope"), SCOPE);
    assert_eq!(value(&address, "trigger_onepick"), "true");
    assert!(value(&address, "mimetypes").starts_with(SHEET));
    let one = sign_in.address(Some("one"), Some("ana@example.com"));
    assert_eq!(value(&one, "file_ids"), "one");
    assert!(!one.contains("mimetypes"));
    stand_in.there().challenge = value(&address, "code_challenge");
    let (back, state) = (value(&address, "redirect_uri"), value(&address, "state"));

    let browser = std::thread::spawn(move || {
        // a connection that is never used, and somebody else's page
        let _idle = TcpStream::connect(back.strip_prefix("http://").unwrap()).unwrap();
        assert!(open(&format!("{back}/?code=evil&state=guess")).starts_with("HTTP/1.1 404"));
        open(&format!(
            "{back}/?state={state}&code=the%2Fcode&scope=x&picked_file_ids=one,two"
        ))
    });
    let (google, picked) = sign_in
        .wait(Duration::from_secs(20), &AtomicBool::new(false))
        .unwrap();
    let page = browser.join().unwrap();
    assert!(page.starts_with("HTTP/1.1 200") && page.contains("You can close this page"));
    assert_eq!(picked, ["one", "two"]);
    // for the next day
    let kept = String::from_utf8(google.keep()).unwrap();
    assert_eq!(kept, r#"{"client":"me.apps","refresh":"again"}"#);
    assert!(!format!("{google:?}").contains("again"));
    let google = stand_in.here(google);
    assert_eq!(google.who().unwrap().address, "ana@example.com");
    assert!(!format!("{:?}", stand_in.there().asked).contains("again"));
}

#[test]
fn not_signing_in() {
    let stand_in = StandIn::new(CSV_FILE, CSV);
    let begin = || stand_in.sign_in();
    let wait = |s: SignIn, ms: u64, stop: bool| {
        let stop = AtomicBool::new(stop);
        s.wait(Duration::from_millis(ms), &stop).unwrap_err().key
    };
    assert_eq!(wait(begin(), 150, false), "cloud.late");
    assert_eq!(wait(begin(), 5000, true), "cloud.stopped");
    let no = begin();
    let address = no.address(None, None);
    let (back, state) = (value(&address, "redirect_uri"), value(&address, "state"));
    let browser =
        std::thread::spawn(move || open(&format!("{back}/?error=<b>denied&state={state}")));
    assert_eq!(wait(no, 5000, false), "cloud.refused");
    assert!(browser.join().unwrap().contains("&lt;b>denied"));
}

#[test]
fn a_new_query_in_a_google_sheet() {
    let stand_in = StandIn::new(EXCEL_FILE, SHEET);
    let google = stand_in.google();
    let file = google.file(&cloud("one", "")).unwrap();
    let (path, bytes) = google.read(&file).unwrap();
    assert_eq!(path, PathBuf::from("Queries of all.xlsx"));
    let (format, grid) = format_of(&bytes, "a.xlsx");

    // somebody writes in it at the same moment, once
    stand_in.there().others = 1;
    google
        .ask(&cloud("one", "Queries"), &format, &[asked(), asked()])
        .unwrap();
    let there = stand_in.there();
    assert_eq!(there.changes.len(), 1);
    let all = there.changes[0]["requests"].as_array().unwrap();
    let insert = &all[0]["insertDimension"];
    let range = &insert["range"];
    let first = range["startIndex"].as_u64().unwrap();
    assert_eq!(range["endIndex"].as_u64().unwrap(), first + 2);
    assert_eq!(insert["inheritFromBefore"], true);
    let id = range["sheetId"].as_u64().unwrap();
    let sheet = &grid.sheets[usize::try_from(id - 100).unwrap()];
    // right below the last one
    let last = |r: &omegaq_core::formats::table::Row| {
        r.cells
            .iter()
            .any(|c| c.text.as_ref().is_some_and(|t| !t.is_empty()))
    };
    let last = sheet.rows.iter().rfind(|r| last(r)).unwrap();
    assert_eq!(first, u64::from(last.index) + 1);
    let texts: Vec<&Value> = all[1..]
        .iter()
        .map(|r| &r["updateCells"]["rows"][0]["values"][0]["userEnteredValue"])
        .collect();
    let question = json!({"stringValue": "=Is this a button?"});
    assert_eq!(texts.iter().filter(|t| ***t == question).count(), 2);
    drop(there);

    // too much going on
    stand_in.there().others = 9;
    let e = google
        .ask(&cloud("one", "Queries"), &format, &[asked()])
        .unwrap_err();
    assert_eq!(e.key, "queries.busy");
    assert_eq!(stand_in.there().changes.len(), 1);
}

#[test]
fn where_the_rows_go() {
    use omegaq_core::formats::table::{Cell, Row, Sheet};
    let cell = |column, value: &str, writable| Cell {
        column,
        text: Some(value.into()),
        value: Some(value.into()),
        writable,
    };
    let row = |index, cells| Row {
        index,
        hidden: false,
        cells,
    };
    let sheet = |name: &str, rows| Sheet {
        name: name.into(),
        hidden: false,
        rows,
    };
    let grid = Grid {
        sheets: vec![
            sheet("A", vec![row(0, vec![cell(0, "Question", true)])]),
            sheet(
                "A long name that Excel has cut o",
                vec![row(0, vec![]), row(4, vec![cell(3, "0", false)])],
            ),
        ],
    };
    let tab = |id, title: &str, rows| Tab {
        id,
        title: title.into(),
        rows,
    };
    let tabs = [
        tab(1, "A", 1000),
        tab(2, "A long name that Excel has cut off", 5),
    ];
    let write = |sheet: &str, row, like| Write {
        sheet: sheet.into(),
        row,
        text: "46383".into(),
        number: true,
        like,
        ..Write::default()
    };
    // the first query of a sheet does not look like the headings
    let all = requests(&grid, &tabs, &[write("A", 1, None)]).unwrap();
    assert_eq!(all[0]["insertDimension"]["inheritFromBefore"], false);
    assert_eq!(
        all[1]["updateCells"]["rows"][0]["values"][0]["userEnteredValue"]["numberValue"],
        46383.0
    );
    // a prefilled row is used, and the sheet gets longer if it ends there
    let long = "A long name that Excel has cut o";
    let all = requests(
        &grid,
        &tabs,
        &[write(long, 4, Some(3)), write(long, 5, Some(3))],
    )
    .unwrap();
    assert_eq!(all[0]["appendDimension"]["length"], 1);
    assert_eq!(all[1]["updateCells"]["start"]["sheetId"], 2);
    assert_eq!(all.len(), 3);
}

#[test]
fn a_new_query_in_a_file() {
    let stand_in = StandIn::new(CSV_FILE, CSV);
    let google = stand_in.google();
    let (format, _) = format_of(CSV_FILE, "a.csv");
    google
        .ask(&cloud("one", "queries.csv"), &format, &[asked()])
        .unwrap();
    let there = stand_in.there();
    let text = String::from_utf8(there.bytes.clone()).unwrap();
    assert!(text.starts_with(std::str::from_utf8(CSV_FILE).unwrap()));
    assert!(
        text.trim_end()
            .ends_with("menu.quit,'=Is this a button?,,Open"),
        "{text}"
    );
}

#[test]
fn what_goes_wrong() {
    let stand_in = StandIn::new(CSV_FILE, CSV);
    let google = stand_in.google();
    let next = |code, said| {
        stand_in
            .there()
            .before
            .push_back(("fields=name", code, said));
        google.file(&cloud("one", "Q")).unwrap_err()
    };
    let e = next(
        403,
        r#"{"error":{"message":"Google Drive API has not been used in project 1 before or it is disabled.","errors":[{"reason":"accessNotConfigured"}]}}"#,
    );
    assert_eq!(
        (e.key, e.with[0].as_str()),
        ("google.off", "Google Drive API")
    );
    for (code, said, key) in [
        (
            403,
            r#"{"error":{"errors":[{"reason":"insufficientFilePermissions"}]}}"#,
            "cloud.forbidden",
        ),
        (
            403,
            r#"{"error":{"errors":[{"reason":"userRateLimitExceeded"}]}}"#,
            "cloud.slow",
        ),
        (429, "", "cloud.slow"),
        (
            403,
            r#"{"error":{"errors":[{"reason":"exportSizeLimitExceeded"}]}}"#,
            "google.large",
        ),
        (500, "<html>", "cloud.said"),
        (
            200,
            r#"{"name":"a.pdf","mimeType":"application/pdf","version":"1"}"#,
            "cloud.kind",
        ),
        (
            200,
            r#"{"name":"a","mimeType":"text/csv","trashed":true}"#,
            "cloud.not_there",
        ),
    ] {
        assert_eq!(next(code, said).key, key, "{said}");
    }
    let e = google.file(&cloud("other", "Q")).unwrap_err();
    assert!(needs_sign_in(&e) && e.with == ["Google", "Q"]);
    // a token that ends before its time is renewed, once
    let before = stand_in.there().tokens.len();
    stand_in.there().tokens.fill(String::new());
    assert_eq!(google.file(&cloud("one", "Q")).unwrap().name, "queries.csv");
    assert_eq!(stand_in.there().tokens.len(), before + 1);
    // and when nothing helps, somebody has to sign in again
    stand_in.there().tokens.fill(String::new());
    stand_in.there().refresh_ends = true;
    assert_eq!(
        google.file(&cloud("one", "Q")).unwrap_err().key,
        "cloud.again"
    );
}
