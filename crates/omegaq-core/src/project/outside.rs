// SPDX-License-Identifier: GPL-3.0-or-later
//! Projects on a server: a file that somebody sends is looked at before it is opened, several people work in the same
//! open project, and a copy of it goes out whole.

use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
};

use rusqlite::{Connection, OpenFlags, config::DbConfig};

use super::{APPLICATION, Project, SCHEMA};
use crate::{Error, Result};

/// The tables of a database, with their columns.
type Shape = BTreeMap<String, BTreeSet<String>>;

/// Refuses what no project has: triggers, views, tables of other kinds, columns that are worked out.
fn shape(db: &Connection) -> Result<Shape> {
    let odd = |what: &str| Error::new("project.not_one", &[&what]);
    let mut out = Shape::new();
    let mut q = db.prepare("SELECT type, name, coalesce(sql, '') FROM sqlite_schema")?;
    let mut rows = q.query([])?;
    while let Some(r) = rows.next()? {
        let (kind, name, sql): (String, String, String) = (r.get(0)?, r.get(1)?, r.get(2)?);
        match kind.as_str() {
            "index" => {}
            "table" if !sql.to_uppercase().contains("VIRTUAL") => {
                out.insert(name, BTreeSet::new());
            }
            _ => return Err(odd(&kind)),
        }
    }
    for (table, columns) in &mut out {
        let mut q = db.prepare("SELECT name, hidden FROM pragma_table_xinfo(?)")?;
        let mut rows = q.query([table])?;
        while let Some(r) = rows.next()? {
            if r.get::<_, i64>(1)? != 0 {
                return Err(odd("columns"));
            }
            columns.insert(r.get(0)?);
        }
    }
    Ok(out)
}

impl Project {
    /// Looks at a project file from outside before anything opens it: it is one of this version, it has the tables of a
    /// project and nothing else, and it is whole.
    ///
    /// # Errors
    /// When it is not.
    pub fn vouch(path: &Path) -> Result<()> {
        let odd = |_| Error::new("project.not_one", &[&"file"]);
        let db = Connection::open_with_flags(
            path,
            OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )
        .map_err(odd)?;
        db.set_db_config(DbConfig::SQLITE_DBCONFIG_DEFENSIVE, true)?;
        db.set_db_config(DbConfig::SQLITE_DBCONFIG_TRUSTED_SCHEMA, false)?;
        db.pragma_update(None, "temp_store", "MEMORY")?;
        let get = |pragma: &str| db.pragma_query_value(None, pragma, |r| r.get::<_, i32>(0));
        if get("application_id").map_err(odd)? != APPLICATION {
            return Err(Error::new("project.not_one", &[&"file"]));
        }
        match get("user_version").map_err(odd)? {
            SCHEMA => {}
            newer if newer > SCHEMA => return Err(Error::new("project.newer", &[&"file"])),
            _ => return Err(Error::new("project.old", &[&"file"])),
        }
        let own = Connection::open_in_memory()?;
        own.execute_batch(include_str!("schema.sql"))?;
        if shape(&db)? != shape(&own)? {
            return Err(Error::new("project.not_one", &[&"tables"]));
        }
        let whole: String = db
            .pragma_query_value(None, "quick_check", |r| r.get(0))
            .map_err(odd)?;
        if whole != "ok" {
            return Err(Error::new("project.damaged", &[&"file"]));
        }
        Ok(())
    }

    /// Forgets which files of the computer it came from it used: here they would be other files, or somebody else's.
    ///
    /// # Errors
    /// When the file cannot be written.
    pub fn forget_places(&mut self) -> Result<()> {
        self.db
            .execute_batch("DELETE FROM memories; DELETE FROM term_bases;")?;
        Ok(())
    }

    /// Who does what is done from now on. A project on a server is open for all of them at once.
    pub fn work_as(&mut self, person: &str) {
        if self.person != person {
            person.clone_into(&mut self.person);
            // what one has done, the next one does not take back
            self.undo.clear();
            self.drafted = None;
        }
    }

    /// Writes a copy of the project as it is now, whole.
    ///
    /// # Errors
    /// When there is a file already, or it cannot be written.
    pub fn copy_to(&self, to: &Path) -> Result<()> {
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
