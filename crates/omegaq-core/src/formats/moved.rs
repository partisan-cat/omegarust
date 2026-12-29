// SPDX-License-Identifier: GPL-3.0-or-later
//! A new version of a table whose columns or sheets are not where they were: what each column is follows its heading.
//!
//! The rules come from OmegaQ's Java version (its `StructureCheck`).

use super::table::{Grid, Role, Sheet, SheetColumns, Table, letters};
use serde::{Deserialize, Serialize};

use crate::message::text;

/// Something about the new version that a person should know before it is taken.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Finding {
    pub said: String,
    /// It cannot be read right like this: somebody must say first what the columns are.
    pub stops: bool,
}

fn finding(key: &str, with: &[&str], stops: bool) -> Finding {
    Finding {
        said: text(key, with),
        stops,
    }
}

/// The headings of a sheet: its first row that has something in it.
fn headings(sheet: &Sheet) -> Vec<String> {
    let first = sheet.first_rows(1).into_iter().next().unwrap_or_default();
    first
        .into_iter()
        .map(|h| h.split_whitespace().collect::<Vec<_>>().join(" "))
        .collect()
}

fn rows(sheet: &Sheet) -> usize {
    let full = sheet.rows.iter().filter(|r| {
        let mut cells = r.cells.iter();
        cells.any(|c| c.value.as_ref().is_some_and(|v| !v.trim().is_empty()))
    });
    full.count().saturating_sub(1)
}

/// How the new version of a table is read, when the old one was read like `how`; and what is different.
pub(super) fn follow(how: &Table, old: &Grid, new: &Grid) -> (Table, Vec<Finding>) {
    let mut said = Vec::new();
    let mut out = Table {
        sheets: Vec::new(),
        separator: how.separator,
    };
    let named = |g: &Grid, name: &str| g.sheets.iter().position(|s| s.name == name);
    let was = |name: &str| old.sheets.iter().find(|s| s.name == name);
    // what became of each sheet that has settings
    let mut now: Vec<Option<usize>> = how.sheets.iter().map(|s| named(new, &s.name)).collect();
    let is_new = |i: usize| named(old, &new.sheets[i].name).is_none();
    for (i, s) in how.sheets.iter().enumerate() {
        let Some(before) = was(&s.name).filter(|_| now[i].is_none()) else {
            continue;
        };
        // another name, but the same headings
        let same = |n: &usize| {
            let head = headings(&new.sheets[*n]);
            is_new(*n) && !now.contains(&Some(*n)) && !head.is_empty() && head == headings(before)
        };
        let mut all = (0..new.sheets.len()).filter(same);
        let found = all.next().filter(|_| all.next().is_none());
        now[i] = found;
        if let Some(n) = found {
            let name = new.sheets[n].name.as_str();
            said.push(finding("moved.sheet.renamed", &[&s.name, name], false));
        } else if s.translate {
            let n = rows(before).to_string();
            said.push(finding("moved.sheet.gone", &[&s.name, &n], false));
        }
    }
    for (n, sheet) in new.sheets.iter().enumerate() {
        if let Some(i) = now.iter().position(|w| *w == Some(n)) {
            let s = &how.sheets[i];
            out.sheets.push(match was(&s.name) {
                Some(before) if s.translate => columns(s, before, sheet, &mut said),
                _ => SheetColumns {
                    name: sheet.name.clone(),
                    ..s.clone()
                },
            });
            continue;
        }
        // a new sheet that is made like one that is translated is read like it
        let head = headings(sheet);
        let like = how.sheets.iter().find(|s| {
            s.translate && s.first_row && was(&s.name).is_some_and(|b| headings(b) == head)
        });
        let n = rows(sheet).to_string();
        if let Some(like) = like {
            let with = [sheet.name.as_str(), &n, &like.name];
            said.push(finding("moved.sheet.like", &with, false));
            out.sheets.push(SheetColumns {
                name: sheet.name.clone(),
                ..like.clone()
            });
        } else {
            if n != "0" {
                said.push(finding("moved.sheet.new", &[&sheet.name, &n], false));
            }
            out.sheets.push(SheetColumns {
                name: sheet.name.clone(),
                translate: false,
                ..SheetColumns::default()
            });
        }
    }
    (out, said)
}

