// SPDX-License-Identifier: GPL-3.0-or-later
//! The one check that every request passes. A request is a line of [`crate::routes::ROUTES`], which says who may make
//! it; what it does gets one of the passes below, and only this file can make them. So nothing can be written that
//! forgets to ask: a function that changes a team wants a [`Managed`], and there is no other way to have one.

use std::collections::HashMap;

use omegaq_core::{
    Error, Language, Result,
    project::{Aside, Cut, Project, Segment, Worked},
    wire::{
        Change, Deed, Doing, Doings, Kind, Listed, Outcome, Part, Person, SEGMENTS, Sending, Team,
        Took, What,
    },
    workflow::{Order, Role, Step},
};

use crate::{
    Server,
    access::{Ground, Place, Reach},
    http::{Answer, Call, Refusal},
    passwords, store,
};

/// Somebody who has signed in.
pub struct Me {
    person: Person,
    session: i64,
}

/// Somebody in a project that they may see.
pub struct Seen {
    me: Me,
    project: Listed,
    team: Team,
    now: i64,
}

/// Somebody in a project that they manage.
pub struct Managed(Seen);

/// Somebody who keeps the library: a project manager or an administrator.
pub struct Keeper(Me);

/// Somebody in a project, for a language that they work in.
pub struct Speaking {
    seen: Seen,
    language: Language,
}

/// So much that somebody says about one segment is taken at a time.
const ASIDES: usize = 1000;

/// What somebody may read and change of the documents in a language that they work in.
pub struct Eyes {
    person: Person,
    team: Team,
    now: i64,
    language: Language,
}

impl Eyes {
    fn ground(&self) -> Ground<'_> {
        Ground {
            person: &self.person,
            team: &self.team,
            now: self.now,
        }
    }

    #[must_use]
    pub fn language(&self) -> &Language {
        &self.language
    }

    /// The documents that they may read something of, and how much of each.
    ///
    /// # Errors
    /// When the project cannot be read.
    pub fn documents(&self, project: &Project) -> Result<Vec<(i64, Reach)>> {
        let ground = self.ground();
        let mut out = Vec::new();
        for d in project.documents()? {
            let place = Place {
                document: d.id,
                language: &self.language,
            };
            out.extend(ground.reads(place).map(|reach| (d.id, reach)));
        }
        Ok(out)
    }
}

/// Somebody before a document in a language, of which they may read something.
pub struct Reading {
    seen: Seen,
    document: i64,
    language: Language,
    reach: Reach,
}

/// Somebody who may change a segment now.
pub struct Editing {
    language: Language,
    segment: Segment,
    role: Role,
    order: Order,
}

/// A pass for one project.
pub trait InProject {
    fn project(&self) -> i64;
    fn person(&self) -> &Person;
}

impl Me {
    #[must_use]
    pub fn person(&self) -> &Person {
        &self.person
    }

    #[must_use]
    pub fn session(&self) -> i64 {
        self.session
    }

    /// Whether this account may change another one: administrators all, project managers those of linguists.
    ///
    /// # Errors
    /// When it may not.
    pub fn may_change(&self, other: &Person) -> Result<()> {
        let fits = match self.person.kind {
            Kind::Admin => true,
            Kind::Manager => other.kind == Kind::Linguist,
            Kind::Linguist => false,
        };
        if fits {
            Ok(())
        } else {
            Err(Error::new("server.not_allowed", &[]))
        }
    }

    /// The projects that somebody may see.
    ///
    /// # Errors
    /// When the server's database cannot be read.
    pub fn projects(&self, server: &Server) -> Result<Vec<Listed>> {
        let all = self.all_seen(server)?.into_iter();
        Ok(all.map(|seen| seen.project).collect())
    }

    /// The same, each with the pass for it.
    ///
    /// # Errors
    /// When the server's database cannot be read.
    pub fn all_seen(&self, server: &Server) -> Result<Vec<Seen>> {
        let mut out = Vec::new();
        for project in server.store.projects()? {
            let team = server.store.team(project.id)?;
            let me = Self {
                person: self.person.clone(),
                session: self.session,
            };
            out.extend(see(me, project, team));
        }
        Ok(out)
    }
}

