// SPDX-License-Identifier: GPL-3.0-or-later
//! What the server knows of people, sign-ins and projects. The projects themselves are in `projects.rs`.

use std::{
    path::Path,
    sync::{Mutex, MutexGuard, PoisonError},
    time::{SystemTime, UNIX_EPOCH},
};

use omegaq_core::{
    Error, Language, Result,
    wire::{Assignment, Kind, Line, Listed, Part, Person, Rules, Session, Team},
};
use rusqlite::{Connection, OptionalExtension, Row, params};

/// "OmS1": says that an `SQLite` file is a server's.
const APPLICATION: i32 = 0x4F6D_5331;
const SCHEMA: i32 = 1;

const DAY: i64 = 24 * 60 * 60 * 1000;
/// How long the book goes back.
const BOOK: i64 = 90 * DAY;
/// A sign-in that nobody has used for so long is over.
const UNUSED: i64 = 30 * DAY;
/// The time of the last use is written this often only.
const MINUTE: i64 = 60 * 1000;

pub struct Store(Mutex<Connection>);

/// Milliseconds since 1970.
#[must_use]
pub fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .ok()
        .and_then(|d| i64::try_from(d.as_millis()).ok())
        .unwrap_or_default()
}

fn kind_of(name: &str) -> Kind {
    // what nobody knows may the least
    Kind::ALL
        .into_iter()
        .find(|k| k.name() == name)
        .unwrap_or_default()
}

const PERSON: &str = "p.id, p.user, p.name, p.email, p.kind, p.active, p.new_password";

fn person(r: &Row<'_>) -> rusqlite::Result<Person> {
    Ok(Person {
        id: r.get(0)?,
        user: r.get(1)?,
        name: r.get(2)?,
        email: r.get(3)?,
        kind: kind_of(&r.get::<_, String>(4)?),
        active: r.get(5)?,
        new_password: r.get(6)?,
    })
}

fn assignment(r: &Row<'_>) -> rusqlite::Result<Option<Assignment>> {
    let (part, language): (String, String) = (r.get(2)?, r.get(3)?);
    let part = Part::ALL.into_iter().find(|p| p.name() == part);
    let (Some(part), Ok(language)) = (part, language.parse()) else {
        return Ok(None);
    };
    Ok(Some(Assignment {
        id: r.get(0)?,
        person: r.get(1)?,
        part,
        language,
        document: r.get(4)?,
        slice: r.get(5)?,
        deadline: r.get(6)?,
        delivered: r.get(7)?,
    }))
}

fn listed(r: &Row<'_>) -> rusqlite::Result<Listed> {
    Ok(Listed {
        id: r.get(0)?,
        name: r.get(1)?,
        source: r.get(2)?,
        targets: serde_json::from_str(&r.get::<_, String>(3)?).unwrap_or_default(),
        manager: false,
        added: r.get(4)?,
    })
}

const LISTED: &str = "SELECT id, name, source, targets, added FROM projects WHERE removed IS NULL";

impl Store {
    /// Opens the server's database, or makes it.
    ///
    /// # Errors
    /// When it is open in another program, it is something else, or it cannot be written.
    pub fn open(path: &Path) -> Result<Self> {
        let busy = |_| Error::new("server.runs_already", &[&path.display()]);
        let db = Connection::open(path)?;
        // one server at a time
        db.pragma_update(None, "locking_mode", "EXCLUSIVE")?;
        db.pragma_update_and_check(None, "journal_mode", "WAL", |_| Ok(()))
            .map_err(busy)?;
        db.pragma_update(None, "synchronous", "FULL")?;
        db.pragma_update(None, "foreign_keys", true)?;
        db.pragma_update(None, "temp_store", "MEMORY")?;
        let get = |pragma: &str| db.pragma_query_value(None, pragma, |r| r.get::<_, i32>(0));
        match (get("application_id")?, get("user_version")?) {
            (0, 0) => db.execute_batch(&format!(
                "BEGIN; {} PRAGMA application_id = {APPLICATION}; PRAGMA user_version = {SCHEMA}; COMMIT;",
                include_str!("schema.sql")
            ))?,
            (APPLICATION, SCHEMA) => {}
            _ => return Err(Error::new("server.other_data", &[&path.display()])),
        }
        let store = Self(Mutex::new(db));
        store.tidy()?;
        Ok(store)
    }

