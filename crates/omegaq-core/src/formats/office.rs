// SPDX-License-Identifier: GPL-3.0-or-later
//! Word, PowerPoint and Excel files, as texts to translate. Only the parts of the package in which something was
//! translated are written, and in them only those paragraphs.

use std::{
    collections::{HashMap, HashSet},
    ops::Range,
    rc::Rc,
};

use super::{
    Changes, Format, Note, NoteKind, Unit, charts, edited,
    encoding::Decoded,
    fields::replaced,
    memoq::set,
    normal,
    package::{self, Package},
    runs::{Around, Dialect, Paragraph},
    styles::Styles,
    tree::Tree,
    xml::{self, attribute_place, escape, escape_attribute, unescaped},
};
use crate::{Language, Result, TagKind, Text, text::Piece};

/// A part to read.
struct Part {
    name: String,
    /// Where its texts are, for people: "Slide 3".
    place: String,
    /// Only what is no placeholder: a layout says "Click to add a title" in the others.
    layout: bool,
    /// A picture of the texts of other parts, made by the program: it gets the same translations.
    echo: bool,
    /// Those of the document.
    styles: Option<Rc<Styles>>,
}

/// What a unit is in its part.
enum Kind {
    Paragraph(Paragraph),
    /// The value of an attribute.
    Attribute(Range<usize>),
    /// The characters of an element.
    Characters(Range<usize>),
}

struct Found {
    unit: Unit,
    kind: Kind,
    /// See [`Part::echo`].
    echo: bool,
    /// It is the same text of the file as one before it, with the same key.
    again: bool,
}

/// The files that a part points to: what they are, and which.
pub(super) fn related(package: &mut Package<'_>, name: &str) -> Result<Vec<Related>> {
    let (folder, file) = name.rsplit_once('/').unwrap_or(("", name));
    let rels = if folder.is_empty() {
        format!("_rels/{file}.rels")
    } else {
        format!("{folder}/_rels/{file}.rels")
    };
    let Some(bytes) = package.part(&rels)? else {
        return Ok(Vec::new());
    };
    let decoded = xml::decode(&bytes)?;
    let tree = Tree::new(&decoded.text)?;
    let mut out = Vec::new();
    for id in 1..tree.nodes.len() {
        if xml::local(tree.node(id).name) != "Relationship"
            || tree.attribute(id, "TargetMode").as_deref() == Some("External")
        {
            continue;
        }
        let get = |n| tree.attribute(id, n).unwrap_or_default();
        out.push(Related {
            id: get("Id"),
            kind: get("Type")
                .rsplit('/')
                .next()
                .unwrap_or_default()
                .to_owned(),
            name: resolved(folder, &get("Target")),
        });
    }
    Ok(out)
}

pub(super) struct Related {
    pub id: String,
    /// The last word of its type: `slide`, `header`.
    pub kind: String,
    /// Its name in the package.
    pub name: String,
}

/// `../slides/slide1.xml` seen from `ppt/notes` is `ppt/slides/slide1.xml`.
fn resolved(folder: &str, target: &str) -> String {
    if let Some(whole) = target.strip_prefix('/') {
        return whole.to_owned();
    }
    let mut parts: Vec<&str> = folder.split('/').filter(|p| !p.is_empty()).collect();
    for p in target.split('/') {
        match p {
            "." | "" => {}
            ".." => drop(parts.pop()),
            p => parts.push(p),
        }
    }
    parts.join("/")
}

/// The part that is the document.
pub(super) fn main_part(package: &mut Package<'_>, usual: &str) -> Result<String> {
    let found = related(package, "")?
        .into_iter()
        .find(|r| r.kind == "officeDocument")
        .map(|r| r.name);
    Ok(found.unwrap_or_else(|| usual.to_owned()))
}

/// `slide2.xml` before `slide10.xml`.
fn number(name: &str) -> (String, u32) {
    let digits: String = name.chars().filter(char::is_ascii_digit).collect();
    let letters = name.chars().filter(|c| !c.is_ascii_digit()).collect();
    (letters, digits.parse().unwrap_or_default())
}

