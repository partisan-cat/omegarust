// SPDX-License-Identifier: GPL-3.0-or-later
//! The pictures of an Excel file, with the cells that they belong to: placed over the cells, put in a cell, or named by a
//! link or a formula.

use std::collections::{HashMap, HashSet};

use super::{
    office::related,
    package::Package,
    sheets::{address, book, cells},
    tree::Tree,
    xml,
};
use crate::{Error, Result};

/// A picture, or a link to something.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Shown {
    /// The name of the part of the file.
    Part(String),
    Link(String),
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Placed {
    pub sheet: String,
    /// 0 is the first.
    pub row: u32,
    pub column: u32,
    pub what: Shown,
}

/// What the rows of a file have.
#[derive(Clone, Debug, Default)]
pub struct Pictures {
    sheets: HashMap<String, HashMap<u32, Vec<Placed>>>,
}

impl Pictures {
    #[must_use]
    pub fn of(&self, sheet: &str, row: u32) -> &[Placed] {
        let rows = self.sheets.get(sheet);
        rows.and_then(|r| r.get(&row)).map_or(&[], Vec::as_slice)
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.sheets.is_empty()
    }
}

impl FromIterator<Placed> for Pictures {
    fn from_iter<T: IntoIterator<Item = Placed>>(all: T) -> Self {
        let mut out = Self::default();
        for p in all {
            let rows = out.sheets.entry(p.sheet.clone()).or_default();
            rows.entry(p.row).or_default().push(p);
        }
        out
    }
}

/// The height of a row of which the file says none, in points.
const HEIGHT: f64 = 15.;
/// A point in the units of drawings.
const POINT: f64 = 12700.;

/// An attribute by the end of its name: the first part may be another one in each file.
fn ending(tree: &Tree<'_>, id: usize, end: &str) -> Option<String> {
    let tag = tree.raw(tree.node(id).open.clone());
    let all = xml::attributes(tag);
    let (_, at) = all
        .into_iter()
        .find(|(n, _)| xml::local(n) == end && *n != end)?;
    Some(xml::unescaped(&tag[at]))
}

