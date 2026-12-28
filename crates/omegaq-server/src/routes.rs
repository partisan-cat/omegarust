// SPDX-License-Identifier: GPL-3.0-or-later
//! Every request that the server knows, with who may make it. What is not in this list does not exist.

use base64::{Engine, engine::general_purpose::STANDARD};
use omegaq_core::{
    Error, Language, Result,
    project::{Project, Segment},
    text,
    wire::{
        Change, Given, Hello, Kind, NewPassword, Opened, Person, Row, Rows, SignIn, SignedIn, Team,
        VERSION, What, Work,
    },
};

use crate::{
    Server,
    access::{Place, Reach},
    gate::{Editing, InProject, Managed, Me, Reading, Run, Said, Seen, slices},
    http::{Answer, Call, Method, Refusal, Takes},
    passwords, store,
};

/// A request.
pub struct Route {
    pub method: Method,
    /// Under [`omegaq_core::wire::PLACE`]. `{p}` is a project, `{d}` a document, `{l}` a language, `{s}` a segment.
    pub path: &'static str,
    pub takes: Takes,
    pub run: Run,
}

const fn route(method: Method, path: &'static str, takes: Takes, run: Run) -> Route {
    Route {
        method,
        path,
        takes,
        run,
    }
}

use Method::{Delete, Get, Post, Put};
use Takes::{File, Json, Nothing};

pub const ROUTES: &[Route] = &[
    route(Get, "/hello", Nothing, Run::Anybody(hello)),
    route(Post, "/sign-in", Json, Run::Anybody(sign_in)),
    route(Post, "/sign-out", Nothing, Run::Early(sign_out)),
    route(Get, "/me", Nothing, Run::Early(who)),
    route(Post, "/me/password", Json, Run::Early(own_password)),
    route(Get, "/me/sessions", Nothing, Run::Signed(own_sessions)),
    route(Delete, "/me/sessions/{i}", Nothing, Run::Signed(end_own)),
    route(Get, "/people", Nothing, Run::Managers(people)),
    route(Post, "/people", Json, Run::Managers(add_person)),
    route(Put, "/people/{i}", Json, Run::Managers(change_person)),
    route(
        Post,
        "/people/{i}/password",
        Nothing,
        Run::Managers(reset_password),
    ),
    route(Get, "/people/{i}/sessions", Nothing, Run::Admins(sessions)),
    route(Get, "/book", Nothing, Run::Admins(book)),
    route(Get, "/projects", Nothing, Run::Signed(projects)),
    route(Post, "/projects", File, Run::Managers(bring)),
    route(Get, "/projects/{p}", Nothing, Run::Sees(project)),
    route(Delete, "/projects/{p}", Nothing, Run::Manages(remove)),
    route(Get, "/projects/{p}/file", Nothing, Run::Manages(copy)),
    route(Get, "/projects/{p}/team", Nothing, Run::Manages(team)),
    route(Put, "/projects/{p}/team", Json, Run::Manages(set_team)),
    route(
        Post,
        "/projects/{p}/assignments/{i}/deliver",
        Nothing,
        Run::Sees(deliver),
    ),
    route(
        Get,
        "/projects/{p}/documents/{d}/{l}",
        Nothing,
        Run::Reads(rows),
    ),
    route(
        Post,
        "/projects/{p}/documents/{d}/{l}/{s}",
        Json,
        Run::Edits(change),
    ),
];

/// The most segments in one answer.
const ROWS: usize = 500;

fn hello(server: &Server, _: &Call) -> Said {
    Ok(Answer::json(&Hello {
        program: "OmegaQ".into(),
        version: VERSION,
        certificate: server.authority.as_ref().map(|a| STANDARD.encode(a.der())),
    }))
}

// ----- signing in

