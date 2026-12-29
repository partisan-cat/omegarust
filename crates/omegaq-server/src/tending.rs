// SPDX-License-Identifier: GPL-3.0-or-later
//! What administrators see of the server itself: its disk, its backups, and what was taken away. Only here something is
//! deleted for good.

use omegaq_core::{
    Error, Result,
    project::Project,
    wire::{Gone, Health, Sort, Thing},
};

use crate::{
    Server, disk,
    gate::{Me, Said},
    http::{Answer, Call, Refusal},
    library::day_and_time,
    routes::note,
    store, updates,
};

pub fn health(server: &Server, _: &Me, _: &Call) -> Said {
    let data = &server.options.data;
    Ok(Answer::json(&Health {
        program: env!("CARGO_PKG_VERSION").into(),
        editor: updates::told(data),
        since: server.since,
        now: store::now(),
        data: data.display().to_string(),
        disk: disk::told(data, server.options.room),
        projects: disk::size(&data.join("projects")),
        library: disk::size(&data.join("library")),
        backups: server.backups.told(),
        trouble: trouble(server),
        signed_in: server.store.signed_in()?,
        open: server.projects.count(),
        memory: memory(),
    }))
}

/// What somebody should look at, by the names that the programs have texts for.
fn trouble(server: &Server) -> Vec<String> {
    let full = server.has_room().is_err();
    let backup = !server.backups.are_well(server.since);
    let database = server.store.all_projects().is_err();
    let forgetting = server.forgetting.is_stuck();
    [
        (full, "disk"),
        (backup, "backup"),
        (database, "database"),
        (forgetting, "forgetting"),
    ]
    .into_iter()
    .filter(|(is, _)| *is)
    .map(|(_, name)| name.to_owned())
    .collect()
}

pub fn well(server: &Server, _: &Call) -> Said {
    if trouble(server).is_empty() {
        Ok(Answer::done())
    } else {
        Err(Refusal::new(503, "server.unwell"))
    }
}

pub fn log(server: &Server, _: &Me, _: &Call) -> Said {
    Ok(Answer::json(&server.log.last_wrong()))
}

/// The memory that the server uses, where the computer says it to everybody.
fn memory() -> Option<u64> {
    let said = std::fs::read_to_string("/proc/self/status").ok()?;
    let line = said.lines().find_map(|l| l.strip_prefix("VmRSS:"))?;
    let kb: u64 = line.trim().strip_suffix("kB")?.trim().parse().ok()?;
    Some(kb * 1024)
}

// ----- backups

pub fn back_up(server: &Server, me: &Me, call: &Call) -> Said {
    server.backups.ask_for_one()?;
    note(server, me, call, "backup", "")?;
    Ok(Answer::done())
}

/// The backup of the address.
fn backup(call: &Call) -> i64 {
    call.number("b").unwrap_or_default()
}

pub fn check(server: &Server, _: &Me, call: &Call) -> Said {
    server.backups.ask_to_check(backup(call))?;
    Ok(Answer::done())
}

pub fn projects(server: &Server, _: &Me, call: &Call) -> Said {
    Ok(Answer::json(&server.backups.projects(backup(call))?))
}

/// Puts a project of a backup beside those that are there: what somebody has done since stays where it is.
pub fn take_out(server: &Server, me: &Me, call: &Call) -> Said {
    let (made, id) = (backup(call), call.number("i").unwrap_or_default());
    let all = server.backups.projects(made)?;
    let old = all.into_iter().find(|p| p.id == id);
    let old = old.ok_or_else(|| Error::new("server.no_project", &[]))?;
    let name = format!("{} ({} UTC)", old.name, day_and_time(made));
    let to = server.arriving()?;
    let done = server.backups.take_out(made, id, &to).and_then(|from| {
        // it can be one of an earlier version of the program
        let mut project = Project::open(&to, "")?;
        for of in server.store.forgotten_in(&from)? {
            project.forget(&of)?;
        }
        project.settle()?;
        drop(project);
        server.store.add_from(&from, id, &name, me.person().id)
    });
    let new = done.and_then(|new| match server.projects.take(new, &to) {
        Ok(()) => Ok(new),
        Err(e) => {
            server.store.remove_project(new)?;
            server.store.forget(Thing::Project, new)?;
            Err(e)
        }
    });
    if new.is_err() {
        let _ = crate::projects::delete(&to);
    }
    let new = new?;
    note(server, me, call, "from_backup", &name)?;
    Ok(Answer::json(
        &server.store.project(new)?.unwrap_or_default(),
    ))
}

// ----- what was taken away

pub fn taken_away(server: &Server, _: &Me, _: &Call) -> Said {
    let mut all = server.store.taken_away()?;
    for one in &mut all {
        one.size = match sort(one.thing) {
            Some(sort) => server.library.size_of_taken(sort, one.id),
            None => {
                let file = server.projects.file(one.id);
                std::fs::metadata(file).map(|m| m.len()).unwrap_or_default()
            }
        };
    }
    Ok(Answer::json(&all))
}

fn sort(thing: Thing) -> Option<Sort> {
    match thing {
        Thing::Project => None,
        Thing::Tm => Some(Sort::Tm),
        Thing::Terms => Some(Sort::Terms),
    }
}

/// What the address means, if it was taken away. What is in use cannot be deleted here.
fn gone(server: &Server, call: &Call, library: bool) -> Result<Gone> {
    let id = call.number("i").unwrap_or_default();
    let all = server.store.taken_away()?.into_iter();
    let mut all = all.filter(|g| sort(g.thing).is_some() == library);
    all.find(|g| g.id == id)
        .ok_or_else(|| Error::new("server.not_taken_away", &[]))
}

pub fn project_back(server: &Server, me: &Me, call: &Call) -> Said {
    let one = gone(server, call, false)?;
    if !server.projects.file(one.id).is_file() {
        return Err(Refusal::new(404, "server.no_project"));
    }
    server.store.project_back(one.id)?;
    note(server, me, call, "put_back", &one.name)?;
    Ok(Answer::done())
}

pub fn delete_project(server: &Server, me: &Me, call: &Call) -> Said {
    let one = gone(server, call, false)?;
    server.projects.delete(one.id)?;
    server.store.forget(one.thing, one.id)?;
    note(server, me, call, "deleted", &one.name)?;
    Ok(Answer::done())
}

pub fn resource_back(server: &Server, me: &Me, call: &Call) -> Said {
    let one = gone(server, call, true)?;
    let sort = sort(one.thing).unwrap_or_default();
    let what = (sort, one.id, one.name.as_str());
    server.library.put_back(server, &me.person().name, what)?;
    note(server, me, call, "put_back", &one.name)?;
    Ok(Answer::done())
}

pub fn delete_resource(server: &Server, me: &Me, call: &Call) -> Said {
    let one = gone(server, call, true)?;
    let sort = sort(one.thing).unwrap_or_default();
    server.library.delete(sort, one.id)?;
    server.store.forget(one.thing, one.id)?;
    note(server, me, call, "deleted", &one.name)?;
    Ok(Answer::done())
}
