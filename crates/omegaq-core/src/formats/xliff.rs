// SPDX-License-Identifier: GPL-3.0-or-later
//! XLIFF 1.0 to 1.2; what is inside the texts, and which version a file is, for all versions.
//!
//! The file is read with the place of everything in it, and only the `<target>` of changed units is written.

use std::ops::Range;

use quick_xml::{Reader, events::Event};

use super::{
    Change, Changes, Contents, Note, NoteKind, Part, Unit, edited,
    encoding::Decoded,
    normal, unique_keys,
    xml::{self, attribute, attribute_place, escape, reference},
};
use crate::{Error, Language, Result, TagKind, Text, limits::Room, text::Piece};

/// A `<file>` of the file.
#[derive(Debug, Clone, Default)]
struct FilePlace {
    original: String,
    source: Option<Language>,
    target: Option<Language>,
    /// Its opening tag.
    open: Range<usize>,
}

/// An element: its opening tag, and what is in it. An empty one (`<a/>`) has nothing after its opening tag.
#[derive(Debug, Clone, Default)]
struct Element {
    open: Range<usize>,
    inner: Range<usize>,
    /// It is written `<a/>`.
    closed: bool,
    end: usize,
}

/// Where a unit is.
#[derive(Debug, Clone, Default)]
struct Place {
    file: usize,
    /// "xlf:" when the file writes `<xlf:source>`.
    prefix: String,
    source: Element,
    cut: Option<Element>,
    target: Option<Element>,
    /// The language its `<target>` says, or the file's.
    language: Option<Language>,
    /// The names of the segments the file cut: `mid`.
    mids: Vec<String>,
}

struct Scan {
    file: Decoded,
    files: Vec<FilePlace>,
    units: Vec<(Unit, Place)>,
}

/// What is known inside an element.
struct Level {
    name: String,
    translate: bool,
    preserve: bool,
    start: Element,
}

/// A `<trans-unit>` being read.
#[derive(Default)]
struct Open {
    unit: Unit,
    place: Place,
    preserve: bool,
    state: Option<String>,
    approved: bool,
    notes: Vec<String>,
}

pub(super) fn wrong(e: &dyn std::fmt::Display) -> Error {
    Error::new("xliff.wrong", &[e])
}

