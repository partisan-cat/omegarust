// SPDX-License-Identifier: GPL-3.0-or-later
//! Forgetting a person: another name, which says nothing, comes in the place of theirs in everything that was done. The
//! work stays, and what one person has done is still seen as the work of one. As in the Java version (`ForgetPerson`,
//! `NameRewrite`), names are replaced only where the program itself has put them: never in a translation, a source, or
//! something that somebody has written to others.

use std::path::Path;

use rusqlite::{Connection, params};
use serde_json::Value;

use crate::{
    Result,
    files::write_whole,
    library::{Kind, Library},
    project::Project,
    terms,
    tm::Memory,
};

/// The names of somebody, and what comes in their place.
#[derive(Clone, Debug)]
pub struct Forgotten {
    /// The name of now, and those before it.
    pub names: Vec<String>,
    /// "person-x4k2p9".
    pub instead: String,
}

/// Where the program writes who did something.
const FIELDS: [&str; 8] = [
    "by",
    "person",
    "asked_by",
    "answered_by",
    "created_by",
    "made_by",
    "changed_by",
    "added_by",
];
/// Where it writes several people, by what they do.
const LISTS: &str = "people";

impl Forgotten {
    #[must_use]
    pub fn is(&self, name: &str) -> bool {
        !name.is_empty() && self.names.iter().any(|n| n == name)
    }

    fn replace(&self, value: &mut Value, named: bool) -> bool {
        match value {
            Value::String(s) if named && self.is(s) => {
                s.clone_from(&self.instead);
                true
            }
            Value::Array(all) => all
                .iter_mut()
                .fold(false, |done, v| self.replace(v, named) | done),
            Value::Object(all) => all.iter_mut().fold(false, |done, (key, v)| {
                let names = FIELDS.contains(&key.as_str()) || key == LISTS;
                // of what is in "people", every text is a name; elsewhere only what is so called
                let below = names || (named && !v.is_object());
                self.replace(v, below) | done
            }),
            _ => false,
        }
    }

    /// Something that the program has written as JSON; `None` if there is nothing to change.
    #[must_use]
    pub fn in_json(&self, json: &str) -> Option<String> {
        // most of them never named anybody
        if !self.names.iter().any(|n| {
            let written = serde_json::to_string(n).unwrap_or_default();
            json.contains(&written)
        }) {
            return None;
        }
        let mut value = serde_json::from_str(json).ok()?;
        self.replace(&mut value, false).then(|| value.to_string())
    }

    /// The list of people of a project or a TM: everything else there has only their numbers. Whether they are in it, also
    /// under the other name: somebody may have stopped the last time before the file was written anew.
    fn in_people(&self, db: &Connection) -> Result<bool> {
        let mut done = db.query_row(
            "SELECT count(*) FROM people WHERE substr(name, 1, length(?1)) = ?1",
            [&self.instead],
            |r| r.get::<_, i64>(0).map(|n| n > 0),
        )?;
        for name in &self.names {
            let there: bool =
                db.query_row("SELECT count(*) FROM people WHERE name = ?", [name], |r| {
                    r.get::<_, i64>(0).map(|n| n > 0)
                })?;
            if !there {
                continue;
            }
            // two names of one person are two people there, and stay two
            for n in 1.. {
                let instead = if n == 1 {
                    self.instead.clone()
                } else {
                    format!("{}-{n}", self.instead)
                };
                let changed = db.execute(
                    "UPDATE OR IGNORE people SET name = ? WHERE name = ?",
                    [&instead, name],
                )?;
                if changed > 0 {
                    break;
                }
            }
            done = true;
        }
        Ok(done)
    }
}

/// The values of a column that name the person, with another name. `key`: what tells the rows apart.
fn in_column(db: &Connection, of: &Forgotten, table: &str, key: &str, column: &str) -> Result<()> {
    let mut changed: Vec<(String, Value)> = Vec::new();
    {
        // the numbers of the rows are not used: some tables have none
        let mut q = db.prepare(&format!(
            "SELECT json_array({key}), {column} FROM {table} WHERE {column} IS NOT NULL"
        ))?;
        let mut rows = q.query([])?;
        while let Some(row) = rows.next()? {
            let value: String = row.get(1)?;
            if let Some(new) = of.in_json(&value) {
                changed.push((
                    new,
                    serde_json::from_str(&row.get::<_, String>(0)?).unwrap_or_default(),
                ));
            }
        }
    }
    let same: Vec<String> = key
        .split(", ")
        .enumerate()
        .map(|(i, k)| format!("{k} = json_extract(?2, '$[{i}]')"))
        .collect();
    let mut write = db.prepare(&format!(
        "UPDATE {table} SET {column} = ?1 WHERE {}",
        same.join(" AND ")
    ))?;
    for (new, key) in changed {
        write.execute(params![new, key.to_string()])?;
    }
    Ok(())
}

