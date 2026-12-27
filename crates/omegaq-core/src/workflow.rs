// SPDX-License-Identifier: GPL-3.0-or-later
//! Who confirms a segment, in which order, and what a change of its text takes back.
//!
//! The rules are Guido's decisions (docs/DECISIONS.md, "Workflow").

use std::fmt;

/// A step that confirms segments, in working order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Step {
    Translator,
    Reviewer1,
    Reviewer2,
}

impl Step {
    pub const ALL: [Self; 3] = [Self::Translator, Self::Reviewer1, Self::Reviewer2];

    /// Its name among the texts of the program.
    #[must_use]
    pub fn key(self) -> &'static str {
        match self {
            Self::Translator => "step.translator",
            Self::Reviewer1 => "step.reviewer1",
            Self::Reviewer2 => "step.reviewer2",
        }
    }

    /// The step before this one, if any.
    #[must_use]
    pub fn before(self) -> Option<Self> {
        match self {
            Self::Translator => None,
            Self::Reviewer1 => Some(Self::Translator),
            Self::Reviewer2 => Some(Self::Reviewer1),
        }
    }
}

/// What a person does on a document.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    /// Translates or reviews: may change the text and confirm it at this step.
    Works(Step),
    /// Records LQA errors: changes nothing, confirms nothing.
    Lqa,
}

/// Why something was refused.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refused {
    /// LQA neither edits nor confirms.
    LqaOnlyRecords,
    /// The steps go in turn, and the step before has not confirmed.
    WaitingFor(Step),
    /// A later step has confirmed; it must reopen the segment first.
    ConfirmedLater(Step),
}

impl fmt::Display for Refused {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::LqaOnlyRecords => write!(f, "LQA records errors only"),
            Self::WaitingFor(s) => write!(f, "waiting for {s:?}"),
            Self::ConfirmedLater(s) => write!(f, "already confirmed by {s:?}"),
        }
    }
}

impl std::error::Error for Refused {}

/// Whether the steps may work at the same time (the default) or go in turn.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Order {
    #[default]
    SameTime,
    InTurn,
}

/// The confirmations of one segment.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Confirmations {
    steps: [bool; 3],
    /// An earlier step may change what a later one has confirmed.
    open: bool,
}

impl Confirmations {
    #[must_use]
    pub fn has(&self, step: Step) -> bool {
        self.steps[step as usize]
    }

    /// The latest step after `step` that has confirmed.
    fn later_than(&self, step: Step) -> Option<Step> {
        Step::ALL
            .into_iter()
            .rev()
            .find(|&s| s > step && self.has(s))
    }

    /// Confirms the segment at the role's step.
    ///
    /// # Errors
    /// When the role confirms nothing, a later step has confirmed, or the step before is awaited.
    pub fn confirm(&mut self, role: Role, order: Order) -> Result<(), Refused> {
        let step = self.may_change(role)?;
        if order == Order::InTurn
            && let Some(before) = step.before()
            && !self.has(before)
        {
            return Err(Refused::WaitingFor(before));
        }
        self.steps[step as usize] = true;
        Ok(())
    }

    /// Records that the role changed the registered text: its own confirmation and all later ones go.
    ///
    /// # Errors
    /// When the role may not change the text now.
    pub fn text_changed(&mut self, role: Role) -> Result<(), Refused> {
        let step = self.may_change(role)?;
        for s in Step::ALL.into_iter().filter(|&s| s >= step) {
            self.steps[s as usize] = false;
        }
        Ok(())
    }

    /// Takes back the role's own confirmation. Whether there was one.
    ///
    /// # Errors
    /// When the role confirms nothing, or a later step has confirmed.
    pub fn take_back(&mut self, role: Role) -> Result<bool, Refused> {
        let step = self.may_change(role)?;
        Ok(std::mem::take(&mut self.steps[step as usize]))
    }

    /// Which steps have confirmed.
    #[must_use]
    pub fn from_steps(steps: [bool; 3]) -> Self {
        Self { steps, open: false }
    }

    /// Whether an earlier step may change what a later one has confirmed. Usually it may not.
    #[must_use]
    pub fn open_to_earlier(self, open: bool) -> Self {
        Self { open, ..self }
    }

    /// The step the role works at, if it may change the text now.
    ///
    /// # Errors
    /// When the role changes nothing, or a later step has confirmed.
    pub fn may_change(&self, role: Role) -> Result<Step, Refused> {
        let Role::Works(step) = role else {
            return Err(Refused::LqaOnlyRecords);
        };
        self.later_than(step)
            .filter(|_| !self.open)
            .map_or(Ok(step), |s| Err(Refused::ConfirmedLater(s)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use Step::{Reviewer1, Reviewer2, Translator};

    #[test]
    fn lqa_confirms_and_changes_nothing() {
        let mut c = Confirmations::default();
        assert_eq!(
            c.confirm(Role::Lqa, Order::SameTime),
            Err(Refused::LqaOnlyRecords)
        );
        assert_eq!(c.text_changed(Role::Lqa), Err(Refused::LqaOnlyRecords));
        assert_eq!(c, Confirmations::default());
    }

    #[test]
    fn at_the_same_time_a_reviewer_does_not_wait() {
        let mut c = Confirmations::default();
        c.confirm(Role::Works(Reviewer1), Order::SameTime).unwrap();
        assert!(c.has(Reviewer1) && !c.has(Translator));
    }

    #[test]
    fn in_turn_a_reviewer_waits_for_the_step_before() {
        let mut c = Confirmations::default();
        let r1 = Role::Works(Reviewer1);
        assert_eq!(
            c.confirm(r1, Order::InTurn),
            Err(Refused::WaitingFor(Translator))
        );
        c.confirm(Role::Works(Translator), Order::InTurn).unwrap();
        c.confirm(r1, Order::InTurn).unwrap();
        assert!(c.has(Reviewer1));
    }

    #[test]
    fn nobody_goes_back_over_a_later_confirmation() {
        let mut c = Confirmations::default();
        c.confirm(Role::Works(Reviewer2), Order::SameTime).unwrap();
        let refused = Err(Refused::ConfirmedLater(Reviewer2));
        assert_eq!(c.confirm(Role::Works(Translator), Order::SameTime), refused);
        assert_eq!(c.text_changed(Role::Works(Reviewer1)), refused);
    }

    #[test]
    fn unless_the_project_says_that_it_may() {
        let mut c = Confirmations::default().open_to_earlier(true);
        c.confirm(Role::Works(Translator), Order::SameTime).unwrap();
        c.confirm(Role::Works(Reviewer2), Order::SameTime).unwrap();
        // the same text: nothing is taken back
        c.confirm(Role::Works(Translator), Order::SameTime).unwrap();
        assert!(c.has(Reviewer2));
        c.text_changed(Role::Works(Translator)).unwrap();
        assert!(!c.has(Translator) && !c.has(Reviewer2));
        assert_eq!(c.may_change(Role::Lqa), Err(Refused::LqaOnlyRecords));
    }

    #[test]
    fn a_change_takes_back_ones_own_confirmation_and_keeps_earlier_ones() {
        let mut c = Confirmations::default();
        c.confirm(Role::Works(Translator), Order::SameTime).unwrap();
        c.confirm(Role::Works(Reviewer1), Order::SameTime).unwrap();
        c.text_changed(Role::Works(Reviewer1)).unwrap();
        assert!(c.has(Translator) && !c.has(Reviewer1));
    }
}
