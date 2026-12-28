// SPDX-License-Identifier: GPL-3.0-or-later
//! Query sheets in SharePoint and OneDrive, with a stand-in that answers as the documentation of Microsoft Graph says.
#![allow(clippy::unwrap_used)]

use std::{
    sync::{Arc, Mutex, atomic::AtomicBool},
    time::Duration,
};

use super::*;
use crate::{
    cloud::Account,
    sign_in::SignIn,
    stand_in::{Asking, asked, decoded, format_of, open, serve, value},
};

const EXCEL_FILE: &[u8] = include_bytes!("../../omegaq-core/tests/data/queries.xlsx");
const LINK: &str = "https://firm.sharepoint.com/:x:/s/Loc/Eab?e=4x";

#[derive(Default)]
struct There {
    bytes: Vec<u8>,
    version: u32,
    /// Somebody writes in it before each new version, so many times.
    others: u32,
    /// Somebody has it open.
    open: bool,
    /// The account is a person's own, without Excel's service.
    personal: bool,
    /// The queries are in a table of Excel's.
    table: bool,
    /// This person has to open the link first.
    closed: bool,
    piece: Vec<u8>,
    tokens: u32,
    /// What Excel's service was told to change.
    told: Vec<(String, Value)>,
}

fn answer(there: &mut There, asking: &Asking, base: &str) -> (u16, String, Vec<u8>) {
    let ok = |v: Value| (200, String::new(), v.to_string().into_bytes());
    let no = |code: u16, key: &str| {
        let v = json!({"error": {"code": key, "message": "m"}});
        (code, String::new(), v.to_string().into_bytes())
    };
    let line = decoded(&asking.line);
    if line == "POST /token" {
        there.tokens += 1;
        let refresh = format!("r{}", there.tokens);
        return ok(json!({"access_token": "t", "expires_in": 3600, "refresh_token": refresh}));
    }
    if line == "PUT /up" {
        // the address is a way in by itself
        assert_eq!(asking.header("authorization"), "");
        assert!(asking.header("content-range").starts_with("bytes "));
        there.piece.extend(&asking.body);
        let whole = asking.header("content-range").rsplit('/').next().unwrap();
        if there.piece.len().to_string() != whole {
            return (202, String::new(), b"{}".to_vec());
        }
        there.bytes = std::mem::take(&mut there.piece);
        there.version += 1;
        return ok(json!({}));
    }
    if line == "GET /preauthenticated" {
        assert_eq!(asking.header("authorization"), "");
        return (200, String::new(), there.bytes.clone());
    }
    assert_eq!(asking.header("authorization"), "Bearer t");
    let item = "/drives/b!d1/items/01A";
    let about = json!({"id": "01A", "name": "Queries.xlsx", "eTag": format!("\"{}\"", there.version),
        "file": {}, "parentReference": {"driveId": "b!d1"}});
    let (how, path) = line.split_once(' ').unwrap();
    if let Some(code) = path.strip_prefix("/shares/u!") {
        assert_eq!(asking.header("prefer"), "redeemSharingLink");
        if !code.starts_with(&URL_SAFE_NO_PAD.encode(LINK)) {
            return no(400, "invalidRequest");
        }
        there.closed = false;
        return ok(about);
    }
    if there.closed {
        return no(403, "accessDenied");
    }
    let Some(rest) = path.strip_prefix(item) else {
        return no(404, "itemNotFound");
    };
    if rest.starts_with("?$select=") {
        return ok(about);
    }
    if rest == "/content" {
        return (
            302,
            format!("Location: {base}/preauthenticated\r\n"),
            vec![],
        );
    }
    if rest == "/createUploadSession" {
        if there.others > 0 {
            there.others -= 1;
            there.version += 1;
        }
        if there.open {
            return no(423, "resourceLocked");
        }
        if asking.header("if-match") != format!("\"{}\"", there.version) {
            return no(412, "preconditionFailed");
        }
        there.piece.clear();
        return ok(json!({"uploadUrl": format!("{base}/up")}));
    }
    let rest = rest.strip_prefix("/workbook").unwrap();
    if there.personal {
        return no(400, "notSupported");
    }
    let body = || serde_json::from_slice::<Value>(&asking.body).unwrap();
    if rest == "/createSession" {
        assert_eq!(body()["persistChanges"], true);
        return ok(json!({"id": "s1"}));
    }
    assert_eq!(asking.header("workbook-session-id"), "s1");
    let grid = format_of(EXCEL_FILE, "a.xlsx").1;
    match (how, rest) {
        ("GET", "/worksheets?$select=id,name,visibility") => {
            let all = grid.sheets.iter().enumerate();
            let all = all.map(
                |(i, s)| json!({"id": format!("{{{i}}}"), "name": s.name, "visibility": "Visible"}),
            );
            ok(json!({"value": all.collect::<Vec<_>>()}))
        }
        ("GET", _) if rest.contains("/usedRange") => {
            let at: usize = rest.split(['{', '}']).nth(1).unwrap().parse().unwrap();
            let sheet = &grid.sheets[at];
            let (rows, width) = (
                sheet.rows.last().map_or(0, |r| r.index + 1),
                sheet.width().max(1),
            );
            let cell = |r: u32, c: u32| {
                let row = sheet.rows.iter().find(|x| x.index == r);
                let cell = row.and_then(|x| x.cells.iter().find(|x| x.column == c));
                let value = cell.and_then(|c| c.value.clone()).unwrap_or_default();
                let number = value.parse::<f64>().ok();
                let number = number.filter(|_| cell.is_some_and(|c| c.text.is_none()));
                number.map_or(json!(value), |n| json!(n))
            };
            let values: Vec<Vec<Value>> = (0..rows)
                .map(|r| (0..width).map(|c| cell(r, c)).collect())
                .collect();
            let address = format!("'{}'!A1:{}{rows}", sheet.name, letters(width - 1));
            ok(json!({"address": address, "values": values, "formulas": values}))
        }
        ("GET", _) if rest.ends_with("/tables?$select=id,name") => {
            let all = if there.table {
                json!([{"id": "{T}"}])
            } else {
                json!([])
            };
            ok(json!({ "value": all }))
        }
        ("GET", _) if rest.contains("/tables/{T}/range") => {
            let at: usize = rest.split(['{', '}']).nth(1).unwrap().parse().unwrap();
            let last = grid.sheets[at].rows.last().unwrap().index + 1;
            ok(json!({"address": format!("'a!b'!A1:Z{last}")}))
        }
        ("POST", "/closeSession") => (204, String::new(), vec![]),
        ("POST" | "PATCH", _) => {
            there.told.push((format!("{how} {rest}"), body()));
            ok(json!({}))
        }
        _ => unreachable!("{line}"),
    }
}