fn sign_in(server: &Server, call: &Call) -> Said {
    let asked: SignIn = call.json()?;
    let from = call.address.to_string();
    let user = store::folded(&asked.user);
    let known = server.store.by_user(&user)?;
    let Some(wait) = server.sign_ins.attempt(&user, call.address) else {
        return Err(Refusal::new(429, "server.wait"));
    };
    let hash = known.as_ref().map(|(_, hash)| hash.as_str());
    let right = passwords::is_right(&asked.password, hash);
    match known {
        Some((person, _)) if right && person.active => {
            server.sign_ins.right(&user, call.address);
            let (token, kept) = passwords::token()?;
            let device = clean(&asked.device, 100);
            server.store.add_session(person.id, &kept, &device, &from)?;
            server
                .store
                .note(Some(person.id), &from, "signed_in", &device)?;
            Ok(Answer::json(&SignedIn::Token { token, person }))
        }
        known => {
            // what somebody has typed in place of a name can be a password
            let (id, about) = match &known {
                Some((p, _)) => (Some(p.id), p.user.as_str()),
                None => (None, "(not an account)"),
            };
            server.store.note(id, &from, "refused", about)?;
            Err(Refusal::new(401, "server.wrong").after(wait))
        }
    }
}

fn sign_out(server: &Server, me: &Me, _: &Call) -> Said {
    server.store.end_session(me.person().id, me.session())?;
    Ok(Answer::done())
}

fn who(_: &Server, me: &Me, _: &Call) -> Said {
    Ok(Answer::json(me.person()))
}

fn own_password(server: &Server, me: &Me, call: &Call) -> Said {
    let asked: NewPassword = call.json()?;
    let person = me.person();
    let Some(wait) = server
        .sign_ins
        .attempt(&store::folded(&person.user), call.address)
    else {
        return Err(Refusal::new(429, "server.wait"));
    };
    let known = server.store.by_user(&person.user)?;
    if !passwords::is_right(&asked.old, known.as_ref().map(|(_, h)| h.as_str())) {
        return Err(Refusal::new(403, "server.wrong_old").after(wait));
    }
    server
        .sign_ins
        .right(&store::folded(&person.user), call.address);
    passwords::fit(&asked.new, &person.user)?;
    if asked.new == asked.old {
        return Err(Error::new("server.password_same", &[]).into());
    }
    let hash = passwords::hash(&asked.new)?;
    server
        .store
        .set_password(person.id, &hash, false, me.session())?;
    note(server, me, call, "own_password", "")?;
    Ok(Answer::done())
}

fn own_sessions(server: &Server, me: &Me, _: &Call) -> Said {
    let mut all = server.store.sessions(me.person().id)?;
    for s in &mut all {
        s.this = s.id == me.session();
    }
    Ok(Answer::json(&all))
}

fn end_own(server: &Server, me: &Me, call: &Call) -> Said {
    let id = call.number("i").unwrap_or_default();
    if !server.store.end_session(me.person().id, id)? {
        return Err(Refusal::new(404, "server.no_session"));
    }
    Ok(Answer::done())
}

// ----- people

fn note(server: &Server, me: &Me, call: &Call, what: &str, about: &str) -> Result<()> {
    let from = call.address.to_string();
    server.store.note(Some(me.person().id), &from, what, about)
}

/// A text for a line: without control characters, and not longer than `most`.
fn clean(text: &str, most: usize) -> String {
    text.trim()
        .chars()
        .filter(|c| !c.is_control())
        .take(most)
        .collect()
}

fn checked(p: Person) -> Result<Person> {
    let odd = |s: &str| {
        // the marks that turn the direction of a text make one name look like another
        let turns = |c: char| {
            ('\u{200b}'..='\u{200f}').contains(&c) || ('\u{202a}'..='\u{202e}').contains(&c)
        };
        s.chars()
            .any(|c| c.is_control() || "<>\"&".contains(c) || turns(c))
            || s.chars().any(|c| ('\u{2066}'..='\u{2069}').contains(&c))
    };
    let (user, name, email) = (p.user.trim(), p.name.trim(), p.email.trim());
    let name = if name.is_empty() { user } else { name };
    let length = |s: &str| s.chars().count();
    if user.is_empty() || length(user) > 50 || odd(user) || user.contains(char::is_whitespace) {
        return Err(Error::new("server.odd_user", &[&50]));
    }
    if length(name) > 100 || odd(name) {
        return Err(Error::new("server.odd_name", &[&100]));
    }
    let is_email = email
        .split_once('@')
        .is_some_and(|(a, b)| !a.is_empty() && b.contains('.'));
    if !email.is_empty() && (length(email) > 254 || odd(email) || !is_email) {
        return Err(Error::new("server.odd_email", &[]));
    }
    let (user, name, email) = (user.to_owned(), name.to_owned(), email.to_owned());
    Ok(Person {
        user,
        name,
        email,
        ..p
    })
}

