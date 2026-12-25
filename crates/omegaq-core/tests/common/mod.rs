// SPDX-License-Identifier: GPL-3.0-or-later
#![allow(dead_code, clippy::unwrap_used)]

use std::path::{Path, PathBuf};

use serde_json::Value;

/// The folder of the answer key made by the Java version; not in Git, so not everywhere.
pub fn answer_key() -> Option<PathBuf> {
    let key = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../samples/answer-key");
    if key.join("documents.json").is_file() {
        Some(key)
    } else {
        eprintln!("skipped: no samples/answer-key here");
        None
    }
}

/// Every line of a JSON Lines file.
pub fn lines(path: &Path) -> Vec<Value> {
    std::fs::read_to_string(path)
        .unwrap()
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect()
}
