// SPDX-License-Identifier: GPL-3.0-or-later
//! Term bases: which terms a segment has, how they are to be translated, and whether they were.

mod base;
mod entry;
pub mod extract;
mod find;
mod glossary;
pub mod import;
mod list;
pub mod matching;
pub mod place;
pub mod platform;
mod swap;
mod tbx;

pub(crate) use base::forget;
pub use base::{Base, By, ENDINGS};
pub use entry::{Entry, Term, same};
pub use find::{Cut, Finder, Sought};
pub use glossary::{Glossary, Hit, Target, bases_of};
pub use list::{Filter, Listed, Show, merged, people};
pub use matching::{Case, Matching, Status, Way};
pub use platform::{Platform, Platforms};
pub use swap::Swapped;
