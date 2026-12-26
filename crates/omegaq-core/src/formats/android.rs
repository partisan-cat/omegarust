// SPDX-License-Identifier: GPL-3.0-or-later
//! Android's `strings.xml`: strings, plurals and lists of strings.

use std::ops::Range;

use super::{
    Changes, Note, NoteKind, Unit, edited,
    encoding::Decoded,
    fields::replaced,
    inline::{inside, write_inside},
    normal, po, unique_keys,
    xml::{self, Token, Tokens, cdata, value},
};
use crate::{Result, Text};

/// Whether an XML file is one of Android's: its first element is `<resources>`.
pub(super) fn looks_like(first: &str) -> bool {
    first == "resources"
}

struct Place {
    range: Range<usize>,
    cdata: bool,
}

struct Scan {
    file: Decoded,
    units: Vec<(Unit, Place)>,
}

/// An element that is open.
struct Open {
    name: String,
    /// What its strings are called.
    id: String,
    translate: bool,
    /// How many `<item>` it had.
    items: usize,
}

fn scan(bytes: &[u8]) -> Result<Scan> {
    let file = xml::decode(bytes)?;
    let text = file.text.as_str();
    let mut tokens = Tokens::new(text);
    let mut stack: Vec<Open> = Vec::new();
    let mut units = Vec::new();
    let mut comments: Vec<&str> = Vec::new();
    while let Some((token, place)) = tokens.next()? {
        let (name, tag, empty) = match token {
            Token::Start { name, tag, empty } => (name, tag, empty),
            Token::Comment(c) => {
                comments.push(c);
                continue;
            }
            Token::End { name } => {
                stack.pop();
                if name != "item" {
                    comments.clear();
                }
                continue;
            }
            _ => continue,
        };
        let translate = value(tag, "translatable").is_none_or(|v| v != "false")
            && stack.last().is_none_or(|o| o.translate);
        let own = value(tag, "name").unwrap_or_default();
        let parent = stack.last_mut();
        let list = parent.as_ref().map(|o| o.name.clone()).unwrap_or_default();
        let list = list.as_str();
        let id = match (name, list, parent) {
            ("item", "plurals", Some(p)) => {
                format!("{}.{}", p.id, value(tag, "quantity").unwrap_or_default())
            }
            ("item", "string-array", Some(p)) => {
                p.items += 1;
                format!("{}[{}]", p.id, p.items - 1)
            }
            _ => own,
        };
        let is_string = name == "string"
            || name == "item" && matches!(list, "plurals" | "string-array")
            || name == "item" && value(tag, "type").is_some_and(|t| t == "string");
        if empty {
            if name != "item" {
                comments.clear();
            }
            continue;
        }
        if !is_string {
            stack.push(Open {
                name: name.to_owned(),
                id,
                translate,
                items: 0,
            });
            continue;
        }
        // to the end of the string
        let mut depth = 1;
        let mut end = place.end;
        while depth > 0
            && let Some((token, at)) = tokens.next()?
        {
            match token {
                Token::Start { empty: false, .. } => depth += 1,
                Token::End { .. } => depth -= 1,
                _ => {}
            }
            end = at.start;
        }
        let range = place.end..end;
        let mut reader = Meaning::default();
        let found = inside(text, range.clone(), |s| reader.read(s))?;
        let mut source = found.text;
        if !reader.keeps_end {
            source = trimmed_end(source);
        }
        let reference = text[range.clone()].trim_start();
        let reference = reference.starts_with('@') || reference.starts_with("?attr/");
        let notes: Vec<String> = comments
            .iter()
            .map(|c| c.lines().map(str::trim).collect::<Vec<_>>().join("\n"))
            .map(|c| c.trim().to_owned())
            .filter(|c| !c.is_empty())
            .collect();
        if name != "item" {
            comments.clear();
        }
        if !translate || reference || source.is_blank() || found.unknown {
            continue;
        }
        let source = source.with_literals(po::placeholders).renumbered();
        units.push((
            Unit {
                key: id.clone(),
                id,
                source: source.composed(),
                notes: (!notes.is_empty())
                    .then(|| Note {
                        kind: NoteKind::Developer,
                        text: normal(&notes.join("\n")),
                    })
                    .into_iter()
                    .collect(),
                ..Unit::default()
            },
            Place {
                range,
                cdata: found.cdata,
            },
        ));
    }
    unique_keys(units.iter_mut().map(|(u, _)| &mut u.key));
    Ok(Scan { file, units })
}

/// Characters as Android means them: white space is one space, `\n` a new line, and quotation marks keep what is
/// between them as it is.
#[derive(Default)]
struct Meaning {
    quoted: bool,
    /// A space that counts only if something comes after it.
    space: bool,
    started: bool,
    keeps_end: bool,
}