fn scan(bytes: &[u8]) -> Result<Scan> {
    let file = xml::decode(bytes)?;
    let text = file.text.as_str();
    let mut reader = Reader::from_str(text);
    let mut stack: Vec<Level> = Vec::new();
    let mut files: Vec<FilePlace> = Vec::new();
    let mut units: Vec<(Unit, Place)> = Vec::new();
    let mut open: Option<Open> = None;
    let mut is_xliff = false;
    let mut from = 0;
    loop {
        let event = reader.read_event().map_err(|e| wrong(&e))?;
        let to = usize::try_from(reader.buffer_position()).map_err(|e| wrong(&e))?;
        let here = from..to;
        from = to;
        let (e, empty) = match event {
            Event::Start(e) => (e, false),
            Event::Empty(e) => (e, true),
            Event::End(_) => {
                if let Some(mut level) = stack.pop() {
                    level.start.inner = level.start.open.end..here.start;
                    level.start.end = here.end;
                    let parent = stack.last().map(|l| l.name.as_str());
                    close(&level, parent, text, &mut open, &files, &mut units)?;
                }
                continue;
            }
            Event::Eof => break,
            _ => continue,
        };
        let name = e.local_name().as_ref().to_owned();
        let parent = stack.last();
        let level = Level {
            translate: match attribute(&e, "translate").as_deref() {
                Some("no") => false,
                Some("yes") => true,
                _ => parent.is_none_or(|p| p.translate),
            },
            preserve: match attribute(&e, "xml:space").as_deref() {
                Some("preserve") => true,
                Some(_) => false,
                None => parent.is_some_and(|p| p.preserve),
            },
            start: Element {
                open: here.clone(),
                inner: here.end..here.end,
                closed: empty,
                end: here.end,
            },
            name,
        };
        match level.name.as_str() {
            "xliff" if stack.is_empty() => {
                is_xliff = true;
            }
            "file" => files.push(FilePlace {
                original: attribute(&e, "original").unwrap_or_default(),
                source: attribute(&e, "source-language").and_then(|l| l.parse().ok()),
                target: attribute(&e, "target-language").and_then(|l| l.parse().ok()),
                open: here,
            }),
            "trans-unit" if !files.is_empty() => {
                let id = attribute(&e, "id").unwrap_or_default();
                // the unit is pixels if the file says none
                let unit = attribute(&e, "size-unit").unwrap_or_else(|| "pixel".into());
                let most: Option<u32> =
                    attribute(&e, "maxwidth").and_then(|w| w.trim().parse().ok());
                let raw = e.name().as_ref().to_owned();
                open = Some(Open {
                    unit: Unit {
                        key: format!("{}\u{4}{id}", files[files.len() - 1].original),
                        id,
                        context: normal(&attribute(&e, "resname").unwrap_or_default()),
                        max_length: most.filter(|_| unit == "char"),
                        room: Room {
                            width: most.filter(|n| unit == "pixel" && *n > 0),
                            style: None,
                        },
                        ..Unit::default()
                    },
                    place: Place {
                        file: files.len() - 1,
                        prefix: raw[..raw.len() - "trans-unit".len()].to_owned(),
                        language: files[files.len() - 1].target.clone(),
                        ..Place::default()
                    },
                    approved: attribute(&e, "approved").is_some_and(|a| a == "yes"),
                    ..Open::default()
                });
            }
            "target" if parent.is_some_and(|p| p.name == "trans-unit") => {
                if let Some(open) = &mut open {
                    open.state = attribute(&e, "state");
                    if let Some(l) = attribute(&e, "xml:lang").and_then(|l| l.parse().ok()) {
                        open.place.language = Some(l);
                    }
                }
            }
            _ => {}
        }
        if empty {
            let parent = stack.last().map(|l| l.name.as_str());
            close(&level, parent, text, &mut open, &files, &mut units)?;
        } else {
            stack.push(level);
        }
    }
    if !is_xliff {
        return Err(wrong(&"<xliff>"));
    }
    unique_keys(units.iter_mut().map(|(u, _)| &mut u.key));
    Ok(Scan { file, files, units })
}

/// An element has ended.
fn close(
    level: &Level,
    parent: Option<&str>,
    text: &str,
    open: &mut Option<Open>,
    files: &[FilePlace],
    units: &mut Vec<(Unit, Place)>,
) -> Result<()> {
    let element = &level.start;
    if level.name == "trans-unit" {
        if let Some(open) = open.take().filter(|_| level.translate) {
            units.extend(finish(open, text, files)?);
        }
        return Ok(());
    }
    let (Some(open), Some("trans-unit")) = (open, parent) else {
        return Ok(());
    };
    match level.name.as_str() {
        "source" => {
            open.place.source = element.clone();
            open.preserve = level.preserve;
        }
        "seg-source" => open.place.cut = Some(element.clone()),
        "target" => open.place.target = Some(element.clone()),
        "note" => open
            .notes
            .push(inline(&text[element.inner.clone()], true)?.text.spelled()),
        _ => {}
    }
    Ok(())
}

