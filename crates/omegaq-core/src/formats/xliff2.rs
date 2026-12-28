// SPDX-License-Identifier: GPL-3.0-or-later
//! XLIFF 2.0, 2.1 and 2.2: units made of segments. As with the older versions, only the targets of what was
//! translated are written.

use std::ops::Range;

use super::{
    Cases, Change, Changes, Contents, Note, NoteKind, Part, Unit, edited,
    encoding::Decoded,
    memoq::set,
    normal,
    tree::Tree,
    unique_keys,
    xliff::{code_of, indent, inline, wrong},
    xml::{attribute_place, local, value},
};
use crate::{Language, Result, Text};

/// Where a `<segment>` is.
struct Segment {
    node: usize,
    source: usize,
    target: Option<usize>,
}

struct Place {
    segments: Vec<Segment>,
    /// "x:" when the file writes `<x:source>`.
    prefix: String,
}

struct Scan<'a> {
    tree: Tree<'a>,
    /// `<xliff>`.
    top: usize,
    source: Option<Language>,
    target: Option<Language>,
    units: Vec<(Unit, Place)>,
}

/// What an element takes from those around it.
#[derive(Clone, Copy)]
struct Inherited<'s> {
    translate: bool,
    preserve: bool,
    cut: bool,
    file: &'s str,
}

fn scan(file: &Decoded) -> Result<Scan<'_>> {
    let tree = Tree::new(&file.text)?;
    let top = tree
        .node(0)
        .children
        .iter()
        .copied()
        .find(|&c| local(tree.node(c).name) == "xliff")
        .ok_or_else(|| wrong(&"<xliff>"))?;
    let language = |name| tree.attribute(top, name).and_then(|l| l.parse().ok());
    let (source, target) = (language("srcLang"), language("trgLang"));
    let mut units = Vec::new();
    let around = Inherited {
        translate: true,
        preserve: false,
        cut: true,
        file: "",
    };
    walk(&tree, top, around, &mut units)?;
    unique_keys(
        units
            .iter_mut()
            .map(|(u, _): &mut (Unit, Place)| &mut u.key),
    );
    Ok(Scan {
        tree,
        top,
        source,
        target,
        units,
    })
}

fn inherited<'s>(tree: &Tree<'_>, id: usize, around: Inherited<'s>) -> Inherited<'s> {
    let says = |name: &str, yes: &str, no: &str, before: bool| match tree.attribute(id, name) {
        Some(v) if v == yes => true,
        Some(v) if v == no => false,
        _ => before,
    };
    Inherited {
        translate: says("translate", "yes", "no", around.translate),
        preserve: says("xml:space", "preserve", "default", around.preserve),
        cut: says("canResegment", "yes", "no", around.cut),
        file: around.file,
    }
}

fn walk(
    tree: &Tree<'_>,
    of: usize,
    around: Inherited<'_>,
    units: &mut Vec<(Unit, Place)>,
) -> Result<()> {
    for &child in &tree.node(of).children {
        let here = inherited(tree, child, around);
        match local(tree.node(child).name) {
            "file" => {
                let id = tree.attribute(child, "id").unwrap_or_default();
                walk(tree, child, Inherited { file: &id, ..here }, units)?;
            }
            "group" => walk(tree, child, here, units)?,
            "unit" if here.translate => units.extend(unit(tree, child, here)?),
            _ => {}
        }
    }
    Ok(())
}

/// The element of that name in another one, whatever the prefix.
fn child(tree: &Tree<'_>, of: usize, name: &str) -> Option<usize> {
    let children = &tree.node(of).children;
    let mut found = children.iter().copied();
    found.find(|&c| local(tree.node(c).name) == name)
}

fn text_of(tree: &Tree<'_>, id: usize, around: Inherited<'_>) -> Result<Text> {
    let preserve = inherited(tree, id, around).preserve;
    Ok(inline(tree.raw(tree.node(id).inner.clone()), preserve)?.text)
}

/// An attribute of the module for plurals, genders and choices, whatever its prefix.
fn own(tree: &Tree<'_>, id: usize, name: &str) -> Option<String> {
    let tag = tree.raw(tree.node(id).open.clone());
    let all = super::xml::attributes(tag);
    let (full, _) = all
        .into_iter()
        .find(|(n, _)| local(n) == name && n.contains(':'))?;
    tree.attribute(id, full)
}

