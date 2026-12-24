// SPDX-License-Identifier: GPL-3.0-or-later
//! The `omegaq` command. It only says its version so far; module 1 adds import, list and export.

use std::process::ExitCode;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        None | Some("--version" | "-V") => {
            println!("OmegaQ {} (Rust)", env!("CARGO_PKG_VERSION"));
            ExitCode::SUCCESS
        }
        Some(other) => {
            eprintln!("Unknown command: {other}");
            ExitCode::FAILURE
        }
    }
}