/// The unit, once everything of it was seen.
fn finish(open: Open, text: &str, files: &[FilePlace]) -> Result<Option<(Unit, Place)>> {
    let Open {
        mut unit,
        mut place,
        preserve,
        state,
        approved,
        notes,
    } = open;
    let source = inline(&text[place.source.inner.clone()], preserve)?;
    unit.source = source.text;
    if unit.source.is_empty() {
        return Ok(None);
    }
    if !notes.is_empty() {
        unit.notes.push(Note {
            kind: NoteKind::Developer,
            text: notes.join("\n"),
        });
    }
    // only what is in the language the file says
    let ours = match (&files[place.file].target, &place.language) {
        (Some(a), Some(b)) => a.same_base(b),
        _ => true,
    };
    let target = match &place.target {
        Some(t) if ours => Some(inline(&text[t.inner.clone()], preserve)?),
        _ => None,
    }
    .filter(|t| !t.text.is_blank())
    .map(|t| Inline {
        text: t.text.numbered_like(&unit.source),
        ..t
    });

    if let Some(cut) = &place.cut {
        let cut = inline(&text[cut.inner.clone()], preserve)?;
        if !cut.segments.is_empty() {
            unit.source = cut.text;
            for (mid, range) in cut.segments {
                let translation = target.as_ref().and_then(|t| {
                    let (_, r) = t.segments.iter().find(|(m, _)| *m == mid)?;
                    Some(t.text.slice(r.clone())).filter(|t| !t.is_blank())
                });
                unit.parts.push(Part {
                    source: range,
                    target: translation,
                });
                place.mids.push(mid);
            }
            return Ok(Some((unit, place)));
        }
    }
    // many programs put the source in the target of what is still to be translated
    let filled = !approved && matches!(state.as_deref(), None | Some("new" | "needs-translation"));
    unit.target = target
        .map(|t| t.text)
        .filter(|t| !(filled && *t == unit.source));
    Ok(Some((unit, place)))
}

pub(super) struct Inline {
    pub text: Text,
    /// `<mrk mtype="seg">`: its `mid`, and where it is in the text.
    segments: Vec<(String, Range<usize>)>,
}

/// An element inside a text that has not ended yet.
struct Within {
    start: usize,
    what: What,
}

enum What {
    /// The number of its tag.
    Pair(u32),
    /// The whole element is one tag of this kind, with this number.
    Whole(TagKind, u32),
    /// A segment, and where it starts in the text.
    Segment(String, usize),
    /// Inside a [`What::Whole`].
    Nothing,
}

