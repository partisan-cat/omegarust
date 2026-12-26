// SPDX-License-Identifier: GPL-3.0-or-later
//! What the formats made of XML share.

use std::ops::Range;

use quick_xml::{
    Reader, XmlVersion,
    events::{BytesRef, BytesStart, Event},
};

use super::encoding::Decoded;
use crate::{Error, Result};

fn wrong(text: &str, at: usize, what: &dyn std::fmt::Display) -> Error {
    let line = text[..text.floor_char_boundary(at)].matches('\n').count() + 1;
    Error::new("xml.wrong", &[&line, what])
}

/// The text of an XML file, in the encoding that it says.
pub fn decode(bytes: &[u8]) -> Result<Decoded> {
    let start = String::from_utf8_lossy(&bytes[..bytes.len().min(200)]).into_owned();
    let declared = start
        .split_once("?>")
        .and_then(|(d, _)| Some(d[attribute_place(d, "encoding")?].to_owned()));
    Decoded::new(bytes, declared.as_deref())
}

/// A piece of a file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Token<'a> {
    /// `<a b="c">` or `<a/>`.
    Start {
        name: &'a str,
        tag: &'a str,
        empty: bool,
    },
    End {
        name: &'a str,
    },
    /// Characters, a reference to one, or a CDATA section, as they are meant.
    Text {
        text: String,
        cdata: bool,
        /// A reference that only the file explains stands here as it is.
        known: bool,
    },
    Comment(&'a str),
    /// The declaration, a processing instruction, a DOCTYPE.
    Other,
}

/// A file as its pieces, each with its place. What does not close, or closes something else, is an error.
pub struct Tokens<'a> {
    text: &'a str,
    reader: Reader<&'a [u8]>,
    from: usize,
    open: usize,
}

/// Elements one inside another: more than this is not a file for people.
const DEEPEST: usize = 1000;

/// The name in a tag: `w:p` in `<w:p w:rsid="1">`.
pub fn tag_name(tag: &str) -> &str {
    let tag = tag.trim_start_matches(['<', '/']);
    tag.split(|c: char| c.is_ascii_whitespace() || matches!(c, '/' | '>'))
        .next()
        .unwrap_or_default()
}

/// The name without its prefix: `p` in `w:p`.
pub fn local(name: &str) -> &str {
    name.split_once(':').map_or(name, |(_, l)| l)
}

impl<'a> Tokens<'a> {
    pub fn new(text: &'a str) -> Self {
        Self {
            text,
            reader: Reader::from_str(text),
            from: 0,
            open: 0,
        }
    }

    /// The next piece and its place; `None` at the end.
    pub fn next(&mut self) -> Result<Option<(Token<'a>, Range<usize>)>> {
        let start = self.from;
        let event = self
            .reader
            .read_event()
            .map_err(|e| wrong(self.text, start, &e))?;
        let end = usize::try_from(self.reader.buffer_position()).unwrap_or(self.text.len());
        self.from = end;
        let place = start..end;
        let raw = self.text.get(place.clone()).unwrap_or_default();
        let token = match event {
            Event::Start(_) => {
                self.open += 1;
                if self.open > DEEPEST {
                    return Err(wrong(self.text, start, &raw));
                }
                Token::Start {
                    name: tag_name(raw),
                    tag: raw,
                    empty: false,
                }
            }
            Event::Empty(_) => Token::Start {
                name: tag_name(raw),
                tag: raw,
                empty: true,
            },
            Event::End(_) => {
                self.open = self.open.saturating_sub(1);
                Token::End {
                    name: tag_name(raw),
                }
            }
            Event::Text(_) => Token::Text {
                text: raw.to_owned(),
                cdata: false,
                known: true,
            },
            Event::GeneralRef(r) => {
                let known = reference(&r);
                Token::Text {
                    known: known.is_some(),
                    text: known.unwrap_or_else(|| raw.to_owned()),
                    cdata: false,
                }
            }
            Event::CData(_) => Token::Text {
                text: raw
                    .strip_prefix("<![CDATA[")
                    .and_then(|r| r.strip_suffix("]]>"))
                    .unwrap_or_default()
                    .to_owned(),
                cdata: true,
                known: true,
            },
            Event::Comment(_) => Token::Comment(
                raw.strip_prefix("<!--")
                    .and_then(|r| r.strip_suffix("-->"))
                    .unwrap_or_default(),
            ),
            Event::Eof if self.open > 0 => return Err(wrong(self.text, start, &"…")),
            Event::Eof => return Ok(None),
            Event::Decl(_) | Event::PI(_) | Event::DocType(_) => Token::Other,
        };
        Ok(Some((token, place)))
    }
}

