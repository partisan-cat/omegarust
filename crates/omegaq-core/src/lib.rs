// SPDX-License-Identifier: GPL-3.0-or-later
//! OmegaQ's core. Everything here works without a window and without a network.

pub mod face;
pub mod formats;
pub mod language;
pub mod message;
pub mod project;
pub mod pseudo;
pub mod segmentation;
pub mod text;
pub mod tm;
pub mod workflow;

pub use face::{Face, Turn};
pub use language::Language;
pub use message::{Error, Result};
pub use text::{Tag, TagCheck, TagKind, TagProblem, Text};