/// The pass for a project, for whoever may see it.
fn see(me: Me, mut project: Listed, team: Team) -> Option<Seen> {
    let now = store::now();
    let ground = Ground {
        person: &me.person,
        team: &team,
        now,
    };
    if !ground.sees() {
        return None;
    }
    tell(&mut project, &ground);
    Some(Seen {
        me,
        project,
        team,
        now,
    })
}

/// Leaves out of a project what somebody may not know.
fn tell(project: &mut Listed, ground: &Ground<'_>) {
    project.manager = ground.manages();
    if !project.manager {
        project
            .targets
            .retain(|l| ground.own().any(|a| a.language == *l));
    }
}

impl Seen {
    #[must_use]
    pub fn me(&self) -> &Me {
        &self.me
    }

    #[must_use]
    pub fn about(&self) -> &Listed {
        &self.project
    }

    #[must_use]
    pub fn team(&self) -> &Team {
        &self.team
    }

    #[must_use]
    pub fn ground(&self) -> Ground<'_> {
        Ground {
            person: &self.me.person,
            team: &self.team,
            now: self.now,
        }
    }
}

impl Managed {
    #[must_use]
    pub fn seen(&self) -> &Seen {
        &self.0
    }
}

impl Keeper {
    #[must_use]
    pub fn me(&self) -> &Me {
        &self.0
    }
}

impl Speaking {
    #[must_use]
    pub fn language(&self) -> &Language {
        &self.language
    }

    #[must_use]
    pub fn seen(&self) -> &Seen {
        &self.seen
    }

    /// What to ask about the documents, for the thread of the project.
    #[must_use]
    pub fn eyes(&self) -> Eyes {
        Eyes {
            person: self.seen.me.person.clone(),
            team: self.seen.team.clone(),
            now: self.seen.now,
            language: self.language.clone(),
        }
    }

    /// Whether they may add a term.
    ///
    /// # Errors
    /// When only managers do.
    pub fn may_add_terms(&self) -> Result<()> {
        if self.seen.team.rules.terms_are_managers && !self.seen.ground().manages() {
            return Err(Error::new("server.terms_are_managers", &[]));
        }
        Ok(())
    }
}

impl Reading {
    #[must_use]
    pub fn document(&self) -> i64 {
        self.document
    }

    #[must_use]
    pub fn language(&self) -> &Language {
        &self.language
    }

    #[must_use]
    pub fn reach(&self) -> &Reach {
        &self.reach
    }

    #[must_use]
    pub fn seen(&self) -> &Seen {
        &self.seen
    }
}

impl Editing {
    #[must_use]
    pub fn language(&self) -> &Language {
        &self.language
    }

    #[must_use]
    pub fn segment(&self) -> &Segment {
        &self.segment
    }

    #[must_use]
    pub fn role(&self) -> Role {
        self.role
    }

    #[must_use]
    pub fn order(&self) -> Order {
        self.order
    }
}

impl InProject for Seen {
    fn project(&self) -> i64 {
        self.project.id
    }

    fn person(&self) -> &Person {
        &self.me.person
    }
}

impl InProject for Managed {
    fn project(&self) -> i64 {
        self.0.project()
    }

    fn person(&self) -> &Person {
        self.0.person()
    }
}

impl InProject for Speaking {
    fn project(&self) -> i64 {
        self.seen.project()
    }

    fn person(&self) -> &Person {
        self.seen.person()
    }
}

impl InProject for Reading {
    fn project(&self) -> i64 {
        self.seen.project()
    }

    fn person(&self) -> &Person {
        self.seen.person()
    }
}

pub type Said = std::result::Result<Answer, Refusal>;