/// The name of the first element of a file, of which this is the start.
pub fn first_element(start: &str) -> Option<&str> {
    let mut tokens = Tokens::new(start);
    loop {
        if let Token::Start { name, .. } = tokens.next().ok()??.0 {
            return Some(local(name));
        }
    }
}

/// The attributes of a tag: name, and where its value is.
pub fn attributes(tag: &str) -> Vec<(&str, Range<usize>)> {
    let mut out = Vec::new();
    let space = |c: char| c.is_ascii_whitespace();
    let Some(mut at) = tag.find(space) else {
        return out;
    };
    loop {
        at += tag[at..].len() - tag[at..].trim_start_matches(space).len();
        let Some(equals) = tag[at..].find('=').map(|e| at + e) else {
            return out;
        };
        let name = tag[at..equals].trim_end_matches(space);
        let from = equals + 1;
        let from = from + tag[from..].len() - tag[from..].trim_start_matches(space).len();
        let quote = tag[from..].chars().next();
        let Some(quote) = quote.filter(|c| matches!(c, '"' | '\'')) else {
            return out;
        };
        let Some(end) = tag[from + 1..].find(quote).map(|e| from + 1 + e) else {
            return out;
        };
        out.push((name, from + 1..end));
        at = end + 1;
    }
}

/// The value of an attribute of a tag, entities undone.
pub fn value(tag: &str, name: &str) -> Option<String> {
    attribute_place(tag, name).map(|r| unescaped(&tag[r]))
}

/// Characters with their references undone; one that is not known stays.
pub fn unescaped(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut rest = raw;
    while let Some(at) = rest.find('&') {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        let found = rest.find(';').filter(|e| *e < 40).and_then(|end| {
            let name = &rest[1..end];
            let code = name
                .strip_prefix('#')
                .and_then(|n| match n.strip_prefix(['x', 'X']) {
                    Some(h) => u32::from_str_radix(h, 16).ok(),
                    None => n.parse().ok(),
                });
            let text = match code.and_then(char::from_u32) {
                Some(c) => c.to_string(),
                None => quick_xml::escape::resolve_predefined_entity(name)?.to_owned(),
            };
            Some((end, text))
        });
        match found {
            Some((end, text)) => {
                out.push_str(&text);
                rest = &rest[end + 1..];
            }
            None => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

/// The value of an attribute as XML writes it between these quotation marks.
pub fn escape_attribute(s: &str, quote: char, has: impl Fn(char) -> bool) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            // as itself it would be read as a space
            '\n' | '\t' | '\r' => out.push_str(&format!("&#{};", u32::from(c))),
            '"' if quote == '"' => out.push_str("&quot;"),
            '\'' if quote == '\'' => out.push_str("&#39;"),
            c => escape(c.encode_utf8(&mut [0; 4]), &has, &mut out),
        }
    }
    out
}

/// A text as a CDATA section.
pub fn cdata(s: &str, has: impl Fn(char) -> bool) -> String {
    let mut out = String::from("<![CDATA[");
    for c in s.chars() {
        match c {
            '>' if out.ends_with("]]") => out.push_str("]]><![CDATA[>"),
            '\0'..='\u{8}' | '\u{B}'..='\u{1F}' | '\u{FFFE}' | '\u{FFFF}' if c != '\r' => {
                out.push(' ');
            }
            c if has(c) => out.push(c),
            c => {
                out.push_str("]]>");
                escape(c.encode_utf8(&mut [0; 4]), |_| false, &mut out);
                out.push_str("<![CDATA[");
            }
        }
    }
    out.push_str("]]>");
    out
}

/// The value of an attribute, entities undone.
pub fn attribute(e: &BytesStart<'_>, name: &str) -> Option<String> {
    e.try_get_attribute(name)
        .ok()??
        .normalized_value(XmlVersion::Implicit1_0)
        .ok()
        .map(Into::into)
}

