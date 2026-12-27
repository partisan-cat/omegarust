// SPDX-License-Identifier: GPL-3.0-or-later
//! The bilingual files of Phrase TMS (Memsource), `.mxliff`: XLIFF whose tags are in the text, as `{1}` or `{b>`.
//!
//! Only segments whose translation or confirmation changed are written, and locked ones are left out. The rules come from
//! OmegaQ's Java version (`MxliffDocument`).

use std::{collections::HashMap, ops::Range, sync::LazyLock};

use super::{
    Changes, Contents, Note, NoteKind, Unit, edited,
    encoding::Decoded,
    fields::limit,
    inline::{Sound, for_each_tag, sound},
    memoq::{characters, differs, halves, set},
    normal, unique_keys,
    xml::{self, Token, Tokens, escape, local, value},
};
use crate::{Language, Result, TagKind, Text};

const NAMESPACE: &str = "http://www.memsource.com/mxlf/2.0";

pub(super) fn looks_like(start: &str) -> bool {
    start.contains(NAMESPACE)
}

/// `\{`, `{1}`, `{1>` and `<1}`. Bold and its like have letters: `{b>`.
#[expect(clippy::unwrap_used, reason = "tested below")]
static TAG: LazyLock<regex::Regex> = LazyLock::new(|| {
    regex::Regex::new(r"\\([{}])|\{([0-9]+)\}|\{([0-9]+|b|i|u|sup|sub)>|<([0-9]+|b|i|u|sup|sub)\}")
        .unwrap()
});

#[derive(Default)]
struct Place {
    open: Range<usize>,
    target: Option<Range<usize>>,
    closed: bool,
    after_source: usize,
    /// Each tag of the source and then of the target, as the file has it.
    raw: Vec<String>,
}

struct Scan {
    file: Decoded,
    /// `m:`
    prefix: String,
    /// The step of the work that the file is for: 1 the translation, 2 the first review...
    step: u8,
    units: Vec<(Unit, Place)>,
    source: Option<Language>,
    target: Option<Language>,
}

/// What a tag stands for: alone, its start, its end.
type Meaning = HashMap<String, [String; 3]>;

fn scan(bytes: &[u8]) -> Result<Scan> {
    let file = xml::decode(bytes)?;
    let text = file.text.as_str();
    let prefix = text
        .find(&format!("=\"{NAMESPACE}\""))
        .and_then(|i| text[..i].rsplit_once("xmlns:"))
        .map_or_else(|| "m:".to_owned(), |(_, p)| format!("{p}:"));
    let mut out = Scan {
        file: file.clone(),
        prefix: prefix.clone(),
        step: 1,
        units: Vec::new(),
        source: None,
        target: None,
    };
    let mut tokens = Tokens::new(text);
    let mut stack: Vec<&str> = Vec::new();
    // what the group says of its segments
    let mut group = Unit::default();
    let mut first_of_group = 0;
    while let Some((token, place)) = tokens.next()? {
        let (name, tag, empty) = match token {
            Token::Start { name, tag, empty } => (name, tag, empty),
            Token::End { name } => {
                stack.pop();
                if local(name) == "group" {
                    for (unit, _) in &mut out.units[first_of_group..] {
                        if unit.id.is_empty() {
                            unit.id.clone_from(&group.id);
                            unit.notes.clone_from(&group.notes);
                            unit.max_length = group.max_length;
                        }
                    }
                    first_of_group = out.units.len();
                    group = Unit::default();
                }
                continue;
            }
            _ => continue,
        };
        match local(name) {
            "xliff" => {
                out.step = value(tag, &format!("{prefix}level"))
                    .and_then(|l| l.trim().parse().ok())
                    .unwrap_or(1)
                    .clamp(1, 3);
            }
            "file" => {
                let of = |n| value(tag, n).and_then(|l| l.parse().ok());
                out.source = out.source.or_else(|| of("source-language"));
                out.target = out.target.or_else(|| of("target-language"));
            }
            "context" if !empty => {
                let what = value(tag, "context-type").unwrap_or_default();
                let is = characters(&mut tokens)?;
                match what.as_str() {
                    "x-key" if group.id.is_empty() => group.id = is,
                    "x-key-note" if !is.trim().is_empty() => group.notes.push(Note {
                        kind: NoteKind::Developer,
                        text: normal(is.trim()),
                    }),
                    "x-max-len" => group.max_length = limit(&is),
                    _ => {}
                }
                continue;
            }
            "trans-unit" if !empty => {
                let mut at = Place {
                    open: place,
                    ..Place::default()
                };
                let mut unit = Unit {
                    key: value(tag, "id").unwrap_or_default(),
                    level: value(tag, &format!("{prefix}confirmed"))
                        .and_then(|c| c.trim().parse().ok())
                        .unwrap_or(0)
                        .min(3),
                    by: "Phrase".to_owned(),
                    whole: true,
                    ..Unit::default()
                };
                let locked =
                    value(tag, &format!("{prefix}locked")).is_some_and(|l| l.trim() == "true");
                segment(&mut tokens, &prefix, &mut unit, &mut at)?;
                if !locked && !unit.source.is_blank() {
                    out.units.push((unit, at));
                }
                continue;
            }
            _ => {}
        }
        if !empty {
            stack.push(name);
        }
    }
    for (unit, _) in &mut out.units {
        if unit.id.is_empty() {
            unit.id.clone_from(&unit.key);
        }
    }
    unique_keys(out.units.iter_mut().map(|(u, _)| &mut u.key));
    Ok(out)
}

