// SPDX-License-Identifier: GPL-3.0-or-later
//! Java properties: `name = text`.
//!
//! The rules come from OmegaT (`ResourceBundleFilter`):
//! Copyright (C) 2000-2006 Keith Godfrey and Maxym Mykhalchuk
//!               2008 Alex Buloichik
//!               2009, 2011 Martin Fleurke, 2013 Enrique Estevez, Didier Briel
//!               2015 Aaron Madlon-Kay, 2022 Hiroshi Miura
//! and OmegaQ's Java version.

use std::{ops::Range, sync::LazyLock};

use super::{
    Changes, Note, NoteKind, Options, Unit, edited, encoding::Decoded, fields::replaced, normal,
    unique_keys,
};
use crate::{Error, Result, Text};

/// A comment with this keeps the next entry from being translated.
const NOT_TO_TRANSLATE: &str = "NOI18N";

#[expect(clippy::unwrap_used, reason = "tested below")]
static PLACEHOLDER: LazyLock<regex::Regex> =
    LazyLock::new(|| regex::Regex::new(r"\{[0-9]+\}").unwrap());

struct Scan {
    file: Decoded,
    /// The units and where their texts are.
    units: Vec<(Unit, Range<usize>)>,
    /// It writes `ñ` as `\u00F1`.
    escapes: bool,
}

pub(super) fn decode(bytes: &[u8], options: &Options) -> Result<Decoded> {
    if let Some(e) = &options.encoding {
        return Decoded::new(bytes, Some(e));
    }
    // before Java 9 they were in ISO 8859-1
    Decoded::new(bytes, None).or_else(|e| Decoded::new(bytes, Some("ISO-8859-1")).map_err(|_| e))
}

fn space(c: char) -> bool {
    matches!(c, ' ' | '\t' | '\u{C}')
}

/// Whether a line ends in a backslash that is not itself escaped: it goes on in the next one.
fn goes_on(line: &str) -> bool {
    (line.len() - line.trim_end_matches('\\').len()) % 2 == 1
}

/// Where the lines are, without their ends.
fn lines(text: &str) -> impl Iterator<Item = Range<usize>> {
    let mut at = 0;
    std::iter::from_fn(move || {
        if at >= text.len() {
            return None;
        }
        let start = at;
        let end = text[at..].find(['\n', '\r']).map_or(text.len(), |e| at + e);
        at = if text[end..].starts_with("\r\n") {
            end + 2
        } else {
            (end + 1).min(text.len())
        };
        Some(start..end)
    })
}

fn scan(bytes: &[u8], options: &Options) -> Result<Scan> {
    let file = decode(bytes, options)?;
    let text = file.text.as_str();
    let escapes = text.is_ascii()
        && text.match_indices("\\u").any(|(i, _)| {
            let code = text.get(i + 2..i + 6);
            code.and_then(|h| u32::from_str_radix(h, 16).ok())
                .is_some_and(|c| c >= 0x80)
        });
    let mut units = Vec::new();
    let mut comments: Vec<&str> = Vec::new();
    let mut skip = false;
    let mut lines = lines(text);
    while let Some(line) = lines.next() {
        let trimmed = text[line.clone()].trim_start_matches(space);
        if trimmed.trim().is_empty() {
            comments.clear();
            continue;
        }
        if trimmed.starts_with(['#', '!']) {
            skip |= trimmed.contains(NOT_TO_TRANSLATE);
            comments.push(trimmed.trim_start_matches(['#', '!']).trim());
            continue;
        }
        let start = line.end - trimmed.len();
        let mut end = line.end;
        while goes_on(&text[start..end]) {
            let Some(next) = lines.next() else {
                break;
            };
            end = next.end;
        }
        let entry = &text[start..end];
        let (key_end, value) = separator(entry);
        let value = start + value..end;
        let raw = &text[value.clone()];
        let key = unescaped(&entry[..key_end], text)?;
        let notes: Vec<&str> = comments.drain(..).filter(|c| !c.is_empty()).collect();
        if std::mem::take(&mut skip) || raw.trim().is_empty() {
            continue;
        }
        let source = Text::from(normal(&unescaped(raw, text)?).as_str());
        let source =
            source.with_literals(|s| PLACEHOLDER.find_iter(s).map(|m| m.range()).collect());
        units.push((
            Unit {
                key: key.clone(),
                id: key,
                source,
                notes: (!notes.is_empty())
                    .then(|| Note {
                        kind: NoteKind::Developer,
                        text: normal(&notes.join("\n")),
                    })
                    .into_iter()
                    .collect(),
                ..Unit::default()
            },
            value,
        ));
    }
    drop(lines);
    unique_keys(units.iter_mut().map(|(u, _)| &mut u.key));
    Ok(Scan {
        units,
        escapes,
        file,
    })
}

/// Where the name ends and the text starts.
fn separator(entry: &str) -> (usize, usize) {
    let mut escaped = false;
    let mut key_end = entry.len();
    for (i, c) in entry.char_indices() {
        if escaped {
            escaped = false;
        } else if c == '\\' {
            escaped = true;
        } else if matches!(c, '=' | ':') || space(c) {
            key_end = i;
            break;
        }
    }
    let rest = entry[key_end..].trim_start_matches(space);
    let rest = rest.strip_prefix(['=', ':']).unwrap_or(rest);
    // the text may start in the next line
    let mut rest = rest.trim_start_matches(space);
    while let Some(next) = rest
        .strip_prefix("\\\r\n")
        .or_else(|| rest.strip_prefix("\\\n"))
        .or_else(|| rest.strip_prefix("\\\r"))
    {
        rest = next.trim_start_matches(space);
    }
    (key_end, entry.len() - rest.len())
}

