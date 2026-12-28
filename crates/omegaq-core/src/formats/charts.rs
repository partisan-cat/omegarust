// SPDX-License-Identifier: GPL-3.0-or-later
//! The labels of the charts in Word and PowerPoint: the names of the series and what stands under the bars. They are
//! twice in the file: in the chart, which is what one sees, and in an Excel file inside it, from which the program
//! takes them again when somebody edits the data. So both are translated.

use std::{
    collections::{HashMap, HashSet},
    ops::Range,
};

use super::{
    office::related,
    package::Package,
    sheets,
    table::{Write, column_of},
    tree::Tree,
};
use crate::Result;

/// A label of a chart.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Label {
    pub text: String,
    /// The characters of the element that has it.
    pub place: Range<usize>,
    /// Tells it from the others of the chart; the same label under each series has the same.
    pub key: String,
    /// Sheet, row and column in the Excel file.
    pub cell: Option<(String, u32, u32)>,
}

/// The cells of `Sheet1!$A$2:$B$5`: the sheet, the first cell and the last.
fn cells(formula: &str) -> Option<(String, [(u32, u32); 2])> {
    let (sheet, range) = formula.trim().rsplit_once('!')?;
    let sheet = match sheet.strip_prefix('\'').and_then(|s| s.strip_suffix('\'')) {
        Some(quoted) => quoted.replace("''", "'"),
        None => sheet.to_owned(),
    };
    // of another file, or several ranges
    if sheet.contains(['[', '(', ',']) {
        return None;
    }
    let cell = |s: &str| {
        let s = s.replace('$', "");
        let digits = s.find(|c: char| c.is_ascii_digit())?;
        let row: u32 = s[digits..].parse().ok()?;
        Some((row.checked_sub(1)?, column_of(&s[..digits])?))
    };
    let (first, last) = range.split_once(':').unwrap_or((range, range));
    let (first, last) = (cell(first)?, cell(last)?);
    (first <= last && first.1 <= last.1).then_some((sheet, [first, last]))
}

/// The labels of a chart, in its order.
pub(super) fn labels(tree: &Tree<'_>) -> Vec<Label> {
    let mut out = Vec::new();
    for id in tree.all("c:v") {
        let point = tree.node(id).parent;
        let text = tree.characters(id);
        if !text.contains(char::is_alphabetic) {
            continue;
        }
        let place = tree.node(id).inner.clone();
        // a name that is in no cell
        let alone = |text| Label {
            text,
            key: format!("v@{}", tree.node(id).place.start),
            place: tree.node(id).inner.clone(),
            cell: None,
        };
        if tree.node(point).name == "c:tx" {
            out.push(alone(text));
            continue;
        }
        let mut cache = tree.node(point).parent;
        let level = (tree.node(cache).name == "c:lvl").then_some(cache);
        if level.is_some() {
            cache = tree.node(cache).parent;
        }
        match tree.node(cache).name {
            "c:strLit" => {
                out.push(alone(text));
                continue;
            }
            "c:strCache" | "c:multiLvlStrCache" => {}
            // numbers, as words of a format
            _ => continue,
        }
        let index = tree.attribute(point, "idx");
        let index: u32 = index.and_then(|i| i.parse().ok()).unwrap_or_default();
        // the innermost level comes first
        let levels = tree.node(cache).children.iter();
        let levels = levels.filter(|&&c| tree.node(c).name == "c:lvl");
        let level = levels
            .enumerate()
            .find(|(_, c)| Some(**c) == level)
            .map_or(0, |(i, _)| u32::try_from(i).unwrap_or_default());
        let formula = tree
            .child(tree.node(cache).parent, "c:f")
            .map(|f| tree.characters(f))
            .unwrap_or_default();
        let cell = cells(&formula).and_then(|(sheet, [first, last])| {
            let (tall, wide) = (last.0 - first.0 + 1, last.1 - first.1 + 1);
            let is_levels = tree.node(cache).name == "c:multiLvlStrCache";
            let (row, column) = if wide == 1 || (is_levels && tall > 1 && tall >= wide) {
                (first.0 + index, last.1.checked_sub(level)?)
            } else if tall == 1 {
                (first.0, first.1 + index)
            } else {
                (last.0.checked_sub(level)?, first.1 + index)
            };
            let inside = row >= first.0 && row <= last.0 && column >= first.1 && column <= last.1;
            inside.then_some((sheet, row, column))
        });
        out.push(Label {
            text,
            place,
            key: format!("v{formula}/{level}/{index}"),
            cell,
        });
    }
    out
}

