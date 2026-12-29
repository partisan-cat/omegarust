// SPDX-License-Identifier: GPL-3.0-or-later
//! Forgetting a person who has worked here: their account is empty at once, and then, beside the requests, another name
//! that says nothing takes the place of theirs in every project, TM and term base. A server that is ended meanwhile goes
//! on where it was. What was decided for the Java version (`ForgetPerson`): the work stays, and backups are not changed
//! but go in time.

use std::sync::{Mutex, MutexGuard, PoisonError};

use omegaq_core::{
    Error, Result,
    forget::Forgotten,
    wire::{Forget, Person},
};

use crate::{
    Server,
    gate::{Me, Said},
    http::{Answer, Call, Refusal},
    passwords,
    routes::{note, other},
    store::{self, folded},
};

const HOUR: i64 = 60 * 60 * 1000;
/// The letters of the other names: none that looks like another one.
const LETTERS: &[u8; 32] = b"abcdefghijkmnpqrstuvwxyz23456789";

/// When it did not work the last time; it is tried again after an hour.
#[derive(Default)]
pub struct Forgetting(Mutex<Option<i64>>);

impl Forgetting {
    fn failed(&self) -> MutexGuard<'_, Option<i64>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    #[must_use]
    pub fn is_stuck(&self) -> bool {
        self.failed().is_some()
    }
}

/// "person-x4k2p9".
fn stand_in() -> Result<String> {
    let bytes: [u8; 6] = passwords::random()?;
    let letters = bytes.map(|b| char::from(LETTERS[usize::from(b) % LETTERS.len()]));
    Ok(format!("person-{}", letters.iter().collect::<String>()))
}

pub fn forget(server: &Server, me: &Me, call: &Call) -> Said {
    let person = other(server, me, call)?;
    if person.id == me.person().id {
        return Err(Refusal::new(403, "server.not_yourself"));
    }
    // it cannot be undone, so nobody does it with one wrong click, or for the line below
    let asked: Forget = call.json()?;
    if folded(&asked.user) != folded(&person.user) {
        return Err(Refusal::new(400, "server.other_name"));
    }
    let instead = stand_in()?;
    server.store.begin_forgetting(person.id, &instead)?;
    note(server, me, call, "forgot_person", &instead)?;
    *server.forgetting.failed() = None;
    server.backups.wake.notify_one();
    let person: Option<Person> = server.store.person(person.id)?;
    Ok(Answer::json(&person.unwrap_or_default()))
}

/// Takes the names of everybody who is being forgotten out of the files.
pub fn work(server: &Server) {
    let now = store::now();
    if server.forgetting.failed().is_some_and(|at| now - at < HOUR) {
        return;
    }
    let all = match server.store.being_forgotten() {
        Ok(all) => all,
        Err(e) => return server.log.wrong(&format!("forgetting: {e}")),
    };
    let mut fine = true;
    for (id, of) in all {
        match everywhere(server, &of) {
            Ok(()) => server.log.did(&format!("person {id} is forgotten")),
            Err(e) => {
                fine = e.key == "server.stopping";
                if !fine {
                    server.log.wrong(&format!("forgetting person {id}: {e}"));
                }
                continue;
            }
        }
        if let Err(e) = server.store.is_forgotten(id) {
            fine = false;
            server.log.wrong(&format!("forgetting person {id}: {e}"));
        }
    }
    *server.forgetting.failed() = (!fine).then_some(now);
}

/// One that cannot be changed does not keep the name in the others.
fn everywhere(server: &Server, of: &Forgotten) -> Result<()> {
    // the projects that are open have the TMs open, too
    server.projects.let_go();
    let mut done = server.library.forget(of);
    for id in server.store.all_projects()? {
        if server.backups.is_ending() {
            return Err(Error::new("server.stopping", &[]));
        }
        let one = server.projects.forget(id, of);
        done = done.and(one.map_err(|e| Error::new("server.project_trouble", &[&id, &e])));
    }
    done
}
