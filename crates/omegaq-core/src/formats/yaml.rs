// SPDX-License-Identifier: GPL-3.0-or-later
//! YAML: the values that are text. What is written is read once more, so that a translation with a colon or a dash at
//! its start does not change what the file says.

use std::ops::Range;

use saphyr_parser::{Event, Parser, ScalarStyle};

use super::{
    Changes, Note, NoteKind, Options, Unit, edited, encoding::Decoded, fields::replaced, normal,
    unique_keys,
};
use crate::{Error, Result, Text};

/// Mappings and lists one inside another: more than this is not a file for people.
const DEEPEST: usize = 500;

struct Place {
    range: Range<usize>,
    style: ScalarStyle,
    /// It stands between brackets.
    flow: bool,
}

struct Scan {
    file: Decoded,
    units: Vec<(Unit, Place)>,
}

fn wrong(e: &saphyr_parser::ScanError) -> Error {
    Error::new("yaml.wrong", &[&e.marker().line(), &e.info()])
}

/// A mapping or a list being read.
enum Level {
    /// The name read last, whose value comes next.
    Mapping(Option<String>),
    List(usize),
}

fn scan(bytes: &[u8]) -> Result<Scan> {
    let file = Decoded::new(bytes, None)?;
    let text = file.text.as_str();
    // the parser counts characters
    let mut places: Vec<usize> = text.char_indices().map(|(i, _)| i).collect();
    places.push(text.len());
    let place = |i: usize| places.get(i).copied().unwrap_or(text.len());

    let mut levels: Vec<Level> = Vec::new();
    let mut flows: Vec<bool> = Vec::new();
    let mut units: Vec<(Unit, Place)> = Vec::new();
    for event in Parser::new_from_str(text) {
        let (event, span) = event.map_err(|e| wrong(&e))?;
        let range = place(span.start.index())..place(span.end.index());
        let starts = matches!(event, Event::MappingStart(..) | Event::SequenceStart(..));
        let value = starts || matches!(event, Event::Scalar(..) | Event::Alias(_));
        if value && let Some(Level::Mapping(name @ None)) = levels.last_mut() {
            // a name; one that is not plain text gets what it looks like
            *name = Some(match &event {
                Event::Scalar(s, ..) => s.to_string(),
                _ => text[range.clone()].to_owned(),
            });
            if !starts {
                continue;
            }
        }
        match event {
            Event::MappingStart(..) | Event::SequenceStart(..) => {
                if levels.len() >= DEEPEST {
                    return Err(Error::new("yaml.wrong", &[&span.start.line(), &"…"]));
                }
                let open = if matches!(event, Event::MappingStart(..)) {
                    levels.push(Level::Mapping(None));
                    '{'
                } else {
                    levels.push(Level::List(0));
                    '['
                };
                let flow = flows.last().copied().unwrap_or_default();
                flows.push(flow || text[range.start..].starts_with(open));
                continue;
            }
            Event::MappingEnd | Event::SequenceEnd => {
                levels.pop();
                flows.pop();
            }
            Event::Scalar(value, style, _, _) => {
                let range = without_marks(text, range);
                if is_text(&value, style) && !range.is_empty() {
                    units.push((
                        Unit {
                            id: id(&levels),
                            source: Text::from(normal(&value).as_str()),
                            notes: notes(text, &range),
                            ..Unit::default()
                        },
                        Place {
                            range,
                            style,
                            flow: flows.last().copied().unwrap_or_default(),
                        },
                    ));
                }
            }
            Event::Alias(_) => {}
            _ => continue,
        }
        match levels.last_mut() {
            Some(Level::Mapping(name)) => *name = None,
            Some(Level::List(i)) => *i += 1,
            None => {}
        }
    }
    for (unit, _) in &mut units {
        unit.key.clone_from(&unit.id);
    }
    unique_keys(units.iter_mut().map(|(u, _)| &mut u.key));
    Ok(Scan { file, units })
}

/// `menu.items[2]`
fn id(levels: &[Level]) -> String {
    let mut out = String::new();
    for level in levels {
        match level {
            Level::Mapping(name) => {
                if !out.is_empty() {
                    out.push('.');
                }
                out.push_str(name.as_deref().unwrap_or_default());
            }
            Level::List(i) => out.push_str(&format!("[{i}]")),
        }
    }
    out
}