/// Writes a database anew. What was replaced is still somewhere in the old file, and in the one beside it.
fn write_anew(db: &Connection) -> Result<()> {
    db.execute_batch("VACUUM")?;
    db.pragma_update_and_check(None, "wal_checkpoint", "TRUNCATE", |_| Ok(()))?;
    Ok(())
}

impl Project {
    /// Puts another name in the place of a person's, wherever the project says who did something.
    ///
    /// # Errors
    /// When the file cannot be written. Then nothing is changed.
    pub fn forget(&mut self, of: &Forgotten) -> Result<()> {
        let tx = self.db.transaction()?;
        let was_here = of.in_people(&tx)?;
        in_column(&tx, of, "translations", "segment, language", "tracked")?;
        in_column(&tx, of, "project", "key", "value")?;
        in_column(&tx, of, "documents", "id", "version")?;
        // whom to ask about the project: a text of its own
        for name in &of.names {
            tx.execute(
                "UPDATE project SET value = ? WHERE value = ?",
                [&of.instead, name],
            )?;
        }
        tx.commit()?;
        if was_here {
            write_anew(&self.db)?;
        }
        Ok(())
    }
}

impl Memory {
    /// The same for who added and changed the entries.
    ///
    /// # Errors
    /// When the file cannot be written.
    pub fn forget(&mut self, of: &Forgotten) -> Result<()> {
        if of.in_people(&self.db)? {
            write_anew(&self.db)?;
        }
        Ok(())
    }
}

/// The same for a file of the library.
fn in_file(kind: Kind, path: &Path, of: &Forgotten) -> Result<()> {
    match kind {
        Kind::Tm => Memory::open(path)?.forget(of),
        Kind::Terms => terms::forget(path, of),
    }
}

impl Library {
    /// The same for all TMs and term bases, also for earlier versions and those that were deleted, and for what is
    /// written down about them. One that cannot be read does not keep the others from being changed.
    ///
    /// # Errors
    /// What was wrong with the first one that could not be changed.
    pub fn forget(&self, of: &Forgotten) -> Result<()> {
        let mut done = Ok(());
        for kind in [Kind::Tm, Kind::Terms] {
            for path in self.every_file(kind)? {
                done = done.and(in_file(kind, &path, of));
            }
        }
        for path in self.descriptions()? {
            done = done.and(in_text(&path, of));
        }
        done
    }
}

/// A file of JSON, or of lines that are JSON.
fn in_text(path: &Path, of: &Forgotten) -> Result<()> {
    let Ok(text) = std::fs::read_to_string(path) else {
        return Ok(());
    };
    let new = of.in_json(&text).unwrap_or_else(|| {
        let lines = text.split_inclusive('\n').map(|line| {
            let end = &line[line.trim_end().len()..];
            of.in_json(line)
                .map_or_else(|| line.to_owned(), |new| new + end)
        });
        lines.collect()
    });
    if new == text {
        Ok(())
    } else {
        write_whole(path, new.as_bytes())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_names_that_the_program_wrote_are_replaced() {
        let of = Forgotten {
            names: vec!["Ana".into(), "Ana \"T\"".into()],
            instead: "person-1".into(),
        };
        let new = |json: &str| of.in_json(json);
        // pieces of a text with tracked changes
        assert_eq!(
            new(r#"[{"a":{"at":5,"by":"Ana"},"t":"Ana"}]"#).as_deref(),
            Some(r#"[{"a":{"at":5,"by":"person-1"},"t":"Ana"}]"#)
        );
        assert_eq!(
            new(r#"{"note":"Ana","people":{"es":"Ana \"T\"","fr":"Bo"}}"#).as_deref(),
            Some(r#"{"note":"Ana","people":{"es":"person-1","fr":"Bo"}}"#)
        );
        assert_eq!(new(r#"{"by":"Anabel","text":"Ana"}"#), None);
        assert_eq!(new("Ana"), None);
        assert_eq!(new(""), None);
    }
}
