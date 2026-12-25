// SPDX-License-Identifier: GPL-3.0-or-later
//! What the formats made of XML share.

use std::ops::Range;

use quick_xml::{
    XmlVersion,
    events::{BytesRef, BytesStart},
};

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
    fn what_a_file_cannot_hold() {
        let mut out = String::new();
        escape("a<b & \u{1}ñ字\r", |c| c != '字', &mut out);
        assert_eq!(out, "a&lt;b &amp;  ñ&#23383;&#13;");
    }
}