/// `plural:count gender:host`.
fn switches(tree: &Tree<'_>, unit: usize) -> Option<Cases> {
    let switch = own(tree, unit, "switch")?;
    let all = switch.split_whitespace().map(|s| {
        let (kind, name) = s.split_once(':')?;
        let known = ["plural", "ordinal", "gender", "select"].contains(&kind);
        (known && !name.is_empty()).then(|| (kind.to_owned(), name.to_owned()))
    });
    let switch: Vec<_> = all.collect::<Option<_>>()?;
    (!switch.is_empty()).then_some(Cases {
        switch,
        parts: Vec::new(),
    })
}

/// The most characters a translation may have, by the size restriction module: "255" or "0,255".
fn most(tag: &str) -> Option<u32> {
    let (_, range) = super::xml::attributes(tag)
        .into_iter()
        .find(|(name, _)| local(name) == "sizeRestriction")?;
    tag[range].rsplit(',').next()?.trim().parse().ok()
}

fn unit(tree: &Tree<'_>, id: usize, around: Inherited<'_>) -> Result<Option<(Unit, Place)>> {
    let node = tree.node(id);
    let name = tree.attribute(id, "id").unwrap_or_default();
    let mut unit = Unit {
        key: format!("{}\u{4}{name}", around.file),
        id: name,
        context: normal(&tree.attribute(id, "name").unwrap_or_default()),
        max_length: most(tree.raw(node.open.clone())),
        whole: !around.cut,
        ..Unit::default()
    };
    if let Some(notes) = child(tree, id, "notes") {
        let notes = tree.node(notes).children.iter();
        let texts: Vec<String> = notes
            .filter(|&&n| local(tree.node(n).name) == "note")
            .map(|&n| normal(tree.characters(n).trim()))
            .filter(|n| !n.is_empty())
            .collect();
        if !texts.is_empty() {
            unit.notes.push(Note {
                kind: NoteKind::Developer,
                text: texts.join("\n"),
            });
        }
    }
    let mut place = Place {
        segments: Vec::new(),
        prefix: node.name[..node.name.len() - "unit".len()].to_owned(),
    };
    let mut cases = switches(tree, id);
    let mut pieces = 0;
    for &part in &node.children {
        let kind = local(tree.node(part).name);
        if !matches!(kind, "segment" | "ignorable") {
            continue;
        }
        let Some(source) = child(tree, part, "source") else {
            continue;
        };
        pieces += 1;
        let text = text_of(tree, source, around)?;
        let start = unit.source.chars().len();
        // each piece counts its tags from 1
        let before = unit.source.tags().iter().map(|t| t.number).max();
        unit.source
            .push_text(&text.numbered_from(before.unwrap_or(0)));
        if kind == "ignorable" {
            continue;
        }
        let range = start..unit.source.chars().len();
        let of_part = unit.source.slice(range.clone());
        let target = child(tree, part, "target");
        // many programs put the source in the target of what is still to be translated
        let new = matches!(
            tree.attribute(part, "state").as_deref(),
            None | Some("initial")
        );
        let translation = match target {
            Some(t) => Some(text_of(tree, t, around)?)
                .filter(|t| !t.is_blank())
                .map(|t| t.numbered_like(&of_part))
                .filter(|t| !(new && *t == of_part)),
            None => None,
        };
        // there is nothing to translate in it, but it has its place in the unit
        if of_part.is_blank() {
            continue;
        }
        unit.parts.push(Part {
            source: range,
            target: translation,
        });
        if let Some(c) = &mut cases {
            let case = own(tree, part, "case").unwrap_or_default();
            c.parts
                .push(case.split_whitespace().map(str::to_owned).collect());
        }
        place.segments.push(Segment {
            node: part,
            source,
            target,
        });
    }
    if unit.parts.is_empty() {
        return Ok(None);
    }
    // each case says a value for each switch, and no two say the same
    unit.cases = cases.filter(|c| {
        let mut all = c.parts.iter().enumerate();
        all.all(|(i, p)| p.len() == c.switch.len() && !c.parts[..i].contains(p))
    });
    if pieces == 1 && unit.cases.is_none() {
        // the file has not cut it: that is for the sentence rules
        unit.target = unit.parts.pop().and_then(|p| p.target);
    }
    Ok(Some((unit, place)))
}

pub(super) fn read(file: &Decoded) -> Result<Contents> {
    let scan = scan(file)?;
    // translations into another language are said to be that by `target_language`
    Ok(Contents {
        source_language: scan.source,
        target_language: scan.target,
        units: scan.units.into_iter().map(|(u, _)| u).collect(),
    })
}