/// The text of a `<source>` or a `<target>`, its elements as tags.
pub(super) fn inline(code: &str, preserve: bool) -> Result<Inline> {
    let code = if preserve { code } else { unfolded(code) };
    let mut reader = Reader::from_str(code);
    // it was already seen that every element ends
    reader.config_mut().check_end_names = false;
    let mut text = Text::default();
    let mut segments = Vec::new();
    let mut within: Vec<Within> = Vec::new();
    // how many of the elements above are part of one tag
    let mut inside = 0u32;
    // paired by name: what the file calls the start, and the number it got
    let mut pairs: Vec<(String, u32)> = Vec::new();
    let mut next = 0u32;
    let mut from = 0;
    loop {
        let event = reader.read_event().map_err(|e| wrong(&e))?;
        let to = usize::try_from(reader.buffer_position()).map_err(|e| wrong(&e))?;
        let here = from..to;
        from = to;
        let (e, empty) = match event {
            Event::Text(t) if inside == 0 => {
                text.push_str(&spaces(&t.xml10_content(), preserve));
                continue;
            }
            Event::CData(t) if inside == 0 => {
                text.push_str(&spaces(&t.xml10_content(), preserve));
                continue;
            }
            Event::GeneralRef(r) if inside == 0 => {
                if let Some(s) = reference(&r) {
                    text.push_str(&s);
                } else {
                    next += 1;
                    text.push_numbered(TagKind::Literal, &code[here], next);
                }
                continue;
            }
            Event::Start(e) => (e, false),
            Event::Empty(e) => (e, true),
            Event::End(_) => {
                match within.pop() {
                    Some(Within {
                        what: What::Pair(n),
                        ..
                    }) => text.push_numbered(TagKind::Close, &code[here], n),
                    Some(Within {
                        start,
                        what: What::Whole(kind, n),
                    }) => {
                        inside -= 1;
                        text.push_numbered(kind, &code[start..here.end], n);
                    }
                    Some(Within {
                        what: What::Segment(mid, start),
                        ..
                    }) => segments.push((mid, start..text.chars().len())),
                    _ => {}
                }
                continue;
            }
            Event::Eof => break,
            _ => continue,
        };
        let what = if inside > 0 {
            What::Nothing
        } else {
            // XLIFF 2 says at the end which start it is the end of
            let id = attribute(&e, "rid")
                .or_else(|| attribute(&e, "startRef"))
                .or_else(|| attribute(&e, "id"))
                .unwrap_or_default();
            let mtype = attribute(&e, "mtype");
            let mut new = || {
                next += 1;
                next
            };
            let started = |pairs: &mut Vec<(String, u32)>, name: &str| {
                let at = pairs
                    .iter()
                    .rposition(|(n, _)| *n == format!("{name} {id}"))?;
                Some(pairs.remove(at).1)
            };
            match (e.local_name().as_ref(), mtype.as_deref()) {
                ("bpt" | "bx", _) => {
                    let n = new();
                    let name = if e.local_name().as_ref() == "bx" {
                        "bx"
                    } else {
                        "bpt"
                    };
                    pairs.push((format!("{name} {id}"), n));
                    What::Whole(TagKind::Open, n)
                }
                ("ept", _) => match started(&mut pairs, "bpt") {
                    Some(n) => What::Whole(TagKind::Close, n),
                    None => What::Whole(TagKind::End, new()),
                },
                ("ex", _) => match started(&mut pairs, "bx") {
                    Some(n) => What::Whole(TagKind::Close, n),
                    None => What::Whole(TagKind::End, new()),
                },
                ("sc", _) => {
                    let n = new();
                    pairs.push((format!("sc {id}"), n));
                    What::Whole(TagKind::Open, n)
                }
                ("ec", _) => match started(&mut pairs, "sc") {
                    Some(n) => What::Whole(TagKind::Close, n),
                    None => What::Whole(TagKind::End, new()),
                },
                ("mrk", _) if attribute(&e, "translate").as_deref() == Some("no") => {
                    What::Whole(TagKind::Alone, new())
                }
                ("it", _) => {
                    let end = matches!(attribute(&e, "pos").as_deref(), Some("close" | "end"));
                    What::Whole(if end { TagKind::End } else { TagKind::Begin }, new())
                }
                ("x" | "ph", _) | ("mrk", Some("protected" | "x-protected")) => {
                    What::Whole(TagKind::Alone, new())
                }
                ("mrk", Some("seg")) => {
                    What::Segment(attribute(&e, "mid").unwrap_or_default(), text.chars().len())
                }
                _ if empty => What::Whole(TagKind::Alone, new()),
                _ => What::Pair(new()),
            }
        };
        if empty {
            match what {
                What::Whole(kind, n) => text.push_numbered(kind, &code[here], n),
                What::Segment(mid, start) => segments.push((mid, start..start)),
                What::Pair(_) | What::Nothing => {}
            }
            continue;
        }
        match &what {
            What::Whole(..) => inside += 1,
            What::Pair(n) => text.push_numbered(TagKind::Open, &code[here.clone()], *n),
            _ => {}
        }
        within.push(Within {
            start: here.start,
            what,
        });
    }
    let text = unpaired(text, &pairs);
    // the places of the segments are in the text as it was before it is made normal, so that is done to each part
    let mut out = Text::default();
    let mut at = 0;
    segments.sort_by_key(|(_, r): &(String, Range<usize>)| r.start);
    for (_, range) in &mut segments {
        out.push_text(&text.slice(at..range.start).composed());
        at = range.end;
        let start = out.chars().len();
        out.push_text(&text.slice(range.clone()).composed());
        *range = start..out.chars().len();
    }
    out.push_text(&text.slice(at..text.chars().len()).composed());
    Ok(Inline {
        text: out,
        segments,
    })
}