/// Who may make a request, and what it does with the pass that they get.
#[derive(Clone, Copy)]
pub enum Run {
    /// Anybody, without an account.
    Anybody(fn(&Server, &Call) -> Said),
    /// Whoever has signed in, also with a password that was given to them and has to be changed first.
    Early(fn(&Server, &Me, &Call) -> Said),
    /// Whoever has signed in.
    Signed(fn(&Server, &Me, &Call) -> Said),
    /// Project managers and administrators.
    Managers(fn(&Server, &Me, &Call) -> Said),
    Admins(fn(&Server, &Me, &Call) -> Said),
    /// The same, for the library.
    Library(fn(&Server, &Keeper, &Call) -> Said),
    /// Whoever may see the project of the address.
    Sees(fn(&Server, &Seen, &Call) -> Said),
    /// Whoever manages it.
    Manages(fn(&Server, &Managed, &Call) -> Said),
    /// Whoever works in the language of the address, whatever the document.
    Speaks(fn(&Server, &Speaking, &Call) -> Said),
    /// Whoever may read something of the document, in the language, of the address.
    Reads(fn(&Server, &Reading, &Call) -> Said),
    /// Whoever may change the segment of the address now.
    Edits(fn(&Editing, &mut Project, &Change) -> Result<()>),
    /// The same for many segments that somebody has worked on in a copy, in the language of the address. Each is looked at
    /// by itself.
    Sends(fn(&Editing, &mut Project, &Worked) -> Result<()>),
    /// Joining, splitting, locking and LQA. The gate says for each kind who may do it.
    Does(fn(&Editing, &mut Project, &Deed) -> Result<()>),
}

fn no_project() -> Refusal {
    Refusal::new(404, "server.no_project")
}

fn me(server: &Server, call: &Call, early: bool) -> std::result::Result<Me, Refusal> {
    let out = || Refusal::new(401, "server.sign_in");
    let token = call.token.as_deref().ok_or_else(out)?;
    let kept = passwords::kept(token);
    let (session, person) = server.store.session(&kept)?.ok_or_else(out)?;
    if person.new_password && !early {
        return Err(Refusal::new(403, "server.new_password"));
    }
    Ok(Me { person, session })
}

/// Whoever may not see a project is told the same as if there was none.
fn seen(server: &Server, call: &Call) -> std::result::Result<Seen, Refusal> {
    let me = me(server, call, false)?;
    let id = call.number("p").ok_or_else(no_project)?;
    let project = server.store.project(id)?.ok_or_else(no_project)?;
    let team = server.store.team(id)?;
    see(me, project, team).ok_or_else(no_project)
}

/// The same for a language.
fn speaking(server: &Server, call: &Call) -> std::result::Result<Speaking, Refusal> {
    let none = || Refusal::new(404, "server.no_language");
    let seen = seen(server, call)?;
    let language: Language = call
        .part("l")
        .and_then(|l| l.parse().ok())
        .ok_or_else(none)?;
    // a project tells everybody only the languages that they work in
    if !seen.project.targets.contains(&language) {
        return Err(none());
    }
    Ok(Speaking { seen, language })
}

/// The same for a document.
fn reading(server: &Server, call: &Call) -> std::result::Result<Reading, Refusal> {
    let none = || Refusal::new(404, "server.no_document");
    let seen = seen(server, call)?;
    let document = call.number("d").ok_or_else(none)?;
    let language: Language = call
        .part("l")
        .and_then(|l| l.parse().ok())
        .ok_or_else(none)?;
    let place = Place {
        document,
        language: &language,
    };
    let reach = seen.ground().reads(place).ok_or_else(none)?;
    let there = server.projects.with(&seen, move |p| {
        Ok(p.documents()?.iter().any(|d| d.id == document))
    })?;
    if !there || !seen.project.targets.contains(&language) {
        return Err(none());
    }
    Ok(Reading {
        seen,
        document,
        language,
        reach,
    })
}

fn role_of(part: Part) -> Role {
    part.step().map_or(Role::Lqa, Role::Works)
}

