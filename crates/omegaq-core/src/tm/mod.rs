// SPDX-License-Identifier: GPL-3.0-or-later
//! TMs: translations from before, found again by their source text.
//!
//! What is a match, and how good it is, follows the Java version (`FuzzyIndex`, `Scorer`, `ContextMatch`, which use
//! `OmegaT`'s own comparison; GPL-3.0-or-later). How a TM is kept is new: see [`memory`].

pub mod analysis;
pub mod concordance;
pub mod delta;
pub mod list;
pub mod memory;
mod replace;
pub mod shelf;
pub mod tmx;
pub mod words;

pub use list::{Filter, Listed, Order, Place, Show};
pub use memory::{Context, Entry, EntryId, Match, Memory, Put};
pub use replace::{Place as Found, Within};
pub use shelf::{Fill, Filling, From, Offer, Shelf, Wanted};