/// Opening tags whose end is not in the text become [`TagKind::Begin`].
fn unpaired(text: Text, pairs: &[(String, u32)]) -> Text {
    if pairs.is_empty() {
        return text;
    }
    let mut out = Text::default();
    for piece in text.pieces() {
        match piece {
            Piece::Chars(s) => out.push_str(s),
            Piece::Tag(t)
                if t.kind == TagKind::Open && pairs.iter().any(|(_, n)| *n == t.number) =>
            {
                out.push_numbered(TagKind::Begin, &t.code, t.number);
            }
            Piece::Tag(t) => out.push_numbered(t.kind, &t.code, t.number),
        }
    }
    out
}

/// A text on lines of its own, without those lines' ends and the space before it.
fn unfolded(code: &str) -> &str {
    let start = code.trim_start();
    let code = match code[..code.len() - start.len()].contains('\n') {
        true => start,
        false => code,
    };
    let end = code.trim_end();
    if code[end.len()..].contains('\n') {
        end
    } else {
        code
    }
}

/// White space as the file means it: one space for any run of it, unless `xml:space="preserve"`.
fn spaces(s: &str, preserve: bool) -> String {
    if preserve || !s.contains([' ', '\t', '\n', '\r']) {
        return s.to_owned();
    }
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        let c = if matches!(c, '\t' | '\n' | '\r') {
            ' '
        } else {
            c
        };
        if c != ' ' || !out.ends_with(' ') {
            out.push(c);
        }
    }
    out
}

/// Whether the file is XLIFF 2.
fn is_two(text: &str) -> bool {
    let start = text.find("<xliff").or_else(|| text.find(":xliff"));
    let tag = start.map(|at| text[at..].split('>').next().unwrap_or_default());
    tag.and_then(|t| attribute_place(t, "version").map(|r| t[r].trim_start().starts_with('2')))
        .unwrap_or_default()
}

pub(super) fn read(bytes: &[u8]) -> Result<Contents> {
    let file = xml::decode(bytes)?;
    if is_two(&file.text) {
        return super::xliff2::read(&file);
    }
    let scan = scan(bytes)?;
    let of =
        |get: fn(&FilePlace) -> &Option<Language>| scan.files.iter().find_map(|f| get(f).clone());
    Ok(Contents {
        source_language: of(|f| &f.source),
        target_language: of(|f| &f.target),
        units: scan.units.into_iter().map(|(u, _)| u).collect(),
    })
}

/// A text as the file writes it.
pub(super) fn code_of(text: &Text, file: &Decoded) -> String {
    let mut out = String::new();
    for piece in text.pieces() {
        match piece {
            Piece::Tag(t)
                if !t.kind.is_text() || (t.kind == TagKind::Literal && is_entity(&t.code)) =>
            {
                out.push_str(&t.code);
            }
            Piece::Tag(t) => escape(&t.code, |c| file.has(c), &mut out),
            Piece::Chars(s) => escape(s, |c| file.has(c), &mut out),
        }
    }
    out
}

fn is_entity(code: &str) -> bool {
    code.starts_with('&') && code.ends_with(';')
}

fn content(unit: &Unit, place: &Place, change: &Change, file: &Decoded) -> String {
    if unit.parts.is_empty() {
        let text = change.parts.first().and_then(Option::as_ref);
        return text.map(|t| code_of(t, file)).unwrap_or_default();
    }
    let mut out = String::new();
    let mut at = 0;
    for (i, part) in unit.parts.iter().enumerate() {
        out.push_str(&code_of(&unit.source.slice(at..part.source.start), file));
        at = part.source.end;
        out.push('<');
        out.push_str(&place.prefix);
        out.push_str("mrk mtype=\"seg\" mid=\"");
        let mid = place.mids.get(i).map(String::as_str).unwrap_or_default();
        escape(&mid.replace('"', "'"), |c| file.has(c), &mut out);
        out.push_str("\">");
        if let Some(Some(text)) = change.parts.get(i) {
            out.push_str(&code_of(text, file));
        }
        out.push_str("</");
        out.push_str(&place.prefix);
        out.push_str("mrk>");
    }
    out.push_str(&code_of(
        &unit.source.slice(at..unit.source.chars().len()),
        file,
    ));
    out
}

