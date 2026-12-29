// SPDX-License-Identifier: GPL-3.0-or-later
//! What the server knows of people, sign-ins and projects. The projects themselves are in `projects.rs`.

use std::{
    path::Path,
    sync::{Mutex, MutexGuard, PoisonError},
    time::{SystemTime, UNIX_EPOCH},
};

use omegaq_core::{
    Error, Language, Result,
    forget::Forgotten,
    wire::{
        Assignment, Gone, Kind, Line, Linked, Listed, Part, Person, Resource, Rules, Session, Sort,
        Team, Thing,
    },
};
use rusqlite::{Connection, OptionalExtension, Row, params};

/// "OmS1": says that an `SQLite` file is a server's.
const APPLICATION: i32 = 0x4F6D_5331;
const SCHEMA: i32 = 4;

const CUTS: &str = "ALTER TABLE projects ADD COLUMN cuts INTEGER NOT NULL DEFAULT 0;";
const FORGET: &str = "ALTER TABLE people ADD COLUMN former TEXT NOT NULL DEFAULT '[]'; \
     ALTER TABLE people ADD COLUMN forgotten INTEGER NOT NULL DEFAULT 0; \
     ALTER TABLE people ADD COLUMN names TEXT;";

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

fn sort_of(name: &str) -> Sort {
    if name == Sort::Terms.name() {
        Sort::Terms
    } else {
        Sort::Tm
    }
}

const PERSON: &str = "p.id, p.user, p.name, p.email, p.kind, p.active, p.new_password, p.forgotten";

