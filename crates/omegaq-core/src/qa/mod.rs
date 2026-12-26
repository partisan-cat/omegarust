// SPDX-License-Identifier: GPL-3.0-or-later
//! The automatic checks of translations. What is looked for is in the [`Profile`]; the rules come from OmegaQ's Java
//! version (`QaEngine`), several of which follow Okapi's CheckMate (Copyright (C) 2010-2023 the Okapi Framework
//! contributors, Apache-2.0).

mod check;
mod profile;
mod report;

pub use check::{Checker, Finding, Item};
pub use profile::{Check, Gate, Group, Profile, Profiles, Rule, Setting, Severity};
pub use report::report;