/// Without `&anchor` and `!tag` before it.
fn without_marks(text: &str, range: Range<usize>) -> Range<usize> {
    let mut rest = &text[range.clone()];
    while rest.starts_with(['&', '!']) {
        let end = rest.find(char::is_whitespace).unwrap_or(rest.len());
        rest = rest[end..].trim_start();
    }
    range.end - rest.len()..range.end
}

fn is_text(value: &str, style: ScalarStyle) -> bool {
    let v = value.trim();
    if v.is_empty() {
        return false;
    }
    style != ScalarStyle::Plain || !is_other(v)
}

/// Whether YAML takes it for a number, a yes or a nothing.
fn is_other(v: &str) -> bool {
    let lower = v.to_ascii_lowercase();
    matches!(
        lower.as_str(),
        "true" | "false" | "yes" | "no" | "on" | "off" | "y" | "n" | "null" | "~" | "=" | "<<"
    ) || v.starts_with(|c: char| c.is_ascii_digit() || "+-.".contains(c))
        && v.contains(|c: char| c.is_ascii_digit())
        && v.chars()
            .all(|c| c.is_ascii_hexdigit() || "+-._:xoTZ ".contains(c))
}

/// The comments right above its line, and the one after it.
fn notes(text: &str, range: &Range<usize>) -> Vec<Note> {
    let mut out: Vec<&str> = Vec::new();
    let mut end = text[..range.start].rfind('\n').unwrap_or(0);
    while end > 0 {
        let start = text[..end].rfind('\n').map_or(0, |i| i + 1);
        let Some(comment) = text[start..end].trim().strip_prefix('#') else {
            break;
        };
        out.push(comment.trim());
        end = start.saturating_sub(1);
    }
    out.reverse();
    let rest = text[range.end..].lines().next().unwrap_or_default();
    if rest.starts_with([' ', '\t'])
        && let Some(comment) = rest.trim().strip_prefix('#')
    {
        out.push(comment.trim());
    }
    out.retain(|c| !c.is_empty());
    (!out.is_empty())
        .then(|| Note {
            kind: NoteKind::Developer,
            text: normal(&out.join("\n")),
        })
        .into_iter()
        .collect()
}

/// What a value would be read as, and in which style.
fn read_back(written: &str, flow: bool) -> Option<(String, ScalarStyle)> {
    let document = if flow {
        format!("[{written}]")
    } else {
        format!("k: {written}\nz: z")
    };
    let scalars: Vec<_> = Parser::new_from_str(&document)
        .map(|e| e.ok().map(|(e, _)| e))
        .collect::<Option<Vec<_>>>()?
        .into_iter()
        .filter_map(|e| match e {
            Event::Scalar(s, style, ..) => Some((s.to_string(), style)),
            Event::Alias(_) | Event::MappingStart(..) if flow => {
                Some((String::new(), ScalarStyle::Plain))
            }
            _ => None,
        })
        .collect();
    match (flow, scalars.as_slice()) {
        (true, [one]) => Some(one.clone()),
        (false, [k, value, z, z2]) if k.0 == "k" && z.0 == "z" && z2.0 == "z" => {
            Some(value.clone())
        }
        _ => None,
    }
}

fn put(old: &str, place: &Place, new: &str) -> String {
    let written = match place.style {
        ScalarStyle::Plain => new.to_owned(),
        ScalarStyle::SingleQuoted => format!("'{}'", new.replace('\'', "''")),
        ScalarStyle::DoubleQuoted => return quoted(new),
        ScalarStyle::Literal | ScalarStyle::Folded => {
            return block(old, place, new).unwrap_or_else(|| {
                // it ended with the line
                quoted(new) + if old.ends_with('\n') { "\n" } else { "" }
            });
        }
    };
    let same = !new.contains('\n')
        && read_back(&written, place.flow)
            .is_some_and(|(s, style)| s == new && style == place.style)
        && (place.style != ScalarStyle::Plain || !is_other(new));
    if same { written } else { quoted(new) }
}

