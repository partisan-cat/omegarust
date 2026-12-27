// SPDX-License-Identifier: GPL-3.0-or-later
//! memoQ's bilingual files, `.mqxliff` and `.mqxlz`: XLIFF with memoQ's own names in it.
//!
//! memoQ's segments stay as they are, with their status. Only rows whose translation or confirmation changed are
//! written. Rows that memoQ has locked are left out. The rules come from OmegaQ's Java version (`MqxliffDocument`).

use std::{collections::HashMap, ops::Range};

use super::{
    Change, Changes, Contents, Note, NoteKind, Unit, edited,
    encoding::Decoded,
    inline::{Sound, for_each_tag, sound},
    normal, package,
    package::Package,
    stamp, unique_keys,
    xml::{self, Token, Tokens, escape, escape_attribute, local, unescaped, value},
};
use crate::{Error, Language, Result, TagKind, Text};

/// The part of an `.mqxlz` that is the document.
const DOCUMENT: &str = "document.mqxliff";
/// What memoQ calls a row that nobody, the translator, and each reviewer has confirmed.
const STATUS: [&str; 4] = [
    "PartiallyEdited",
    "ManuallyConfirmed",
    "Reviewer1Confirmed",
    "Proofread",
];
/// The same people in the names of its attributes, and memoQ's number for them.
const PEOPLE: [(&str, &str); 3] = [
    ("translator", "1000"),
    ("reviewer1", "2000"),
    ("reviewer2", "3000"),
];

/// Whether an XLIFF file is memoQ's.
pub(super) fn looks_like(start: &str) -> bool {
    start.contains("\"MQXliff\"")
}

#[derive(Default)]
struct Place {
    /// The opening tag of the row.
    open: Range<usize>,
    /// The inside of the target, or where one can go.
    target: Option<Range<usize>>,
    /// `<target/>`
    closed: bool,
    after_source: usize,
    /// Each tag of the source and then of the target, as the file has it.
    raw: Vec<String>,
}

struct Scan {
    file: Decoded,
    /// `mq:`
    prefix: String,
    units: Vec<(Unit, Place)>,
    source: Option<Language>,
    target: Option<Language>,
}

/// The document itself, out of its package if it is in one.
fn document(bytes: &[u8]) -> Result<Option<Vec<u8>>> {
    if !package::looks_like(bytes) {
        return Ok(None);
    }
    let part = Package::open(bytes)?.part(DOCUMENT)?;
    part.map(Some)
        .ok_or_else(|| Error::new("package.part", &[&DOCUMENT]))
}

fn scan(bytes: &[u8]) -> Result<Scan> {
    let file = xml::decode(bytes)?;
    let text = file.text.as_str();
    let prefix = text
        .find("=\"MQXliff\"")
        .and_then(|i| text[..i].rsplit_once("xmlns:"))
        .map_or_else(|| "mq:".to_owned(), |(_, p)| format!("{p}:"));
    let mq = |name: &str| format!("{prefix}{name}");
    let mut out = Scan {
        units: Vec::new(),
        source: None,
        target: None,
        prefix: prefix.clone(),
        file: file.clone(),
    };
    let mut tokens = Tokens::new(text);
    while let Some((token, place)) = tokens.next()? {
        let Token::Start { name, tag, empty } = token else {
            continue;
        };
        match local(name) {
            "file" => {
                let of = |n| value(tag, n).and_then(|l| l.parse().ok());
                out.source = out.source.or_else(|| of("source-language"));
                out.target = out.target.or_else(|| of("target-language"));
            }
            "trans-unit" if !empty => {
                let of = |n: &str| value(tag, &mq(n));
                let locked = of("locked").is_some_and(|l| l == "locked")
                    || value(tag, "translate").is_some_and(|t| t == "no");
                let level = of("status")
                    .and_then(|s| STATUS.iter().position(|x| *x == s))
                    .unwrap_or_default();
                let by = PEOPLE[..level]
                    .iter()
                    .rev()
                    .find_map(|(p, _)| of(&format!("{p}commitusername")))
                    .filter(|by| !by.is_empty());
                let mut unit = Unit {
                    key: value(tag, "id").unwrap_or_default(),
                    max_length: of("maxlengthchars").and_then(|m| m.parse().ok()),
                    level: u8::try_from(level).unwrap_or_default(),
                    by: by.map_or_else(|| "memoQ".to_owned(), |by| format!("memoQ: {by}")),
                    whole: true,
                    ..Unit::default()
                };
                let mut at = Place {
                    open: place,
                    ..Place::default()
                };
                row(text, &mut tokens, &prefix, &mut unit, &mut at)?;
                if unit.id.is_empty() {
                    unit.id.clone_from(&unit.key);
                }
                if !locked && !unit.source.is_blank() {
                    out.units.push((unit, at));
                }
            }
            _ => {}
        }
    }
    unique_keys(out.units.iter_mut().map(|(u, _)| &mut u.key));
    Ok(out)
}