fn client() -> Client {
    Client::typed("1111-2222", "").unwrap()
}

fn microsoft() -> (Microsoft, Arc<Mutex<There>>) {
    let there = Arc::new(Mutex::new(There {
        bytes: EXCEL_FILE.to_vec(),
        version: 1,
        ..There::default()
    }));
    let state = Arc::clone(&there);
    let base = serve(move |asking, base| answer(&mut state.lock().unwrap(), asking, base));
    let kept = br#"{"client":"1111-2222","refresh":"r0"}"#;
    let account = Account::from_kept(Service::Microsoft, &client(), kept).unwrap();
    let Account::Microsoft(mut out) = account else {
        unreachable!()
    };
    out.keys.place = format!("{base}/token");
    out.graph = base;
    (out, there)
}

#[test]
fn from_a_link_to_a_new_row() {
    let (microsoft, there) = microsoft();
    let cloud = microsoft.find(LINK).unwrap();
    assert_eq!(
        (cloud.id.as_str(), cloud.name.as_str()),
        ("b!d1/01A", "Queries.xlsx")
    );
    let file = microsoft.file(&cloud).unwrap();
    let (path, bytes) = microsoft.read(&file).unwrap();
    assert_eq!(bytes, EXCEL_FILE);
    let (format, before) = format_of(&bytes, "a.xlsx");
    assert_eq!(path, PathBuf::from("Queries.xlsx"));
    // somebody writes in it at the same moment, twice
    there.lock().unwrap().others = 2;
    microsoft.ask(&cloud, &format, &[asked()]).unwrap();
    let after = format_of(&there.lock().unwrap().bytes, "a.xlsx").1;
    let n = |g: &Grid| format.read(g).len();
    assert_eq!(n(&after), n(&before) + 1);
    assert!(there.lock().unwrap().told.is_empty());
    let e = microsoft
        .find("https://firm.sharepoint.com/other")
        .unwrap_err();
    assert_eq!(e.key, "cloud.not_known");
}

