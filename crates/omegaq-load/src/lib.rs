// SPDX-License-Identifier: GPL-3.0-or-later
//! The load simulation: a real server, and made-up people who work on it at the speed of people, with the same code as
//! the editor. What the server needs, how long people wait, and whether every text is still there in the end.
//!
//! What the people do, and the shape of the data, are those of the Java version's simulation
//! (`test/src/org/omegat/server/load`), so that the two can be compared; it reads the same data, too.

pub mod check;
pub mod data;
pub mod measured;
pub mod people;
pub mod report;
pub mod run;

/// Everything that can go wrong here ends the run, and is read by whoever started it.
pub type Result<T> = std::result::Result<T, Box<dyn std::error::Error + Send + Sync>>;