/// What the file calls a translation that is this far.
fn state(change: &Change) -> &'static str {
    match change.level {
        0 | 1 => "translated",
        2 => "reviewed",
        _ => "final",
    }
}

/// The opening tag of a segment, with its new state.
fn with_state(tag: &str, state: &str) -> String {
    let mut tag = tag.to_owned();
    if value(&tag, "state").unwrap_or_else(|| "initial".into()) == state {
        return tag;
    }
    set(&mut tag, "state", state);
    // says more about the old one
    if let Some(r) = attribute_place(&tag, "subState") {
        let start = tag[..r.start].rfind("subState").unwrap_or(r.start);
        let start = tag[..start].trim_end().len();
        tag.replace_range(start..r.end + 1, "");
    }
    tag
}

pub(super) fn write(
    bytes: &[u8],
    file: &Decoded,
    target: &Language,
    changes: &Changes,
) -> Result<Vec<u8>> {
    let scan = scan(file)?;
    let tree = &scan.tree;
    let foreign = scan.target.as_ref().is_some_and(|l| !l.same_base(target));
    let mut edits: Vec<(Range<usize>, String)> = Vec::new();
    for (unit, place) in &scan.units {
        let change = changes.get(&unit.key);
        for (i, segment) in place.segments.iter().enumerate() {
            let p = &place.prefix;
            let old = segment.target.map(|t| tree.node(t));
            let open = tree.node(segment.node).open.clone();
            let Some(change) = change else {
                // a translation into another language does not stay among the new ones
                if let Some(old) = old.filter(|_| foreign) {
                    edits.push((old.place.clone(), String::new()));
                    edits.push((open.clone(), with_state(tree.raw(open), "initial")));
                }
                continue;
            };
            let new = change.parts.get(i).and_then(Option::as_ref);
            let before = if unit.parts.is_empty() {
                unit.target.as_ref()
            } else {
                unit.parts.get(i).and_then(|p| p.target.as_ref())
            };
            let Some(new) = new else {
                if let Some(old) = old.filter(|_| foreign || before.is_some()) {
                    edits.push((old.place.clone(), String::new()));
                    edits.push((open.clone(), with_state(tree.raw(open), "initial")));
                }
                continue;
            };
            let tag = with_state(tree.raw(open.clone()), state(change));
            edits.push((open, tag));
            if before == Some(new) && !foreign {
                continue;
            }
            let code = code_of(new, file);
            match old {
                Some(old) if old.open == old.place => {
                    let tag = tree.raw(old.open.clone());
                    let tag = tag.trim_end_matches('>').trim_end_matches('/').trim_end();
                    edits.push((old.place.clone(), format!("{tag}>{code}</{p}target>")));
                }
                Some(old) => edits.push((old.inner.clone(), code)),
                None => {
                    let source = tree.node(segment.source);
                    let after = source.place.end;
                    let indent = indent(tree.text, source.place.start);
                    let space = tree.attribute(segment.source, "xml:space");
                    let space = space.map_or(String::new(), |s| {
                        let preserve = s == "preserve";
                        format!(
                            " xml:space=\"{}\"",
                            if preserve { "preserve" } else { "default" }
                        )
                    });
                    let new = format!("{indent}<{p}target{space}>{code}</{p}target>");
                    edits.push((after..after, new));
                }
            }
        }
    }
    for (unit, place) in &scan.units {
        if let Some(change) = changes.get(&unit.key).filter(|c| !c.more.is_empty()) {
            edits.extend(new_cases(&scan, file, unit, place, change));
        }
    }
    edits.retain(|(r, new)| tree.raw(r.clone()) != new);
    if edits.is_empty() {
        return Ok(bytes.to_vec());
    }
    if scan.target.as_ref().is_none_or(|l| !l.same_base(target)) {
        let open = tree.node(scan.top).open.clone();
        let mut tag = tree.raw(open.clone()).to_owned();
        set(&mut tag, "trgLang", target.code());
        edits.push((open, tag));
    }
    file.encode(&edited(tree.text, edits))
}