/// Where the value of an attribute is in a tag's own code, quotation marks not included.
pub fn attribute_place(tag: &str, name: &str) -> Option<Range<usize>> {
    let space = |c: char| c.is_ascii_whitespace();
    let mut at = tag.find(space)?;
    loop {
        at += tag[at..].len() - tag[at..].trim_start_matches(space).len();
        let key = tag[at..].split(|c: char| space(c) || c == '=').next()?;
        let equals = at + tag[at..].find('=')?;
        let from = equals + 1;
        let from = from + tag[from..].len() - tag[from..].trim_start_matches(space).len();
        let quote = tag[from..]
            .chars()
            .next()
            .filter(|c| matches!(c, '"' | '\''))?;
        let end = from + 1 + tag[from + 1..].find(quote)?;
        if key == name {
            return Some(from + 1..end);
        }
        at = end + 1;
    }
}

/// The characters of `&amp;`, `&#241;`...; `None` for an entity that only the file itself explains.
pub fn reference(r: &BytesRef<'_>) -> Option<String> {
    if let Ok(Some(c)) = r.resolve_char_ref() {
        return Some(c.to_string());
    }
    quick_xml::escape::resolve_predefined_entity(&r.xml10_content()).map(str::to_owned)
}

/// Text as XML writes it. `has` says whether the file's encoding has a character; the others go as numbers.
pub fn escape(s: &str, has: impl Fn(char) -> bool, out: &mut String) {
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '\t' | '\n' => out.push(c),
            '\r' => out.push_str("&#13;"),
            // XML 1.0 has no way to write these
            '\0'..='\u{1F}' | '\u{FFFE}' | '\u{FFFF}' => out.push(' '),
            c if has(c) => out.push(c),
            c => {
                out.push_str("&#");
                out.push_str(&u32::from(c).to_string());
                out.push(';');
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn places_of_attributes() {
        let tag = "<target  a = 'x>\"y'\n state=\"new\" b=\"\"/>";
        let get = |n| attribute_place(tag, n).map(|r| &tag[r]);
        assert_eq!(get("state"), Some("new"));
        assert_eq!(get("a"), Some("x>\"y"));
        assert_eq!(get("b"), Some(""));
        assert_eq!(get("tate"), None);
        assert_eq!(attribute_place("<a>", "b"), None);
    }

    #[test]
    fn pieces_of_a_file() {
        let s =
            "<?xml version='1.0'?><a b='1 &amp; 2'>x&lt;&#241;<c/><![CDATA[<d>]]><!-- e --></a>";
        let mut tokens = Tokens::new(s);
        let mut seen = Vec::new();
        while let Some((t, place)) = tokens.next().unwrap() {
            if let Token::Start { tag, .. } = &t {
                assert_eq!(*tag, &s[place]);
                seen.push(format!("{:?}", value(tag, "b")));
            }
            if let Token::Text { text, .. } = &t {
                seen.push(text.clone());
            }
        }
        assert_eq!(seen, ["Some(\"1 & 2\")", "x", "<", "ñ", "None", "<d>"]);
        for wrong in ["<a>", "<a></b>", "<a", &"<a>".repeat(5000)] {
            let mut tokens = Tokens::new(wrong);
            let e = loop {
                match tokens.next() {
                    Ok(Some(_)) => {}
                    Ok(None) => panic!("{wrong}"),
                    Err(e) => break e,
                }
            };
            assert_eq!(e.key, "xml.wrong");
        }
        assert_eq!(unescaped("a &lt; b & c &x; &#x41;"), "a < b & c &x; A");
        assert_eq!(cdata("a]]>b", |_| true), "<![CDATA[a]]]]><![CDATA[>b]]>");
        assert_eq!(
            escape_attribute("a\"b\n<", '"', |_| true),
            "a&quot;b&#10;&lt;"
        );
        let names: Vec<_> = attributes("<a b='1' c = \"2\"/>")
            .iter()
            .map(|a| a.0)
            .collect();
        assert_eq!(names, ["b", "c"]);
    }

    #[test]
    fn what_a_file_cannot_hold() {
        let mut out = String::new();
        escape("a<b & \u{1}ñ字\r", |c| c != '字', &mut out);
        assert_eq!(out, "a&lt;b &amp;  ñ&#23383;&#13;");
    }
}
