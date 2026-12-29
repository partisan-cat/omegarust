// SPDX-License-Identifier: GPL-3.0-or-later
//! OmegaQ's core. Everything here works without a window and without a network.

pub mod actions;
pub mod align;
pub mod customer;
pub mod face;
pub mod files;
pub mod filter;
pub mod forget;
pub mod formats;
pub mod grammar;
pub mod kit;
pub mod language;
pub mod library;
pub mod limits;
pub mod message;
pub mod pairing;
pub mod pick;
pub mod project;
pub mod pseudo;
pub mod qa;
pub mod queries;
pub mod review;
pub mod screenshots;
pub mod search;
pub mod segmentation;
pub mod spelling;
pub mod terms;
pub mod text;
pub mod tm;
pub mod tracked;
pub mod update;
pub mod view;
pub mod wire;
pub mod workflow;

pub use face::{Face, Turn};
pub use language::Language;
pub use message::{Error, Result};
pub use text::{Tag, TagCheck, TagKind, TagProblem, Text};