    fn db(&self) -> MutexGuard<'_, Connection> {
        // a change is whole or undone, so what is there is right even after a panic
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Takes away what is too old.
    ///
    /// # Errors
    /// When the file cannot be written.
    pub fn tidy(&self) -> Result<()> {
        let db = self.db();
        db.execute("DELETE FROM book WHERE at < ?", [now() - BOOK])?;
        db.execute("DELETE FROM sessions WHERE used < ?", [now() - UNUSED])?;
        Ok(())
    }

    // ----- people

    pub fn people(&self) -> Result<Vec<Person>> {
        let db = self.db();
        let mut q =
            db.prepare_cached(&format!("SELECT {PERSON} FROM people p ORDER BY p.folded"))?;
        let all = q.query_map([], person)?.collect::<rusqlite::Result<_>>()?;
        Ok(all)
    }

    pub fn person(&self, id: i64) -> Result<Option<Person>> {
        let db = self.db();
        let mut q = db.prepare_cached(&format!("SELECT {PERSON} FROM people p WHERE p.id = ?"))?;
        Ok(q.query_row([id], person).optional()?)
    }

    /// The person with a name to sign in with, and the hash of the password.
    pub fn by_user(&self, user: &str) -> Result<Option<(Person, String)>> {
        let db = self.db();
        let mut q = db.prepare_cached(&format!(
            "SELECT {PERSON}, w.data FROM people p JOIN ways w ON w.person = p.id AND w.kind = 'password' \
             WHERE p.folded = ?"
        ))?;
        let found = q
            .query_row([folded(user)], |r| Ok((person(r)?, r.get(7)?)))
            .optional()?;
        Ok(found)
    }

    /// Adds somebody, whose id is not looked at.
    pub fn add_person(&self, p: &Person, hash: &str) -> Result<Person> {
        let mut db = self.db();
        let tx = db.transaction()?;
        let added = tx.execute(
            "INSERT OR IGNORE INTO people (user, folded, name, folded_name, email, kind, active, new_password) \
             VALUES (?, ?, ?, ?, ?, ?, ?, ?)",
            params![
                p.user,
                folded(&p.user),
                p.name,
                folded(&p.name),
                p.email,
                p.kind.name(),
                p.active,
                p.new_password
            ],
        )?;
        if added == 0 {
            return Err(Error::new("server.user_taken", &[&p.user, &p.name]));
        }
        let id = tx.last_insert_rowid();
        tx.execute(
            "INSERT INTO ways VALUES (?, 'password', ?)",
            params![id, hash],
        )?;
        tx.commit()?;
        Ok(Person { id, ..p.clone() })
    }

    /// Changes the name, the address, the kind and whether the account is in use. The name to sign in with stays.
    /// Somebody who may less than before, or nothing, is signed out.
    pub fn change_person(&self, p: &Person) -> Result<()> {
        let mut db = self.db();
        let tx = db.transaction()?;
        let before: String =
            tx.query_row("SELECT kind FROM people WHERE id = ?", [p.id], |r| r.get(0))?;
        let changed = tx.execute(
            "UPDATE OR IGNORE people SET name = ?, folded_name = ?, email = ?, kind = ?, active = ? WHERE id = ?",
            params![p.name, folded(&p.name), p.email, p.kind.name(), p.active, p.id],
        )?;
        if changed == 0 {
            return Err(Error::new("server.user_taken", &[&p.user, &p.name]));
        }
        let admins: i64 = tx.query_row(
            "SELECT count(*) FROM people WHERE kind = 'admin' AND active",
            [],
            |r| r.get(0),
        )?;
        if admins == 0 {
            return Err(Error::new("server.last_admin", &[]));
        }
        if !p.active || p.kind < kind_of(&before) {
            tx.execute("DELETE FROM sessions WHERE person = ?", [p.id])?;
        }
        tx.commit()?;
        Ok(())
    }