fn person(r: &Row<'_>) -> rusqlite::Result<Person> {
    Ok(Person {
        id: r.get(0)?,
        user: r.get(1)?,
        name: r.get(2)?,
        email: r.get(3)?,
        kind: kind_of(&r.get::<_, String>(4)?),
        active: r.get(5)?,
        new_password: r.get(6)?,
        forgotten: r.get(7)?,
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
                [include_str!("schema.sql"), include_str!("library.sql")].concat()
            ))?,
            // the first servers had no library
            (APPLICATION, 1) => db.execute_batch(&format!(
                "BEGIN; ALTER TABLE projects ADD COLUMN terms INTEGER NOT NULL DEFAULT 0; {CUTS} {FORGET} {} \
                 PRAGMA user_version = {SCHEMA}; COMMIT;",
                include_str!("library.sql")
            ))?,
            // these had copies, but nobody could join or split in them
            (APPLICATION, 2) => db.execute_batch(&format!(
                "BEGIN; {CUTS} {FORGET} PRAGMA user_version = {SCHEMA}; COMMIT;"
            ))?,
            // and in these nobody could be forgotten
            (APPLICATION, 3) => db.execute_batch(&format!(
                "BEGIN; {FORGET} PRAGMA user_version = {SCHEMA}; COMMIT;"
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
            .query_row([folded(user)], |r| Ok((person(r)?, r.get("data")?)))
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
        let (before, name, former): (String, String, String) = tx.query_row(
            "SELECT kind, name, former FROM people WHERE id = ?",
            [p.id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )?;
        if name != p.name {
            // the projects still have it
            let mut former: Vec<String> = serde_json::from_str(&former).unwrap_or_default();
            former.retain(|n| *n != name && *n != p.name);
            former.push(name);
            let former = serde_json::to_string(&former).unwrap_or_default();
            tx.execute(
                "UPDATE people SET former = ? WHERE id = ?",
                params![former, p.id],
            )?;
        }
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

    /// Takes everything about a person out of the server's own database but what they were given to do, and remembers
    /// their names until they are out of the files too.
    pub fn begin_forgetting(&self, id: i64, instead: &str) -> Result<()> {
        let mut db = self.db();
        let tx = db.transaction()?;
        let (user, name, former): (String, String, String) = tx.query_row(
            "SELECT user, name, former FROM people WHERE id = ?",
            [id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )?;
        let mut names: Vec<String> = serde_json::from_str(&former).unwrap_or_default();
        names.insert(0, name.clone());
        // somebody else can have one of the earlier names now
        let taken = "SELECT count(*) FROM people WHERE folded_name = ? AND id <> ?";
        let mut own = Vec::new();
        for n in names {
            let others: i64 = tx.query_row(taken, params![folded(&n), id], |r| r.get(0))?;
            if others == 0 {
                own.push(n);
            }
        }
        tx.execute(
            "UPDATE people SET user = ?2, folded = ?2, name = ?2, folded_name = ?2, email = '', kind = 'linguist', \
             active = 0, new_password = 0, former = '[]', forgotten = 1, names = ?3 WHERE id = ?1",
            params![id, instead, serde_json::to_string(&own).unwrap_or_default()],
        )?;
        let admins: i64 = tx.query_row(
            "SELECT count(*) FROM people WHERE kind = 'admin' AND active",
            [],
            |r| r.get(0),
        )?;
        if admins == 0 {
            return Err(Error::new("server.last_admin", &[]));
        }
        for table in ["ways", "sessions", "managers"] {
            tx.execute(&format!("DELETE FROM {table} WHERE person = ?"), [id])?;
        }
        tx.execute("UPDATE book SET address = '' WHERE person = ?", [id])?;
        // "ana", and "ana: linguist"
        for n in [&user, &name] {
            tx.execute("UPDATE book SET about = ? WHERE about = ?", [instead, n])?;
            tx.execute(
                "UPDATE book SET about = ?1 || substr(about, length(?2) + 1) \
                 WHERE substr(about, 1, length(?2) + 2) = ?2 || ': '",
                [instead, n],
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    /// Whose names are still to be taken out of the files.
    pub fn being_forgotten(&self) -> Result<Vec<(i64, Forgotten)>> {
        let db = self.db();
        let mut q =
            db.prepare_cached("SELECT id, name, names FROM people WHERE names IS NOT NULL")?;
        let all = q
            .query_map([], |r| {
                let names: String = r.get(2)?;
                Ok((
                    r.get(0)?,
                    Forgotten {
                        names: serde_json::from_str(&names).unwrap_or_default(),
                        instead: r.get(1)?,
                    },
                ))
            })?
            .collect::<rusqlite::Result<_>>()?;
        Ok(all)
    }

    /// No file has the names of somebody any more, and now this one has not either.
    pub fn is_forgotten(&self, id: i64) -> Result<()> {
        let db = self.db();
        db.execute("UPDATE people SET names = NULL WHERE id = ?", [id])?;
        // what was there before is still somewhere in the old file, and in the one beside it
        db.execute_batch("VACUUM")?;
        db.pragma_update_and_check(None, "wal_checkpoint", "TRUNCATE", |_| Ok(()))?;
        Ok(())
    }

    /// The names that people who are forgotten here have in a backup from before.
    pub fn forgotten_in(&self, backup: &Connection) -> Result<Vec<Forgotten>> {
        let db = self.db();
        let gone: Vec<(i64, String)> = db
            .prepare_cached("SELECT id, name FROM people WHERE forgotten")?
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<rusqlite::Result<_>>()?;
        let mut out = Vec::new();
        for (id, instead) in gone {
            // every column: the backup can be of an earlier version
            let names = backup.query_row("SELECT * FROM people WHERE id = ?", [id], |r| {
                let former = r.get::<_, String>("former").unwrap_or_default();
                let mut names: Vec<String> = serde_json::from_str(&former).unwrap_or_default();
                names.insert(0, r.get("name")?);
                Ok(names)
            });
            if let Some(names) = names.optional()? {
                out.push(Forgotten { names, instead });
            }
        }
        Ok(out)
    }

    /// How many people have done something in the last quarter of an hour.
    pub fn signed_in(&self) -> Result<usize> {
        let since = now() - 15 * 60 * 1000;
        let count: i64 = self.db().query_row(
            "SELECT count(DISTINCT person) FROM sessions WHERE used > ?",
            [since],
            |r| r.get(0),
        )?;
        Ok(usize::try_from(count).unwrap_or_default())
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
            "SELECT {PERSON}, s.id AS session, s.used FROM sessions s JOIN people p ON p.id = s.person \
             WHERE s.token = ? AND p.active AND s.used >= ?"
        ))?;
        let at = now();
        let found = q
            .query_row(params![token, at - UNUSED], |r| {
                Ok((
                    person(r)?,
                    r.get::<_, i64>("session")?,
                    r.get::<_, i64>("used")?,
                ))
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

    /// The project has other languages now.
    pub fn set_targets(&self, id: i64, targets: &[Language]) -> Result<()> {
        let targets = serde_json::to_string(targets).unwrap_or_default();
        self.db().execute(
            "UPDATE projects SET targets = ? WHERE id = ?",
            params![targets, id],
        )?;
        Ok(())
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
            .prepare_cached(
                "SELECT in_turn, ends, terms, cuts, version FROM projects WHERE id = ?",
            )?
            .query_row([project], |r| {
                let rules = Rules {
                    in_turn: r.get(0)?,
                    ends_at_deadline: r.get(1)?,
                    terms_are_managers: r.get(2)?,
                    all_cut: r.get(3)?,
                };
                Ok((rules, r.get(4)?))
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
            "UPDATE projects SET in_turn = ?, ends = ?, terms = ?, cuts = ?, version = version + 1 WHERE id = ? AND version = ?",
            params![team.rules.in_turn, team.rules.ends_at_deadline,
                team.rules.terms_are_managers, team.rules.all_cut, project, team.version],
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

    pub fn open_again(&self, project: i64, assignment: i64) -> Result<()> {
        let mut db = self.db();
        let tx = db.transaction()?;
        tx.execute(
            "UPDATE assignments SET delivered = NULL WHERE id = ? AND project = ?",
            [assignment, project],
        )?;
        tx.execute(
            "UPDATE projects SET version = version + 1 WHERE id = ?",
            [project],
        )?;
        tx.commit()?;
        Ok(())
    }

    // ----- what was taken away

    /// Projects, TMs and term bases that were taken away, the last first. Their sizes are not looked at here.
    pub fn taken_away(&self) -> Result<Vec<Gone>> {
        let db = self.db();
        let mut out = projects_in(&db)?;
        out.retain(|p| p.removed.is_some());
        let mut q = db.prepare_cached(
            "SELECT id, sort, name, source, target, removed FROM resources WHERE removed IS NOT NULL",
        )?;
        let all = q.query_map([], |r| {
            Ok(Gone {
                id: r.get(0)?,
                thing: match sort_of(&r.get::<_, String>(1)?) {
                    Sort::Tm => Thing::Tm,
                    Sort::Terms => Thing::Terms,
                },
                name: r.get(2)?,
                source: r.get(3)?,
                targets: vec![r.get(4)?],
                removed: r.get(5)?,
                size: 0,
            })
        })?;
        for one in all {
            out.push(one?);
        }
        out.sort_by_key(|g| std::cmp::Reverse(g.removed));
        Ok(out)
    }

    /// A project that was taken away is there again.
    pub fn project_back(&self, id: i64) -> Result<()> {
        self.db()
            .execute("UPDATE projects SET removed = NULL WHERE id = ?", [id])?;
        Ok(())
    }

    /// The same for a TM or term base.
    pub fn resource_back(&self, id: i64, name: &str) -> Result<()> {
        let changed = self.db().execute(
            "UPDATE OR IGNORE resources SET removed = NULL WHERE id = ?",
            [id],
        )?;
        if changed == 0 {
            return Err(Error::new("server.resource_taken", &[&name]));
        }
        Ok(())
    }

    /// Forgets something that was taken away.
    pub fn forget(&self, thing: Thing, id: i64) -> Result<()> {
        let table = match thing {
            Thing::Project => "projects",
            Thing::Tm | Thing::Terms => "resources",
        };
        self.db().execute(
            &format!("DELETE FROM {table} WHERE id = ? AND removed IS NOT NULL"),
            [id],
        )?;
        Ok(())
    }

    // ----- for backups

    /// Writes all of it to a new file.
    pub fn copy_to(&self, to: &Path) -> Result<()> {
        let to = to.to_string_lossy();
        self.db().execute("VACUUM INTO ?", [to])?;
        Ok(())
    }

    /// The ids of all projects, also of those that were taken away.
    pub fn all_projects(&self) -> Result<Vec<i64>> {
        let db = self.db();
        let mut q = db.prepare_cached("SELECT id FROM projects ORDER BY id")?;
        let all = q
            .query_map([], |r| r.get(0))?
            .collect::<rusqlite::Result<_>>()?;
        Ok(all)
    }

    pub fn end_all_sessions(&self) -> Result<()> {
        self.db().execute("DELETE FROM sessions", [])?;
        Ok(())
    }

    /// Writes down a project of a backup as a new one, with those of its team, and those of its TMs and term bases, that
    /// are still there.
    pub fn add_from(&self, backup: &Connection, id: i64, name: &str, by: i64) -> Result<i64> {
        let mut db = self.db();
        let tx = db.transaction()?;
        // every column by its name: the backup can be of an earlier version
        let project = backup.query_row("SELECT * FROM projects WHERE id = ?", [id], |r| {
            let or = |column: &str| r.get::<_, i64>(column).or(Ok::<_, rusqlite::Error>(0));
            Ok((
                r.get::<_, String>("source")?,
                r.get::<_, String>("targets")?,
                [or("in_turn")?, or("ends")?, or("terms")?, or("cuts")?],
            ))
        });
        let (source, targets, [in_turn, ends, terms, cuts]) = project
            .optional()?
            .ok_or_else(|| Error::new("server.no_project", &[]))?;
        tx.execute(
            "INSERT INTO projects (name, source, targets, added, added_by, in_turn, ends, terms, cuts) \
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)",
            params![name, source, targets, now(), by, in_turn, ends, terms, cuts],
        )?;
        let new = tx.last_insert_rowid();
        // whoever has left the server since is not in the team any more
        let copies = [
            (
                "SELECT person FROM managers WHERE project = ?",
                "INSERT INTO managers SELECT ?1, id FROM people WHERE id = ?2",
            ),
            (
                "SELECT person, part, language, document, slice, deadline, delivered FROM assignments WHERE project = ?",
                "INSERT INTO assignments (project, person, part, language, document, slice, deadline, delivered) \
                 SELECT ?1, id, ?3, ?4, ?5, ?6, ?7, ?8 FROM people WHERE id = ?2",
            ),
            (
                "SELECT resource, language, writes FROM uses WHERE project = ? ORDER BY id",
                "INSERT INTO uses (project, resource, language, writes) \
                 SELECT ?1, id, ?3, ?4 FROM resources WHERE id = ?2 AND removed IS NULL",
            ),
        ];
        for (from, to) in copies {
            let mut from = backup.prepare(from)?;
            let columns = from.column_count();
            let mut rows = from.query([id])?;
            let mut to = tx.prepare(to)?;
            while let Some(row) = rows.next()? {
                let mut all = vec![rusqlite::types::Value::Integer(new)];
                for i in 0..columns {
                    all.push(row.get(i)?);
                }
                to.execute(rusqlite::params_from_iter(all))?;
            }
        }
        tx.execute("INSERT OR IGNORE INTO managers VALUES (?, ?)", [new, by])?;
        tx.commit()?;
        Ok(new)
    }

    // ----- the library

    /// Writes down a new TM or term base, and gives its id. `make` makes its file; if it cannot, nothing is there.
    pub fn add_resource(
        &self,
        r: &Resource,
        by: i64,
        make: impl FnOnce(i64) -> Result<()>,
    ) -> Result<i64> {
        let mut db = self.db();
        let tx = db.transaction()?;
        let added = tx.execute(
            "INSERT OR IGNORE INTO resources \
             (sort, name, folded, source, target, client, subject, domain, description, added, added_by) \
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
            params![
                r.sort.name(),
                r.name,
                folded(&r.name),
                r.source,
                r.target,
                r.client,
                r.subject,
                r.domain,
                r.description,
                now(),
                by
            ],
        )?;
        if added == 0 {
            return Err(Error::new("server.resource_taken", &[&r.name]));
        }
        let id = tx.last_insert_rowid();
        make(id)?;
        tx.commit()?;
        Ok(id)
    }

    /// Changes what is said about one. Its languages stay.
    pub fn change_resource(&self, r: &Resource) -> Result<()> {
        let changed = self.db().execute(
            "UPDATE OR IGNORE resources SET name = ?, folded = ?, client = ?, subject = ?, domain = ?, \
             description = ? WHERE id = ?",
            params![
                r.name,
                folded(&r.name),
                r.client,
                r.subject,
                r.domain,
                r.description,
                r.id
            ],
        )?;
        if changed == 0 {
            return Err(Error::new("server.resource_taken", &[&r.name]));
        }
        Ok(())
    }

    /// Takes one away that no project uses.
    pub fn remove_resource(&self, id: i64) -> Result<()> {
        let mut db = self.db();
        let tx = db.transaction()?;
        let used: i64 = tx.query_row(
            "SELECT count(DISTINCT project) FROM uses JOIN projects p ON p.id = project \
             WHERE resource = ? AND p.removed IS NULL",
            [id],
            |r| r.get(0),
        )?;
        if used > 0 {
            return Err(Error::new("server.resource_used", &[&used]));
        }
        tx.execute("UPDATE resources SET removed = ? WHERE id = ?", [now(), id])?;
        tx.commit()?;
        Ok(())
    }

    /// The whole library, or the one with an id. Their entries are not counted here.
    pub fn resources(&self, id: Option<i64>) -> Result<Vec<Resource>> {
        let db = self.db();
        let mut q = db.prepare_cached(
            "SELECT r.id, r.sort, r.name, r.source, r.target, r.client, r.subject, r.domain, r.description, \
             r.added, coalesce(p.name, ''), (SELECT count(DISTINCT u.project) FROM uses u \
             JOIN projects q ON q.id = u.project WHERE u.resource = r.id AND q.removed IS NULL) \
             FROM resources r LEFT JOIN people p ON p.id = r.added_by \
             WHERE r.removed IS NULL AND (?1 IS NULL OR r.id = ?1) ORDER BY r.folded, r.id",
        )?;
        let all = q
            .query_map([id], |r| {
                Ok(Resource {
                    id: r.get(0)?,
                    sort: sort_of(&r.get::<_, String>(1)?),
                    name: r.get(2)?,
                    source: r.get(3)?,
                    target: r.get(4)?,
                    client: r.get(5)?,
                    subject: r.get(6)?,
                    domain: r.get(7)?,
                    description: r.get(8)?,
                    added: r.get(9)?,
                    added_by: r.get(10)?,
                    entries: 0,
                    used: usize::try_from(r.get::<_, i64>(11)?).unwrap_or_default(),
                })
            })?
            .collect::<rusqlite::Result<_>>()?;
        Ok(all)
    }

    /// What a project uses for a language.
    pub fn uses(&self, project: i64, language: &Language) -> Result<Vec<Linked>> {
        let db = self.db();
        let mut q = db.prepare_cached(
            "SELECT r.id, r.sort, r.name, u.writes FROM uses u JOIN resources r ON r.id = u.resource \
             WHERE u.project = ? AND u.language = ? AND r.removed IS NULL ORDER BY u.id",
        )?;
        let all = q
            .query_map(params![project, language.code()], |r| {
                Ok(Linked {
                    id: r.get(0)?,
                    sort: sort_of(&r.get::<_, String>(1)?),
                    name: r.get(2)?,
                    writes: r.get(3)?,
                })
            })?
            .collect::<rusqlite::Result<_>>()?;
        Ok(all)
    }

    /// Uses one, or says anew whether it is written. New terms go into one term base only.
    pub fn link(
        &self,
        project: i64,
        language: &Language,
        r: &Resource,
        writes: bool,
    ) -> Result<()> {
        let mut db = self.db();
        let tx = db.transaction()?;
        if writes && r.sort == Sort::Terms {
            tx.execute(
                "UPDATE uses SET writes = 0 WHERE project = ? AND language = ? \
                 AND resource IN (SELECT id FROM resources WHERE sort = 'terms')",
                params![project, language.code()],
            )?;
        }
        tx.execute(
            "INSERT INTO uses (project, language, resource, writes) VALUES (?, ?, ?, ?) \
             ON CONFLICT DO UPDATE SET writes = excluded.writes",
            params![project, language.code(), r.id, writes],
        )?;
        tx.commit()?;
        Ok(())
    }

    pub fn unlink(&self, project: i64, language: &Language, resource: i64) -> Result<()> {
        self.db().execute(
            "DELETE FROM uses WHERE project = ? AND language = ? AND resource = ?",
            params![project, language.code(), resource],
        )?;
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

/// All projects of a server's database, also those that were taken away. It can be the one of a backup.
pub fn projects_in(db: &Connection) -> Result<Vec<Gone>> {
    let mut q = db.prepare(
        "SELECT id, name, source, targets, removed FROM projects ORDER BY added DESC, id DESC",
    )?;
    let all = q
        .query_map([], |r| {
            Ok(Gone {
                id: r.get(0)?,
                name: r.get(1)?,
                source: r.get(2)?,
                targets: serde_json::from_str(&r.get::<_, String>(3)?).unwrap_or_default(),
                removed: r.get(4)?,
                ..Gone::default()
            })
        })?
        .collect::<rusqlite::Result<_>>()?;
    Ok(all)
}

/// "Ana" and "ana" are the same person.
#[must_use]
pub fn folded(user: &str) -> String {
    user.trim().to_lowercase()
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn a_database_from_before_is_taken_over() {
        let path = std::env::temp_dir().join(format!("omegaq-store-{}.db", std::process::id()));
        let ana = Person {
            user: "ana".into(),
            name: "Ana".into(),
            kind: Kind::Admin,
            active: true,
            ..Person::default()
        };
        Store::open(&path).unwrap().add_person(&ana, "x").unwrap();
        let old = Connection::open(&path).unwrap();
        old.execute_batch(
            "ALTER TABLE people DROP COLUMN former; ALTER TABLE people DROP COLUMN forgotten; \
             ALTER TABLE people DROP COLUMN names; PRAGMA user_version = 3;",
        )
        .unwrap();
        drop(old);
        let store = Store::open(&path).unwrap();
        let all = store.people().unwrap();
        assert!(all.len() == 1 && !all[0].forgotten);
        assert_eq!(store.being_forgotten().unwrap().len(), 0);
        // the last administrator stays
        let e = store.begin_forgetting(all[0].id, "person-1").unwrap_err();
        assert_eq!(e.key, "server.last_admin");
        assert_eq!(store.person(all[0].id).unwrap().unwrap().name, "Ana");
        drop(store);
        for ending in ["", "-wal", "-shm"] {
            let _ = std::fs::remove_file(format!("{}{ending}", path.display()));
        }
    }
}
