// SPDX-License-Identifier: GPL-3.0-or-later
//! The one check that every request passes. A request is a line of [`crate::routes::ROUTES`], which says who may make
//! it; what it does gets one of the passes below, and only this file can make them. So nothing can be written that
//! forgets to ask: a function that changes a team wants a [`Managed`], and there is no other way to have one.

use omegaq_core::{
    Error, Language, Result,
    project::{Project, Segment},
    wire::{Change, Kind, Listed, Part, Person, Team},
    workflow::{Order, Role},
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
        let mut out = Vec::new();
        for mut project in server.store.projects()? {
            let team = server.store.team(project.id)?;
            let ground = Ground {
                person: &self.person,
                team: &team,
                now: store::now(),
            };
            if ground.sees() {
                tell(&mut project, &ground);
                out.push(project);
            }
        }
        Ok(out)
    }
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
    /// Whoever may see the project of the address.
    Sees(fn(&Server, &Seen, &Call) -> Said),
    /// Whoever manages it.
    Manages(fn(&Server, &Managed, &Call) -> Said),
    /// Whoever may read something of the document, in the language, of the address.
    Reads(fn(&Server, &Reading, &Call) -> Said),
    /// Whoever may change the segment of the address now.
    Edits(fn(&Editing, &mut Project, &Change) -> Result<()>),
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
    let mut project = server.store.project(id)?.ok_or_else(no_project)?;
    let team = server.store.team(id)?;
    let now = store::now();
    let ground = Ground {
        person: &me.person,
        team: &team,
        now,
    };
    if !ground.sees() {
        return Err(no_project());
    }
    tell(&mut project, &ground);
    Ok(Seen {
        me,
        project,
        team,
        now,
    })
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
    let row = server.projects.with(&reading, move |project| {
        let none = || Error::new("server.no_segment", &[]);
        let all = slices(project, document, &language)?;
        let at = all.iter().position(|(s, _)| *s == id).ok_or_else(none)?;
        let slice = all[at].1.as_deref();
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
        Ok(crate::routes::row(&after, at + 1))
    })?;
    Ok(Answer::json(&row))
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
        Run::Managers(_) => at_least(Kind::Manager, me(server, call, false)?)?,
        Run::Admins(_) => at_least(Kind::Admin, me(server, call, false)?)?,
        Run::Sees(_) => seen(server, call)?.me,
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
        Run::Sees(f) => f(server, &seen(server, call)?, call),
        Run::Manages(f) => f(server, &managed(server, call)?, call),
        Run::Reads(f) => f(server, &reading(server, call)?, call),
        Run::Edits(f) => edit(server, call, f),
    }
}