/// The slice that each segment of a document is in; `None` where the document is whole.
///
/// # Errors
/// When the project cannot be read.
pub fn slices(
    project: &Project,
    document: i64,
    language: &Language,
) -> Result<Vec<(i64, Option<String>)>> {
    let slicing = project.slicing(document, language)?;
    let segments = project.segments(document, language)?;
    let cut = slicing.parts.len() > 1;
    let mut part = 0;
    let places: std::collections::HashMap<i64, usize> = slicing
        .paragraphs
        .iter()
        .enumerate()
        .map(|(i, p)| (p.unit, i))
        .collect();
    Ok(segments
        .iter()
        .map(|s| {
            let at = places.get(&s.unit).copied().unwrap_or_default();
            while slicing.parts.get(part + 1).is_some_and(|p| p.start <= at) {
                part += 1;
            }
            let name = slicing.parts.get(part).map(|p| p.name.clone());
            (s.id, name.filter(|_| cut))
        })
        .collect())
}

/// Changes a segment, if the person may. All of it happens while nobody else changes the project.
fn edit(
    server: &Server,
    call: &Call,
    run: fn(&Editing, &mut Project, &Change) -> Result<()>,
) -> Said {
    let reading = reading(server, call)?;
    let id = call
        .number("s")
        .ok_or_else(|| Refusal::new(404, "server.no_segment"))?;
    let change: Change = call.json()?;
    let (person, team, now) = (
        reading.person().clone(),
        reading.seen.team.clone(),
        reading.seen.now,
    );
    let (document, language, reach) = (
        reading.document,
        reading.language.clone(),
        reading.reach.clone(),
    );
    let tms = server.library.tms(server, &reading, &language)?;
    let row = server.projects.with_desk(&reading, move |desk| {
        let none = || Error::new("server.no_segment", &[]);
        let plan = desk.plan(document, &language)?;
        let project = &mut desk.project;
        let at = *plan.places.get(&id).ok_or_else(none)?;
        let slice = plan.slice(id);
        if !reach.has(slice) {
            return Err(none());
        }
        let ground = Ground {
            person: &person,
            team: &team,
            now,
        };
        let place = Place {
            document,
            language: &language,
        };
        let part = ground.edits(place, slice, change.part)?;
        let segment = project.segment(id, &language)?;
        if segment.version != change.version {
            return Err(Error::new("server.changed", &[]));
        }
        let editing = Editing {
            language,
            segment,
            role: role_of(part),
            order: if team.rules.in_turn {
                Order::InTurn
            } else {
                Order::SameTime
            },
        };
        run(&editing, project, &change)?;
        let after = project.segment(id, &editing.language)?;
        let confirmed = change.what == What::Confirm;
        desk.changed(document, &editing.language, &[(id, confirmed)], &tms)?;
        Ok(crate::routes::row(&after, at + 1))
    })?;
    Ok(Answer::json(&row))
}

