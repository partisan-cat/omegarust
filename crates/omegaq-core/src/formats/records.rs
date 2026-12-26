// SPDX-License-Identifier: GPL-3.0-or-later
//! XML made of records: an entry with a name, a text, a comment. Only the texts that were translated are written.
//!
//! The rules come from OmegaQ's Java version (`XmlRecords`).

use std::ops::Range;

use super::{
    encoding::Decoded,
    fields::{Event, Value, Walk},
    xml::{Token, Tokens, attributes, cdata, escape, escape_attribute, unescaped},
};
use crate::Result;

/// An element whose text is being read.
struct Open {
    path: String,
    has_elements: bool,
    /// From the first character that is not a space to the last.
    text: String,
    place: Option<Range<usize>>,
    /// White space that is only part of the text if more comes.
    waiting: String,
    writable: bool,
    broken: bool,
    cdata: bool,
    pieces: usize,
}

impl Open {
    fn add(&mut self, text: &str, place: &Range<usize>, is_cdata: bool, known: bool) {
        if !is_cdata && text.trim_matches([' ', '\t', '\r', '\n']).is_empty() {
            self.waiting.push_str(text);
            return;
        }
        // spaces and references are as long as they are written only outside CDATA and references
        let plain = !is_cdata && place.len() == text.len();
        let lead = text.len() - text.trim_start_matches([' ', '\t', '\r', '\n']).len();
        let trail = text.len() - text.trim_end_matches([' ', '\t', '\r', '\n']).len();
        let (lead, trail) = if plain { (lead, trail) } else { (0, 0) };
        if let Some(p) = &mut self.place {
            // something between the pieces, a comment, would be lost
            self.writable &= !self.broken;
            self.text.push_str(&self.waiting);
            self.text.push_str(&text[..text.len() - trail]);
            p.end = place.end - trail;
        } else {
            self.text = text[lead..text.len() - trail].to_owned();
            self.place = Some(place.start + lead..place.end - trail);
        }
        self.waiting = text[text.len() - trail..].to_owned();
        self.broken = false;
        self.pieces += 1;
        self.cdata = is_cdata && self.pieces == 1;
        self.writable &= known;
    }
}

/// The fields of a file.
pub(super) fn walk(s: &str) -> Result<Walk> {
    let mut walk = Walk::default();
    let mut stack: Vec<Open> = Vec::new();
    let mut tokens = Tokens::new(s);
    while let Some((token, place)) = tokens.next()? {
        match token {
            Token::Start { name, tag, empty } => {
                let above = stack.last_mut().map_or("", |o| {
                    o.has_elements = true;
                    &o.path
                });
                let path = format!("{above}/{name}");
                let id = walk.path(&path);
                walk.events.push(Event::Open(id));
                for (name, r) in attributes(tag) {
                    let path = walk.path(&format!("{path}/@{name}"));
                    let start = place.start + r.start;
                    walk.events.push(Event::Value(Value {
                        path,
                        text: unescaped(&tag[r.clone()]),
                        place: start..place.start + r.end,
                        quote: tag[..r.start].chars().next_back(),
                        writable: true,
                        ..Value::default()
                    }));
                }
                if empty {
                    walk.events.push(Event::Close(id));
                } else {
                    stack.push(Open {
                        path,
                        has_elements: false,
                        text: String::new(),
                        place: None,
                        waiting: String::new(),
                        writable: true,
                        broken: false,
                        cdata: false,
                        pieces: 0,
                    });
                }
            }
            Token::End { .. } => {
                let Some(open) = stack.pop() else {
                    continue;
                };
                let id = walk.path(&open.path);
                if !open.has_elements
                    && let Some(place) = open.place
                {
                    walk.events.push(Event::Value(Value {
                        path: id,
                        text: open.text,
                        place,
                        cdata: open.cdata,
                        writable: open.writable,
                        ..Value::default()
                    }));
                }
                walk.events.push(Event::Close(id));
            }
            Token::Text { text, cdata, known } => {
                if let Some(open) = stack.last_mut() {
                    open.add(&text, &place, cdata, known);
                }
            }
            Token::Comment(_) | Token::Other => {
                if let Some(open) = stack.last_mut() {
                    open.broken = true;
                }
            }
        }
    }
    Ok(walk)
}

pub(super) fn put(file: &Decoded, v: &Value, new: &str) -> String {
    let has = |c| file.has(c);
    if let Some(quote) = v.quote {
        return escape_attribute(new, quote, has);
    }
    if v.cdata {
        return cdata(new, has);
    }
    let mut out = String::new();
    // its line ends are the file's own
    for (i, part) in new.split('\r').enumerate() {
        if i > 0 {
            out.push('\r');
        }
        escape(part, has, &mut out);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::super::{
        Change, Changes, Format, Options,
        fields::{Fields, Role},
    };
    use crate::Text;

    #[test]
    fn records_and_what_is_written() {
        let s = "<?xml version=\"1.0\"?>\n<Texts>\n <Entry max=\"9\"><Key>menu.a</Key><Value>Save &amp; quit</Value>\
                 <Comment>A button</Comment></Entry>\n <Entry><Key>menu.b</Key><Value>\n  <![CDATA[Two <b>words</b>]]>\n </Value>\
                 </Entry>\n <Entry><Key>c</Key><Value>Not <!-- so --> easy</Value></Entry></Texts>";
        let options = Options::default();
        let c = Format::Xml.read(s.as_bytes(), &options).unwrap();
        let seen: Vec<_> = c
            .units
            .iter()
            .map(|u| {
                (
                    u.id.as_str(),
                    u.source.spelled(),
                    u.max_length,
                    u.notes.len(),
                )
            })
            .collect();
        assert_eq!(
            seen,
            [
                ("menu.a", "Save & quit".to_owned(), Some(9), 1),
                ("menu.b", "Two <b>words</b>".to_owned(), None, 0),
            ]
        );
        let changes: Changes = c
            .units
            .iter()
            .map(|u| (u.key.clone(), Change::of(Text::from("<ñ>"))))
            .collect();
        let out = Format::Xml
            .write(s.as_bytes(), &options, &"es".parse().unwrap(), &changes)
            .unwrap();
        let expected = s
            .replace("Save &amp; quit", "&lt;ñ&gt;")
            .replace("Two <b>words</b>", "<ñ>");
        assert_eq!(String::from_utf8(out).unwrap(), expected);
    }

    #[test]
    fn a_person_says_what_the_fields_are() {
        let s = "<r><e a='The note'>One text</e><e a='Another'>Two texts</e></r>";
        let options = Options {
            fields: Some(Fields {
                record: Some("/r/e".into()),
                roles: vec![("@a".into(), Role::Translate), (".".into(), Role::Comment)],
            }),
            ..Options::default()
        };
        let c = Format::Xml.read(s.as_bytes(), &options).unwrap();
        assert_eq!(c.units[0].source.chars(), "The note");
        assert_eq!(c.units[1].notes[0].text, "Two texts");
        let listed = Format::Xml.fields(s.as_bytes(), &options).unwrap().unwrap();
        assert_eq!(listed.fields.len(), 2);
        assert_eq!(listed.records, ["/r/e"]);
        assert_eq!(listed.fields[1].example, "The note");
        assert!(listed.left_out.is_empty());
    }
}