fn quoted(new: &str) -> String {
    let mut out = String::with_capacity(new.len() + 2);
    out.push('"');
    for c in new.chars() {
        match c {
            '"' | '\\' => {
                out.push('\\');
                out.push(c);
            }
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            '\r' => out.push_str("\\r"),
            '\u{85}' | '\u{2028}' | '\u{2029}' | '\u{FEFF}' => {
                out.push_str(&format!("\\u{:04X}", u32::from(c)));
            }
            c if c < ' ' || c == '\u{7F}' => out.push_str(&format!("\\x{:02X}", u32::from(c))),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// A text of several lines, as indented as it was; `None` if it cannot be written so.
fn block(old: &str, place: &Place, new: &str) -> Option<String> {
    let (header, body) = old.split_once('\n')?;
    let end = if header.ends_with('\r') { "\r\n" } else { "\n" };
    let first = body.lines().find(|l| !l.trim().is_empty())?;
    let indent = &first[..first.len() - first.trim_start_matches(' ').len()];
    let tail = &body[body.trim_end().len()..];
    let mut out = format!("{header}\n");
    let folded = place.style == ScalarStyle::Folded;
    for (i, line) in new.trim_end_matches('\n').split('\n').enumerate() {
        if i > 0 {
            out.push_str(end);
            if folded && !line.is_empty() {
                out.push_str(end);
            }
        }
        if !line.is_empty() {
            out.push_str(indent);
            out.push_str(line);
        }
    }
    out.push_str(tail);
    let (read, style) = read_back(&out.replace("\r\n", "\n"), false)?;
    let trim = |s: &str| s.trim_end_matches('\n').to_owned();
    (style == place.style && trim(&read) == trim(new)).then_some(out)
}

pub(super) fn read(bytes: &[u8], _: &Options) -> Result<Vec<Unit>> {
    Ok(scan(bytes)?.units.into_iter().map(|(u, _)| u).collect())
}

pub(super) fn write(bytes: &[u8], changes: &Changes) -> Result<Vec<u8>> {
    let scan = scan(bytes)?;
    let text = &scan.file.text;
    let edits = scan
        .units
        .iter()
        .filter_map(|(unit, place)| {
            let new = replaced(unit, changes)?.written();
            let old = &text[place.range.clone()];
            Some((place.range.clone(), put(old, place, &new)))
        })
        .collect();
    scan.file.encode(&edited(text, edits))
}

#[cfg(test)]
mod tests {
    use super::super::{Format, tests::fill};
    use super::*;

    const FILE: &str = "# about it\n# all\na: &x one two # c\nb: !t 'it''s'\nc: \"x\\ny\"\nd: |\n  l1\n    l2\n\n  l3\n\n\
                        e: >-\n  f1\n  f2\n\n  g\nf:\n- - p1\n    p2\n  - q\n- k: v\n  m: *x\nñ: [yes, uno, {a: dos}]\n\
                        n: 3\no: 1.5\np: true\nq: ''\n";

    #[test]
    fn values_that_are_text() {
        let units = read(FILE.as_bytes(), &Options::default()).unwrap();
        let seen: Vec<_> = units
            .iter()
            .map(|u| (u.id.as_str(), u.source.chars()))
            .collect();
        assert_eq!(
            seen,
            [
                ("a", "one two"),
                ("b", "it's"),
                ("c", "x\ny"),
                ("d", "l1\n  l2\n\nl3\n"),
                ("e", "f1 f2\ng"),
                ("f[0][0]", "p1 p2"),
                ("f[0][1]", "q"),
                ("f[1].k", "v"),
                ("ñ[1]", "uno"),
                ("ñ[2].a", "dos"),
            ]
        );
        assert_eq!(units[0].notes[0].text, "about it\nall\nc");
        assert!(units[1].notes.is_empty());
    }

    #[test]
    fn a_translation_does_not_change_what_the_file_says() {
        let to = [
            "- a: b",
            "'x'\n",
            "\"ñ\"",
            "uno\n\ndos",
            "uno\ndos",
            "true",
            "# x",
            "12",
            "a, b",
            "c]",
        ];
        let out = fill(Format::Yaml, FILE.as_bytes(), &to);
        let text = String::from_utf8(out.clone()).unwrap();
        assert!(text.contains("a: &x \"- a: b\" # c\n"), "{text}");
        assert!(text.contains("d: |\n  uno\n\n  dos\n\ne: >-\n  uno\n\n  dos\nf:"));
        assert!(text.contains("[yes, \"a, b\", {a: \"c]\"}]"));
        let again = read(&out, &Options::default()).unwrap();
        let texts: Vec<_> = again.iter().map(|u| u.source.chars().trim_end()).collect();
        let to: Vec<_> = to.iter().map(|t| t.trim_end()).collect();
        assert_eq!(texts, to);
        assert_eq!(
            read(b"a: [b", &Options::default()).unwrap_err().key,
            "yaml.wrong"
        );
    }
}