fn parts(package: &mut Package<'_>, format: Format) -> Result<Vec<Part>> {
    let mut out: Vec<Part> = Vec::new();
    let part = |name: &str, place: &str| Part {
        name: name.to_owned(),
        place: place.to_owned(),
        layout: false,
        echo: false,
        styles: None,
    };
    if format == Format::Word {
        let main = main_part(package, "word/document.xml")?;
        let mut others = related(package, &main)?;
        let styles = others.iter().find(|r| r.kind == "styles");
        let styles = styles.map(|r| r.name.clone());
        others.sort_by_key(|r| number(&r.name));
        out.push(part(&main, ""));
        for kind in ["footnotes", "endnotes", "header", "footer"] {
            for r in others.iter().filter(|r| r.kind == kind) {
                out.push(part(&r.name, kind));
            }
        }
        graphics(package, &main, "", &mut out)?;
        // without them the texts are the same, but no heading looks bold
        let read = |package: &mut Package<'_>| {
            let bytes = package.part(&styles?).ok()??;
            let file = xml::decode(&bytes).ok()?;
            Some(Rc::new(Styles::read(&Tree::new(&file.text).ok()?)))
        };
        let styles = read(package);
        for part in &mut out {
            part.styles.clone_from(&styles);
        }
    } else {
        let main = main_part(package, "ppt/presentation.xml")?;
        let of = related(package, &main)?;
        let Some(bytes) = package.part(&main)? else {
            return Err(crate::Error::new("package.part", &[&main]));
        };
        let decoded = xml::decode(&bytes)?;
        let tree = Tree::new(&decoded.text)?;
        for (i, id) in tree.all("p:sldId").into_iter().enumerate() {
            let id = tree.attribute(id, "r:id");
            let Some(slide) = of.iter().find(|r| Some(&r.id) == id.as_ref()) else {
                continue;
            };
            let place = format!("slide {}", i + 1);
            out.push(part(&slide.name, &place));
            graphics(package, &slide.name, &place, &mut out)?;
            for notes in related(package, &slide.name)? {
                if notes.kind == "notesSlide" {
                    out.push(part(&notes.name, &format!("{place}, notes")));
                }
            }
        }
        for master in of.iter().filter(|r| r.kind == "slideMaster") {
            let mut names = vec![master.name.clone()];
            let layouts = related(package, &master.name)?;
            names.extend(
                layouts
                    .into_iter()
                    .filter(|r| r.kind == "slideLayout")
                    .map(|r| r.name),
            );
            for name in names {
                out.push(Part {
                    layout: true,
                    ..part(&name, "layout")
                });
            }
        }
    }
    if package.has("docProps/core.xml") {
        out.push(part("docProps/core.xml", "properties"));
    }
    let mut seen = HashSet::new();
    out.retain(|p| seen.insert(p.name.clone()));
    Ok(out)
}

/// The charts and diagrams of a part.
fn graphics(package: &mut Package<'_>, name: &str, place: &str, out: &mut Vec<Part>) -> Result<()> {
    let mut of = related(package, name)?;
    of.sort_by_key(|r| number(&r.name));
    for (kind, echo) in [
        ("chart", false),
        ("diagramData", false),
        ("diagramDrawing", true),
    ] {
        for r in of.iter().filter(|r| r.kind == kind) {
            out.push(Part {
                name: r.name.clone(),
                place: place.to_owned(),
                layout: false,
                echo,
                styles: None,
            });
        }
    }
    Ok(())
}

fn note(place: &str) -> Vec<Note> {
    (!place.is_empty())
        .then(|| Note {
            kind: NoteKind::Reference,
            text: place.to_owned(),
        })
        .into_iter()
        .collect()
}

/// The labels of a chart. Every series has those under the bars once more.
fn labels(tree: &Tree<'_>, part: &Part) -> Vec<Found> {
    let mut seen = HashSet::new();
    let place = if part.place.is_empty() {
        "chart".to_owned()
    } else {
        format!("{}, chart", part.place)
    };
    charts::labels(tree)
        .into_iter()
        .map(|l| Found {
            unit: Unit {
                key: format!("{}#{}", part.name, l.key),
                source: Text::from(normal(&l.text).as_str()),
                notes: note(&place),
                ..Unit::default()
            },
            kind: Kind::Characters(l.place),
            echo: false,
            again: !seen.insert(l.key),
        })
        .collect()
}