/// The forms that a unit gets: each is a segment like that of "other", before it.
fn new_cases(
    scan: &Scan<'_>,
    file: &Decoded,
    unit: &Unit,
    place: &Place,
    change: &Change,
) -> Vec<(Range<usize>, String)> {
    let tree = &scan.tree;
    let Some(cases) = &unit.cases else {
        return Vec::new();
    };
    let p = &place.prefix;
    let ids: Vec<String> = place
        .segments
        .iter()
        .filter_map(|s| tree.attribute(s.node, "id"))
        .collect();
    let mut out = Vec::new();
    for (case, text) in &change.more {
        let like = super::forms::other_of(cases, case);
        let like = cases.parts.iter().position(|p| Some(p) == like.as_ref());
        let Some(segment) = like.and_then(|i| place.segments.get(i)) else {
            continue;
        };
        let end = case.join("-");
        let node = tree.node(segment.node);
        let mut open = tree.raw(node.open.clone()).to_owned();
        let name = super::xml::attributes(&open)
            .into_iter()
            .map(|(n, _)| n.to_owned())
            .find(|n| local(n) == "case" && n.contains(':'));
        if let Some(name) = name {
            set(&mut open, &name, &case.join(" "));
        }
        if let Some(id) = tree.attribute(segment.node, "id") {
            let mut new = format!("{id}-{end}");
            while ids.contains(&new) {
                new.push('_');
            }
            set(&mut open, "id", &new);
        }
        let open = with_state(&open, state(change));
        // what is in the text has an ID of its own in the whole unit
        let source = tree.raw(tree.node(segment.source).place.clone());
        let source = with_ids(source, &end);
        let code = with_ids(&code_of(text, file), &end);
        let own = tree.raw(tree.node(segment.source).open.clone());
        let space = match value(own, "xml:space") {
            Some(s) if s == "preserve" => " xml:space=\"preserve\"",
            _ => "",
        };
        let inside = indent(tree.text, tree.node(segment.source).place.start);
        let around = indent(tree.text, node.place.start);
        let last = if inside.is_empty() { "" } else { around };
        let at = node.place.start;
        out.push((
            at..at,
            format!(
                "{open}{inside}{source}{inside}<{p}target{space}>{code}</{p}target>{last}</{p}segment>{around}"
            ),
        ));
    }
    // several at one place are one edit
    let mut joined: Vec<(Range<usize>, String)> = Vec::new();
    for (at, new) in out {
        match joined.iter_mut().find(|(r, _)| *r == at) {
            Some((_, all)) => all.push_str(&new),
            None => joined.push((at, new)),
        }
    }
    joined
}

/// The tags of a piece of the file with other IDs: `<ph id="1"/>` as `<ph id="1-few"/>`.
fn with_ids(xml: &str, end: &str) -> String {
    let mut out = String::with_capacity(xml.len());
    let mut rest = xml;
    while let Some(from) = rest.find('<') {
        out.push_str(&rest[..from]);
        rest = &rest[from..];
        let to = rest.find('>').map_or(rest.len(), |i| i + 1);
        let mut tag = rest[..to].to_owned();
        for name in ["id", "startRef"] {
            if let Some(old) = value(&tag, name) {
                set(&mut tag, name, &format!("{old}-{end}"));
            }
        }
        out.push_str(&tag);
        rest = &rest[to..];
    }
    out.push_str(rest);
    out
}

#[cfg(test)]
mod tests {
    use super::super::xliff;
    use super::*;

    fn file(units: &str) -> String {
        format!(
            "<?xml version=\"1.0\"?>\n<xliff xmlns=\"urn:oasis:names:tc:xliff:document:2.0\" version=\"2.0\" \
             srcLang=\"en\" trgLang=\"es\">\n<file id=\"f1\">\n{units}\n</file></xliff>\n"
        )
    }

    fn units(xml: &str) -> Vec<Unit> {
        xliff::read(file(xml).as_bytes()).unwrap().units
    }

    fn written(xml: &str, target: &str, to: &[(&str, &[Option<&str>], u8)]) -> String {
        let f = file(xml);
        let all = units(xml);
        let changes = to
            .iter()
            .map(|(id, parts, level)| {
                let unit = all.iter().find(|u| u.id == *id).unwrap();
                let parts = parts
                    .iter()
                    .map(|p| p.map(|p| Text::from_spelled(p, &unit.source)));
                let change = Change {
                    parts: parts.collect(),
                    level: *level,
                    ..Change::of(Text::default())
                };
                (unit.key.clone(), change)
            })
            .collect();
        let out = xliff::write(f.as_bytes(), &target.parse().unwrap(), &changes).unwrap();
        String::from_utf8(out).unwrap()
    }

