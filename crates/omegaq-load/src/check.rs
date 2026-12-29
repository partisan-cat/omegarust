// SPDX-License-Identifier: GPL-3.0-or-later
//! Whether anything is lost: every text that the server has got has to be somewhere in the project, as the text of its
//! segment, in the history, waiting beside it, or with a segment that a new version of the document took away.

use std::{collections::HashSet, path::Path};

use rusqlite::{Connection, OpenFlags, types::ValueRef};
use serde_json::Value;

use crate::{Result, people::Given};

/// The strings of a JSON value, also those in JSON that is a string itself.
fn strings(value: &Value, out: &mut HashSet<String>) {
    match value {
        Value::String(s) => {
            if s.starts_with(['{', '['])
                && let Ok(inside) = serde_json::from_str::<Value>(s)
            {
                strings(&inside, out);
            }
            out.insert(s.clone());
        }
        Value::Array(all) => all.iter().for_each(|v| strings(v, out)),
        Value::Object(all) => all.values().for_each(|v| strings(v, out)),
        _ => {}
    }
}

/// All texts of a project, wherever they are in it.
pub fn texts(file: &Path) -> Result<HashSet<String>> {
    let db = Connection::open_with_flags(file, OpenFlags::SQLITE_OPEN_READ_WRITE)?;
    let mut tables = db.prepare(
        "SELECT name FROM sqlite_schema WHERE type = 'table' AND name NOT LIKE 'sqlite_%'
         AND name NOT IN ('documents', 'units', 'segments')",
    )?;
    let names = tables.query_map([], |r| r.get::<_, String>(0))?;
    let names = names.collect::<std::result::Result<Vec<_>, _>>()?;
    let mut out = HashSet::new();
    for name in names {
        let mut all = db.prepare(&format!("SELECT * FROM \"{}\"", name.replace('"', "\"\"")))?;
        let columns = all.column_count();
        let mut rows = all.query([])?;
        while let Some(row) = rows.next()? {
            for c in 0..columns {
                if let ValueRef::Text(bytes) = row.get_ref(c)? {
                    let text = String::from_utf8_lossy(bytes).into_owned();
                    strings(&Value::String(text), &mut out);
                }
            }
        }
    }
    Ok(out)
}

/// Those of the texts that are nowhere.
pub fn missing<'a>(
    given: impl IntoIterator<Item = &'a Given>,
    there: &HashSet<String>,
) -> Vec<&'a Given> {
    let mut out: Vec<_> = given.into_iter().collect();
    out.retain(|g| !there.contains(&g.text));
    out
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::{missing, texts};
    use crate::people::Given;
    use omegaq_core::{
        formats::Options,
        project::{Cutting, Project},
        workflow::{Order, Role, Step},
    };

    #[test]
    fn a_text_that_is_nowhere_is_noticed() {
        let file = std::env::temp_dir().join(format!("omegaq-load-{}.omegaq", std::process::id()));
        let _ = std::fs::remove_file(&file);
        let (source, es) = ("en".parse().unwrap(), "es".parse().unwrap());
        let mut p = Project::create(&file, "Farm", &source, &[es], "Somebody").unwrap();
        let es = "es".parse().unwrap();
        let options = Options::default();
        p.add_document("a.txt", b"The cow.", &options, &Cutting::Paragraphs)
            .unwrap();
        let document = p.documents().unwrap()[0].id;
        let segment = p.segments(document, &es).unwrap()[0].id;
        let role = Role::Works(Step::Translator);
        for text in ["La vaca.", "Una vaca."] {
            p.confirm(segment, &es, role, Order::SameTime, Some(&text.into()))
                .unwrap();
        }
        p.settle().unwrap();
        drop(p);
        let there = texts(&file).unwrap();
        // the first one is only in the history now; and the source does not count
        let given: Vec<Given> = ["La vaca.", "Una vaca.", "El toro.", "The cow."]
            .map(|text| Given {
                project: 1,
                who: "x".into(),
                segment,
                text: text.into(),
            })
            .into();
        let gone: Vec<&str> = missing(&given, &there)
            .iter()
            .map(|g| g.text.as_str())
            .collect();
        assert_eq!(gone, ["El toro.", "The cow."]);
        std::fs::remove_file(&file).unwrap();
    }
}