fn people(server: &Server, _: &Me, _: &Call) -> Said {
    Ok(Answer::json(&server.store.people()?))
}

fn add_person(server: &Server, me: &Me, call: &Call) -> Said {
    let mut person = checked(call.json()?)?;
    me.may_change(&person)?;
    (person.active, person.new_password) = (true, true);
    let password = passwords::made()?;
    let person = server
        .store
        .add_person(&person, &passwords::hash(&password)?)?;
    note(server, me, call, "added_person", &person.user)?;
    Ok(Answer::json(&Given { person, password }))
}

/// The account of the address, if this person may change it.
fn other(server: &Server, me: &Me, call: &Call) -> std::result::Result<Person, Refusal> {
    let id = call.number("i").unwrap_or_default();
    let other = server.store.person(id)?;
    let other = other.ok_or_else(|| Refusal::new(404, "server.no_person"))?;
    me.may_change(&other)?;
    Ok(other)
}

fn change_person(server: &Server, me: &Me, call: &Call) -> Said {
    let before = other(server, me, call)?;
    let asked: Person = call.json()?;
    let person = checked(Person {
        id: before.id,
        user: before.user,
        new_password: before.new_password,
        ..asked
    })?;
    // nobody makes more of somebody than they may change
    me.may_change(&person)?;
    server.store.change_person(&person)?;
    let state = if person.active {
        person.kind.name()
    } else {
        "not in use"
    };
    note(
        server,
        me,
        call,
        "changed_person",
        &format!("{}: {state}", person.user),
    )?;
    Ok(Answer::json(&person))
}

fn reset_password(server: &Server, me: &Me, call: &Call) -> Said {
    let mut person = other(server, me, call)?;
    if person.id == me.person().id {
        // with the old one: whoever finds an open program cannot take the account
        return Err(Refusal::new(403, "server.own_password"));
    }
    let password = passwords::made()?;
    server
        .store
        .set_password(person.id, &passwords::hash(&password)?, true, 0)?;
    note(server, me, call, "new_password", &person.user)?;
    person.new_password = true;
    Ok(Answer::json(&Given { person, password }))
}

fn sessions(server: &Server, _: &Me, call: &Call) -> Said {
    let id = call.number("i").unwrap_or_default();
    Ok(Answer::json(&server.store.sessions(id)?))
}

fn book(server: &Server, _: &Me, _: &Call) -> Said {
    Ok(Answer::json(&server.store.book()?))
}

// ----- projects

fn projects(server: &Server, me: &Me, _: &Call) -> Said {
    Ok(Answer::json(&me.projects(server)?))
}

/// Takes in a project from somebody's computer.
fn bring(server: &Server, me: &Me, call: &Call) -> Said {
    let file = call.file()?;
    Project::vouch(file)?;
    let mut project = Project::open(file, &me.person().name)?;
    // nothing of it leads to other files of this computer
    project.forget_places()?;
    let name = clean(project.name(), 200);
    let targets: Vec<Language> = project.targets().cloned().collect();
    let source = project.source().clone();
    project.settle()?;
    drop(project);
    let id = server
        .store
        .add_project(&name, &source, &targets, me.person().id)?;
    if let Err(e) = server.projects.take(id, file) {
        server.store.remove_project(id)?;
        return Err(e.into());
    }
    note(server, me, call, "brought", &name)?;
    let all = server.store.project(id)?.unwrap_or_default();
    Ok(Answer::json(&omegaq_core::wire::Listed {
        manager: true,
        ..all
    }))
}