    /// Sets a password and signs the person out everywhere, but where `stays` is.
    pub fn set_password(&self, person: i64, hash: &str, given: bool, stays: i64) -> Result<()> {
        let mut db = self.db();
        let tx = db.transaction()?;
        tx.execute(
            "INSERT INTO ways VALUES (?1, 'password', ?2) ON CONFLICT DO UPDATE SET data = ?2",
            params![person, hash],
        )?;
        tx.execute(
            "UPDATE people SET new_password = ? WHERE id = ?",
            params![given, person],
        )?;
        tx.execute(
            "DELETE FROM sessions WHERE person = ? AND id <> ?",
            params![person, stays],
        )?;
        tx.commit()?;
        Ok(())
    }

    // ----- sign-ins

    pub fn add_session(
        &self,
        person: i64,
        token: &[u8],
        device: &str,
        address: &str,
    ) -> Result<()> {
        self.db()
            .prepare_cached(
                "INSERT INTO sessions (person, token, device, address, since, used) VALUES (?1, ?2, ?3, ?4, ?5, ?5)",
            )?
            .execute(params![person, token, device, address, now()])?;
        Ok(())
    }

    /// Whose sign-in this is, if it is one and the account is in use.
    pub fn session(&self, token: &[u8]) -> Result<Option<(i64, Person)>> {
        let db = self.db();
        let mut q = db.prepare_cached(&format!(
            "SELECT {PERSON}, s.id, s.used FROM sessions s JOIN people p ON p.id = s.person \
             WHERE s.token = ? AND p.active AND s.used >= ?"
        ))?;
        let at = now();
        let found = q
            .query_row(params![token, at - UNUSED], |r| {
                Ok((person(r)?, r.get::<_, i64>(7)?, r.get::<_, i64>(8)?))
            })
            .optional()?;
        let Some((who, id, used)) = found else {
            return Ok(None);
        };
        if at - used > MINUTE {
            db.prepare_cached("UPDATE sessions SET used = ? WHERE id = ?")?
                .execute([at, id])?;
        }
        Ok(Some((id, who)))
    }

    pub fn sessions(&self, of: i64) -> Result<Vec<Session>> {
        let db = self.db();
        let mut q = db.prepare_cached(
            "SELECT id, person, device, address, since, used FROM sessions WHERE person = ? ORDER BY used DESC",
        )?;
        let all = q
            .query_map([of], |r| {
                Ok(Session {
                    id: r.get(0)?,
                    person: r.get(1)?,
                    device: r.get(2)?,
                    address: r.get(3)?,
                    since: r.get(4)?,
                    used: r.get(5)?,
                    this: false,
                })
            })?
            .collect::<rusqlite::Result<_>>()?;
        Ok(all)
    }

    /// Ends a sign-in of a person. Whether there was one.
    pub fn end_session(&self, person: i64, id: i64) -> Result<bool> {
        let n = self.db().execute(
            "DELETE FROM sessions WHERE person = ? AND id = ?",
            [person, id],
        )?;
        Ok(n > 0)
    }

    // ----- projects

    /// Adds a project that somebody brings, who manages it from then on.
    pub fn add_project(
        &self,
        name: &str,
        source: &Language,
        targets: &[Language],
        by: i64,
    ) -> Result<i64> {
        let mut db = self.db();
        let tx = db.transaction()?;
        let targets = serde_json::to_string(targets).unwrap_or_default();
        tx.execute(
            "INSERT INTO projects (name, source, targets, added, added_by) VALUES (?, ?, ?, ?, ?)",
            params![name, source.code(), targets, now(), by],
        )?;
        let id = tx.last_insert_rowid();
        tx.execute("INSERT INTO managers VALUES (?, ?)", [id, by])?;
        tx.commit()?;
        Ok(id)
    }

    pub fn projects(&self) -> Result<Vec<Listed>> {
        let db = self.db();
        let mut q = db.prepare_cached(&format!("{LISTED} ORDER BY added DESC, id DESC"))?;
        let all = q.query_map([], listed)?.collect::<rusqlite::Result<_>>()?;
        Ok(all)
    }

    pub fn project(&self, id: i64) -> Result<Option<Listed>> {
        let db = self.db();
        let mut q = db.prepare_cached(&format!("{LISTED} AND id = ?"))?;
        Ok(q.query_row([id], listed).optional()?)
    }

    pub fn remove_project(&self, id: i64) -> Result<()> {
        self.db()
            .execute("UPDATE projects SET removed = ? WHERE id = ?", [now(), id])?;
        Ok(())
    }