/// A name or a text without its escapes, and in one line.
fn unescaped(raw: &str, file: &str) -> Result<String> {
    let mut units: Vec<u16> = Vec::new();
    let mut out = String::with_capacity(raw.len());
    let mut chars = raw.chars().peekable();
    let mut put = |c: char, units: &mut Vec<u16>| {
        out.push_str(&String::from_utf16_lossy(units));
        units.clear();
        out.push(c);
    };
    while let Some(c) = chars.next() {
        if c != '\\' {
            put(c, &mut units);
            continue;
        }
        match chars.next() {
            Some('n') => put('\n', &mut units),
            Some('r') => put('\r', &mut units),
            Some('t') => put('\t', &mut units),
            Some('f') => put('\u{C}', &mut units),
            Some('u') => {
                let hex: String = chars.by_ref().take(4).collect();
                let unit = u16::from_str_radix(&hex, 16)
                    .ok()
                    .filter(|_| hex.len() == 4)
                    .ok_or_else(|| {
                        let before = raw.as_ptr() as usize - file.as_ptr() as usize;
                        let line = file[..before.min(file.len())].matches('\n').count() + 1;
                        Error::new("properties.wrong", &[&line, &format!("\\u{hex}")])
                    })?;
                units.push(unit);
            }
            Some(end @ ('\n' | '\r')) => {
                if end == '\r' {
                    chars.next_if_eq(&'\n');
                }
                while chars.next_if(|c| space(*c)).is_some() {}
            }
            Some(c) => put(c, &mut units),
            None => {}
        }
    }
    out.push_str(&String::from_utf16_lossy(&units));
    Ok(out)
}

fn escaped(new: &str, scan: &Scan) -> String {
    let mut out = String::with_capacity(new.len());
    for (i, c) in new.chars().enumerate() {
        match c {
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            // a space at the start would be lost
            ' ' if i == 0 => out.push_str("\\ "),
            c if c < ' ' || !(c.is_ascii() || !scan.escapes && scan.file.has(c)) => {
                for unit in c.encode_utf16(&mut [0; 2]) {
                    out.push_str(&format!("\\u{unit:04X}"));
                }
            }
            c => out.push(c),
        }
    }
    out
}

pub(super) fn read(bytes: &[u8], options: &Options) -> Result<Vec<Unit>> {
    Ok(scan(bytes, options)?
        .units
        .into_iter()
        .map(|(u, _)| u)
        .collect())
}

pub(super) fn write(bytes: &[u8], options: &Options, changes: &Changes) -> Result<Vec<u8>> {
    let scan = scan(bytes, options)?;
    let edits = scan
        .units
        .iter()
        .filter_map(|(unit, place)| {
            let new = replaced(unit, changes)?.written();
            Some((place.clone(), escaped(&new, &scan)))
        })
        .collect();
    scan.file.encode(&edited(&scan.file.text, edits))
}

#[cfg(test)]
mod tests {
    use super::super::tests::fill;
    use super::*;

    #[test]
    fn entries_and_what_is_written() {
        let s = "# Buttons\n! of the menu\nmenu.open = Open {0}\nmenu\\ two:\\u00d1o\\\n    \\u00f1o\\ \n\n# NOI18N\nx=y\n\
                 empty=\nlong \\\n  Two \\\n  lines\\\\\n";
        let units = read(s.as_bytes(), &Options::default()).unwrap();
        let seen: Vec<_> = units
            .iter()
            .map(|u| (u.id.as_str(), u.source.spelled(), u.notes.len()))
            .collect();
        assert_eq!(
            seen,
            [
                ("menu.open", "Open {0}".into(), 1),
                ("menu two", "Ñoño ".into(), 0),
                ("long", "Two lines\\".to_owned(), 0),
            ]
        );
        assert_eq!(units[0].notes[0].text, "Buttons\nof the menu");
        assert_eq!(units[0].source.tags().len(), 1);
        let format = super::super::Format::Properties;
        let out = fill(format, s.as_bytes(), &[" ñ\n{0}", "a", "b\\"]);
        let out = String::from_utf8(out).unwrap();
        assert_eq!(
            out,
            "# Buttons\n! of the menu\nmenu.open = \\ \\u00F1\\n{0}\nmenu\\ two:a\n\n# NOI18N\nx=y\n\
             empty=\nlong \\\n  b\\\\\n"
        );
        let e = read(b"a=b\nc=\\u12x", &Options::default()).unwrap_err();
        assert_eq!((e.key, e.with[0].as_str()), ("properties.wrong", "2"));
    }

    #[test]
    fn old_files_are_in_latin_1() {
        let out = fill(super::super::Format::Properties, b"a=\xF1", &["é字"]);
        assert_eq!(out, b"a=\xE9\\u5B57");
        let out = fill(super::super::Format::Properties, "a=ñ".as_bytes(), &["é字"]);
        assert_eq!(out, "a=é字".as_bytes());
    }
}