/// The translations the file has, as a [`Change`] gives them.
fn was(unit: &Unit) -> Vec<Option<Text>> {
    if unit.parts.is_empty() {
        vec![unit.target.clone()]
    } else {
        unit.parts.iter().map(|p| p.target.clone()).collect()
    }
}

/// What the file calls a translation that is this far, where it says how far they are.
fn state(change: &Change) -> &'static str {
    match (change.complete, change.level) {
        (false, _) => "needs-translation",
        (true, 0 | 1) => "translated",
        (true, _) => "signed-off",
    }
}

pub(super) fn write(bytes: &[u8], target: &Language, changes: &Changes) -> Result<Vec<u8>> {
    let file = xml::decode(bytes)?;
    if is_two(&file.text) {
        return super::xliff2::write(bytes, &file, target, changes);
    }
    let scan = scan(bytes)?;
    let text = scan.file.text.as_str();
    let mut edits: Vec<(Range<usize>, String)> = Vec::new();
    for (unit, place) in &scan.units {
        let foreign = place
            .language
            .as_ref()
            .is_some_and(|l| !l.same_base(target));
        match (changes.get(&unit.key), &place.target) {
            (Some(change), Some(old)) => {
                let mut tag = text[old.open.clone()].to_owned();
                if let Some(r) = attribute_place(&tag, "state") {
                    tag.replace_range(r, state(change));
                }
                if let Some(r) = attribute_place(&tag, "xml:lang").filter(|_| foreign) {
                    tag.replace_range(r, target.code());
                }
                let same = !foreign && was(unit) == change.parts;
                if tag == text[old.open.clone()] && same {
                    continue;
                }
                let new = if same {
                    text[old.inner.clone()].to_owned()
                } else {
                    content(unit, place, change, &scan.file)
                };
                if old.closed {
                    tag.truncate(
                        tag.trim_end_matches('>')
                            .trim_end_matches('/')
                            .trim_end()
                            .len(),
                    );
                    let whole = format!("{tag}>{new}</{}target>", place.prefix);
                    edits.push((old.open.clone(), whole));
                } else {
                    edits.push((old.open.clone(), tag));
                    edits.push((old.inner.clone(), new));
                }
            }
            (Some(change), None) if change.parts.iter().all(Option::is_none) => {}
            (Some(change), None) => {
                let after = place.cut.as_ref().unwrap_or(&place.source).end;
                let new = content(unit, place, change, &scan.file);
                edits.push((
                    after..after,
                    format!(
                        "{}<{p}target>{new}</{p}target>",
                        indent(text, place.source.open.start),
                        p = place.prefix
                    ),
                ));
            }
            // a translation into another language does not stay among the new ones
            (None, Some(old)) if foreign && !old.closed => {
                edits.push((old.inner.clone(), String::new()));
            }
            (None, _) => {}
        }
    }
    if edits.is_empty() {
        return Ok(bytes.to_vec());
    }
    for file in &scan.files {
        let tag = &text[file.open.clone()];
        match attribute_place(tag, "target-language") {
            Some(r) if file.target.as_ref().is_none_or(|l| !l.same_base(target)) => {
                let at = file.open.start;
                edits.push((at + r.start..at + r.end, target.code().to_owned()));
            }
            Some(_) => {}
            None => {
                let end = tag
                    .trim_end_matches('>')
                    .trim_end_matches('/')
                    .trim_end()
                    .len();
                let at = file.open.start + end;
                edits.push((at..at, format!(" target-language=\"{}\"", target.code())));
            }
        }
    }
    scan.file.encode(&edited(text, edits))
}