    #[test]
    fn units_and_their_tags() {
        let u = units(
            "<unit id=\"1\" name=\"menu\" xmlns:slr=\"s\" slr:sizeRestriction=\"0,20\"><notes><note>A note</note></notes>\
             <originalData><data id=\"d1\">&lt;b></data></originalData><segment><source>A <pc id=\"1\" \
             dataRefStart=\"d1\">b</pc> <ph id=\"2\"/><sc id=\"3\"/>c<ec startRef=\"3\"/> <mrk id=\"m\" \
             translate=\"no\">X</mrk></source></segment></unit>\
             <group id=\"g\" translate=\"no\"><unit id=\"2\"><segment><source>no</source></segment></unit>\
             <unit id=\"3\" translate=\"yes\"><segment state=\"translated\"><source>Yes</source><target>Yes</target>\
             </segment></unit></group><unit id=\"4\" canResegment=\"no\"><segment><source>A. B.</source>\
             <target>A. B.</target></segment></unit>",
        );
        assert_eq!(u.len(), 3);
        assert_eq!(u[0].source.spelled(), "A <g1>b</g1> <x2/><g3>c</g3> <x4/>");
        assert_eq!((u[0].context.as_str(), u[0].max_length), ("menu", Some(20)));
        assert_eq!(u[0].notes[0].text, "A note");
        // a source that stands in the target is no translation, unless the file says so
        assert_eq!(u[1].target.as_ref().map(Text::chars), Some("Yes"));
        assert!(u[2].whole && u[2].target.is_none());
    }

    #[test]
    fn segments_and_what_is_between_them() {
        let xml = "<unit id=\"1\"><segment id=\"s1\"><source>One <ph id=\"1\"/>.</source></segment><ignorable>\
                   <source> </source></ignorable><segment id=\"s2\" state=\"initial\" subState=\"a:b\">\n  \
                   <source>Two <ph id=\"2\"/>.</source>\n</segment></unit>";
        let u = units(xml);
        assert_eq!(u[0].source.spelled(), "One <x1/>. Two <x2/>.");
        assert_eq!(u[0].parts.len(), 2);
        let out = written(xml, "es-AR", &[("1", &[None, Some("Dos <x2/> & ñ.")], 2)]);
        let expected = xml.replace(
            "state=\"initial\" subState=\"a:b\">\n  <source>Two <ph id=\"2\"/>.</source>",
            "state=\"reviewed\">\n  <source>Two <ph id=\"2\"/>.</source>\n  <target>Dos <ph id=\"2\"/> &amp; ñ.</target>",
        );
        assert_eq!(out, file(&expected));
    }

    #[test]
    fn a_target_that_is_there() {
        let xml = "<unit id=\"1\"><segment state=\"final\"><source>a</source><target>x</target></segment></unit>\
                   <unit id=\"2\"><segment><source>b</source><target/></segment></unit>\
                   <unit id=\"3\"><segment><source>c</source><target>C</target></segment></unit>";
        assert_eq!(written(xml, "es", &[]), file(xml));
        let out = written(xml, "es", &[("1", &[Some("y")], 1), ("2", &[Some("z")], 3)]);
        assert!(out.contains("<segment state=\"translated\"><source>a</source><target>y</target>"));
        assert!(out.contains("<segment state=\"final\"><source>b</source><target>z</target>"));
        assert!(out.contains("<segment><source>c</source><target>C</target>"));
        // another language: what the file had is not of it
        let out = written(xml, "fr", &[("2", &[Some("z")], 1)]);
        assert!(out.contains("trgLang=\"fr\""));
        assert!(out.contains("<segment state=\"initial\"><source>a</source></segment>"));
        assert!(!out.contains(">C<"));
    }

    #[test]
    fn no_target_language_yet() {
        let f = file("<unit id=\"1\"><segment><source>a</source></segment></unit>")
            .replace(" trgLang=\"es\"", "");
        let changes = Changes::from([("f1\u{4}1".to_owned(), Change::of(Text::from("á")))]);
        let out = xliff::write(f.as_bytes(), &"es-MX".parse().unwrap(), &changes).unwrap();
        let out = String::from_utf8(out).unwrap();
        assert!(out.contains("srcLang=\"en\" trgLang=\"es-MX\">"));
        assert!(out.contains("<segment state=\"translated\"><source>a</source><target>á</target>"));
        assert_eq!(
            xliff::read(b"<xliff version='2.0'><file></xliff>")
                .err()
                .unwrap()
                .key,
            "xml.wrong"
        );
    }
}