fn segment(tokens: &mut Tokens<'_>, prefix: &str, unit: &mut Unit, at: &mut Place) -> Result<()> {
    let (mut source, mut target) = (String::new(), String::new());
    let mut meaning = Meaning::new();
    while let Some((token, place)) = tokens.next()? {
        let (name, empty) = match token {
            Token::End { .. } => break,
            Token::Start { name, empty, .. } => (name, empty),
            _ => continue,
        };
        match local(name) {
            "target" if empty => {
                at.target = Some(place);
                at.closed = true;
            }
            _ if empty => {}
            "source" | "target" => {
                let start = place.end;
                let mut end = place.clone();
                let mut chars = String::new();
                while let Some((token, place)) = tokens.next()? {
                    match token {
                        Token::Text { text, .. } => chars.push_str(&text),
                        Token::Start { empty: false, .. } => drop(characters(tokens)?),
                        Token::End { .. } => {
                            end = place;
                            break;
                        }
                        _ => {}
                    }
                }
                if local(name) == "source" {
                    source = chars;
                    at.after_source = end.end;
                } else {
                    target = chars;
                    at.target = Some(start..end.start);
                }
            }
            "tunit-metadata" if name.starts_with(prefix) => marks(tokens, &mut meaning)?,
            _ => drop(characters(tokens)?),
        }
    }
    let (text, mut raw) = read_text(&source, &meaning);
    unit.source = text;
    at.raw.append(&mut raw);
    let (text, mut raw) = read_text(&target, &meaning);
    at.raw.append(&mut raw);
    unit.target = (!text.is_empty()).then(|| text.numbered_like(&unit.source));
    Ok(())
}

/// `<m:mark id="1">` and what it stands for.
fn marks(tokens: &mut Tokens<'_>, meaning: &mut Meaning) -> Result<()> {
    while let Some((token, _)) = tokens.next()? {
        match token {
            Token::End { .. } => break,
            Token::Start {
                tag, empty: false, ..
            } => {
                let id = value(tag, "id").unwrap_or_default();
                let mut is: [String; 3] = Default::default();
                while let Some((token, _)) = tokens.next()? {
                    match token {
                        Token::End { .. } => break,
                        Token::Start {
                            name, empty: false, ..
                        } => {
                            let text = characters(tokens)?;
                            match local(name) {
                                "content" => is[0] = text,
                                "open-mark-content" => is[1] = text,
                                "close-mark-content" => is[2] = text,
                                _ => {}
                            }
                        }
                        _ => {}
                    }
                }
                meaning.insert(id, is);
            }
            _ => {}
        }
    }
    Ok(())
}

fn read_text(s: &str, meaning: &Meaning) -> (Text, Vec<String>) {
    let mut text = Text::default();
    let mut raw = Vec::new();
    let mut plain = String::new();
    let mut at = 0;
    let mut next = 0;
    let mut open: Vec<(&str, u32)> = Vec::new();
    for found in TAG.captures_iter(s) {
        let Some(all) = found.get(0) else {
            continue;
        };
        plain.push_str(&s[at..all.start()]);
        at = all.end();
        if let Some(c) = found.get(1) {
            plain.push_str(c.as_str());
            continue;
        }
        text.push_str(&normal(&std::mem::take(&mut plain)));
        let (which, name) = (2..5)
            .find_map(|i| Some((i - 2, found.get(i)?.as_str())))
            .unwrap_or_default();
        let kind = [TagKind::Alone, TagKind::Open, TagKind::Close][which];
        let number = if kind == TagKind::Close
            && let Some(i) = open.iter().rposition(|(n, _)| *n == name)
        {
            open.remove(i).1
        } else {
            next += 1;
            if kind == TagKind::Open {
                open.push((name, next));
            }
            next
        };
        let code = shown(name, which, meaning.get(name), all.as_str());
        text.push_numbered(kind, &code, number);
        raw.push(all.as_str().to_owned());
    }
    plain.push_str(&s[at..]);
    text.push_str(&normal(&plain));
    let raw = for_each_tag(&text, raw);
    (halves(text), raw)
}

