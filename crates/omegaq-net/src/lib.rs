// SPDX-License-Identifier: GPL-3.0-or-later
//! The only place where OmegaQ uses a network. Nothing is sent unless a person has asked for it in the settings.

mod languagetool;
mod pictures;

pub use languagetool::{Known, LanguageTool, Program};
pub use pictures::Web;