/// The Excel file inside a chart with the new labels: its name in the package, and its bytes.
pub(super) fn data(
    package: &mut Package<'_>,
    chart: &str,
    new: &[(&Label, String)],
) -> Result<Option<(String, Vec<u8>)>> {
    let file = related(package, chart)?
        .into_iter()
        .find(|r| r.kind == "package" && r.name.to_ascii_lowercase().ends_with(".xlsx"));
    let Some(file) = file else {
        return Ok(None);
    };
    let Some(bytes) = package.part(&file.name)? else {
        return Ok(None);
    };
    let writes: Vec<Write> = new
        .iter()
        .filter_map(|(label, text)| {
            let (sheet, row, column) = label.cell.clone()?;
            Some(Write {
                sheet,
                row,
                column,
                text: text.clone(),
                ..Write::default()
            })
        })
        .collect();
    let names: HashMap<String, String> = new
        .iter()
        .map(|(label, text)| (label.text.clone(), text.clone()))
        .collect();
    // two columns of a table cannot have the same name: then the data stay as they were
    let different: HashSet<&String> = names.values().collect();
    if writes.is_empty() || different.len() < names.len() {
        return Ok(None);
    }
    Ok(Some((
        file.name,
        sheets::with_labels(&bytes, &writes, &names)?,
    )))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn where_labels_are() {
        let one = |s: &str| cells(s).map(|(s, [a, b])| (s, a, b));
        assert_eq!(
            one("Sheet1!$A$2:$A$5"),
            Some(("Sheet1".into(), (1, 0), (4, 0)))
        );
        assert_eq!(
            one("'My ''new'' data'!$AA$10"),
            Some(("My 'new' data".into(), (9, 26), (9, 26)))
        );
        for no in [
            "[1]Sheet1!$A$1",
            "(Sheet1!$A$1,Sheet1!$A$3)",
            "name",
            "Sheet1!A",
        ] {
            assert_eq!(one(no), None, "{no}");
        }
        let xml = "<c><c:ser><c:tx><c:strRef><c:f>S!$B$1</c:f><c:strCache><c:pt idx='0'><c:v>Saved</c:v></c:pt>\
            </c:strCache></c:strRef></c:tx><c:cat><c:multiLvlStrRef><c:f>S!$A$2:$B$4</c:f><c:multiLvlStrCache>\
            <c:lvl><c:pt idx='0'><c:v>May</c:v></c:pt><c:pt idx='2'><c:v>July</c:v></c:pt></c:lvl>\
            <c:lvl><c:pt idx='0'><c:v>Summer</c:v></c:pt></c:lvl></c:multiLvlStrCache></c:multiLvlStrRef></c:cat>\
            <c:val><c:numRef><c:numCache><c:pt idx='0'><c:v>1E5</c:v></c:pt></c:numCache></c:numRef></c:val></c:ser>\
            <c:ser><c:tx><c:v>Own name</c:v></c:tx></c:ser></c>";
        let tree = Tree::new(xml).unwrap();
        let all: Vec<_> = labels(&tree)
            .into_iter()
            .map(|l| (l.text, l.cell.map(|(_, r, c)| (r, c))))
            .collect();
        let of = |s: &str, at| (s.to_owned(), at);
        assert_eq!(
            all,
            [
                of("Saved", Some((0, 1))),
                of("May", Some((1, 1))),
                of("July", Some((3, 1))),
                of("Summer", Some((1, 0))),
                of("Own name", None)
            ]
        );
    }
}