fn columns(how: &SheetColumns, old: &Sheet, new: &Sheet, said: &mut Vec<Finding>) -> SheetColumns {
    let mut out = SheetColumns {
        name: new.name.clone(),
        ..how.clone()
    };
    let at_sheet = |key: &str, with: &[&str]| {
        let told = text(key, with);
        if new.name.is_empty() {
            told
        } else {
            text("moved.in_sheet", &[&new.name, &told])
        }
    };
    let mut say = |key: &str, with: &[&str], stops: bool| {
        said.push(Finding {
            said: at_sheet(key, with),
            stops,
        });
    };
    if !how.first_row {
        // nothing says which column is which
        let (before, now) = (old.width(), new.width());
        if before != now {
            let (before, now) = (before.to_string(), now.to_string());
            say("moved.width", &[&before, &now], true);
        }
        return out;
    }
    let (before, now) = (headings(old), headings(new));
    let place = |i: u32| usize::try_from(i).unwrap_or(usize::MAX);
    let mut moves = Vec::new();
    for c in &mut out.columns {
        let name = before.get(place(c.index)).cloned().unwrap_or_default();
        if name.is_empty() {
            let there = now.get(place(c.index)).cloned().unwrap_or_default();
            if !there.is_empty() && c.role != Role::Ignore {
                say("moved.column.named", &[&letters(c.index), &there], true);
            }
            continue;
        }
        let same = || (0..).zip(&now).filter(|(_, h)| **h == name);
        // several of that name: the first stays the first
        let nth = before[..place(c.index)]
            .iter()
            .filter(|h| **h == name)
            .count();
        let many = before.iter().filter(|h| **h == name).count();
        let found: Option<u32> = if same().count() == many {
            same().nth(nth).map(|(i, _)| i)
        } else {
            None
        };
        match found {
            Some(to) if to != c.index => {
                moves.push(format!("\"{name}\" {} → {}", letters(c.index), letters(to)));
                c.index = to;
            }
            Some(_) => {}
            None if c.role == Role::Ignore => {}
            None => {
                let key = if same().next().is_some() {
                    "moved.column.twice"
                } else {
                    "moved.column.gone"
                };
                say(key, &[&name, &letters(c.index)], true);
            }
        }
    }
    if !moves.is_empty() {
        say("moved.columns", &[&moves.join(", ")], false);
    }
    let more: Vec<String> = now
        .iter()
        .filter(|h| !h.is_empty() && !before.contains(h))
        .map(|h| format!("\"{h}\""))
        .collect();
    if !more.is_empty() {
        say("moved.columns.new", &[&more.join(", ")], false);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::formats::{Format, Options, table::Column};

    fn grid(csv: &str) -> Grid {
        let options = Options::default();
        Format::Csv.grid(csv.as_bytes(), &options).unwrap()
    }

    fn how(columns: &[(u32, Role)]) -> Table {
        Table {
            sheets: vec![SheetColumns {
                columns: columns
                    .iter()
                    .map(|&(index, role)| Column {
                        index,
                        role,
                        language: String::new(),
                    })
                    .collect(),
                ..SheetColumns::default()
            }],
            separator: None,
        }
    }

    fn places(t: &Table) -> Vec<(u32, Role)> {
        let all = t.sheets.iter().flat_map(|s| &s.columns);
        all.map(|c| (c.index, c.role)).collect()
    }

    #[test]
    fn columns_follow_their_headings() {
        let t = how(&[(0, Role::Id), (1, Role::Source), (2, Role::Target)]);
        let old = grid("ID,English,Spanish\na,One,Uno\n");
        let (same, said) = follow(&t, &old, &old);
        assert_eq!((places(&same), said.len()), (places(&t), 0));
        let new = grid("ID,Status,English,Notes,Spanish\na,x,One,y,Uno\n");
        let (moved, said) = follow(&t, &old, &new);
        assert_eq!(
            places(&moved),
            [(0, Role::Id), (2, Role::Source), (4, Role::Target)]
        );
        assert_eq!(said.len(), 2);
        assert!(said.iter().all(|f| !f.stops));
        assert!(said[0].said.contains("\"English\" B → C"), "{said:?}");
    }

    #[test]
    fn a_column_that_is_not_there_stops_it() {
        let t = how(&[(0, Role::Id), (1, Role::Source)]);
        let old = grid("ID,English\na,One\n");
        for new in ["ID,EN text\na,One\n", "ID,English,English\na,One,Two\n"] {
            let (_, said) = follow(&t, &old, &grid(new));
            assert!(said.iter().any(|f| f.stops), "{new}");
        }
        // it was there twice before too
        let old = grid("English,English\nOne,Two\n");
        let (moved, said) = follow(
            &how(&[(1, Role::Source)]),
            &old,
            &grid("x,English,English\na,One,Two\n"),
        );
        assert_eq!(places(&moved), [(2, Role::Source)]);
        assert!(said.iter().all(|f| !f.stops));
    }

    #[test]
    fn without_headings_only_the_number_of_columns_says_something() {
        let mut t = how(&[(0, Role::Source)]);
        t.sheets[0].first_row = false;
        let (_, said) = follow(&t, &grid("One,Uno\n"), &grid("Two,Dos\n"));
        assert!(said.is_empty());
        let (_, said) = follow(&t, &grid("One,Uno\n"), &grid("a,Two,Dos\n"));
        assert!(said[0].stops);
    }

    #[test]
    fn sheets_with_other_names() {
        let sheet = |name: &str, csv: &str| Sheet {
            name: name.to_owned(),
            ..grid(csv).sheets.remove(0)
        };
        let head = "ID,English\na,One\n";
        let mut t = how(&[(1, Role::Source)]);
        t.sheets[0].name = "Menu".to_owned();
        let old = Grid {
            sheets: vec![sheet("Menu", head)],
        };
        let new = Grid {
            sheets: vec![sheet("Menus", head), sheet("Info", "Read me\nx\n")],
        };
        let (out, said) = follow(&t, &old, &new);
        assert_eq!(out.sheets[0].name, "Menus");
        assert_eq!(out.sheets[0].columns.len(), 1);
        assert!(!out.sheets[1].translate);
        assert_eq!(said.len(), 2);
        // one more like it
        let new = Grid {
            sheets: vec![sheet("Menu", head), sheet("Shop", head)],
        };
        let (out, said) = follow(&t, &old, &new);
        assert!(out.sheets[1].translate && out.sheets[1].columns.len() == 1);
        assert_eq!(said.len(), 1);
        // it is gone
        let new = Grid {
            sheets: vec![sheet("Info", "Read me\nx\n")],
        };
        let (_, said) = follow(&t, &old, &new);
        assert_eq!(said.len(), 2);
    }
}
