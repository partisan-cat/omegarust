// SPDX-License-Identifier: GPL-3.0-or-later
//! Which segments somebody has touched. A server is asked all the time what is new in a project, and does not look at
//! all of a large one each time.

use rusqlite::params;

use super::{Project, SegmentId, aside::LINKED, screenshots::BY_HAND, waiting::WAITING};
use crate::{Language, Result};

/// The tables that a [`super::Mark`] stands for.
const TABLES: [&str; 4] = ["translations", "comments", "lqa_errors", "qa_ignored"];
/// So many are remembered.
const MOST: i64 = 50_000;

/// What was touched since somebody looked the last time.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Touched {
    These(Vec<SegmentId>),
    /// It is not known, or it is too much.
    All,
}

impl Project {
    /// Remembers from now on, as long as the project is open, what is touched.
    ///
    /// # Errors
    /// Only when there is no memory left.
    pub fn watch(&self) -> Result<()> {
        let mut all = String::from(
            "CREATE TEMP TABLE touched (at INTEGER PRIMARY KEY, segment INTEGER, language INTEGER);",
        );
        for table in TABLES {
            for (what, row) in [("INSERT", "new"), ("UPDATE", "new"), ("DELETE", "old")] {
                all += &format!(
                    "CREATE TEMP TRIGGER touched_{table}_{what} AFTER {what} ON main.{table} BEGIN \
                     INSERT INTO touched (segment, language) VALUES ({row}.segment, {row}.language); END;"
                );
            }
        }
        // these are kept together for all segments
        for (what, row) in [("INSERT", "new"), ("UPDATE", "new"), ("DELETE", "old")] {
            all += &format!(
                "CREATE TEMP TRIGGER touched_project_{what} AFTER {what} ON main.project \
                 WHEN {row}.key IN ('{WAITING}', '{LINKED}', '{BY_HAND}') BEGIN \
                 INSERT INTO touched (segment, language) VALUES (NULL, NULL); END; \
                 CREATE TEMP TRIGGER touched_languages_{what} AFTER {what} ON main.languages BEGIN \
                 INSERT INTO touched (segment, language) VALUES (NULL, NULL); END;"
            );
        }
        Ok(self.db.execute_batch(&all)?)
    }

    /// What was touched in a language after `since`, and the number to ask with the next time.
    ///
    /// # Errors
    /// When nobody has asked to [`Self::watch`], or the language is not of the project.
    pub fn touched(&self, language: &Language, since: Option<i64>) -> Result<(i64, Touched)> {
        let target = self.target(language)?;
        let (first, last): (i64, i64) = self.db.query_row(
            // one by one: both together would read all of it
            "SELECT coalesce((SELECT min(at) FROM touched), 1), coalesce((SELECT max(at) FROM touched), 0)",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?;
        let known = since.filter(|at| *at >= first - 1);
        let mut out = Touched::All;
        if let Some(since) = known.filter(|at| last - at < MOST / 10) {
            let mut q = self.db.prepare_cached(
                "SELECT DISTINCT segment FROM touched WHERE at > ? AND (language = ? OR language IS NULL)",
            )?;
            let rows = q.query_map(params![since, target], |r| r.get(0))?;
            let all: Option<Vec<SegmentId>> = rows.collect::<rusqlite::Result<_>>()?;
            out = all.map_or(Touched::All, Touched::These);
        }
        if last - first >= MOST {
            // the last one stays, so that the numbers go on
            (self.db).execute("DELETE FROM touched WHERE at < ?", [last])?;
        }
        Ok((last, out))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn somebody_who_was_away_for_too_long_looks_at_everything() {
        let file = std::env::temp_dir().join(format!("omegaq-touched-{}", std::process::id()));
        let _ = std::fs::remove_file(&file);
        let (en, es): (Language, Language) = ("en".parse().unwrap(), "es".parse().unwrap());
        let one = std::slice::from_ref(&es);
        let p = Project::create(&file, "P", &en, one, "Ana").unwrap();
        p.watch().unwrap();
        let target = p.target(&es).unwrap();
        let many = |n: i64| {
            let sql = "INSERT INTO touched (segment, language) WITH RECURSIVE c(x) AS \
                       (SELECT 1 UNION ALL SELECT x + 1 FROM c WHERE x < ?1) SELECT x, ?2 FROM c";
            p.db.execute(sql, [n, target]).unwrap();
        };
        many(3);
        let (at, _) = p.touched(&es, None).unwrap();
        assert_eq!(at, 3);
        many(MOST + 5);
        let (last, these) = p.touched(&es, Some(at)).unwrap();
        assert_eq!((last, these), (MOST + 8, Touched::All));
        // the old ones are gone now, and that is noticed
        assert_eq!(p.touched(&es, Some(at)).unwrap().1, Touched::All);
        many(2);
        let (next, these) = p.touched(&es, Some(last)).unwrap();
        assert_eq!((next, these), (last + 2, Touched::These(vec![1, 2])));
        drop(p);
        let _ = std::fs::remove_file(&file);
    }
}