impl Meaning {
    fn read(&mut self, s: &str) -> String {
        let mut out = String::with_capacity(s.len());
        let mut chars = s.chars();
        while let Some(c) = chars.next() {
            if !self.quoted && matches!(c, ' ' | '\t' | '\n' | '\r') {
                self.space = true;
                continue;
            }
            if c == '"' {
                self.quoted = !self.quoted;
                continue;
            }
            self.keeps_end = false;
            if std::mem::take(&mut self.space) && self.started {
                out.push(' ');
            }
            self.started = true;
            if c != '\\' {
                self.keeps_end = self.quoted;
                out.push(c);
                continue;
            }
            self.keeps_end = true;
            match chars.next() {
                Some('n') => out.push('\n'),
                Some('t') => out.push('\t'),
                Some('u') => {
                    let rest = chars.as_str();
                    let code = rest.get(..4).and_then(|h| u32::from_str_radix(h, 16).ok());
                    if let Some(c) = code.and_then(char::from_u32) {
                        out.push(c);
                        chars = rest[4..].chars();
                    } else {
                        out.push_str("\\u");
                    }
                }
                // the line is broken only in the file
                Some('\n') | None => {}
                Some(c) => out.push(c),
            }
        }
        if std::mem::take(&mut self.space) {
            // before a tag, or at the end, where it is taken away
            if self.started {
                out.push(' ');
                self.keeps_end = false;
            }
        }
        out
    }
}

fn trimmed_end(text: Text) -> Text {
    let end = text.chars().trim_end_matches(' ').len();
    if end == text.chars().len() {
        text
    } else {
        text.slice(0..end)
    }
}

fn escaped(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut before = None;
    for c in s.chars() {
        match c {
            '\\' | '\'' | '"' => {
                out.push('\\');
                out.push(c);
            }
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            // more than one would become one
            ' ' if before == Some(' ') => out.push_str("\\u0020"),
            c => out.push(c),
        }
        before = Some(c);
    }
    out
}

/// What goes in the element: a space at its ends, and `@` and `?` at its start, need an escape.
fn whole(mut s: String) -> String {
    if s.starts_with(' ') {
        s.replace_range(..1, "\\u0020");
    }
    if s.ends_with(' ') {
        s.truncate(s.len() - 1);
        s.push_str("\\u0020");
    }
    if s.starts_with(['@', '?']) {
        s.insert(0, '\\');
    }
    s
}

pub(super) fn read(bytes: &[u8]) -> Result<Vec<Unit>> {
    Ok(scan(bytes)?.units.into_iter().map(|(u, _)| u).collect())
}

pub(super) fn write(bytes: &[u8], changes: &Changes) -> Result<Vec<u8>> {
    let scan = scan(bytes)?;
    let edits = scan
        .units
        .iter()
        .filter_map(|(unit, place)| {
            let new = replaced(unit, changes)?;
            let new = if place.cdata {
                cdata(&whole(escaped(&new.written())), |c| scan.file.has(c))
            } else {
                whole(write_inside(new, &unit.source, &scan.file, escaped))
            };
            Some((place.range.clone(), new))
        })
        .collect();
    scan.file.encode(&edited(&scan.file.text, edits))
}

#[cfg(test)]
mod tests {
    use super::super::{Format, tests::fill};
    use super::*;

    const FILE: &str = "<resources>\n  <!-- Name -->\n  <string name=\"a\">It\\'s\n     <b>here</b>  now </string>\n\
                        <string name=\"no\" translatable=\"false\">X</string>\n<string name=\"r\">@string/a</string>\n\
                        <plurals name=\"n\"><!-- one --><item quantity=\"one\">%d minute</item>\
                        <item quantity=\"other\"><xliff:g id=\"c\">%d</xliff:g> minutes</item></plurals>\n\
                        <string-array name=\"l\"><item>\" two  spaces \"</item><item>Line\\nTwo\\u00A0</item></string-array>\n\
                        <string name=\"c\"><![CDATA[<b>Bold</b> &amp; 'x']]></string><color name=\"d\">#fff</color></resources>";

    #[test]
    fn strings_plurals_and_lists() {
        let units = read(FILE.as_bytes()).unwrap();
        let seen: Vec<_> = units
            .iter()
            .map(|u| (u.id.as_str(), u.source.spelled(), u.notes.len()))
            .collect();
        assert_eq!(
            seen,
            [
                ("a", "It's <g1>here</g1> now".to_owned(), 1),
                ("n.one", "%d minute".into(), 1),
                ("n.other", "<g1>%d</g1> minutes".into(), 1),
                ("l[0]", " two  spaces ".into(), 0),
                ("l[1]", "Line\nTwo\u{A0}".into(), 0),
                ("c", "<b>Bold</b> &amp; 'x'".into(), 0),
            ]
        );
    }

    #[test]
    fn what_is_written_is_read_the_same() {
        let to = [
            "@ñ 'a' \"b\"",
            "?",
            "a  b ",
            " \\ \n",
            "<c> & d",
            "]]> it's",
        ];
        let out = fill(Format::Android, FILE.as_bytes(), &to);
        let text = String::from_utf8(out.clone()).unwrap();
        assert!(text.contains(">\\@ñ \\'a\\' \\\"b\\\"</string>"), "{text}");
        let again = read(&out).unwrap();
        let texts: Vec<_> = again.iter().map(|u| u.source.chars()).collect();
        assert_eq!(texts, to);
    }
}
