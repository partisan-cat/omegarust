// SPDX-License-Identifier: GPL-3.0-or-later
//! Excel files: their cells, for tables with a column for each language ([`super::table`]), and their texts, for files
//! that are to be translated as a whole.

use std::{
    collections::{BTreeMap, HashMap, HashSet},
    ops::Range,
};

use super::{
    Changes, Note, NoteKind, Unit, edited,
    encoding::Decoded,
    fields::replaced,
    memoq::set,
    normal,
    office::{main_part, related},
    package::{self, Package},
    runs::{Around, Dialect, Paragraph},
    styles,
    table::{Cell, Grid, Row, Sheet, Write, letters},
    tree::Tree,
    xml::{self, attribute_place, escape, escape_attribute, unescaped},
};
use crate::{Error, Face, Language, Result};

/// Excel has no more rows and columns than these.
const ROWS: u32 = 1 << 20;
const COLUMNS: u32 = 1 << 14;

/// A worksheet of the package.
pub(super) struct Place {
    pub name: String,
    pub part: String,
    hidden: bool,
}

pub(super) struct Book {
    pub workbook: String,
    pub sheets: Vec<Place>,
    strings: Option<String>,
    /// The looks of the cells.
    looks: Vec<Face>,
}

impl Book {
    fn look(&self, tree: &Tree<'_>, cell: usize) -> Around<'static> {
        let style = tree.attribute(cell, "s").and_then(|s| s.parse().ok());
        let look = style.and_then(|s: usize| self.looks.get(s));
        Around {
            cell: look.copied().unwrap_or_default(),
            ..Around::default()
        }
    }
}

pub(super) fn book(package: &mut Package<'_>) -> Result<Book> {
    let workbook = main_part(package, "xl/workbook.xml")?;
    let of = related(package, &workbook)?;
    let bytes = package
        .part(&workbook)?
        .ok_or_else(|| Error::new("package.part", &[&workbook]))?;
    let file = xml::decode(&bytes)?;
    let tree = Tree::new(&file.text)?;
    let mut sheets = Vec::new();
    for id in 1..tree.nodes.len() {
        if xml::local(tree.node(id).name) != "sheet" {
            continue;
        }
        let tag = tree.raw(tree.node(id).open.clone());
        let rel = xml::attributes(tag)
            .into_iter()
            .find(|(n, _)| n.ends_with(":id"))
            .map(|(_, r)| tag[r].to_owned());
        let Some(part) = of.iter().find(|r| Some(&r.id) == rel.as_ref()) else {
            continue;
        };
        // a chart that is a sheet of its own has no cells
        if part.kind != "worksheet" {
            continue;
        }
        let state = tree.attribute(id, "state").unwrap_or_default();
        sheets.push(Place {
            name: tree.attribute(id, "name").unwrap_or_default(),
            part: part.name.clone(),
            hidden: state == "hidden" || state == "veryHidden",
        });
    }
    // without them the texts are the same, but no cell looks bold
    let styles = of.iter().find(|r| r.kind == "styles");
    let looks = |package: &mut Package<'_>| {
        let bytes = package.part(&styles?.name).ok()??;
        let file = xml::decode(&bytes).ok()?;
        Some(styles::of_cells(&Tree::new(&file.text).ok()?))
    };
    Ok(Book {
        looks: looks(package).unwrap_or_default(),
        workbook,
        sheets,
        strings: of
            .into_iter()
            .find(|r| r.kind == "sharedStrings")
            .map(|r| r.name),
    })
}

/// `B12` as row 11 and column 1.
pub(super) fn address(a: &str) -> Option<(u32, u32)> {
    let letters = a.len()
        - a.trim_start_matches(|c: char| c.is_ascii_alphabetic())
            .len();
    let column = a[..letters].bytes().try_fold(0_u32, |n, b| {
        n.checked_mul(26)?
            .checked_add(u32::from(b.to_ascii_uppercase() - b'A') + 1)
    })?;
    let row: u32 = a[letters..].parse().ok()?;
    (column > 0 && row > 0 && column <= COLUMNS && row <= ROWS).then(|| (row - 1, column - 1))
}

