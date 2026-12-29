// SPDX-License-Identifier: GPL-3.0-or-later
//! The load simulation in small (crates/omegaq-load): a few people for some seconds, while a manager pre-translates and
//! brings a new version, and the server is ended hard in the middle. Nothing may be lost.
#![allow(clippy::unwrap_used)]

mod common;

use omegaq_load::{
    data::{SMALL, make},
    run::{Options, run},
};

#[test]
fn nothing_is_lost_when_many_work() {
    let folder = common::folder("load");
    let data = make(&folder.0.join("data"), SMALL).unwrap();
    let o = Options {
        server: env!("CARGO_BIN_EXE_omegaq-server").into(),
        out: folder.0.clone(),
        minutes: 0.5,
        pace: 0.3,
        kill: true,
        writes: true,
    };
    let done = run(&data, &o).unwrap();
    let report = done.report();
    println!("{report}");
    assert!(done.given > 50, "{report}");
    assert!(done.lost.is_empty(), "{report}");
    assert_eq!((done.differ, done.unsent), (0, 0), "{report}");
    assert!(!report.contains("stopped"), "{report}");
    assert!(done.wrong.is_empty(), "{report}");
}
