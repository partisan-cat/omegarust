// SPDX-License-Identifier: GPL-3.0-or-later
//! Programs and servers of different versions, and the version of the editor that a server hands out.
#![allow(clippy::unwrap_used)]

mod common;

use std::path::Path;

use common::{key, world};
use omegaq_core::{
    update::{EDITOR, How, Package, Release, Signed, write},
    wire::{Health, SPEAKS, VERSION},
};
use serde_json::Value;

fn update(folder: &Path, version: &str, says: &[u8]) -> std::path::PathBuf {
    std::fs::write(folder.join("setup.exe"), says).unwrap();
    let release = Release {
        customer: String::new(),
        program: EDITOR.into(),
        version: version.into(),
        about: "Better.".into(),
        packages: vec![Package {
            system: "windows-x86_64".into(),
            how: How::Setup,
            name: "setup.exe".into(),
            size: says.len() as u64,
            // whether it is genuine is not for the server to say
            sha256: "0".into(),
        }],
    };
    let signed = Signed {
        release: serde_json::to_string(&release).unwrap(),
        signature: "of nobody".into(),
    };
    let to = folder.join("x.omegaq-update");
    write(&to, &signed, folder).unwrap();
    to
}

#[test]
fn a_server_hands_out_the_version_that_an_administrator_has_put_there() {
    let w = world("updates");
    let which = || -> Option<Signed> { w.lin1.server.get("/update").unwrap() };
    let to = w.folder.0.join("got");
    assert_eq!(which(), None);
    assert_eq!(
        key(w.lin1.server.fetch_file("/update/0", &to)),
        "server.no_update"
    );

    let file = update(&w.folder.0, "0.7.0", b"seven");
    assert_eq!(
        key(w.pm1.server.send_file::<Value>("/update", &file)),
        "server.not_allowed"
    );
    let _: Value = w.admin.server.send_file("/update", &file).unwrap();
    assert_eq!(which().unwrap().read().unwrap().version, "0.7.0");
    // everybody gets it, more than once
    for who in [&w.lin1, &w.lin2] {
        who.server.fetch_file("/update/0", &to).unwrap();
        assert_eq!(std::fs::read(&to).unwrap(), b"seven");
    }
    assert_eq!(
        key(w.lin1.server.fetch_file("/update/1", &to)),
        "server.no_update"
    );
    let health: Health = w.admin.server.get("/server").unwrap();
    assert_eq!(health.editor.as_deref(), Some("0.7.0"));

    // something that is none does not take its place
    std::fs::write(&to, b"nothing").unwrap();
    assert_eq!(
        key(w.admin.server.send_file::<Value>("/update", &to)),
        "update.not_one"
    );
    assert_eq!(which().unwrap().read().unwrap().version, "0.7.0");

    // the next one does
    let file = update(&w.folder.0, "0.8.0", b"eight");
    let _: Value = w.admin.server.send_file("/update", &file).unwrap();
    w.lin1.server.fetch_file("/update/0", &to).unwrap();
    assert_eq!(std::fs::read(&to).unwrap(), b"eight");
    let there = common::options(&w.folder.0).data.join("updates");
    assert_eq!(std::fs::read_dir(&there).unwrap().count(), 1);
    // an editor does not even look into one that nobody has signed
    assert!(["update.not_genuine", "update.no_key"].contains(&key(w.lin1.server.update())));

    w.admin.server.delete("/update").unwrap();
    assert_eq!(which(), None);
    assert_eq!(std::fs::read_dir(&there).unwrap().count(), 0);
}

#[test]
fn a_program_that_is_too_old_can_still_be_updated() {
    let w = world("too-old");
    let file = update(&w.folder.0, "0.7.0", b"seven");
    let _: Value = w.admin.server.send_file("/update", &file).unwrap();
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .http_status_as_error(false)
        .build()
        .into();
    let ask = |path: &str, speaks: Option<&str>| {
        let mut request = agent
            .get(format!("{}/api/v1{path}", w.place.address))
            .header("Authorization", format!("Bearer {}", w.lin1.server.token()));
        if let Some(speaks) = speaks {
            request = request.header(SPEAKS, speaks);
        }
        let answer = request.call().unwrap();
        let says = answer.headers().get(SPEAKS).unwrap().to_str().unwrap();
        assert_eq!(says, VERSION.to_string());
        answer.status().as_u16()
    };
    for path in ["/projects", "/me/assignments"] {
        assert_eq!(ask(path, Some("2")), 426, "{path}");
        assert_eq!(ask(path, Some("3")), 200, "{path}");
        // the first programs did not say it, and a newer one knows itself what it can do
        assert_eq!(ask(path, None), 200, "{path}");
        assert_eq!(ask(path, Some("99")), 200, "{path}");
    }
    for path in ["/hello", "/me", "/update", "/update/0"] {
        assert_eq!(ask(path, Some("2")), 200, "{path}");
    }
}