/// The characters of a string: all its runs, without how it is read.
fn string(tree: &Tree<'_>, id: usize) -> String {
    let mut out = String::new();
    for &c in &tree.node(id).children {
        match xml::local(tree.node(c).name) {
            "t" => out.push_str(&characters(tree, c)),
            "r" => {
                for &t in &tree.node(c).children {
                    if xml::local(tree.node(t).name) == "t" {
                        out.push_str(&characters(tree, t));
                    }
                }
            }
            _ => {}
        }
    }
    out
}

fn characters(tree: &Tree<'_>, id: usize) -> String {
    // _x000D_ is a character that XML does not have
    tree.characters(id)
        .replace("_x000D_", "")
        .replace("\r\n", "\n")
}

fn strings(package: &mut Package<'_>, book: &Book) -> Result<Vec<String>> {
    let Some(name) = &book.strings else {
        return Ok(Vec::new());
    };
    let Some(bytes) = package.part(name)? else {
        return Ok(Vec::new());
    };
    let file = xml::decode(&bytes)?;
    let tree = Tree::new(&file.text)?;
    Ok((1..tree.nodes.len())
        .filter(|&i| xml::local(tree.node(i).name) == "si")
        .map(|i| string(&tree, i))
        .collect())
}

/// A row of a worksheet: its number, whether it is hidden, its node, and the column and node of each cell.
pub(super) type RowPlace = (u32, bool, usize, Vec<(u32, usize)>);

/// The cells of a worksheet, by the place that they say or that follows.
pub(super) fn cells(tree: &Tree<'_>) -> Vec<RowPlace> {
    let mut out = Vec::new();
    let mut next_row = 0;
    for id in 1..tree.nodes.len() {
        if xml::local(tree.node(id).name) != "row" {
            continue;
        }
        let row = tree
            .attribute(id, "r")
            .and_then(|r| r.parse::<u32>().ok())
            .filter(|r| (1..=ROWS).contains(r))
            .map_or(next_row, |r| r - 1);
        next_row = row + 1;
        let hidden = tree
            .attribute(id, "hidden")
            .is_some_and(|h| h == "1" || h == "true");
        let mut of = Vec::new();
        let mut next = 0;
        for &c in &tree.node(id).children {
            if xml::local(tree.node(c).name) != "c" {
                continue;
            }
            let column = tree.attribute(c, "r").and_then(|a| address(&a));
            let column = column.map_or(next, |(_, c)| c);
            next = column + 1;
            of.push((column, c));
        }
        out.push((row, hidden, id, of));
    }
    out
}

fn child(tree: &Tree<'_>, id: usize, name: &str) -> Option<usize> {
    let children = tree.node(id).children.iter().copied();
    children
        .into_iter()
        .find(|&c| xml::local(tree.node(c).name) == name)
}

fn cell(tree: &Tree<'_>, id: usize, column: u32, strings: &[String]) -> Cell {
    let kind = tree.attribute(id, "t").unwrap_or_default();
    let formula = child(tree, id, "f").is_some();
    let ticked = |v: String| if v.trim() == "1" { "TRUE" } else { "FALSE" };
    let v = child(tree, id, "v").map(|v| tree.characters(v));
    let text = match kind.as_str() {
        _ if formula => None,
        "s" => v
            .as_ref()
            .and_then(|v| strings.get(v.trim().parse::<usize>().ok()?).cloned()),
        "inlineStr" => child(tree, id, "is").map(|is| string(tree, is)),
        "str" => v.clone(),
        _ => None,
    };
    let is_text = matches!(kind.as_str(), "s" | "inlineStr" | "str");
    Cell {
        column,
        writable: !formula && (is_text || v.is_none()),
        value: text.clone().or_else(|| match kind.as_str() {
            "" | "n" => v,
            // a box that can be ticked
            "b" => v.map(|v| ticked(v).to_owned()),
            _ => None,
        }),
        text: text.filter(|t| !t.is_empty()),
    }
}