/// What is in a `<trans-unit>`, up to its end.
fn row(
    text: &str,
    tokens: &mut Tokens<'_>,
    prefix: &str,
    unit: &mut Unit,
    at: &mut Place,
) -> Result<()> {
    let mut comments: Vec<String> = Vec::new();
    let mut target_raw = Vec::new();
    while let Some((token, place)) = tokens.next()? {
        let (name, tag, empty) = match token {
            Token::End { .. } => break,
            Token::Start { name, tag, empty } => (name, tag, empty),
            _ => continue,
        };
        let own = name.starts_with(prefix);
        match local(name) {
            "target" if empty => {
                at.target = Some(place);
                at.closed = true;
            }
            _ if empty => {}
            "source" if !own => {
                let (source, raw, end) = inline(text, tokens, place.end)?;
                unit.source = source;
                at.raw = raw;
                at.after_source = end.end;
            }
            "target" if !own => {
                let (target, raw, end) = inline(text, tokens, place.end)?;
                at.target = Some(place.end..end.start);
                target_raw = raw;
                unit.target = (!target.is_empty()).then_some(target);
            }
            "note" if !own => comments.push(characters(tokens)?),
            "context-group" if !own => {
                while let Some((token, _)) = tokens.next()? {
                    match token {
                        Token::End { .. } => break,
                        Token::Start {
                            tag, empty: false, ..
                        } => {
                            let what = value(tag, "context-type").unwrap_or_default();
                            let is = characters(tokens)?;
                            match what.as_str() {
                                "x-mmq-context" => unit.id = is,
                                "x-mmq-structural-context" => unit.context = is,
                                _ => {}
                            }
                        }
                        _ => {}
                    }
                }
            }
            "comments" if own => {
                while let Some((token, _)) = tokens.next()? {
                    match token {
                        Token::End { .. } => break,
                        Token::Start {
                            tag, empty: false, ..
                        } => {
                            let deleted = value(tag, "deleted").is_some_and(|d| d == "true");
                            let comment = characters(tokens)?;
                            if !deleted {
                                comments.push(comment);
                            }
                        }
                        _ => {}
                    }
                }
            }
            // history, matches: texts of other times
            _ => drop(characters(tokens)?),
        }
        let _ = tag;
    }
    unit.target = unit.target.take().map(|t| t.numbered_like(&unit.source));
    at.raw.append(&mut target_raw);
    let mut seen: Vec<String> = Vec::new();
    for c in comments {
        let c = normal(c.trim());
        if !c.is_empty() && !seen.contains(&c) {
            seen.push(c);
        }
    }
    unit.notes = (!seen.is_empty())
        .then(|| Note {
            kind: NoteKind::Developer,
            text: seen.join("\n"),
        })
        .into_iter()
        .collect();
    Ok(())
}

/// All characters in an element, whose opening tag was read.
pub(super) fn characters(tokens: &mut Tokens<'_>) -> Result<String> {
    let mut out = String::new();
    let mut depth = 1;
    while depth > 0
        && let Some((token, _)) = tokens.next()?
    {
        match token {
            Token::Start { empty: false, .. } => depth += 1,
            Token::End { .. } => depth -= 1,
            Token::Text { text, .. } => out.push_str(&text),
            _ => {}
        }
    }
    Ok(out)
}