fn local(tree: &Tree<'_>, id: usize) -> &'static str {
    const KNOWN: [&str; 16] = [
        "twoCellAnchor",
        "oneCellAnchor",
        "from",
        "row",
        "col",
        "rowOff",
        "blip",
        "cNvPr",
        "cellImage",
        "bk",
        "rc",
        "rvb",
        "rv",
        "v",
        "s",
        "rel",
    ];
    let name = xml::local(tree.node(id).name);
    KNOWN.into_iter().find(|k| *k == name).unwrap_or_default()
}

fn inside(tree: &Tree<'_>, id: usize) -> impl Iterator<Item = usize> {
    let end = tree.node(id).place.end;
    (id + 1..tree.nodes.len()).take_while(move |&i| tree.node(i).place.start < end)
}

fn first(tree: &Tree<'_>, id: usize, name: &str) -> Option<usize> {
    inside(tree, id).find(|&i| local(tree, i) == name)
}

fn number(tree: &Tree<'_>, id: usize, name: &str) -> Option<f64> {
    tree.characters(first(tree, id, name)?).trim().parse().ok()
}

/// The links of a part to what is outside of the file.
fn outside(package: &mut Package<'_>, name: &str) -> Result<HashMap<String, String>> {
    let (folder, file) = name.rsplit_once('/').unwrap_or(("", name));
    let Some(bytes) = package.part(&format!("{folder}/_rels/{file}.rels"))? else {
        return Ok(HashMap::new());
    };
    let decoded = xml::decode(&bytes)?;
    let tree = Tree::new(&decoded.text)?;
    let all = (1..tree.nodes.len()).filter(|&id| {
        tree.attribute(id, "TargetMode")
            .is_some_and(|m| m.eq_ignore_ascii_case("external"))
    });
    let of = |id: usize| Some((tree.attribute(id, "Id")?, tree.attribute(id, "Target")?));
    Ok(all.filter_map(of).collect())
}

/// What the pictures of a part are, by their names in it.
fn targets(package: &mut Package<'_>, name: &str) -> Result<HashMap<String, Shown>> {
    let links = outside(package, name)?;
    let parts = related(package, name)?;
    let mut out: HashMap<String, Shown> = links
        .into_iter()
        .filter(|(_, to)| is_web(to))
        .map(|(id, to)| (id, Shown::Link(to)))
        .collect();
    out.extend(parts.into_iter().map(|r| (r.id, Shown::Part(r.name))));
    Ok(out)
}

/// Whether a text is an address on the web.
#[must_use]
pub fn is_web(text: &str) -> bool {
    let start: String = text.chars().take(8).collect::<String>().to_lowercase();
    (start.starts_with("https://") || start.starts_with("http://"))
        && !text.contains(char::is_whitespace)
}

/// The addresses in a formula or a text.
#[must_use]
pub fn links_in(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut rest = text;
    while let Some(at) = rest.find("http") {
        let from = &rest[at..];
        let odd = |c: char| c.is_whitespace() || matches!(c, '"' | '<' | '>' | '|' | '\\' | '`');
        let link = from.split(odd).next().unwrap_or_default();
        rest = &from[link.len().max(4)..];
        // the end of the sentence, and the bracket that the link is in
        let mut link = link.trim_end_matches(['.', ',', ';', ':', '!', '?', '\'']);
        while link.ends_with(')') && link.matches(')').count() > link.matches('(').count() {
            link = link[..link.len() - 1].trim_end_matches(['.', ',', ';', '\'']);
        }
        if is_web(link) && link.len() > 10 && !out.iter().any(|l| l == link) {
            out.push(link.to_owned());
        }
    }
    out
}

/// The pictures put in cells by Excel 365: for each number that a cell has, its picture.
fn in_cells(package: &mut Package<'_>, workbook: &str) -> Result<HashMap<usize, Shown>> {
    let mut out = HashMap::new();
    let parts = related(package, workbook)?;
    let one = |kind: &str| {
        parts
            .iter()
            .find(|r| r.kind == kind)
            .map(|r| r.name.clone())
    };
    let (Some(values), Some(rels), Some(metadata)) = (
        one("rdRichValue"),
        one("richValueRel"),
        one("sheetMetadata"),
    ) else {
        return Ok(out);
    };
    let mut read = |name: &str| -> Result<_> {
        let bytes = package
            .part(name)?
            .ok_or_else(|| Error::new("package.part", &[&name]))?;
        xml::decode(&bytes)
    };
    let (values, metadata, order) = (read(&values)?, read(&metadata)?, read(&rels)?);
    let structures = one("rdRichValueStructure").map(|n| read(&n)).transpose()?;
    let targets = targets(package, &rels)?;

    let tree = Tree::new(&order.text)?;
    let order: Vec<Option<Shown>> = (1..tree.nodes.len())
        .filter(|&i| local(&tree, i) == "rel")
        .map(|i| ending(&tree, i, "id").and_then(|id| targets.get(&id).cloned()))
        .collect();
    // where in a value of each kind the number of the picture is
    let mut place: Vec<Option<usize>> = Vec::new();
    if let Some(file) = &structures {
        let tree = Tree::new(&file.text)?;
        for s in (1..tree.nodes.len()).filter(|&i| local(&tree, i) == "s") {
            let keys = tree.node(s).children.iter();
            let mut keys = keys.filter_map(|&k| tree.attribute(k, "n"));
            place.push(keys.position(|n| n.ends_with("LocalImageIdentifier")));
        }
    }
    let tree = Tree::new(&values.text)?;
    let values: Vec<Option<Shown>> = (1..tree.nodes.len())
        .filter(|&i| local(&tree, i) == "rv")
        .map(|rv| {
            let kind: usize = tree.attribute(rv, "s")?.parse().ok()?;
            let at = if place.is_empty() {
                0
            } else {
                (*place.get(kind)?)?
            };
            let all = tree.node(rv).children.iter();
            let v = *all.filter(|&&v| local(&tree, v) == "v").nth(at)?;
            let n: usize = tree.characters(v).trim().parse().ok()?;
            order.get(n)?.clone()
        })
        .collect();
    let tree = Tree::new(&metadata.text)?;
    let named = |name: &str| (1..tree.nodes.len()).find(|&i| xml::local(tree.node(i).name) == name);
    let blocks = |id: usize| -> Vec<usize> {
        let all = tree.node(id).children.iter().copied();
        all.filter(|&b| local(&tree, b) == "bk").collect()
    };
    // the kinds of metadata; only the one of rich values counts
    let kinds: Vec<usize> = (1..tree.nodes.len())
        .filter(|&i| xml::local(tree.node(i).name) == "metadataType")
        .collect();
    let rich = kinds
        .iter()
        .position(|&k| tree.attribute(k, "name").as_deref() == Some("XLRICHVALUE"));
    let future = (1..tree.nodes.len()).find(|&i| {
        xml::local(tree.node(i).name) == "futureMetadata"
            && tree.attribute(i, "name").as_deref() == Some("XLRICHVALUE")
    });
    let (Some(rich), Some(future), Some(of_cells)) = (rich, future, named("valueMetadata")) else {
        return Ok(out);
    };
    let future: Vec<Option<usize>> = (blocks(future).into_iter())
        .map(|b| tree.attribute(first(&tree, b, "rvb")?, "i")?.parse().ok())
        .collect();
    for (i, block) in blocks(of_cells).into_iter().enumerate() {
        let of = inside(&tree, block).filter(|&r| local(&tree, r) == "rc");
        let of = of.filter_map(|r| {
            let get = |n| tree.attribute(r, n)?.parse::<usize>().ok();
            (get("t")? == rich + 1).then(|| get("v")).flatten()
        });
        let mut shown = of.filter_map(|v| values.get((*future.get(v)?)?)?.clone());
        if let Some(shown) = shown.next() {
            out.insert(i + 1, shown);
        }
    }
    Ok(out)
}

/// The pictures of `DISPIMG`, the way in which WPS puts them in cells.
fn of_wps(package: &mut Package<'_>, workbook: &str) -> Result<HashMap<String, Shown>> {
    let mut out = HashMap::new();
    let folder = workbook.rsplit_once('/').map_or("", |(f, _)| f);
    let name = format!("{folder}/cellimages.xml");
    let Some(bytes) = package.part(&name)? else {
        return Ok(out);
    };
    let targets = targets(package, &name)?;
    let file = xml::decode(&bytes)?;
    let tree = Tree::new(&file.text)?;
    for id in (1..tree.nodes.len()).filter(|&i| local(&tree, i) == "cellImage") {
        let name = first(&tree, id, "cNvPr").and_then(|n| tree.attribute(n, "name"));
        let shown = first(&tree, id, "blip")
            .and_then(|b| ending(&tree, b, "embed"))
            .and_then(|b| targets.get(&b).cloned());
        if let (Some(name), Some(shown)) = (name, shown) {
            out.insert(name, shown);
        }
    }
    Ok(out)
}

/// Everything in an Excel file that shows a picture, or is a link.
///
/// # Errors
/// When it is no Excel file, or a damaged one.
pub fn in_excel(bytes: &[u8]) -> Result<Pictures> {
    let mut package = Package::open(bytes)?;
    let book = book(&mut package)?;
    // a picture that cannot be found hides nothing else
    let in_cells = in_cells(&mut package, &book.workbook).unwrap_or_default();
    let of_wps = of_wps(&mut package, &book.workbook).unwrap_or_default();
    let mut out: Vec<Placed> = Vec::new();
    let mut seen: HashSet<Placed> = HashSet::new();
    for sheet in &book.sheets {
        let Some(bytes) = package.part(&sheet.part)? else {
            continue;
        };
        let file = xml::decode(&bytes)?;
        let tree = Tree::new(&file.text)?;
        let mut add = |row: u32, column: u32, what: Shown| {
            let new = Placed {
                sheet: sheet.name.clone(),
                row,
                column,
                what,
            };
            if seen.insert(new.clone()) {
                out.push(new);
            }
        };
        let mut heights: HashMap<u32, f64> = HashMap::new();
        let usual = (1..tree.nodes.len())
            .find(|&i| xml::local(tree.node(i).name) == "sheetFormatPr")
            .and_then(|i| tree.attribute(i, "defaultRowHeight")?.parse().ok())
            .unwrap_or(HEIGHT);
        for (row, _, id, of) in cells(&tree) {
            if let Some(height) = tree.attribute(id, "ht").and_then(|h| h.parse().ok()) {
                heights.insert(row, height);
            }
            for (column, cell) in of {
                let number = tree.attribute(cell, "vm").and_then(|n| n.parse().ok());
                if let Some(shown) = number.and_then(|n: usize| in_cells.get(&n)) {
                    add(row, column, shown.clone());
                }
                let children = tree.node(cell).children.iter().copied();
                let mut children = children.filter(|&c| xml::local(tree.node(c).name) == "f");
                let Some(formula) = children.next().map(|f| tree.characters(f)) else {
                    continue;
                };
                for (name, shown) in &of_wps {
                    if formula.contains(name.as_str()) {
                        add(row, column, shown.clone());
                    }
                }
                // IMAGE("https://...") and HYPERLINK("https://...")
                for link in links_in(&formula) {
                    add(row, column, Shown::Link(link));
                }
            }
        }
        let links = outside(&mut package, &sheet.part)?;
        for id in 1..tree.nodes.len() {
            if xml::local(tree.node(id).name) != "hyperlink" {
                continue;
            }
            let to = ending(&tree, id, "id").and_then(|id| links.get(&id).cloned());
            let at = tree.attribute(id, "ref");
            let at = at.and_then(|a| address(a.split(':').next().unwrap_or_default()));
            if let (Some(to), Some((row, column))) = (to.filter(|t| is_web(t)), at) {
                add(row, column, Shown::Link(to));
            }
        }
        for drawing in related(&mut package, &sheet.part)? {
            if drawing.kind != "drawing" {
                continue;
            }
            let Some(bytes) = package.part(&drawing.name)? else {
                continue;
            };
            let targets = targets(&mut package, &drawing.name)?;
            let file = xml::decode(&bytes)?;
            let tree = Tree::new(&file.text)?;
            for id in 1..tree.nodes.len() {
                if !matches!(local(&tree, id), "twoCellAnchor" | "oneCellAnchor") {
                    continue;
                }
                let Some(from) = first(&tree, id, "from") else {
                    continue;
                };
                let whole = |name| {
                    let n = number(&tree, from, name).filter(|n| (0. ..1e8).contains(n))?;
                    #[expect(
                        clippy::cast_possible_truncation,
                        clippy::cast_sign_loss,
                        reason = "it is between 0 and a hundred million"
                    )]
                    Some(n as u32)
                };
                let (Some(mut row), Some(column)) = (whole("row"), whole("col")) else {
                    continue;
                };
                // one that only begins at the foot of a row belongs to the next
                let height = heights.get(&row).copied().unwrap_or(usual) * POINT;
                if number(&tree, from, "rowOff").unwrap_or(0.) > height * 0.67 {
                    row += 1;
                }
                for blip in inside(&tree, id).filter(|&b| local(&tree, b) == "blip") {
                    let name = ending(&tree, blip, "embed").filter(|n| !n.is_empty());
                    let name = name.or_else(|| ending(&tree, blip, "link"));
                    if let Some(shown) = name.and_then(|n| targets.get(&n)) {
                        add(row, column, shown.clone());
                    }
                }
            }
        }
    }
    Ok(out.into_iter().collect())
}

/// The bytes of a picture of an Excel file.
///
/// # Errors
/// When it is not there.
pub fn part(bytes: &[u8], name: &str) -> Result<Vec<u8>> {
    let mut package = Package::open(bytes)?;
    let part = package.part(name)?;
    part.ok_or_else(|| Error::new("package.part", &[&name]))
}
