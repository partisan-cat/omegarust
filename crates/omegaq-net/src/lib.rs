// SPDX-License-Identifier: GPL-3.0-or-later
//! The only place where OmegaQ uses a network. Nothing is sent unless a person has asked for it in the settings.

mod building;
mod cloud;
mod copies;
mod dropbox;
mod google;
mod languagetool;
mod microsoft;
mod pictures;
pub mod renewal;
mod server;
mod shelving;
mod sign_in;
#[cfg(test)]
mod stand_in;
pub mod update;

pub use cloud::{Account, Client, File, Who, needs_sign_in};
pub use copies::{Kept, Of, take_answers, take_outcome};
pub use languagetool::{Known, LanguageTool, Program};
pub use pictures::Web;
pub use server::{Found, Place, Server, look};
pub use shelving::Own;
pub use sign_in::{DROPBOX_PORT, SignIn};