/// A `<source>` or `<target>`: its text, its tags as the file has them, and the place of its closing tag.
fn inline(
    file: &str,
    tokens: &mut Tokens<'_>,
    start: usize,
) -> Result<(Text, Vec<String>, Range<usize>)> {
    let mut text = Text::default();
    let mut raw: Vec<String> = Vec::new();
    let mut chars = String::new();
    // the elements that are open: a pair of tags with its number, or a change that is only marked
    let mut open: Vec<Option<u32>> = Vec::new();
    let mut pairs: HashMap<String, u32> = HashMap::new();
    let mut next = 0;
    let mut end = start..start;
    while let Some((token, place)) = tokens.next()? {
        end = place.clone();
        let (name, tag, empty) = match token {
            Token::Text { text, .. } => {
                chars.push_str(&text);
                continue;
            }
            Token::End { .. } => {
                match open.pop() {
                    Some(Some(n)) => {
                        text.push_str(&normal(&std::mem::take(&mut chars)));
                        text.push_numbered(TagKind::Close, "</g>", n);
                        raw.push(file[place].to_owned());
                    }
                    Some(None) => {}
                    None => break,
                }
                continue;
            }
            Token::Start { name, tag, empty } => (local(name), tag, empty),
            _ => continue,
        };
        if name == "mrk" {
            // a tracked change: what was deleted is not in the text
            let kind = tag.contains("x-mq-tc") && tag.contains("tctype=\"del\"");
            if kind && !empty {
                characters(tokens)?;
            } else if !empty {
                open.push(None);
            }
            continue;
        }
        text.push_str(&normal(&std::mem::take(&mut chars)));
        let id = value(tag, "rid")
            .or_else(|| value(tag, "id"))
            .unwrap_or_default();
        if name == "g" && !empty {
            next += 1;
            text.push_numbered(TagKind::Open, "<g>", next);
            raw.push(file[place].to_owned());
            open.push(Some(next));
            continue;
        }
        let mut code = String::new();
        let mut to = place.end;
        if !empty {
            let mut depth = 1;
            while depth > 0
                && let Some((token, at)) = tokens.next()?
            {
                match token {
                    Token::Start { empty: false, .. } => depth += 1,
                    Token::End { .. } => depth -= 1,
                    Token::Text { text, .. } => code.push_str(&text),
                    _ => {}
                }
                to = at.end;
            }
        }
        let code = shown(&code, name);
        let (kind, number) = match name {
            "bpt" => {
                next += 1;
                pairs.insert(id, next);
                (TagKind::Open, next)
            }
            "ept" => match pairs.remove(&id) {
                Some(n) => (TagKind::Close, n),
                None => {
                    next += 1;
                    (TagKind::End, next)
                }
            },
            _ => {
                next += 1;
                (TagKind::Alone, next)
            }
        };
        text.push_numbered(kind, &code, number);
        raw.push(file[place.start..to].to_owned());
    }
    text.push_str(&normal(&chars));
    let raw = for_each_tag(&text, raw);
    Ok((halves(text), raw, end))
}

/// An opening tag whose other half is not there stands alone.
pub(super) fn halves(text: Text) -> Text {
    let mut tags = text.tags().to_vec();
    for i in 0..tags.len() {
        let closed = tags
            .iter()
            .any(|t| t.kind == TagKind::Close && t.number == tags[i].number);
        if tags[i].kind == TagKind::Open && !closed {
            tags[i].kind = TagKind::Begin;
        }
    }
    Text::from_parts(text.chars().to_owned(), tags).unwrap_or(text)
}

/// What memoQ shows for a tag: `<mq:rxt displaytext="{player}" ...>` is `{player}`.
fn shown(code: &str, element: &str) -> String {
    let code = code.trim();
    let of = |name: &str| {
        let from = code.find(&format!("{name}=\""))? + name.len() + 2;
        let end = code[from..].find('"')?;
        Some(unescaped(&code[from..from + end]))
    };
    // what the value has is escaped once more
    if let Some(t) = of("displaytext").filter(|t| !t.is_empty()) {
        return unescaped(&t);
    }
    if code.starts_with("<mq:ch") {
        return match of("val").as_deref() {
            Some("\n" | "\r\n") => "\u{21B5}".to_owned(),
            Some("\t") => "\u{21E5}".to_owned(),
            Some(s) if s.chars().count() == 1 => s
                .chars()
                .map(|c| format!("U+{:04X}", u32::from(c)))
                .collect(),
            _ => element.to_owned(),
        };
    }
    if code.is_empty() {
        element.to_owned()
    } else {
        code.to_owned()
    }
}

