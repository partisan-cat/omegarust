// SPDX-License-Identifier: GPL-3.0-or-later
//! Query sheets in Dropbox, with a stand-in that answers as Dropbox's own description of its services says.
#![allow(clippy::unwrap_used)]

use std::sync::{Arc, Mutex};

use super::*;
use crate::{
    cloud::{Account, Client},
    sign_in::{DROPBOX_PORT, SignIn},
    stand_in::{Asking, asked, format_of, serve, value},
};

const CSV: &[u8] =
    b"ID,Question,Answer,Status\nmenu.start,Noun or verb?,Verb,Closed\nshop.a,Who?,,Open\n";
const LINK: &str = "https://www.dropbox.com/scl/fi/ab/preguntas.csv?rlkey=x&dl=0";

struct There {
    bytes: Vec<u8>,
    rev: u32,
    /// It is among the person's own files.
    own: bool,
    /// Somebody writes in it before each new version, so many times.
    others: u32,
    routes: Vec<String>,
}

fn answer(there: &mut There, asking: &Asking) -> (u16, String, Vec<u8>) {
    let ok = |v: Value| (200, String::new(), v.to_string().into_bytes());
    let no = |said: &str| {
        let v = json!({ "error_summary": said });
        (409, String::new(), v.to_string().into_bytes())
    };
    let route = asking.line.strip_prefix("POST /").unwrap().to_owned();
    there.routes.push(route.clone());
    if route == "token" {
        let body = String::from_utf8(asking.body.clone()).unwrap();
        assert_eq!(value(&body, "client_secret"), "");
        return ok(json!({"access_token": "t", "expires_in": 14400}));
    }
    assert_eq!(asking.header("authorization"), "Bearer t");
    if route == "users/get_current_account" {
        return ok(
            json!({"name": {"display_name": "Ana"}, "email": "ana@example.com",
            "root_info": {".tag": "team", "root_namespace_id": "77"}}),
        );
    }
    let root: Value = serde_json::from_str(asking.header("dropbox-api-path-root")).unwrap();
    assert_eq!(root, json!({".tag": "root", "root": "77"}));
    let arg = asking.header("dropbox-api-arg");
    let arg: Value = if arg.is_empty() {
        serde_json::from_slice(&asking.body).unwrap()
    } else {
        serde_json::from_str(arg).unwrap()
    };
    let rev = there.rev.to_string();
    let about = json!({".tag": "file", "id": "id:one", "name": "preguntas ñ.csv", "rev": rev});
    match route.as_str() {
        "sharing/get_shared_link_metadata" if arg["url"] == LINK => ok(about),
        "sharing/get_shared_link_metadata" => no("shared_link_not_found/.."),
        "sharing/get_shared_link_file" => (200, String::new(), there.bytes.clone()),
        _ if !there.own || (arg["path"] != "id:one") => no("path/not_found/.."),
        "files/get_metadata" => ok(about),
        "files/download" => (200, String::new(), there.bytes.clone()),
        "files/upload" => {
            if there.others > 0 {
                there.others -= 1;
                there.rev += 1;
            }
            assert_eq!(arg["strict_conflict"], true);
            let rev = there.rev.to_string();
            if arg["mode"]["update"].as_str() != Some(&rev) {
                return no("path/conflict/file/...");
            }
            there.bytes = asking.body.clone();
            there.rev += 1;
            ok(json!({}))
        }
        _ => unreachable!("{route}"),
    }
}

fn dropbox() -> (Dropbox, Arc<Mutex<There>>) {
    let there = Arc::new(Mutex::new(There {
        bytes: CSV.to_vec(),
        rev: 1,
        own: true,
        others: 0,
        routes: Vec::new(),
    }));
    let state = Arc::clone(&there);
    let base = serve(move |asking, _| answer(&mut state.lock().unwrap(), asking));
    let client = Client::typed(" key1 ", "").unwrap();
    let kept = br#"{"client":"key1","refresh":"r"}"#;
    let account = Account::from_kept(Service::Dropbox, &client, kept).unwrap();
    let Account::Dropbox(mut out) = account else {
        unreachable!()
    };
    out.keys.place = format!("{base}/token");
    (out.api, out.content) = (base.clone(), base);
    (out, there)
}