/// The line end and the space before an element, if it starts a line.
pub(super) fn indent(text: &str, at: usize) -> &str {
    let before = &text[..at];
    let line = before.trim_end_matches([' ', '\t']);
    let start = line.strip_suffix("\r\n").or(line.strip_suffix('\n'));
    start.map_or("", |s| &before[s.len()..])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(units: &str) -> String {
        format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\r\n<xliff version='1.2'>\n<file original='a' \
             source-language='en' target-language='es'><body>\n{units}\n</body></file></xliff>\n"
        )
    }

    fn units(xml: &str) -> Vec<Unit> {
        read(file(xml).as_bytes()).unwrap().units
    }

    fn written(xml: &str, target: &str, change: impl Fn(&Unit) -> Option<Change>) -> String {
        let f = file(xml);
        let changes = units(xml)
            .iter()
            .filter_map(|u| Some((u.key.clone(), change(u)?)))
            .collect();
        String::from_utf8(write(f.as_bytes(), &target.parse().unwrap(), &changes).unwrap()).unwrap()
    }

    /// The source in brackets, tags kept.
    fn marked(unit: &Unit) -> Option<Change> {
        let mark = |t: &Text| {
            let mut out = Text::from("[");
            out.push_text(t);
            out.push_str("]");
            Some(out)
        };
        Some(Change {
            parts: if unit.parts.is_empty() {
                vec![mark(&unit.source)]
            } else {
                unit.parts
                    .iter()
                    .map(|p| mark(&unit.source.slice(p.source.clone())))
                    .collect()
            },
            level: 1,
            ..Change::of(Text::default())
        })
    }

    #[test]
    fn tags_of_every_kind() {
        let u = units(
            "<trans-unit id='1'><source>A <bpt id=\"1\">&lt;b></bpt>b<ept id=\"1\">x</ept> <ph id='2'>{<sub>s</sub>}</ph>\
             <it id='3' pos='open'>i</it><bx id='4'/>c<ex id='4'/> <mrk mtype='protected'>P</mrk> <g id='9'>g</g> \
             &foo;</source></trans-unit>",
        );
        assert_eq!(
            u[0].source.spelled(),
            "A <g1>b</g1> <x2/><b3/><g4>c</g4> <x5/> <g6>g</g6> &foo;"
        );
        assert_eq!(u[0].source.tags()[2].code, "<ph id='2'>{<sub>s</sub>}</ph>");
        // the end is in another unit
        let u = units("<trans-unit id='1'><source><bpt id=\"1\"/>b</source></trans-unit>");
        assert_eq!(u[0].source.spelled(), "<b1/>b");
    }

    #[test]
    fn the_target_is_put_in_and_nothing_else_changes() {
        let xml = "<trans-unit id='1'>\r\n  <source>a <x id='1'/> &#241;&amp;</source>\r\n</trans-unit>\n\
                   <trans-unit id='2'><source>b</source><target state='new'/><note>n</note></trans-unit>\n\
                   <trans-unit id='3' ><source>c</source><target xml:lang='es'>C</target></trans-unit>";
        let out = written(xml, "es-AR", |u| marked(u).filter(|_| u.id != "3"));
        let expected = xml
            .replace(
                "</source>\r\n<",
                "</source>\r\n  <target>[a <x id='1'/> ñ&amp;]</target>\r\n<",
            )
            .replace(
                "<target state='new'/>",
                "<target state='translated'>[b]</target>",
            );
        assert_eq!(out, file(&expected));
    }

    #[test]
    fn what_is_not_to_be_translated_is_left_alone() {
        let u = units(
            "<group translate='no'><trans-unit id='1'><source>a</source></trans-unit>\
             <trans-unit id='2' translate='yes'><source>b</source><alt-trans><source>z</source><target>y</target>\
             </alt-trans></trans-unit></group><trans-unit id='3'><source/></trans-unit>",
        );
        assert_eq!(u.len(), 1);
        assert_eq!((u[0].source.chars(), &u[0].target), ("b", &None));
    }

    #[test]
    fn white_space_as_the_file_means_it() {
        let u = units(
            "<trans-unit id='1'><source>\n  a  b\n c </source></trans-unit>\
             <trans-unit id='2' xml:space='preserve'><source> a  b\r\nc\u{a0}</source></trans-unit>",
        );
        assert_eq!(u[0].source.chars(), "a b c ");
        assert_eq!(u[1].source.chars(), " a  b\nc\u{a0}");
    }

    #[test]
    fn a_target_that_is_only_the_source() {
        let u = units(
            "<trans-unit id='1'><source>a</source><target>a</target></trans-unit>\
             <trans-unit id='2'><source>a</source><target state='final'>a</target></trans-unit>",
        );
        assert_eq!(u[0].target, None);
        assert!(u[1].target.is_some());
    }

    #[test]
    fn segments_the_file_already_cut() {
        let xml = "<trans-unit id='1'><source>A. B.</source><seg-source><g id='1'><mrk mtype='seg' mid='1'>A.</mrk> \
                   <mrk mid='2' mtype='seg'>B.</mrk></g></seg-source><target><g id='1'><mrk mtype='seg' mid='2'>Be.</mrk>\
                   </g></target></trans-unit>";
        let u = units(xml);
        assert_eq!(u[0].parts.len(), 2);
        assert_eq!(u[0].parts[0].target, None);
        assert_eq!(u[0].parts[1].target.as_ref().unwrap().chars(), "Be.");
        let out = written(xml, "es", marked);
        assert!(out.contains(
            "<target><g id='1'><mrk mtype=\"seg\" mid=\"1\">[A.]</mrk> <mrk mtype=\"seg\" mid=\"2\">[B.]</mrk></g></target>"
        ), "{out}");
    }

    #[test]
    fn another_language_than_the_file_had() {
        let xml = "<trans-unit id='1'><source>a</source><target xml:lang='es'>A</target></trans-unit>\
                   <trans-unit id='2'><source>b</source><target>B</target></trans-unit>";
        let out = written(xml, "fr-CA", |u| marked(u).filter(|_| u.id == "1"));
        assert!(out.contains("target-language='fr-CA'"));
        assert!(out.contains("<target xml:lang='fr-CA'>[a]</target>"));
        assert!(out.contains("<source>b</source><target></target>"));
        let bare = file("<trans-unit id='1'><source>a</source></trans-unit>")
            .replace(" target-language='es'", "");
        let changes = Changes::from([("a\u{4}1".to_owned(), marked(&units(xml)[0]).unwrap())]);
        let out = write(bare.as_bytes(), &"fr".parse().unwrap(), &changes).unwrap();
        assert!(
            String::from_utf8(out)
                .unwrap()
                .contains("source-language='en' target-language=\"fr\">")
        );
    }

    #[test]
    fn a_prefix_and_an_old_encoding() {
        let f = "<?xml version='1.0' encoding='ISO-8859-1'?><z:xliff version='1.1' xmlns:z='u'><z:file><z:trans-unit \
                 id='1'><z:source>a</z:source></z:trans-unit></z:file></z:xliff>";
        let u = read(f.as_bytes()).unwrap().units;
        let change = Change {
            parts: vec![Some(Text::from("ñ字"))],
            level: 3,
            ..Change::of(Text::default())
        };
        let changes = Changes::from([(u[0].key.clone(), change)]);
        let out = write(f.as_bytes(), &"zh".parse().unwrap(), &changes).unwrap();
        let tail =
            b"</z:source><z:target>\xF1&#23383;</z:target></z:trans-unit></z:file></z:xliff>";
        assert!(out.ends_with(tail));
    }

    #[test]
    fn files_that_are_something_else() {
        assert_eq!(read(b"<a/>").err().unwrap().key, "xliff.wrong");
        assert!(read(b"<xliff><file></xliff>").is_err());
    }
}