/// The cells of the file.
pub(crate) fn grid(bytes: &[u8]) -> Result<Grid> {
    let mut package = Package::open(bytes)?;
    let book = book(&mut package)?;
    let strings = strings(&mut package, &book)?;
    let mut out = Grid::default();
    for place in &book.sheets {
        let Some(bytes) = package.part(&place.part)? else {
            continue;
        };
        let file = xml::decode(&bytes)?;
        let tree = Tree::new(&file.text)?;
        let rows = cells(&tree)
            .into_iter()
            .map(|(index, hidden, _, cells)| Row {
                index,
                hidden,
                cells: cells
                    .into_iter()
                    .map(|(column, id)| cell(&tree, id, column, &strings))
                    .collect(),
            });
        out.sheets.push(Sheet {
            name: place.name.clone(),
            hidden: place.hidden,
            rows: rows.collect(),
        });
    }
    Ok(out)
}

/// The file with other texts in some of its cells.
pub(super) fn with_cells(bytes: &[u8], new: &[Write]) -> Result<Vec<u8>> {
    with_labels(bytes, new, &HashMap::new())
}

/// The same with rows that may be new. A table whose last row is above one of them has it too, as when somebody types
/// there.
pub(super) fn with_rows(bytes: &[u8], new: &[Write]) -> Result<Vec<u8>> {
    let bytes = with_cells(bytes, new)?;
    let mut package = Package::open(&bytes)?;
    let book = book(&mut package)?;
    let mut parts: HashMap<String, Vec<u8>> = HashMap::new();
    for place in &book.sheets {
        let mut rows: Vec<u32> = new
            .iter()
            .filter(|w| w.sheet == place.name)
            .map(|w| w.row)
            .collect();
        rows.sort_unstable();
        rows.dedup();
        if rows.is_empty() {
            continue;
        }
        for table in related(&mut package, &place.part)? {
            if table.kind != "table" {
                continue;
            }
            let Some(bytes) = package.part(&table.name)? else {
                continue;
            };
            let file = xml::decode(&bytes)?;
            let tree = Tree::new(&file.text)?;
            // one with a row of totals has no room below
            let counted = |id: usize| tree.attribute(id, "totalsRowCount");
            let totals = tree.all("table").into_iter().filter_map(counted);
            if totals.into_iter().any(|n| n != "0") {
                continue;
            }
            let mut edits = Vec::new();
            for name in ["table", "autoFilter"] {
                for id in tree.all(name) {
                    let open = tree.node(id).open.clone();
                    let mut tag = tree.raw(open.clone()).to_owned();
                    let Some(area) = tree.attribute(id, "ref") else {
                        continue;
                    };
                    let Some((from, to)) = area.split_once(':') else {
                        continue;
                    };
                    let Some((mut last, column)) = address(to) else {
                        continue;
                    };
                    for row in &rows {
                        if *row == last + 1 {
                            last = *row;
                        }
                    }
                    let to = format!("{from}:{}{}", letters(column), last + 1);
                    if to != area {
                        set(&mut tag, "ref", &to);
                        edits.push((open, tag));
                    }
                }
            }
            if !edits.is_empty() {
                let text = edited(&file.text, edits);
                parts.insert(table.name.clone(), file.encode(&text)?);
            }
        }
    }
    if parts.is_empty() {
        return Ok(bytes);
    }
    package::with_parts(&bytes, &parts)
}

/// The same, where cells may be the names of a table's columns: `names` are the old ones and the new.
pub(super) fn with_labels(
    bytes: &[u8],
    new: &[Write],
    names: &HashMap<String, String>,
) -> Result<Vec<u8>> {
    let mut package = Package::open(bytes)?;
    let book = book(&mut package)?;
    let mut parts: HashMap<String, Vec<u8>> = HashMap::new();
    for place in &book.sheets {
        let mut of: BTreeMap<u32, BTreeMap<u32, &Write>> = BTreeMap::new();
        for w in new.iter().filter(|w| w.sheet == place.name) {
            of.entry(w.row).or_default().insert(w.column, w);
        }
        if of.is_empty() {
            continue;
        }
        let Some(bytes) = package.part(&place.part)? else {
            continue;
        };
        let file = xml::decode(&bytes)?;
        let edits = cell_edits(&file, of)?;
        parts.insert(place.part.clone(), file.encode(&edited(&file.text, edits))?);
    }
    let _ = column_names(&mut package, &book, names, &mut parts);
    let _ = recalculated(&mut package, &book, &mut parts);
    package::with_parts(bytes, &parts)
}