#[test]
fn from_a_link_to_a_new_row() {
    let (dropbox, there) = dropbox();
    let cloud = dropbox.find(LINK).unwrap();
    assert_eq!((cloud.id.as_str(), cloud.link.as_str()), ("id:one", LINK));
    assert_eq!(dropbox.who().unwrap().address, "ana@example.com");
    let (format, _) = format_of(CSV, "a.csv");
    there.lock().unwrap().others = 2;
    dropbox.ask(&cloud, &format, &[asked()]).unwrap();
    let text = String::from_utf8(there.lock().unwrap().bytes.clone()).unwrap();
    assert!(text.starts_with(std::str::from_utf8(CSV).unwrap()));
    assert!(
        text.trim_end()
            .ends_with("menu.quit,'=Is this a button?,,Open")
    );
    // somebody goes on writing in it
    there.lock().unwrap().others = 99;
    let e = dropbox.ask(&cloud, &format, &[asked()]).unwrap_err();
    assert_eq!(e.key, "queries.busy");
}

#[test]
fn whoever_has_only_the_link_can_read_it() {
    let (dropbox, there) = dropbox();
    let cloud = dropbox.find(LINK).unwrap();
    there.lock().unwrap().own = false;
    let file = dropbox.file(&cloud).unwrap();
    assert_eq!(dropbox.read(&file).unwrap().1, CSV);
    let (format, _) = format_of(CSV, "a.csv");
    let e = dropbox.ask(&cloud, &format, &[asked()]).unwrap_err();
    assert_eq!(e.key, "cloud.only_link");
    assert!(
        !there
            .lock()
            .unwrap()
            .routes
            .contains(&"files/upload".to_owned())
    );
    // and without it, nothing
    let bare = Cloud {
        link: String::new(),
        ..cloud
    };
    assert_eq!(dropbox.file(&bare).unwrap_err().key, "cloud.not_there");
    assert_eq!(
        dropbox.find("https://x.org/a").unwrap_err().key,
        "cloud.not_known"
    );
}

#[test]
fn what_goes_wrong() {
    let key = |code, said: &str| no(code, said.as_bytes(), "a").key;
    let sum = |said: &str| json!({ "error_summary": said }).to_string();
    assert_eq!(key(401, &sum("missing_scope/..")), "cloud.permissions");
    assert_eq!(key(401, &sum("expired_access_token/")), "cloud.again");
    assert_eq!(
        key(409, &sum("path/no_write_permission/")),
        "cloud.forbidden"
    );
    assert_eq!(key(409, &sum("path/locked/")), "queries.open");
    assert_eq!(key(429, &sum("too_many_requests/")), "cloud.slow");
    assert_eq!(key(400, "Error in call to API"), "cloud.said");
    assert_eq!(
        for_header(&json!({"a": "ñ😀"})),
        r#"{"a":"\u00f1\ud83d\ude00"}"#
    );
}

#[test]
fn signing_in() {
    let client = Client::typed("key1", "").unwrap();
    let first = SignIn::begin(Service::Dropbox, &client).unwrap();
    let address = first.address(None, None);
    assert!(address.starts_with("https://www.dropbox.com/oauth2/authorize?"));
    // the registration names it, so it must never change
    assert_eq!(value(&address, "redirect_uri"), "http://localhost:47218/");
    assert_eq!(DROPBOX_PORT, 47218);
    assert_eq!(value(&address, "token_access_type"), "offline");
    assert!(value(&address, "scope").contains("files.content.write"));
    // only one at a time
    let second = SignIn::begin(Service::Dropbox, &client).err().unwrap();
    assert_eq!(second.key, "cloud.port");
}