    /// Who works in a project, without the names.
    pub fn team(&self, project: i64) -> Result<Team> {
        let db = self.db();
        let (rules, version) = db
            .prepare_cached("SELECT in_turn, ends, version FROM projects WHERE id = ?")?
            .query_row([project], |r| {
                let rules = Rules {
                    in_turn: r.get(0)?,
                    ends_at_deadline: r.get(1)?,
                };
                Ok((rules, r.get(2)?))
            })?;
        let managers = db
            .prepare_cached("SELECT person FROM managers WHERE project = ? ORDER BY person")?
            .query_map([project], |r| r.get(0))?
            .collect::<rusqlite::Result<_>>()?;
        let assignments: Vec<Option<Assignment>> = db
            .prepare_cached(
                "SELECT id, person, part, language, document, slice, deadline, delivered FROM assignments \
                 WHERE project = ? ORDER BY id",
            )?
            .query_map([project], assignment)?
            .collect::<rusqlite::Result<_>>()?;
        Ok(Team {
            managers,
            assignments: assignments.into_iter().flatten().collect(),
            rules,
            people: Vec::new(),
            version,
        })
    }

    /// Writes who works in a project. An assignment with an id that the project does not have is a new one.
    pub fn set_team(&self, project: i64, team: &Team) -> Result<()> {
        let mut db = self.db();
        let tx = db.transaction()?;
        let changed = tx.execute(
            "UPDATE projects SET in_turn = ?, ends = ?, version = version + 1 WHERE id = ? AND version = ?",
            params![team.rules.in_turn, team.rules.ends_at_deadline, project, team.version],
        )?;
        if changed == 0 {
            return Err(Error::new("server.changed", &[]));
        }
        tx.execute("DELETE FROM managers WHERE project = ?", [project])?;
        for person in &team.managers {
            tx.execute(
                "INSERT OR IGNORE INTO managers VALUES (?, ?)",
                [project, *person],
            )?;
        }
        let known: Vec<i64> = tx
            .prepare("SELECT id FROM assignments WHERE project = ?")?
            .query_map([project], |r| r.get(0))?
            .collect::<rusqlite::Result<_>>()?;
        tx.execute("DELETE FROM assignments WHERE project = ?", [project])?;
        for a in &team.assignments {
            tx.execute(
                "INSERT INTO assignments VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)",
                params![
                    known.contains(&a.id).then_some(a.id),
                    project,
                    a.person,
                    a.part.name(),
                    a.language.code(),
                    a.document,
                    a.slice,
                    a.deadline,
                    a.delivered
                ],
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    pub fn deliver(&self, project: i64, assignment: i64) -> Result<()> {
        let mut db = self.db();
        let tx = db.transaction()?;
        tx.execute(
            "UPDATE assignments SET delivered = ? WHERE id = ? AND project = ? AND delivered IS NULL",
            [now(), assignment, project],
        )?;
        tx.execute(
            "UPDATE projects SET version = version + 1 WHERE id = ?",
            [project],
        )?;
        tx.commit()?;
        Ok(())
    }

    // ----- the book

    pub fn note(&self, person: Option<i64>, address: &str, what: &str, about: &str) -> Result<()> {
        self.db()
            .prepare_cached("INSERT INTO book VALUES (?, ?, ?, ?, ?)")?
            .execute(params![now(), person, address, what, about])?;
        Ok(())
    }

    /// The last lines of the book, the newest first.
    pub fn book(&self) -> Result<Vec<Line>> {
        let db = self.db();
        let mut q = db.prepare_cached(
            "SELECT at, person, address, what, about FROM book ORDER BY at DESC, rowid DESC LIMIT 1000",
        )?;
        let all = q
            .query_map([], |r| {
                Ok(Line {
                    at: r.get(0)?,
                    person: r.get(1)?,
                    address: r.get(2)?,
                    what: r.get(3)?,
                    about: r.get(4)?,
                })
            })?
            .collect::<rusqlite::Result<_>>()?;
        Ok(all)
    }
}

/// "Ana" and "ana" are the same person.
#[must_use]
pub fn folded(user: &str) -> String {
    user.trim().to_lowercase()
}