/// The texts of a part, in its order.
fn found(tree: &Tree<'_>, part: &Part) -> Vec<Found> {
    let mut out = Vec::new();
    let mut count = 0;
    for id in 1..tree.nodes.len() {
        let name = tree.node(id).name;
        let dialect = match name {
            "w:p" => Dialect::Word,
            "a:p" => Dialect::Drawing,
            "dc:title" | "dc:subject" | "dc:description" | "cp:keywords"
                if part.place == "properties" =>
            {
                let text = tree.characters(id);
                if !text.trim().is_empty() {
                    out.push(Found {
                        unit: Unit {
                            key: format!("{}#{name}", part.name),
                            source: Text::from(normal(&text).as_str()),
                            notes: note(&format!("{}: {}", part.place, xml::local(name))),
                            ..Unit::default()
                        },
                        kind: Kind::Characters(tree.node(id).inner.clone()),
                        echo: false,
                        again: false,
                    });
                }
                continue;
            }
            "wp:docPr" | "p:cNvPr" | "xdr:cNvPr" => {
                let open = tree.node(id).open.clone();
                for attribute in ["title", "descr"] {
                    let tag = tree.raw(open.clone());
                    let Some(r) = attribute_place(tag, attribute) else {
                        continue;
                    };
                    let text = unescaped(&tag[r.clone()]);
                    if !text.contains(char::is_alphabetic) || is_file(&text) {
                        continue;
                    }
                    count += 1;
                    let mut place = part.place.clone();
                    if !place.is_empty() {
                        place.push_str(", ");
                    }
                    out.push(Found {
                        unit: Unit {
                            key: format!("{}#a{count}", part.name),
                            source: Text::from(normal(&text).as_str()),
                            notes: note(&format!("{place}image")),
                            ..Unit::default()
                        },
                        kind: Kind::Attribute(open.start + r.start..open.start + r.end),
                        echo: tree.is_inside(id, "mc:Fallback"),
                        again: false,
                    });
                }
                continue;
            }
            _ => continue,
        };
        if part.layout && is_placeholder(tree, id) {
            continue;
        }
        count += 1;
        let around = Around {
            styles: part.styles.as_deref().filter(|_| dialect == Dialect::Word),
            ..Around::default()
        };
        let Some(p) = Paragraph::read(tree, id, dialect, around) else {
            continue;
        };
        out.push(Found {
            unit: Unit {
                key: format!("{}#{count}", part.name),
                source: p.source.clone(),
                face: p.face(),
                notes: note(&part.place),
                ..Unit::default()
            },
            kind: Kind::Paragraph(p),
            again: false,
            // the same text once more: for older programs, or a line of the table of contents
            echo: part.echo
                || tree.is_inside(id, "mc:Fallback")
                || dialect == Dialect::Word
                    && tree
                        .raw(tree.node(id).place.clone())
                        .contains("PAGEREF _Toc"),
        });
    }
    out.extend(labels(tree, part));
    out
}

/// What tells whether two texts are the same: also when a part of one of them is bold or has another font.
fn words(text: &Text) -> String {
    let of = |p: Piece<'_>| match p {
        Piece::Chars(s) => s.to_owned(),
        Piece::Tag(t) if matches!(t.kind, TagKind::Open | TagKind::Close) => String::new(),
        Piece::Tag(t) => t.code.clone(),
    };
    text.pieces().map(of).collect()
}

/// An alternative text that is only the name of the picture's file.
fn is_file(text: &str) -> bool {
    let ends = [
        "png", "jpg", "jpeg", "gif", "svg", "emf", "wmf", "tif", "tiff", "bmp",
    ];
    text.rsplit_once('.')
        .is_some_and(|(_, e)| ends.contains(&e.trim().to_ascii_lowercase().as_str()))
}

fn is_placeholder(tree: &Tree<'_>, mut id: usize) -> bool {
    while id != 0 {
        id = tree.node(id).parent;
        if tree.node(id).name == "p:sp" {
            let place = tree.node(id).place.clone();
            return tree.raw(place).contains("<p:ph");
        }
    }
    false
}

/// All texts that are not echoes. An echo of none of them is a text like the others.
fn originals(package: &mut Package<'_>, parts: &[Part]) -> Result<HashSet<String>> {
    let mut out = HashSet::new();
    let mut any = false;
    for part in parts {
        each(package, part, None, |_, _, found| {
            for f in found {
                any |= f.echo;
                if !f.echo {
                    out.insert(words(&f.unit.source));
                }
            }
            Ok(())
        })?;
    }
    if !any {
        out.clear();
    }
    Ok(out)
}