/// Takes what somebody has done in a copy. What may not go into a segment that they may read is kept beside it.
fn send(
    server: &Server,
    call: &Call,
    run: fn(&Editing, &mut Project, &Worked) -> Result<()>,
) -> Said {
    let speaking = speaking(server, call)?;
    let sending: Sending = call.json()?;
    if sending.all.len() > SEGMENTS {
        return Err(Refusal::new(413, "server.too_large"));
    }
    let tms = server.library.tms(server, &speaking, speaking.language())?;
    let eyes = speaking.eyes();
    let took = server.projects.with_desk(&speaking, move |desk| {
        let documents = eyes.documents(&desk.project)?;
        let sight = desk.sight(&eyes.language, documents)?;
        let mut changed: HashMap<i64, Vec<(i64, bool)>> = HashMap::new();
        let mut out = Vec::with_capacity(sending.all.len());
        for sent in &sending.all {
            let id = sent.segment;
            let document = desk.project.documents_of(&[id])?.into_iter().next();
            let Some(document) = document.filter(|_| sight.among.contains(&id)) else {
                out.push(Took {
                    segment: id,
                    no: Some(Error::new("server.no_segment", &[]).into()),
                    ..Took::default()
                });
                continue;
            };
            let plan = desk.plan(document, &eyes.language)?;
            let slice = plan.slice(id);
            let project = &mut desk.project;
            for (at, text) in &sent.comments {
                project.comment_from(id, &eyes.language, *at, text)?;
            }
            let place = Place {
                document,
                language: &eyes.language,
            };
            let may = |part| eyes.ground().edits(place, slice, part);
            // what a manager has chosen is still the work of whoever wrote it
            if eyes.ground().manages() && !sent.taken.is_empty() {
                let before = project.segment(id, &eyes.language)?;
                if before.version == sent.version {
                    project.take_versions(id, &eyes.language, &sent.taken)?;
                    let now = project.segment(id, &eyes.language)?;
                    if now.version != before.version {
                        let by = now.confirmed.iter().any(Option::is_some);
                        changed.entry(document).or_default().push((id, by));
                    }
                }
            }
            if !sent.settled.is_empty() && may(sending.part).is_ok() {
                project.settle_versions(id, &eyes.language, &sent.settled)?;
            }
            // which queries and pictures are about it says everybody who reads it, like a comment
            for aside in sent.asides.iter().take(ASIDES) {
                if !matches!(aside, Aside::Ignored { .. }) || may(sending.part).is_ok() {
                    project.take_aside(id, &eyes.language, aside)?;
                }
            }
            let (mut no, mut kept) = (None, false);
            let same = project.segment(id, &eyes.language)?.version == sent.version;
            // the answer to it was lost, or somebody else has done just that
            if let Some(work) = &sent.work
                && (same || !project.has_work(id, &eyes.language, work)?)
            {
                let done = if same {
                    eyes.work(project, id, may, sending.part, work, run)
                } else {
                    Err(Error::new("server.changed", &[]))
                };
                match done {
                    Ok(()) => {
                        let all = changed.entry(document).or_default();
                        all.push((id, !work.steps.is_empty()));
                    }
                    // the file cannot be written
                    Err(e) if e.key.starts_with("project.") => return Err(e),
                    Err(e) => {
                        let step = sending.part.and_then(Part::step);
                        let step = work.steps.last().copied().or(step);
                        let step = step.unwrap_or(Step::Translator);
                        // what does not fit the segment is not kept either
                        kept =
                            is_no(&e) && project.put_beside(id, &eyes.language, step, work).is_ok();
                        no = Some(e.into());
                    }
                }
            }
            out.push(Took {
                segment: id,
                no,
                kept,
                state: project.states(&eyes.language, &[id])?.pop(),
            });
        }
        for (document, these) in changed {
            desk.changed(document, &eyes.language, &these, &tms)?;
        }
        Ok(out)
    })?;
    Ok(Answer::json(&took))
}

