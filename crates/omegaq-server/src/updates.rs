// SPDX-License-Identifier: GPL-3.0-or-later
//! The version of the editor that the server hands out. The server passes on what an administrator has put there; whether
//! it is genuine is for each editor to say.

use std::{
    fs,
    path::{Path, PathBuf},
};

use omegaq_core::{
    Error, Result,
    files::write_whole,
    update::{Signed, Update},
};

use crate::{
    Server, folder,
    gate::{Me, Said},
    http::{Answer, Call},
    routes::note,
    store,
};

/// What was signed. It is written last: a folder without it is not complete.
const LIST: &str = "release.json";

fn all(data: &Path) -> Vec<(i64, PathBuf)> {
    let there = fs::read_dir(data.join("updates"));
    let mut out: Vec<(i64, PathBuf)> = there
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| Some((e.file_name().to_str()?.parse().ok()?, e.path())))
        .collect();
    out.sort_unstable();
    out
}

/// The version that is handed out, and where its files are.
fn now(data: &Path) -> Option<(Signed, PathBuf)> {
    all(data).into_iter().rev().find_map(|(_, folder)| {
        let list = fs::read(folder.join(LIST)).ok()?;
        Some((serde_json::from_slice(&list).ok()?, folder))
    })
}

pub fn told(data: &Path) -> Option<String> {
    Some(now(data)?.0.read().ok()?.version)
}

pub fn which(server: &Server, _: &Me, _: &Call) -> Said {
    let now = now(&server.options.data).map(|(signed, _)| signed);
    Ok(Answer::json(&now))
}

pub fn package(server: &Server, _: &Me, call: &Call) -> Said {
    let none = || Error::new("server.no_update", &[]);
    let (_, folder) = now(&server.options.data).ok_or_else(none)?;
    let file = folder.join(call.number("n").unwrap_or(-1).to_string());
    if file.is_file() {
        Ok(Answer::kept(file))
    } else {
        Err(none().into())
    }
}

/// Deletes what is not handed out any more. Something that somebody is just fetching can stay, and goes the next time.
fn tidy(data: &Path, except: Option<&Path>) {
    for (_, folder) in all(data) {
        if Some(folder.as_path()) != except {
            // from then on it is not one, even if the rest stays
            let _ = fs::remove_file(folder.join(LIST));
            let _ = fs::remove_dir_all(folder);
        }
    }
}

fn unpack(from: &Path, to: &Path) -> Result<String> {
    let mut update = Update::open(from)?;
    folder(to)?;
    for n in 0..update.release.packages.len() {
        update.take(n, &to.join(n.to_string()))?;
    }
    let list = serde_json::to_vec(&update.signed).unwrap_or_default();
    write_whole(&to.join(LIST), &list)?;
    Ok(update.release.version)
}

pub fn put(server: &Server, me: &Me, call: &Call) -> Said {
    server.has_room()?;
    let data = &server.options.data;
    let newest = all(data).last().map_or(0, |(n, _)| *n);
    let name = store::now().max(newest + 1);
    let to = data.join("updates").join(name.to_string());
    let version = unpack(call.file()?, &to).map_err(|e| {
        let _ = fs::remove_dir_all(&to);
        match e.key {
            "update.not_one" => e,
            _ => Error::new("server.trouble", &[&e]),
        }
    })?;
    tidy(data, Some(&to));
    note(server, me, call, "update", &version)?;
    Ok(Answer::done())
}

pub fn take_away(server: &Server, me: &Me, call: &Call) -> Said {
    tidy(&server.options.data, None);
    note(server, me, call, "no_update", "")?;
    Ok(Answer::done())
}