/// Reads a part and gives its texts to `then`.
fn each(
    package: &mut Package<'_>,
    part: &Part,
    originals: Option<&HashSet<String>>,
    then: impl FnOnce(&Decoded, &Tree<'_>, Vec<Found>) -> Result<()>,
) -> Result<()> {
    let Some(bytes) = package.part(&part.name)? else {
        return Ok(());
    };
    let file = xml::decode(&bytes)?;
    let tree = Tree::new(&file.text)?;
    let mut found = found(&tree, part);
    if let Some(originals) = originals {
        for f in &mut found {
            f.echo &= originals.contains(&words(&f.unit.source));
        }
    }
    then(&file, &tree, found)
}

pub(super) fn read(bytes: &[u8], format: Format) -> Result<Vec<Unit>> {
    if format == Format::Excel {
        return super::sheets::read(bytes);
    }
    let mut package = Package::open(bytes)?;
    let mut out = Vec::new();
    let parts = parts(&mut package, format)?;
    let originals = originals(&mut package, &parts)?;
    let mut package = Package::open(bytes)?;
    for part in &parts {
        each(&mut package, part, Some(&originals), |_, _, found| {
            let own = found.into_iter().filter(|f| !f.echo && !f.again);
            out.extend(own.map(|f| f.unit));
            Ok(())
        })?;
    }
    Ok(out)
}

/// A part with its changes; `None` if it has none.
fn part_with(
    file: &Decoded,
    tree: &Tree<'_>,
    mut units: Vec<Found>,
    target: &Language,
    changes: &Changes,
    echoes: &mut HashMap<String, Text>,
) -> Option<Vec<(Range<usize>, String)>> {
    for f in &units {
        if !f.echo
            && let Some(new) = replaced(&f.unit, changes)
        {
            echoes
                .entry(words(&f.unit.source))
                .or_insert_with(|| new.clone());
        }
    }
    let mut edits: Vec<(Range<usize>, String)> = Vec::new();
    let has = |c| file.has(c);
    // those inside others first
    let start = |f: &Found| match &f.kind {
        Kind::Paragraph(p) => p.place(tree).start,
        Kind::Attribute(r) | Kind::Characters(r) => r.start,
    };
    units.sort_by_key(|f| std::cmp::Reverse(start(f)));
    for f in &units {
        let new = if f.echo {
            echoes.get(&words(&f.unit.source))
        } else {
            replaced(&f.unit, changes)
        };
        let Some(new) = new else {
            continue;
        };
        match &f.kind {
            Kind::Paragraph(p) => {
                let place = p.place(tree);
                let inside = |r: &Range<usize>| place.start <= r.start && r.end <= place.end;
                let (in_it, others): (Vec<_>, Vec<_>) =
                    edits.into_iter().partition(|(r, _)| inside(r));
                edits = others;
                let text = p.write(tree, new, target, &has, &in_it);
                edits.push((place, text));
            }
            Kind::Attribute(r) => {
                edits.push((r.clone(), escape_attribute(&new.written(), '"', has)));
            }
            Kind::Characters(r) => {
                let mut out = String::new();
                escape(&new.written(), has, &mut out);
                edits.push((r.clone(), out));
            }
        }
    }
    (!edits.is_empty()).then_some(edits)
}

pub(super) fn write(
    bytes: &[u8],
    format: Format,
    target: &Language,
    changes: &Changes,
) -> Result<Vec<u8>> {
    if format == Format::Excel {
        return super::sheets::write(bytes, target, changes);
    }
    let mut package = Package::open(bytes)?;
    let mut new: HashMap<String, Vec<u8>> = HashMap::new();
    let mut echoes = HashMap::new();
    let mut all = parts(&mut package, format)?;
    let originals = originals(&mut package, &all)?;
    let mut package = Package::open(bytes)?;
    all.sort_by_key(|p| p.echo);
    let mut with_data = Vec::new();
    for part in &all {
        each(&mut package, part, Some(&originals), |file, tree, units| {
            let labels = charts::labels(tree).into_iter();
            let labels: Vec<_> = labels
                .filter_map(|l| {
                    let unit = Unit {
                        key: format!("{}#{}", part.name, l.key),
                        source: Text::from(normal(&l.text).as_str()),
                        ..Unit::default()
                    };
                    let new = replaced(&unit, changes)?.written();
                    Some((l, new))
                })
                .collect();
            if !labels.is_empty() {
                with_data.push((part.name.clone(), labels));
            }
            let edits = part_with(file, tree, units, target, changes, &mut echoes);
            if let Some(mut edits) = edits {
                if format == Format::Word {
                    edits.extend(tables(tree, target.is_rtl()));
                } else {
                    edits.extend(slide_tables(tree, target.is_rtl()));
                }
                let text = edited(&file.text, inner_out(edits));
                new.insert(part.name.clone(), file.encode(&text)?);
            }
            Ok(())
        })?;
    }
    for (chart, labels) in &with_data {
        let labels: Vec<_> = labels.iter().map(|(l, t)| (l, t.clone())).collect();
        // what one sees is translated, also if the data cannot be
        if let Ok(Some((name, bytes))) = charts::data(&mut package, chart, &labels) {
            new.insert(name, bytes);
        }
    }
    if format == Format::Word && !new.is_empty() {
        // it only has settings: if it is damaged, it was before
        let _ = styles(&mut package, target, &mut new);
    }
    package::with_parts(bytes, &new)
}

/// Without the edits that are inside another one.
fn inner_out(mut edits: Vec<(Range<usize>, String)>) -> Vec<(Range<usize>, String)> {
    edits.sort_by_key(|(r, _)| (r.start, std::cmp::Reverse(r.end)));
    let mut end = 0;
    edits.retain(|(r, _)| {
        let keep = r.start >= end;
        end = end.max(r.end);
        keep
    });
    edits
}

/// The columns of a table go from right to left with the language.
fn tables(tree: &Tree<'_>, rtl: bool) -> Vec<(Range<usize>, String)> {
    let mut out = Vec::new();
    for id in tree.all("w:tblPr") {
        let node = tree.node(id);
        match (tree.child(id, "w:bidiVisual"), rtl) {
            (Some(b), false) => out.push((tree.node(b).place.clone(), String::new())),
            (None, true) if node.open != node.place => {
                let before = ["w:tblStyle", "w:tblpPr", "w:tblOverlap"];
                let at = node
                    .children
                    .iter()
                    .filter(|&&c| before.contains(&tree.node(c).name))
                    .map(|&c| tree.node(c).place.end)
                    .max()
                    .unwrap_or(node.inner.start);
                out.push((at..at, "<w:bidiVisual/>".to_owned()));
            }
            _ => {}
        }
    }
    out
}

fn slide_tables(tree: &Tree<'_>, rtl: bool) -> Vec<(Range<usize>, String)> {
    let mut out = Vec::new();
    for id in tree.all("a:tblPr") {
        let was = matches!(tree.attribute(id, "rtl").as_deref(), Some("1" | "true"));
        if was != rtl {
            let place = tree.node(id).open.clone();
            let mut tag = tree.raw(place.clone()).to_owned();
            set(&mut tag, "rtl", if rtl { "1" } else { "0" });
            out.push((place, tag));
        }
    }
    out
}

/// The language that the document is written in, for the spelling checker.
fn styles(
    package: &mut Package<'_>,
    target: &Language,
    new: &mut HashMap<String, Vec<u8>>,
) -> Result<()> {
    let main = main_part(package, "word/document.xml")?;
    let of = related(package, &main)?;
    let Some(name) = of.into_iter().find(|r| r.kind == "styles").map(|r| r.name) else {
        return Ok(());
    };
    let Some(bytes) = package.part(&name)? else {
        return Ok(());
    };
    let file = xml::decode(&bytes)?;
    let tree = Tree::new(&file.text)?;
    let edits: Vec<(Range<usize>, String)> = tree
        .all("w:lang")
        .into_iter()
        .filter(|&id| tree.is_inside(id, "w:docDefaults"))
        .map(|id| {
            let place = tree.node(id).open.clone();
            let mut tag = tree.raw(place.clone()).to_owned();
            let name = if target.is_rtl() {
                "w:bidi"
            } else if matches!(target.base(), "zh" | "ja" | "ko") {
                "w:eastAsia"
            } else {
                "w:val"
            };
            set(&mut tag, name, target.code());
            (place, tag)
        })
        .collect();
    if !edits.is_empty() {
        new.insert(name, file.encode(&edited(&file.text, edits))?);
    }
    Ok(())
}
