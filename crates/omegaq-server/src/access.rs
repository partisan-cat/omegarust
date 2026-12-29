// SPDX-License-Identifier: GPL-3.0-or-later
//! Who may do what in a project: the rules, and nothing else. They are those of the Java version (`Access.java`).
//!
//! An administrator manages every project, and so does whoever is named a manager there, if their account is a project
//! manager's. The others have what somebody has given them: a language, a document, a slice of it, and what they are
//! there. What they were not given does not exist for them.

use std::collections::BTreeSet;

use omegaq_core::{
    Error, Language, Result,
    wire::{Assignment, Kind, Part, Person, Team},
};

/// How much of a document somebody sees.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Reach {
    All,
    Slices(BTreeSet<String>),
}

impl Reach {
    #[must_use]
    pub fn has(&self, slice: Option<&str>) -> bool {
        match self {
            Self::All => true,
            Self::Slices(own) => slice.is_some_and(|s| own.contains(s)),
        }
    }
}

/// Somebody in a project, at a time.
#[derive(Clone, Copy, Debug)]
pub struct Ground<'a> {
    pub person: &'a Person,
    pub team: &'a Team,
    /// Milliseconds since 1970.
    pub now: i64,
}

/// Where in a project.
#[derive(Clone, Copy, Debug)]
pub struct Place<'a> {
    pub document: i64,
    pub language: &'a Language,
}

fn is_at(a: &Assignment, place: Place<'_>) -> bool {
    a.language == *place.language && a.document.is_none_or(|d| d == place.document)
}

/// It is about this slice, or about all of the document.
fn covers(a: &Assignment, slice: Option<&str>) -> bool {
    a.slice.is_none() || a.slice.as_deref() == slice
}

/// Both are about some of the same segments.
fn touch(a: &Assignment, b: &Assignment) -> bool {
    let documents = a.document.is_none() || b.document.is_none() || a.document == b.document;
    let slices = a.slice.is_none() || b.slice.is_none() || a.slice == b.slice;
    a.language == b.language && documents && slices
}

impl<'a> Ground<'a> {
    /// The person manages the project.
    #[must_use]
    pub fn manages(&self) -> bool {
        match self.person.kind {
            Kind::Admin => true,
            Kind::Manager => self.team.managers.contains(&self.person.id),
            // a linguist whom somebody has named a manager is none
            Kind::Linguist => false,
        }
    }