fn cell_edits(
    file: &Decoded,
    mut new: BTreeMap<u32, BTreeMap<u32, &Write>>,
) -> Result<Vec<(Range<usize>, String)>> {
    let tree = Tree::new(&file.text)?;
    let rows = cells(&tree);
    // the look of a cell above, for one that has none
    let like = |w: &Write| {
        let (.., of) = rows.iter().find(|(r, ..)| Some(*r) == w.like)?;
        let (_, id) = of.iter().find(|(c, _)| *c == w.column)?;
        tree.attribute(*id, "s")
    };
    let written = |row: u32, column: u32, style: Option<String>, w: &Write, prefix: &str| {
        let mut t = String::new();
        escape(&w.text, |c| file.has(c), &mut t);
        let style = style.or_else(|| like(w));
        let style = style.map(|s| format!(" s=\"{s}\"")).unwrap_or_default();
        if w.number {
            let at = format!("{}{}", letters(column), row + 1);
            return format!("<{prefix}c r=\"{at}\"{style}><{prefix}v>{t}</{prefix}v></{prefix}c>");
        }
        format!(
            "<{prefix}c r=\"{}{}\"{style} t=\"inlineStr\"><{prefix}is><{prefix}t xml:space=\"preserve\">{t}</{prefix}t></{prefix}is></{prefix}c>",
            letters(column),
            row + 1
        )
    };
    let mut edits: Vec<(Range<usize>, String)> = Vec::new();
    let data = (1..tree.nodes.len()).find(|&i| xml::local(tree.node(i).name) == "sheetData");
    let Some(data) = data else {
        return Ok(edits);
    };
    let prefix = tree
        .node(data)
        .name
        .strip_suffix("sheetData")
        .unwrap_or_default();
    for (row, _, id, cells) in &rows {
        let Some(mut texts) = new.remove(row) else {
            continue;
        };
        let node = tree.node(*id);
        let mut inside = String::new();
        let mut at = node.inner.start;
        for (column, c) in cells {
            // those that were not there, in their place
            while let Some((&first, text)) = texts.first_key_value()
                && first < *column
            {
                inside.push_str(tree.raw(at..tree.node(*c).place.start));
                at = tree.node(*c).place.start;
                inside.push_str(&written(*row, first, None, text, prefix));
                texts.pop_first();
            }
            if let Some(text) = texts.remove(column) {
                let place = tree.node(*c).place.clone();
                inside.push_str(tree.raw(at..place.start));
                at = place.end;
                let style = tree.attribute(*c, "s");
                inside.push_str(&written(*row, *column, style, text, prefix));
            }
        }
        inside.push_str(tree.raw(at..node.inner.end));
        for (column, text) in texts {
            inside.push_str(&written(*row, column, None, text, prefix));
        }
        let mut open = tree.raw(node.open.clone()).to_owned();
        // which columns the row has: Excel does without
        if let Some(r) = attribute_place(&open, "spans") {
            let from = open[..r.start].rfind("spans").unwrap_or(r.start);
            open.replace_range(from..r.end + 1, "");
        }
        if node.open == node.place {
            open = format!("{}>", open.trim_end_matches("/>").trim_end());
        }
        edits.push((
            node.place.clone(),
            format!("{open}{inside}</{}>", node.name),
        ));
    }
    // rows that were not there
    for (row, texts) in new {
        let at = rows
            .iter()
            .find(|(r, ..)| *r > row)
            .map_or(tree.node(data).inner.end, |(_, _, id, _)| {
                tree.node(*id).place.start
            });
        let mut out = format!("<{prefix}row r=\"{}\">", row + 1);
        for (column, text) in texts {
            out.push_str(&written(row, column, None, text, prefix));
        }
        out.push_str(&format!("</{prefix}row>"));
        edits.push((at..at, out));
    }
    Ok(edits)
}