fn project(server: &Server, seen: &Seen, _: &Call) -> Said {
    let (person, team, about) = (
        seen.person().clone(),
        seen.team().clone(),
        seen.about().clone(),
    );
    let now = store::now();
    let opened = server.projects.with(seen, move |p| {
        let ground = crate::access::Ground {
            person: &person,
            team: &team,
            now,
        };
        let mut out = Opened {
            about,
            ..Opened::default()
        };
        let cut = p.slices()?;
        for document in p.documents()? {
            if ground.manages() {
                let names = cut.get(&document.id).into_iter().flatten();
                out.slices
                    .push((document.id, names.map(|s| s.name.clone()).collect()));
            }
            for language in &out.about.targets {
                let place = Place {
                    document: document.id,
                    language,
                };
                let Some(reach) = ground.reads(place) else {
                    continue;
                };
                let slices = slices(p, document.id, language)?;
                let segments = p.segments(document.id, language)?;
                let own = segments
                    .iter()
                    .zip(&slices)
                    .filter(|(_, (_, slice))| reach.has(slice.as_deref()));
                let mut work = Work {
                    document: document.id,
                    name: document.name.clone(),
                    language: language.code().to_owned(),
                    ..Work::default()
                };
                for (s, _) in own {
                    work.segments += 1;
                    work.translated += usize::from(s.target().is_some_and(|t| !t.is_blank()));
                    for (n, by) in work.confirmed.iter_mut().zip(&s.confirmed) {
                        *n += usize::from(by.is_some());
                    }
                }
                let one = match &reach {
                    Reach::All => None,
                    Reach::Slices(names) => {
                        work.slices = names.iter().cloned().collect();
                        names.first().map(String::as_str)
                    }
                };
                work.parts = ground.parts(place).into_iter().collect();
                work.closed = ground.edits(place, one, None).err().map(Into::into);
                work.deadline = ground
                    .own()
                    .filter(|a| a.language == *language)
                    .filter(|a| {
                        a.document.is_none_or(|d| d == document.id) && a.delivered.is_none()
                    })
                    .filter_map(|a| a.deadline)
                    .min();
                out.work.push(work);
            }
        }
        Ok(out)
    })?;
    Ok(Answer::json(&opened))
}

fn remove(server: &Server, managed: &Managed, call: &Call) -> Said {
    let id = managed.project();
    server.store.remove_project(id)?;
    server.projects.close(id);
    note(
        server,
        managed.seen().me(),
        call,
        "took_away",
        &managed.seen().about().name,
    )?;
    Ok(Answer::done())
}

/// A copy of the project for somebody's computer.
fn copy(server: &Server, managed: &Managed, call: &Call) -> Said {
    let to = server.arriving()?;
    let place = to.clone();
    server.projects.with(managed, move |p| p.copy_to(&place))?;
    note(
        server,
        managed.seen().me(),
        call,
        "copied",
        &managed.seen().about().name,
    )?;
    Ok(Answer::file(to))
}

fn team(server: &Server, managed: &Managed, _: &Call) -> Said {
    with_people(server, managed.seen().team().clone())
}

/// A team with the names of those in it.
fn with_people(server: &Server, mut team: Team) -> Said {
    team.people = server.store.people()?;
    let named = |p: &Person| {
        team.managers.contains(&p.id) || team.assignments.iter().any(|a| a.person == p.id)
    };
    let people = team.people.iter().filter(|p| named(p)).cloned().collect();
    team.people = people;
    Ok(Answer::json(&team))
}