    /// What the person has been given, as long as they get at it.
    pub fn own(&self) -> impl Iterator<Item = &'a Assignment> {
        let (person, now, ends) = (self.person.id, self.now, self.team.rules.ends_at_deadline);
        self.team
            .assignments
            .iter()
            .filter(move |a| a.person == person)
            .filter(move |a| !ends || a.deadline.is_none_or(|d| now <= d))
    }

    /// The person may know that the project is there.
    #[must_use]
    pub fn sees(&self) -> bool {
        self.manages() || self.own().next().is_some()
    }

    /// How much of a document the person may read in a language.
    #[must_use]
    pub fn reads(&self, place: Place<'_>) -> Option<Reach> {
        if self.manages() {
            return Some(Reach::All);
        }
        let mut slices = BTreeSet::new();
        for a in self.own().filter(|a| is_at(a, place)) {
            match &a.slice {
                None => return Some(Reach::All),
                Some(slice) => slices.insert(slice.clone()),
            };
        }
        (!slices.is_empty()).then_some(Reach::Slices(slices))
    }

    /// What the person is somewhere, in working order.
    #[must_use]
    pub fn parts(&self, place: Place<'_>) -> BTreeSet<Part> {
        self.own()
            .filter(|a| is_at(a, place))
            .map(|a| a.part)
            .collect()
    }

    /// Whose turn it is where people work in turn: the first step that somebody still has to deliver.
    fn turn(&self, place: Place<'_>, slice: Option<&str>) -> Option<Part> {
        self.team
            .assignments
            .iter()
            .filter(|a| is_at(a, place) && covers(a, slice))
            .filter(|a| a.part.step().is_some() && a.delivered.is_none())
            .map(|a| a.part)
            .min()
    }

    /// As what the person may change a segment that is in this slice. `wanted` is for somebody who is more than one
    /// thing there.
    ///
    /// # Errors
    /// When they may not, or not now.
    pub fn edits(
        &self,
        place: Place<'_>,
        slice: Option<&str>,
        wanted: Option<Part>,
    ) -> Result<Part> {
        let in_turn = self.team.rules.in_turn;
        if self.manages() {
            let turn = self.turn(place, slice).filter(|_| in_turn);
            return Ok(wanted.or(turn).unwrap_or(Part::Translator));
        }
        let own: Vec<&Assignment> = self
            .own()
            .filter(|a| is_at(a, place) && covers(a, slice))
            .filter(|a| wanted.is_none_or(|w| a.part == w))
            .collect();
        if own.is_empty() {
            return Err(Error::new("server.not_yours", &[]));
        }
        let open: BTreeSet<Part> = own
            .iter()
            .filter(|a| a.delivered.is_none())
            .map(|a| a.part)
            .collect();
        let Some(&first) = open.first() else {
            return Err(Error::new("server.delivered", &[]));
        };
        if !in_turn {
            return Ok(first);
        }
        match self.turn(place, slice) {
            Some(turn) if open.contains(&turn) => Ok(turn),
            // LQA comes after all of them
            None if open.contains(&Part::Lqa) => Ok(Part::Lqa),
            turn => Err(waits(turn)),
        }
    }

    /// As what the person may join and split a segment.
    ///
    /// # Errors
    /// When they may not, or not now.
    pub fn cuts(
        &self,
        place: Place<'_>,
        slice: Option<&str>,
        wanted: Option<Part>,
    ) -> Result<Part> {
        if !self.manages() && !self.team.rules.all_cut {
            return Err(Error::new("server.cuts_by_manager", &[]));
        }
        self.edits(place, slice, wanted)
    }

    /// As what the person says what becomes of an LQA error. LQA comes after all others, so it does not matter whether
    /// they have delivered.
    ///
    /// # Errors
    /// When they are nothing there.
    pub fn answers(
        &self,
        place: Place<'_>,
        slice: Option<&str>,
        wanted: Option<Part>,
    ) -> Result<Part> {
        if self.manages() {
            return Ok(wanted.unwrap_or(Part::Translator));
        }
        let own = self
            .own()
            .filter(|a| is_at(a, place) && covers(a, slice))
            .map(|a| a.part)
            .filter(|p| wanted.is_none_or(|w| *p == w));
        own.min().ok_or_else(|| Error::new("server.not_yours", &[]))
    }

    /// Whether the work of an assignment may be handed in now. A manager may do it for anybody.
    ///
    /// # Errors
    /// When it is somebody else's, or handed in already, or a step before it is not.
    pub fn delivers(&self, a: &Assignment) -> Result<()> {
        if !self.manages() && !self.own().any(|own| own.id == a.id) {
            return Err(Error::new("server.not_yours", &[]));
        }
        if a.delivered.is_some() {
            return Err(Error::new("server.delivered", &[]));
        }
        let earlier = self
            .team
            .assignments
            .iter()
            .filter(|b| b.delivered.is_none() && b.part < a.part && touch(a, b))
            .map(|b| b.part)
            .min();
        earlier.map_or(Ok(()), |turn| Err(waits(Some(turn))))
    }

    /// Whether an assignment that was handed in may be opened again: by whoever handed it in, or by a manager. Not after
    /// somebody has handed in a later step of it, which was made from this one.
    ///
    /// # Errors
    /// When it may not.
    pub fn takes_back(&self, a: &Assignment) -> Result<()> {
        if !self.manages() && !self.own().any(|own| own.id == a.id) {
            return Err(Error::new("server.not_yours", &[]));
        }
        if a.delivered.is_none() {
            return Err(Error::new("server.not_delivered", &[]));
        }
        let mut all = self.team.assignments.iter();
        if all.any(|b| b.delivered.is_some() && b.part > a.part && touch(a, b)) {
            return Err(Error::new("server.delivered_later", &[]));
        }
        Ok(())
    }
}

fn waits(turn: Option<Part>) -> Error {
    match turn.and_then(Part::step) {
        Some(step) => Error::new(
            "server.turn",
            &[&omegaq_core::message::text(step.key(), &[])],
        ),
        None => Error::new("server.not_yours", &[]),
    }
}