/// Excel works its formulas out again when it opens the file, since they may use a text that changed.
fn recalculated(
    package: &mut Package<'_>,
    book: &Book,
    parts: &mut HashMap<String, Vec<u8>>,
) -> Result<()> {
    if parts.is_empty() {
        return Ok(());
    }
    let Some(bytes) = package.part(&book.workbook)? else {
        return Ok(());
    };
    let file = xml::decode(&bytes)?;
    let tree = Tree::new(&file.text)?;
    if let Some(&id) = tree.all("calcPr").first() {
        let place = tree.node(id).open.clone();
        let mut tag = tree.raw(place.clone()).to_owned();
        set(&mut tag, "fullCalcOnLoad", "1");
        let text = edited(&file.text, vec![(place, tag)]);
        parts.insert(book.workbook.clone(), file.encode(&text)?);
    }
    Ok(())
}

/// A text of a cell: one of the strings that the sheets share, or its own.
enum Used {
    /// With the look of its first cell.
    Shared(usize, Around<'static>),
    /// Its sheet's part and its address.
    Own(String, String, Paragraph),
}

/// The texts of the cells that people see, in the order of the sheets, with the first cell of each.
fn used(package: &mut Package<'_>, book: &Book) -> Result<Vec<(Used, String)>> {
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    for place in book.sheets.iter().filter(|s| !s.hidden) {
        let Some(bytes) = package.part(&place.part)? else {
            continue;
        };
        let file = xml::decode(&bytes)?;
        let tree = Tree::new(&file.text)?;
        for (at, id) in text_cells(&tree) {
            let whole = format!("{}!{at}", place.name);
            if let Some(is) = child(&tree, id, "is") {
                if let Some(p) = Paragraph::read(&tree, is, Dialect::Sheet, book.look(&tree, id)) {
                    out.push((Used::Own(place.part.clone(), at, p), whole));
                }
                continue;
            }
            let string = child(&tree, id, "v").map(|v| tree.characters(v));
            let string = string.and_then(|s| s.trim().parse::<usize>().ok());
            if let Some(s) = string.filter(|s| seen.insert(*s)) {
                out.push((Used::Shared(s, book.look(&tree, id)), whole));
            }
        }
    }
    Ok(out)
}

/// The cells with a text that is no result: their address and node.
fn text_cells(tree: &Tree<'_>) -> Vec<(String, usize)> {
    let mut out = Vec::new();
    for (row, _, _, cells) in cells(tree) {
        for (column, id) in cells {
            let kind = tree.attribute(id, "t").unwrap_or_default();
            if matches!(kind.as_str(), "s" | "inlineStr") && child(tree, id, "f").is_none() {
                out.push((format!("{}{}", letters(column), row + 1), id));
            }
        }
    }
    out
}

fn own_key(part: &str, at: &str) -> String {
    format!("{part}!{at}")
}

/// A string that is a number or a formula's name for something is no text.
fn is_text(p: &Paragraph) -> bool {
    p.source.chars().contains(char::is_alphabetic)
}

pub(super) fn read(bytes: &[u8]) -> Result<Vec<Unit>> {
    let mut package = Package::open(bytes)?;
    let book = book(&mut package)?;
    let mut out = Vec::new();
    let mut text = |key: String, p: Paragraph, place: String| {
        if is_text(&p) {
            out.push(Unit {
                key,
                face: p.face(),
                source: p.source,
                notes: vec![Note {
                    kind: NoteKind::Reference,
                    text: place,
                }],
                ..Unit::default()
            });
        }
    };
    let shared = match &book.strings {
        Some(name) => package.part(name)?.unwrap_or_default(),
        None => Vec::new(),
    };
    let file = xml::decode(&shared)?;
    let tree = Tree::new(&file.text)?;
    let items = tree.all("si");
    for (used, place) in used(&mut package, &book)? {
        match used {
            Used::Own(part, at, p) => text(own_key(&part, &at), p, place),
            Used::Shared(index, around) => {
                let p = items
                    .get(index)
                    .and_then(|&id| Paragraph::read(&tree, id, Dialect::Sheet, around));
                if let Some(p) = p {
                    text(format!("s{index}"), p, place);
                }
            }
        }
    }
    for (part, place) in drawings(&mut package, &book)? {
        let Some(bytes) = package.part(&part)? else {
            continue;
        };
        let file = xml::decode(&bytes)?;
        let tree = Tree::new(&file.text)?;
        for (i, p) in paragraphs(&tree) {
            text(format!("{part}#{i}"), p, place.clone());
        }
    }
    Ok(out)
}

fn paragraphs(tree: &Tree<'_>) -> Vec<(usize, Paragraph)> {
    tree.all("a:p")
        .into_iter()
        .enumerate()
        .filter(|(_, id)| !tree.is_inside(*id, "mc:Fallback"))
        .filter_map(|(i, id)| {
            Some((
                i,
                Paragraph::read(tree, id, Dialect::Drawing, Around::default())?,
            ))
        })
        .filter(|(_, p)| is_text(p))
        .collect()
}

/// The shapes and charts of the sheets, and which sheet they are on.
fn drawings(package: &mut Package<'_>, book: &Book) -> Result<Vec<(String, String)>> {
    let mut out: Vec<(String, String)> = Vec::new();
    for sheet in book.sheets.iter().filter(|s| !s.hidden) {
        for drawing in related(package, &sheet.part)? {
            if drawing.kind != "drawing" {
                continue;
            }
            out.push((drawing.name.clone(), sheet.name.clone()));
            for chart in related(package, &drawing.name)? {
                if chart.kind == "chart" {
                    out.push((chart.name, sheet.name.clone()));
                }
            }
        }
    }
    Ok(out)
}

pub(super) fn write(bytes: &[u8], target: &Language, changes: &Changes) -> Result<Vec<u8>> {
    let mut package = Package::open(bytes)?;
    let book = book(&mut package)?;
    let mut parts: HashMap<String, Vec<u8>> = HashMap::new();
    // the same looks as when they were read, or their tags would have other names
    let looks: HashMap<usize, Around<'_>> = used(&mut package, &book)?
        .into_iter()
        .filter_map(|(u, _)| match u {
            Used::Shared(i, around) => Some((i, around)),
            Used::Own(..) => None,
        })
        .collect();
    // what the strings were and are, for the names of the columns of tables
    let mut names: HashMap<String, String> = HashMap::new();
    let mut texts: Vec<(String, bool)> = book.strings.iter().map(|n| (n.clone(), true)).collect();
    texts.extend(
        book.sheets
            .iter()
            .filter(|s| !s.hidden)
            .map(|s| (s.part.clone(), false)),
    );
    for (part, shared) in texts {
        let Some(bytes) = package.part(&part)? else {
            continue;
        };
        let file = xml::decode(&bytes)?;
        let tree = Tree::new(&file.text)?;
        let items: Vec<(String, usize, Around<'_>)> = if shared {
            let items = tree.all("si").into_iter().enumerate();
            let look = |i| looks.get(&i).copied().unwrap_or_default();
            items
                .map(|(i, id)| (format!("s{i}"), id, look(i)))
                .collect()
        } else {
            let own = text_cells(&tree).into_iter();
            own.filter_map(|(at, id)| {
                let is = child(&tree, id, "is")?;
                Some((own_key(&part, &at), is, book.look(&tree, id)))
            })
            .collect()
        };
        let mut edits = Vec::new();
        for (key, id, around) in items {
            if !changes.contains_key(&key) {
                continue;
            }
            let Some(p) = Paragraph::read(&tree, id, Dialect::Sheet, around) else {
                continue;
            };
            let unit = Unit {
                key,
                source: p.source.clone(),
                ..Unit::default()
            };
            if let Some(new) = replaced(&unit, changes) {
                let text = p.write(&tree, new, target, &|c| file.has(c), &[]);
                edits.push((p.place(&tree), text));
                names.insert(
                    string(&tree, id),
                    new.pieces()
                        .filter_map(|p| match p {
                            crate::text::Piece::Chars(s) => Some(s),
                            crate::text::Piece::Tag(_) => None,
                        })
                        .collect(),
                );
            }
        }
        if !edits.is_empty() {
            parts.insert(part, file.encode(&edited(&file.text, edits))?);
        }
    }
    for (part, _) in drawings(&mut package, &book)? {
        let Some(bytes) = package.part(&part)? else {
            continue;
        };
        let file = xml::decode(&bytes)?;
        let tree = Tree::new(&file.text)?;
        let edits: Vec<_> = paragraphs(&tree)
            .into_iter()
            .filter_map(|(i, p)| {
                let unit = Unit {
                    key: format!("{part}#{i}"),
                    source: p.source.clone(),
                    ..Unit::default()
                };
                let new = replaced(&unit, changes)?;
                let text = p.write(&tree, new, target, &|c| file.has(c), &[]);
                Some((p.place(&tree), text))
            })
            .collect();
        if !edits.is_empty() {
            parts.insert(part, file.encode(&edited(&file.text, edits))?);
        }
    }
    // parts that have no texts: if one is damaged, it was before, and the translation is not held back for it
    let _ = column_names(&mut package, &book, &names, &mut parts);
    let _ = recalculated(&mut package, &book, &mut parts);
    package::with_parts(bytes, &parts)
}

/// The columns of a table are called as the cells above them, or Excel says that the file is damaged. Formulas use
/// those names: `Table1[Price]`.
fn column_names(
    package: &mut Package<'_>,
    book: &Book,
    names: &HashMap<String, String>,
    parts: &mut HashMap<String, Vec<u8>>,
) -> Result<()> {
    if names.is_empty() {
        return Ok(());
    }
    let mut renamed: HashMap<String, String> = HashMap::new();
    let mut with_formulas: Vec<String> = Vec::new();
    for sheet in &book.sheets {
        with_formulas.push(sheet.part.clone());
        for table in related(package, &sheet.part)? {
            if table.kind != "table" {
                continue;
            }
            let Some(bytes) = package.part(&table.name)? else {
                continue;
            };
            let file = xml::decode(&bytes)?;
            let tree = Tree::new(&file.text)?;
            let mut edits = Vec::new();
            for id in tree.all("tableColumn") {
                let open = tree.node(id).open.clone();
                let tag = tree.raw(open.clone());
                let Some(r) = attribute_place(tag, "name") else {
                    continue;
                };
                // Excel writes a new line in it as _x000a_
                let old = unescaped(&tag[r.clone()]).replace("_x000a_", "\n");
                let Some(new) = names.get(&old) else {
                    continue;
                };
                renamed.insert(old, new.clone());
                let new = escape_attribute(new, '"', |c| file.has(c)).replace("&#10;", "_x000a_");
                edits.push((open.start + r.start..open.start + r.end, new));
            }
            if !edits.is_empty() {
                let text = edited(&file.text, edits);
                parts.insert(table.name.clone(), file.encode(&text)?);
                with_formulas.push(table.name);
            }
        }
    }
    if renamed.is_empty() {
        return Ok(());
    }
    for part in with_formulas {
        // with what was written in it already
        let bytes = match parts.get(&part) {
            Some(b) => b.clone(),
            None => package.part(&part)?.unwrap_or_default(),
        };
        let file = xml::decode(&bytes)?;
        let tree = Tree::new(&file.text)?;
        let mut edits = Vec::new();
        for name in ["f", "calculatedColumnFormula", "totalsRowFormula"] {
            for id in tree.all(name) {
                let formula = tree.characters(id);
                if !formula.contains('[') {
                    continue;
                }
                let new = with_names(&formula, &renamed);
                if new != formula {
                    let mut out = String::new();
                    escape(&new, |c| file.has(c), &mut out);
                    edits.push((tree.node(id).inner.clone(), out));
                }
            }
        }
        if !edits.is_empty() {
            parts.insert(part, file.encode(&edited(&file.text, edits))?);
        }
    }
    Ok(())
}

/// A formula with other names for the columns in it. In a formula, some signs of a name have a `'` before them.
fn with_names(formula: &str, names: &HashMap<String, String>) -> String {
    let quoted = |s: &str| {
        let mut out = String::new();
        for c in s.chars() {
            if matches!(c, '[' | ']' | '#' | '\'' | '@') {
                out.push('\'');
            }
            out.push(c);
        }
        out
    };
    let mut out = String::new();
    let mut rest = formula;
    while let Some(at) = rest.find('[') {
        out.push_str(&rest[..=at]);
        rest = &rest[at + 1..];
        let mut end = rest.len();
        let mut escaped = false;
        for (i, c) in rest.char_indices() {
            if escaped {
                escaped = false;
            } else if c == '\'' {
                escaped = true;
            } else if matches!(c, '[' | ']') {
                end = i;
                break;
            }
        }
        let name = &rest[..end];
        let bare = name.trim_start_matches('@');
        let found = names.iter().find(|(old, _)| quoted(old) == bare);
        match found {
            Some((_, new)) => {
                out.push_str(&name[..name.len() - bare.len()]);
                out.push_str(&quoted(new));
            }
            None => out.push_str(name),
        }
        rest = &rest[end..];
    }
    out.push_str(rest);
    out
}

/// Normal characters for a cell that is read as a text.
pub(super) fn clean(s: &str) -> String {
    normal(s)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses_and_names() {
        assert_eq!(address("A1"), Some((0, 0)));
        assert_eq!(address("AB12"), Some((11, 27)));
        for wrong in ["", "A", "1", "A0", "ZZZZ1", "A1B", "A99999999"] {
            assert_eq!(address(wrong), None, "{wrong}");
        }
        assert_eq!(letters(27), "AB");
        let names = HashMap::from([
            ("Price".to_owned(), "Precio [€]".to_owned()),
            ("Qty".to_owned(), "Cant.".to_owned()),
        ]);
        assert_eq!(
            with_names("SUM(T[[#Data],[Price]])*T[@Qty]+T[Prices]+[1]x!A1", &names),
            "SUM(T[[#Data],[Precio '[€']]])*T[@Cant.]+T[Prices]+[1]x!A1"
        );
    }

    #[test]
    fn cells_in_their_place() {
        let xml = "<worksheet><sheetData><row r=\"1\" spans=\"1:2\"><c r=\"A1\" s=\"4\" t=\"s\"><v>0</v></c><c r=\"C1\"/></row>\
                   <row r=\"4\"/></sheetData></worksheet>";
        let file = xml::decode(xml.as_bytes()).unwrap();
        let list = [
            (0, 0, "a&"),
            (0, 1, "b"),
            (0, 3, "d"),
            (2, 0, "e"),
            (3, 1, "f"),
            (9, 0, "g"),
        ];
        let list = list.map(|(row, column, text)| Write {
            row,
            column,
            text: text.to_owned(),
            ..Write::default()
        });
        let mut new: BTreeMap<u32, BTreeMap<u32, &Write>> = BTreeMap::new();
        for w in &list {
            new.entry(w.row).or_default().insert(w.column, w);
        }
        let out = edited(xml, cell_edits(&file, new).unwrap());
        let is = |at: &str, style: &str, t: &str| {
            format!(
                "<c r=\"{at}\"{style} t=\"inlineStr\"><is><t xml:space=\"preserve\">{t}</t></is></c>"
            )
        };
        assert_eq!(
            out,
            format!(
                "<worksheet><sheetData><row r=\"1\" >{}{}<c r=\"C1\"/>{}</row><row r=\"3\">{}</row><row r=\"4\">{}</row>\
                 <row r=\"10\">{}</row></sheetData></worksheet>",
                is("A1", " s=\"4\"", "a&amp;"),
                is("B1", "", "b"),
                is("D1", "", "d"),
                is("A3", "", "e"),
                is("B4", "", "f"),
                is("A10", "", "g"),
            )
        );
    }
}