/// Does something in segments at once. All of it or nothing.
fn does(
    server: &Server,
    call: &Call,
    run: fn(&Editing, &mut Project, &Deed) -> Result<()>,
) -> Said {
    let speaking = speaking(server, call)?;
    let doings: Doings = call.json()?;
    if doings.all.len() > SEGMENTS {
        return Err(Refusal::new(413, "server.too_large"));
    }
    let tms = server.library.tms(server, &speaking, speaking.language())?;
    let eyes = speaking.eyes();
    let outcome = server.projects.with_desk(&speaking, move |desk| {
        let documents = eyes.documents(&desk.project)?;
        let sight = desk.sight(&eyes.language, documents.clone())?;
        // where each segment is, before any is changed
        let mut places = Vec::with_capacity(doings.all.len());
        for doing in &doings.all {
            let id = doing.segment;
            let document = desk.project.documents_of(&[id])?.into_iter().next();
            let document = document.filter(|_| sight.among.contains(&id));
            let document = document.ok_or_else(|| Error::new("server.no_segment", &[]))?;
            let plan = desk.plan(document, &eyes.language)?;
            let cut = desk.project.cut_around(id, &eyes.language)?;
            places.push((document, plan.slice(id).map(str::to_owned), cut));
        }
        desk.project.together(|project| {
            for (doing, (document, slice, _)) in doings.all.iter().zip(&places) {
                let place = Place {
                    document: *document,
                    language: &eyes.language,
                };
                let part = eyes.does(project, place, slice.as_deref(), doings.part, doing)?;
                let editing = Editing {
                    language: eyes.language.clone(),
                    segment: project.segment(doing.segment, &eyes.language)?,
                    role: role_of(part),
                    order: Order::SameTime,
                };
                run(&editing, project, &doing.deed)?;
            }
            Ok(())
        })?;
        let mut out = Outcome::default();
        let mut ids = Vec::new();
        for (doing, (document, _, old)) in doings.all.iter().zip(places) {
            let now = desk.project.cut_around(doing.segment, &eyes.language)?;
            if now == old {
                ids.push(doing.segment);
                desk.changed(document, &eyes.language, &[(doing.segment, false)], &tms)?;
                continue;
            }
            let of = |cut: &Cut| -> Vec<i64> { cut.segments.iter().map(|(id, ..)| *id).collect() };
            let (old, new) = (of(&old), of(&now));
            let gone: Vec<i64> = old.iter().filter(|id| !new.contains(id)).copied().collect();
            let come: Vec<i64> = new.iter().filter(|id| !old.contains(id)).copied().collect();
            desk.recut(document, &eyes.language, &gone, &come, &tms)?;
            ids.extend(new);
            out.cuts.push(now);
        }
        ids.sort_unstable();
        ids.dedup();
        out.states = desk.project.states(&eyes.language, &ids)?;
        out.shape = desk.sight(&eyes.language, documents)?.shape;
        out.ground = desk.ground();
        Ok(out)
    })?;
    Ok(Answer::json(&outcome))
}

/// The segment is not to be changed so, and nothing is broken.
fn is_no(e: &Error) -> bool {
    [
        "server.changed",
        "server.not_yours",
        "server.delivered",
        "server.turn",
    ]
    .contains(&e.key)
        || e.key.starts_with("workflow.")
        || e.key.starts_with("segment.")
}

impl Eyes {
    /// As what somebody may do this to a segment.
    fn does(
        &self,
        project: &Project,
        place: Place<'_>,
        slice: Option<&str>,
        wanted: Option<Part>,
        doing: &Doing,
    ) -> Result<Part> {
        let ground = self.ground();
        // an error has to be one of this segment, and somebody else's is theirs
        let own = |error: i64| {
            let all = project.lqa_errors(doing.segment, &self.language)?;
            let one = all.into_iter().find(|e| e.id == error);
            one.ok_or_else(|| Error::new("lqa.gone", &[]))
        };
        match &doing.deed {
            Deed::Join | Deed::Split { .. } => ground.cuts(place, slice, wanted),
            Deed::Uncut { now } => {
                // all of them are of the same unit, as the segment itself, so also of its slice
                let cut = project.cut_around(doing.segment, &self.language)?;
                let there = |id: i64| cut.segments.iter().any(|(s, ..)| *s == id);
                if !now.iter().all(|(id, _)| there(*id)) {
                    return Err(Error::new("server.no_segment", &[]));
                }
                ground.cuts(place, slice, wanted)
            }
            Deed::Lock { .. } if ground.manages() => Ok(wanted.unwrap_or(Part::Translator)),
            Deed::Lock { .. } => Err(Error::new("server.not_allowed", &[])),
            Deed::Record { error: None, .. } => ground.edits(place, slice, wanted),
            Deed::Record {
                error: Some(error), ..
            }
            | Deed::Unrecord { error } => {
                if own(*error)?.by != self.person.name && !ground.manages() {
                    return Err(Error::new("server.not_yours", &[]));
                }
                ground.edits(place, slice, wanted)
            }
            Deed::Answer { error, .. } => {
                own(*error)?;
                ground.answers(place, slice, wanted)
            }
        }
    }