pub(super) fn read(bytes: &[u8]) -> Result<Contents> {
    let inner = document(bytes)?;
    let scan = scan(inner.as_deref().unwrap_or(bytes))?;
    Ok(Contents {
        units: scan.units.into_iter().map(|(u, _)| u).collect(),
        source_language: scan.source,
        target_language: scan.target,
    })
}

/// Puts an attribute in a tag, or another value for it.
pub(super) fn set(tag: &mut String, name: &str, new: &str) {
    if let Some(r) = xml::attribute_place(tag, name) {
        let quote = tag[..r.start].chars().next_back().unwrap_or('"');
        tag.replace_range(r, &escape_attribute(new, quote, |_| true));
        return;
    }
    let end = tag.trim_end_matches(['>', '/']).trim_end().len();
    tag.insert_str(
        end,
        &format!(" {name}=\"{}\"", escape_attribute(new, '"', |_| true)),
    );
}

/// Whether a change is one: another text, or another confirmation.
pub(super) fn differs(unit: &Unit, change: &Change) -> (bool, bool) {
    let new = change.parts.first().and_then(Option::as_ref);
    let old = unit.target.as_ref();
    let text = new.map(Text::written).unwrap_or_default()
        != old.map(Text::written).unwrap_or_default()
        || new.map(Text::tags) != old.map(Text::tags) && new.is_some();
    (text, change.level != unit.level)
}

pub(super) fn write(bytes: &[u8], changes: &Changes) -> Result<Vec<u8>> {
    let inner = document(bytes)?;
    let scan = scan(inner.as_deref().unwrap_or(bytes))?;
    let text = scan.file.text.as_str();
    let now = stamp();
    let mut edits: Vec<(Range<usize>, String)> = Vec::new();
    for (unit, place) in &scan.units {
        let Some(change) = changes.get(&unit.key) else {
            continue;
        };
        let (new_text, new_level) = differs(unit, change);
        if !new_text && !new_level {
            continue;
        }
        let new = change.parts.first().and_then(Option::as_ref);
        let empty = new.is_none_or(Text::is_empty);
        let level = usize::from(change.level.min(3));
        let mut tag = text[place.open.clone()].to_owned();
        let mut put = |name: &str, new: &str| set(&mut tag, &format!("{}{name}", scan.prefix), new);
        put("status", if empty { "NotStarted" } else { STATUS[level] });
        put("lastchangedtimestamp", &now);
        let by = change.by.as_str();
        if !by.is_empty() {
            put("lastchanginguser", by);
        }
        if !empty && level > 0 {
            let (person, role) = PEOPLE[level - 1];
            if level == 3 {
                put("segmentproofread", "segmentproofread");
            }
            put("lastmodifrole", role);
            put(&format!("{person}committimestamp"), &now);
            if !by.is_empty() {
                put(&format!("{person}commitusername"), by);
            }
        }
        edits.push((place.open.clone(), tag));
        if new_text {
            let mut known = unit.source.tags().to_vec();
            known.extend(unit.target.iter().flat_map(|t| t.tags().iter().cloned()));
            let mut out = String::new();
            for piece in new
                .map(|t| sound(t, &known, false, None))
                .unwrap_or_default()
            {
                match piece {
                    Sound::Chars(s) | Sound::Literal(s) => {
                        escape(&s, |c| scan.file.has(c), &mut out);
                    }
                    Sound::Tag(i) | Sound::Changed(i, _) => out.push_str(&place.raw[i]),
                    Sound::Face(..) => {}
                }
            }
            let element = format!("<target xml:space=\"preserve\">{out}</target>");
            edits.push(match &place.target {
                Some(at) if place.closed => (at.clone(), element),
                Some(at) => (at.clone(), out),
                None => (place.after_source..place.after_source, element),
            });
        }
    }
    let out = scan.file.encode(&edited(text, edits))?;
    if inner.is_none() {
        return Ok(out);
    }
    package::with_parts(bytes, &HashMap::from([(DOCUMENT.to_owned(), out)]))
}
