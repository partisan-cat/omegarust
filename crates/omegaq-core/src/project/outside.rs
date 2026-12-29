// SPDX-License-Identifier: GPL-3.0-or-later
//! Projects on a server: a file that somebody sends is looked at before it is opened, several people work in the same
//! open project, and a copy of it goes out whole.

use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
};

use rusqlite::{Connection, OpenFlags, config::DbConfig};

use super::{APPLICATION, Project, SCHEMA};
use crate::Error;

/// The tables of a database, with their columns.
type Shape = BTreeMap<String, BTreeSet<String>>;

/// What is wrong with a database from outside.
#[derive(Debug)]
pub(crate) enum Odd {
    /// It is something else.
    Other(String),
    Newer,
    Old,
    Damaged,
}

/// What a file of ours is known by.
pub(crate) struct Sort {
    pub application: i32,
    pub version: i32,
    /// How it is made.
    pub schema: &'static str,
}

/// Refuses what none of our files has: triggers, views, tables of other kinds, columns that are worked out.
fn shape(db: &Connection) -> Result<Shape, Odd> {
    let odd = |e: rusqlite::Error| Odd::Other(e.to_string());
    let mut out = Shape::new();
    let mut q = db
        .prepare("SELECT type, name, coalesce(sql, '') FROM sqlite_schema")
        .map_err(odd)?;
    let mut rows = q.query([]).map_err(odd)?;
    while let Some(r) = rows.next().map_err(odd)? {
        let get = |i: usize| r.get::<_, String>(i).map_err(odd);
        let (kind, name, sql) = (get(0)?, get(1)?, get(2)?);
        match kind.as_str() {
            "index" => {}
            "table" if !sql.to_uppercase().contains("VIRTUAL") => {
                out.insert(name, BTreeSet::new());
            }
            _ => return Err(Odd::Other(kind)),
        }
    }
    for (table, columns) in &mut out {
        let mut q = db
            .prepare("SELECT name, hidden FROM pragma_table_xinfo(?)")
            .map_err(odd)?;
        let mut rows = q.query([table]).map_err(odd)?;
        while let Some(r) = rows.next().map_err(odd)? {
            if r.get::<_, i64>(1).map_err(odd)? != 0 {
                return Err(Odd::Other("columns".to_owned()));
            }
            columns.insert(r.get(0).map_err(odd)?);
        }
    }
    Ok(out)
}

/// Looks at a file from outside before anything opens it: it is one of this version, it has the tables of one and
/// nothing else, and it is whole.
pub(crate) fn vouch(path: &Path, sort: &Sort) -> Result<(), Odd> {
    let odd = |e: rusqlite::Error| Odd::Other(e.to_string());
    let flags = OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX;
    let db = Connection::open_with_flags(path, flags).map_err(odd)?;
    db.set_db_config(DbConfig::SQLITE_DBCONFIG_DEFENSIVE, true)
        .map_err(odd)?;
    db.set_db_config(DbConfig::SQLITE_DBCONFIG_TRUSTED_SCHEMA, false)
        .map_err(odd)?;
    db.pragma_update(None, "temp_store", "MEMORY")
        .map_err(odd)?;
    let get = |pragma: &str| db.pragma_query_value(None, pragma, |r| r.get::<_, i32>(0));
    if get("application_id").map_err(odd)? != sort.application {
        return Err(Odd::Other("file".to_owned()));
    }
    let version = get("user_version").map_err(odd)?;
    if version > sort.version {
        return Err(Odd::Newer);
    }
    if version < sort.version {
        return Err(Odd::Old);
    }
    let own = Connection::open_in_memory().map_err(odd)?;
    own.execute_batch(sort.schema).map_err(odd)?;
    if shape(&db)? != shape(&own)? {
        return Err(Odd::Other("tables".to_owned()));
    }
    let whole: String = db
        .pragma_query_value(None, "quick_check", |r| r.get(0))
        .map_err(odd)?;
    if whole == "ok" {
        Ok(())
    } else {
        Err(Odd::Damaged)
    }
}

impl Project {
    /// Looks at a project file from outside before anything opens it: it is one of this version, it has the tables of a
    /// project and nothing else, and it is whole.
    ///
    /// # Errors
    /// When it is not.
    pub fn vouch(path: &Path) -> crate::Result<()> {
        let sort = Sort {
            application: APPLICATION,
            version: SCHEMA,
            schema: include_str!("schema.sql"),
        };
        vouch(path, &sort).map_err(|odd| match odd {
            Odd::Other(what) => Error::new("project.not_one", &[&what]),
            Odd::Newer => Error::new("project.newer", &[&"file"]),
            Odd::Old => Error::new("project.old", &[&"file"]),
            Odd::Damaged => Error::new("project.damaged", &[&"file"]),
        })
    }

    /// Forgets which files of the computer it came from it used: here they would be other files, or somebody else's.
    ///
    /// # Errors
    /// When the file cannot be written.
    pub fn forget_places(&mut self) -> crate::Result<()> {
        self.db
            .execute_batch("DELETE FROM memories; DELETE FROM term_bases;")?;
        Ok(())
    }

    /// Who does what is done from now on. A project on a server is open for all of them at once.
    pub fn work_as(&mut self, person: &str) {
        if self.person != person {
            let before = std::mem::replace(&mut self.person, person.to_owned());
            // what one has done, the next one does not take back
            self.keep_cuts(&before);
            self.drafted = None;
        }
    }

    /// Writes a copy of the project as it is now, whole.
    ///
    /// # Errors
    /// When there is a file already, or it cannot be written.
    pub fn copy_to(&self, to: &Path) -> crate::Result<()> {
        if to.exists() {
            return Err(Error::new("project.exists", &[&to.display()]));
        }
        let place = to
            .to_str()
            .ok_or_else(|| Error::new("file.not_written", &[&to.display(), &"name"]))?;
        self.db.execute("VACUUM INTO ?", [place])?;
        Ok(())
    }
}