/// What Phrase shows for a tag.
fn shown(name: &str, which: usize, meaning: Option<&[String; 3]>, raw: &str) -> String {
    if !name.starts_with(|c: char| c.is_ascii_digit()) {
        return if which == 2 {
            format!("</{name}>")
        } else {
            format!("<{name}>")
        };
    }
    let Some(meaning) = meaning else {
        return raw.to_owned();
    };
    if !meaning[which].is_empty() {
        return meaning[which].clone();
    }
    let content = &meaning[0];
    if content.is_empty() {
        return raw.to_owned();
    }
    // a pair with only its start: <span font="..."> ends with </span>
    if which == 2 && content.starts_with('<') && content.ends_with('>') {
        return format!("</{}>", xml::tag_name(content));
    }
    content.clone()
}

/// Characters that Phrase would take for a tag.
fn escaped(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut at = 0;
    for found in TAG.find_iter(s) {
        out.push_str(&s[at..found.start()]);
        at = found.end();
        let tag = found.as_str();
        if tag.starts_with('\\') {
            out.push_str(tag);
            continue;
        }
        for c in tag.chars() {
            if matches!(c, '{' | '}') {
                out.push('\\');
            }
            out.push(c);
        }
    }
    out.push_str(&s[at..]);
    out
}

pub(super) fn read(bytes: &[u8]) -> Result<Contents> {
    let scan = scan(bytes)?;
    Ok(Contents {
        units: scan.units.into_iter().map(|(u, _)| u).collect(),
        source_language: scan.source,
        target_language: scan.target,
    })
}

pub(super) fn write(bytes: &[u8], changes: &Changes) -> Result<Vec<u8>> {
    let scan = scan(bytes)?;
    let text = scan.file.text.as_str();
    let now = crate::project::now().to_string();
    let mut edits: Vec<(Range<usize>, String)> = Vec::new();
    for (unit, place) in &scan.units {
        let Some(change) = changes.get(&unit.key) else {
            continue;
        };
        let new = change.parts.first().and_then(Option::as_ref);
        let empty = new.is_none_or(Text::is_empty);
        // never further than the step the file is for
        let level = if empty {
            0
        } else {
            change.level.min(scan.step)
        };
        let (new_text, _) = differs(unit, change);
        if !new_text && level == unit.level {
            continue;
        }
        let mut tag = text[place.open.clone()].to_owned();
        let mut put = |name: &str, new: &str| set(&mut tag, &format!("{}{name}", scan.prefix), new);
        put("confirmed", &level.to_string());
        put("modified-at", &now);
        if new_text {
            put("level-edited", "true");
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
                        escape(&escaped(&s), |c| scan.file.has(c), &mut out);
                    }
                    Sound::Tag(i) | Sound::Changed(i, _) => {
                        escape(&place.raw[i], |c| scan.file.has(c), &mut out)
                    }
                    Sound::Face(..) => {}
                }
            }
            edits.push(match &place.target {
                Some(at) if place.closed => (at.clone(), format!("<target>{out}</target>")),
                Some(at) => (at.clone(), out),
                None => (
                    place.after_source..place.after_source,
                    format!("<target>{out}</target>"),
                ),
            });
        }
    }
    scan.file.encode(&edited(text, edits))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tags_in_the_text() {
        let meaning = Meaning::from([
            (
                "1".to_owned(),
                ["{player}".into(), String::new(), String::new()],
            ),
            (
                "2".to_owned(),
                ["<a href=\"x\">".into(), String::new(), String::new()],
            ),
        ]);
        let s = r"Hi {1}, {2>go<2} {b>now<b} \{1\} {3} \n";
        let (text, raw) = read_text(s, &meaning);
        assert_eq!(
            text.spelled(),
            r"Hi <x1/>, <g2>go</g2> <g3>now</g3> {1} <x4/> \n"
        );
        assert_eq!(raw, ["{1}", "{2>", "<2}", "{b>", "<b}", "{3}"]);
        let codes: Vec<_> = text.tags().iter().map(|t| t.code.as_str()).collect();
        assert_eq!(
            codes,
            ["{player}", "<a href=\"x\">", "</a>", "<b>", "</b>", "{3}"]
        );
        assert_eq!(escaped("{1} {b> <b} {x}"), r"\{1\} \{b> <b\} {x}");
    }
}
