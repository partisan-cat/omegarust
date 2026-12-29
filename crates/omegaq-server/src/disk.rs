// SPDX-License-Identifier: GPL-3.0-or-later
//! How much room there is. A full disk is the worst that can happen to a server's files, so it takes nothing large any
//! more while there is still some room. What people translate is small and goes on.

use std::path::Path;

use omegaq_core::{Error, Result, wire::Disk};

/// How it is with the disk of a folder, or of the nearest folder above it that is there.
#[must_use]
pub fn told(of: &Path, reserve: u64) -> Disk {
    let there = of.ancestors().find(|p| p.is_dir()).unwrap_or(of);
    Disk {
        free: fs4::available_space(there).unwrap_or_default(),
        total: fs4::total_space(there).unwrap_or_default(),
        reserve,
    }
}

/// Whether there is room for something large.
///
/// # Errors
/// When there is not.
pub fn room(of: &Path, reserve: u64) -> Result<()> {
    let now = told(of, reserve);
    // a disk that does not say it has room
    if now.total == 0 || now.free > reserve {
        Ok(())
    } else {
        Err(Error::new("server.full", &[]))
    }
}

/// How much the files in a folder take up.
#[must_use]
pub fn size(folder: &Path) -> u64 {
    let all = std::fs::read_dir(folder).into_iter().flatten().flatten();
    all.map(|e| match e.metadata() {
        Ok(m) if m.is_dir() => size(&e.path()),
        Ok(m) => m.len(),
        Err(_) => 0,
    })
    .sum()
}
