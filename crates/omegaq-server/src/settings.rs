// SPDX-License-Identifier: GPL-3.0-or-later
//! The settings of a project, which its managers change and every copy has, and the pictures in its Excel documents, which
//! no copy has.

use std::collections::BTreeSet;

use omegaq_core::{
    Error,
    files::write_whole,
    screenshots::Picture,
    wire::{No, Pictured, Settings},
};

use crate::{
    Server,
    building::told,
    gate::{Managed, Said, Speaking},
    http::{Answer, Call, Refusal},
    routes::{clean, note},
};

/// The most settings of one request.
const MOST: usize = 100;

/// Those that the person's copy has.
pub fn settings(server: &Server, speaking: &Speaking, _: &Call) -> Said {
    let (language, manages) = (
        speaking.language().clone(),
        speaking.seen().ground().manages(),
    );
    let all: Settings = server
        .projects
        .with(speaking, move |p| p.settings(&language, manages))?;
    Ok(Answer::json(&all))
}

/// Takes what a manager has changed. For each of them, why not.
pub fn change(server: &Server, managed: &Managed, call: &Call) -> Said {
    let asked: Settings = call.json()?;
    if asked.len() > MOST {
        return Err(Refusal::new(413, "server.too_large"));
    }
    let names: BTreeSet<String> = asked.iter().map(|(key, _)| key.clone()).collect();
    let done = server.projects.with(managed, move |p| {
        let one = |(key, value): &(String, String)| p.change_setting(key, value).err();
        Ok(asked.iter().map(one).collect::<Vec<Option<Error>>>())
    })?;
    let done: Vec<Option<No>> = done
        .into_iter()
        .map(|e| e.map(|e| No::from(told(e).error)))
        .collect();
    if done.iter().any(Option::is_none) {
        let seen = managed.seen();
        let names: Vec<String> = names.into_iter().collect();
        let about = clean(&format!("{}: {}", seen.about().name, names.join(", ")), 500);
        note(server, seen.me(), call, "settings_changed", &about)?;
    }
    Ok(Answer::json(&done))
}

/// The pictures in the documents that are about segments of the person.
pub fn pictures(server: &Server, speaking: &Speaking, _: &Call) -> Said {
    let eyes = speaking.eyes();
    let all: Pictured = server.projects.with_desk(speaking, move |desk| {
        let documents = eyes.documents(&desk.project)?;
        let sight = desk.sight(eyes.language(), documents)?;
        let all = desk.pictured(eyes.language())?;
        let own = all.iter().filter(|(id, _)| sight.among.contains(id));
        let mut out: Pictured = own.map(|(id, all)| (*id, all.clone())).collect();
        out.sort_by_key(|(id, _)| *id);
        Ok(out)
    })?;
    Ok(Answer::json(&all))
}

/// One of the pictures of a segment, by its place among them.
pub fn picture(server: &Server, speaking: &Speaking, call: &Call) -> Said {
    let none = || Refusal::new(404, "server.no_picture");
    let segment = call.number("s").ok_or_else(none)?;
    let at = call.number("n").and_then(|n| usize::try_from(n).ok());
    let at = at.ok_or_else(none)?;
    let to = server.arriving()?;
    let (place, eyes) = (to.clone(), speaking.eyes());
    server.projects.with_desk(speaking, move |desk| {
        let none = || Error::new("server.no_picture", &[]);
        let documents = eyes.documents(&desk.project)?;
        let sight = desk.sight(eyes.language(), documents)?;
        let all = desk.pictured(eyes.language())?;
        let own = all.get(&segment).filter(|_| sight.among.contains(&segment));
        let Some(Picture::Part(inside, part)) = own.and_then(|all| all.get(at)) else {
            return Err(none());
        };
        let omegaq_core::screenshots::Inside::Document(document) = inside else {
            return Err(none());
        };
        let bytes = desk.project.picture(*document, part).map_err(|_| none())?;
        write_whole(&place, &bytes)
    })?;
    Ok(Answer::file(to))
}