#[test]
fn a_file_that_somebody_has_open() {
    let (microsoft, there) = microsoft();
    let cloud = microsoft.find(LINK).unwrap();
    let (format, grid) = format_of(EXCEL_FILE, "a.xlsx");
    there.lock().unwrap().open = true;
    microsoft.ask(&cloud, &format, &[asked(), asked()]).unwrap();
    let all = cells(&grid, &format, &[asked(), asked()]).unwrap();
    let row = all.iter().map(|w| w.row).min().unwrap() + 1;
    let told = std::mem::take(&mut there.lock().unwrap().told);
    assert_eq!(told.len(), 2);
    assert!(
        told[0]
            .0
            .ends_with(&format!("/range(address='{row}:{}')/insert", row + 1)),
        "{told:?}"
    );
    assert_eq!(told[0].1["shift"], "Down");
    assert!(told[1].0.starts_with("PATCH "));
    let values = told[1].1["values"].as_array().unwrap();
    assert_eq!(values.len(), 2);
    let first = values[0].as_array().unwrap();
    // a text stays one
    assert!(first.contains(&json!("'=Is this a button?")));
    // the answers are not touched
    assert!(first.contains(&Value::Null));

    // a table of Excel's gets a row of its own, as wide as it is
    there.lock().unwrap().table = true;
    microsoft.ask(&cloud, &format, &[asked()]).unwrap();
    let told = std::mem::take(&mut there.lock().unwrap().told);
    assert_eq!(told.len(), 1);
    assert!(told[0].0.ends_with("/tables/{T}/rows"));
    assert_eq!(told[0].1["values"][0].as_array().unwrap().len(), 26);

    // without that service it waits
    there.lock().unwrap().personal = true;
    let e = microsoft.ask(&cloud, &format, &[asked()]).unwrap_err();
    assert_eq!(e.key, "queries.open");
}

#[test]
fn somebody_else_opens_the_project() {
    let (microsoft, there) = microsoft();
    let cloud = microsoft.find(LINK).unwrap();
    there.lock().unwrap().closed = true;
    assert_eq!(microsoft.file(&cloud).unwrap().name, "Queries.xlsx");
    there.lock().unwrap().closed = true;
    let bare = Cloud {
        link: String::new(),
        ..cloud
    };
    assert_eq!(microsoft.file(&bare).unwrap_err().key, "cloud.forbidden");
}

#[test]
fn signing_in_and_staying_in() {
    let (own, there) = microsoft();
    let mut sign_in = SignIn::begin(Service::Microsoft, &client()).unwrap();
    let address = sign_in.address(None, Some("ana@example.com"));
    assert!(address.starts_with("https://login.microsoftonline.com/common/oauth2/v2.0/authorize?"));
    let firm = Client::typed("1", "firm.com").unwrap();
    assert!(login(&firm, "token").contains(".com/firm.com/oauth2/"));
    assert_eq!(value(&address, "scope"), SCOPE);
    sign_in.place = Some(own.keys.place.clone());
    let (back, state) = (value(&address, "redirect_uri"), value(&address, "state"));
    assert!(back.starts_with("http://localhost:"));
    let browser = std::thread::spawn(move || open(&format!("{back}/?code=c&state={state}")));
    let stop = AtomicBool::new(false);
    let (account, picked) = sign_in.wait(Duration::from_secs(10), &stop).unwrap();
    assert!(picked.is_empty() && browser.join().unwrap().contains("200 OK"));
    assert!(
        String::from_utf8(account.keep())
            .unwrap()
            .contains(r#""r1""#)
    );
    drop(there);

    // Microsoft gives another key each time, and the old one ends some day
    let own = Account::Microsoft(own);
    assert!(!own.is_renewed());
    own.find(LINK).unwrap();
    assert!(own.is_renewed());
    assert!(String::from_utf8(own.keep()).unwrap().contains(r#""r2""#));
    assert!(!own.is_renewed());
    assert_eq!(own.find("Queries.xlsx").unwrap_err().key, "cloud.no_link");
}

#[test]
fn addresses_and_registrations() {
    assert_eq!(area("'a!b'!$B$3:$I$9"), Some((2, 1, 8, 8)));
    assert_eq!(area("Sheet1!A1"), Some((0, 0, 0, 0)));
    assert_eq!(area("8:9"), None);
    for wrong in ["", "a b", "https://x"] {
        assert_eq!(Client::typed(wrong, "").unwrap_err().key, "cloud.no_id");
    }
}