    /// Does what somebody has done to a segment, once for each step that they have confirmed: all of it or nothing.
    fn work(
        &self,
        project: &mut Project,
        id: i64,
        may: impl Fn(Option<Part>) -> Result<Part>,
        wanted: Option<Part>,
        work: &Worked,
        run: fn(&Editing, &mut Project, &Worked) -> Result<()>,
    ) -> Result<()> {
        let mut parts: Vec<Option<Part>> = Vec::new();
        for step in &work.steps {
            let of = Part::ALL.into_iter().find(|p| p.step() == Some(*step));
            // what they have confirmed long ago, as something that they are not any more, is there already
            let has = project.segment(id, &self.language)?;
            let there = has.confirmed[*step as usize].as_ref();
            if !there.is_some_and(|c| c.by == self.person.name) || work.steps.len() == 1 {
                parts.push(of);
            }
        }
        if parts.is_empty() {
            parts.push(wanted);
        }
        project.together(|project| {
            for part in parts {
                let part = may(part)?;
                let editing = Editing {
                    language: self.language.clone(),
                    segment: project.segment(id, &self.language)?,
                    role: role_of(part),
                    order: if self.team.rules.in_turn {
                        Order::InTurn
                    } else {
                        Order::SameTime
                    },
                };
                run(&editing, project, work)?;
            }
            Ok(())
        })
    }
}

/// Whether somebody may make this request, before anything of it is read.
///
/// # Errors
/// When they may not.
pub fn may(server: &Server, run: Run, call: &Call) -> std::result::Result<Option<i64>, Refusal> {
    let me = match run {
        Run::Anybody(_) => return Ok(None),
        Run::Early(_) => me(server, call, true)?,
        Run::Signed(_) => me(server, call, false)?,
        Run::Managers(_) | Run::Library(_) => at_least(Kind::Manager, me(server, call, false)?)?,
        Run::Admins(_) => at_least(Kind::Admin, me(server, call, false)?)?,
        Run::Sees(_) => seen(server, call)?.me,
        Run::Speaks(_) | Run::Sends(_) | Run::Does(_) => speaking(server, call)?.seen.me,
        Run::Manages(_) => managed(server, call)?.0.me,
        Run::Reads(_) | Run::Edits(_) => reading(server, call)?.seen.me,
    };
    Ok(Some(me.person.id))
}

fn at_least(kind: Kind, me: Me) -> std::result::Result<Me, Refusal> {
    if me.person.kind >= kind {
        Ok(me)
    } else {
        Err(Refusal::new(403, "server.not_allowed"))
    }
}

fn managed(server: &Server, call: &Call) -> std::result::Result<Managed, Refusal> {
    let seen = seen(server, call)?;
    if !seen.ground().manages() {
        return Err(Refusal::new(403, "server.not_allowed"));
    }
    Ok(Managed(seen))
}

/// Does what a request asks for, if whoever makes it may. It asks again, as reading the request can take long.
///
/// # Errors
/// When they may not, or it cannot be done.
pub fn pass(server: &Server, run: Run, call: &Call) -> Said {
    match run {
        Run::Anybody(f) => f(server, call),
        Run::Early(f) => f(server, &me(server, call, true)?, call),
        Run::Signed(f) => f(server, &me(server, call, false)?, call),
        Run::Managers(f) => {
            let me = at_least(Kind::Manager, me(server, call, false)?)?;
            f(server, &me, call)
        }
        Run::Admins(f) => {
            let me = at_least(Kind::Admin, me(server, call, false)?)?;
            f(server, &me, call)
        }
        Run::Library(f) => {
            let me = at_least(Kind::Manager, me(server, call, false)?)?;
            f(server, &Keeper(me), call)
        }
        Run::Speaks(f) => f(server, &speaking(server, call)?, call),
        Run::Sees(f) => f(server, &seen(server, call)?, call),
        Run::Manages(f) => f(server, &managed(server, call)?, call),
        Run::Reads(f) => f(server, &reading(server, call)?, call),
        Run::Edits(f) => edit(server, call, f),
        Run::Sends(f) => send(server, call, f),
        Run::Does(f) => does(server, call, f),
    }
}