fn set_team(server: &Server, managed: &Managed, call: &Call) -> Said {
    let mut asked: Team = call.json()?;
    let people = server.store.people()?;
    let find = |id: i64| people.iter().find(|p| p.id == id);
    let before = managed.seen().team();
    for id in &asked.managers {
        let fits = find(*id).is_some_and(|p| p.kind >= Kind::Manager);
        if !fits && !before.managers.contains(id) {
            return Err(
                Error::new("server.no_manager", &[&find(*id).map_or("", |p| &p.name)]).into(),
            );
        }
    }
    let about = managed.seen().about();
    let (documents, slices) = server.projects.with(managed, |p| {
        let documents: Vec<i64> = p.documents()?.iter().map(|d| d.id).collect();
        Ok((documents, p.slices()?))
    })?;
    for a in &mut asked.assignments {
        // what is there already stays, also for somebody who has left
        if before.assignments.iter().any(|b| b == a) {
            continue;
        }
        let has = |d: i64| documents.contains(&d);
        let slice_there = match (&a.slice, a.document) {
            (None, _) => true,
            (Some(_), None) => false,
            (Some(name), Some(d)) => slices
                .get(&d)
                .is_some_and(|all| all.iter().any(|s| s.name == *name)),
        };
        if !find(a.person).is_some_and(|p| p.active)
            || !about.targets.contains(&a.language)
            || !a.document.is_none_or(has)
            || !slice_there
        {
            return Err(Error::new("server.odd_assignment", &[]).into());
        }
        a.delivered = a.delivered.map(|at| at.min(store::now()));
    }
    server.store.set_team(managed.project(), &asked)?;
    note(server, managed.seen().me(), call, "team", &about.name)?;
    with_people(server, server.store.team(managed.project())?)
}

fn deliver(server: &Server, seen: &Seen, call: &Call) -> Said {
    let id = call.number("i").unwrap_or_default();
    let ground = seen.ground();
    let visible =
        |a: &&omegaq_core::wire::Assignment| ground.manages() || a.person == seen.person().id;
    let one = seen
        .team()
        .assignments
        .iter()
        .filter(visible)
        .find(|a| a.id == id);
    let one = one.ok_or_else(|| Refusal::new(404, "server.no_assignment"))?;
    ground.delivers(one)?;
    server.store.deliver(seen.project(), id)?;
    note(server, seen.me(), call, "delivered", &seen.about().name)?;
    Ok(Answer::done())
}

// ----- segments

/// A segment as it is sent.
#[must_use]
pub fn row(s: &Segment, number: usize) -> Row {
    Row {
        id: s.id,
        number,
        name: s.name.clone(),
        context: s.context.clone(),
        source: s.source.spelled(),
        target: s.target().map(text::Text::spelled),
        draft: s.draft.is_some(),
        confirmed: s.confirmed.each_ref().map(Option::is_some),
        locked: s.locked,
        version: s.version,
    }
}

fn rows(server: &Server, reading: &Reading, call: &Call) -> Said {
    let from = call.from();
    let (document, language) = (reading.document(), reading.language().clone());
    let reach = reading.reach().clone();
    let rows = server.projects.with(reading, move |p| {
        let slices = slices(p, document, &language)?;
        let segments = p.segments(document, &language)?;
        let mut own = segments
            .iter()
            .zip(&slices)
            .enumerate()
            .skip(from)
            .filter(|(_, (_, (_, slice)))| reach.has(slice.as_deref()));
        let rows = own
            .by_ref()
            .take(ROWS)
            .map(|(i, (s, _))| row(s, i + 1))
            .collect();
        Ok(Rows {
            rows,
            next: own.next().map(|(i, _)| i),
        })
    })?;
    Ok(Answer::json(&rows))
}

fn change(editing: &Editing, project: &mut Project, change: &Change) -> Result<()> {
    let segment = editing.segment();
    let (id, language, role) = (segment.id, editing.language(), editing.role());
    let known = |text: &String| {
        if text.chars().count() > 100_000 {
            return Err(Error::new("server.too_long", &[]));
        }
        Ok(omegaq_core::Text::from_spelled(text, &segment.source))
    };
    let text = change.text.as_ref().map(known).transpose()?;
    match change.what {
        What::Draft => project.keep_draft(id, language, role, &text.unwrap_or_default()),
        What::Confirm => project.confirm(id, language, role, editing.order(), text.as_ref()),
        What::Reopen => project.take_back(id, language, role),
    }
}
