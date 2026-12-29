// SPDX-License-Identifier: GPL-3.0-or-later
//! JSON, with comments, single quotes, names without quotes and commas too many (JSON5, JSONC, ARB). Only the strings
//! that were translated are written; the rest of the file stays as it is.
//!
//! The rules come from OmegaQ's Java version (`JsonLexer`, `JsonFormat`).

use std::collections::HashMap;

use super::{
    encoding::Decoded,
    fields::{Event, Value, Walk},
};
use crate::{Error, Result};

/// Objects and arrays one inside another: more than this is not a file for people.
const DEEPEST: usize = 200;
/// Stands for any key in a path.
const KEYS: &str = "**";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    OpenObject,
    CloseObject,
    OpenArray,
    CloseArray,
    Colon,
    Comma,
    String,
    Literal,
    Comment,
}

#[derive(Debug, Clone)]
struct Token {
    kind: Kind,
    start: usize,
    end: usize,
    /// The value of a string, a literal as it is, a comment without its marks.
    text: String,
    quote: Option<char>,
}

fn wrong(text: &str, at: usize, what: &str) -> Error {
    let line = text[..text.floor_char_boundary(at)].matches('\n').count() + 1;
    Error::new("json.wrong", &[&line, &what])
}

fn lex(s: &str) -> Result<Vec<Token>> {
    let mut out = Vec::new();
    let mut at = 0;
    while let Some(c) = s[at..].chars().next() {
        let start = at;
        let single = |kind| Token {
            kind,
            start,
            end: start + 1,
            text: String::new(),
            quote: None,
        };
        let rest = &s[at..];
        let token = match c {
            '{' => single(Kind::OpenObject),
            '}' => single(Kind::CloseObject),
            '[' => single(Kind::OpenArray),
            ']' => single(Kind::CloseArray),
            ':' => single(Kind::Colon),
            ',' => single(Kind::Comma),
            '"' | '\'' => string(s, at, c)?,
            '#' => line_comment(s, at, 1),
            '/' if rest.starts_with("//") => line_comment(s, at, 2),
            '/' if rest.starts_with("/*") => {
                let end = rest
                    .find("*/")
                    .filter(|e| *e >= 2)
                    .ok_or_else(|| wrong(s, at, "/*"))?;
                let lines = rest[2..end].lines().map(|l| {
                    let l = l.trim();
                    l.strip_prefix('*').unwrap_or(l).trim()
                });
                Token {
                    kind: Kind::Comment,
                    start,
                    end: at + end + 2,
                    text: lines
                        .filter(|l| !l.is_empty())
                        .collect::<Vec<_>>()
                        .join("\n"),
                    quote: None,
                }
            }
            c if c.is_whitespace() || c == '\u{FEFF}' => {
                at += c.len_utf8();
                continue;
            }
            _ => {
                let end = rest
                    .find(|c: char| "{}[]:,\"'#/".contains(c) || c.is_whitespace())
                    .unwrap_or(rest.len());
                if end == 0 {
                    return Err(wrong(s, at, &c.to_string()));
                }
                Token {
                    kind: Kind::Literal,
                    start,
                    end: at + end,
                    text: rest[..end].to_owned(),
                    quote: None,
                }
            }
        };
        at = token.end;
        out.push(token);
    }
    Ok(out)
}

fn line_comment(s: &str, at: usize, mark: usize) -> Token {
    let end = s[at..].find('\n').map_or(s.len(), |e| at + e);
    let end = at + s[at..end].trim_end_matches('\r').len();
    Token {
        kind: Kind::Comment,
        start: at,
        end,
        text: s[at + mark..end].trim().to_owned(),
        quote: None,
    }
}

fn string(s: &str, at: usize, quote: char) -> Result<Token> {
    let open = || wrong(s, at, &quote.to_string());
    let mut text = String::new();
    // \uD83D\uDE00: two halves of one character
    let mut half: Option<u16> = None;
    let mut chars = s[at + 1..].char_indices();
    loop {
        let (i, c) = chars.next().ok_or_else(open)?;
        let place = at + 1 + i;
        let mut take = |c: Option<char>, half: &mut Option<u16>| {
            if half.take().is_some() {
                text.push('\u{FFFD}');
            }
            text.extend(c);
        };
        if c == quote {
            take(None, &mut half);
            return Ok(Token {
                kind: Kind::String,
                start: at,
                end: place + 1,
                text,
                quote: Some(quote),
            });
        }
        if c != '\\' {
            take(Some(c), &mut half);
            continue;
        }
        let (_, c) = chars.next().ok_or_else(open)?;
        let c = match c {
            'n' => '\n',
            'r' => '\r',
            't' => '\t',
            'b' => '\u{8}',
            'f' => '\u{C}',
            // the line goes on
            '\n' => continue,
            'u' => {
                let code = s
                    .get(place + 2..place + 6)
                    .filter(|h| h.bytes().all(|b| b.is_ascii_hexdigit()))
                    .and_then(|h| u16::from_str_radix(h, 16).ok())
                    .ok_or_else(|| wrong(s, place, "\\u"))?;
                for _ in 0..4 {
                    chars.next();
                }
                match (half, code) {
                    (Some(high), 0xDC00..=0xDFFF) => {
                        half = None;
                        char::decode_utf16([high, code])
                            .next()
                            .and_then(std::result::Result::ok)
                            .unwrap_or('\u{FFFD}')
                    }
                    (_, 0xD800..=0xDBFF) => {
                        take(None, &mut half);
                        half = Some(code);
                        continue;
                    }
                    _ => char::from_u32(code.into()).unwrap_or('\u{FFFD}'),
                }
            }
            c => c,
        };
        let mut take = |c: char| {
            if half.take().is_some() {
                text.push('\u{FFFD}');
            }
            text.push(c);
        };
        take(c);
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Shape {
    Object,
    Array,
    String,
    Other,
}

#[derive(Debug)]
struct Node {
    shape: Shape,
    token: Token,
    end: usize,
    names: Vec<String>,
    children: Vec<Node>,
    comments: Vec<String>,
}

impl Node {
    fn new(shape: Shape, token: Token) -> Self {
        Self {
            shape,
            end: token.end,
            token,
            names: Vec::new(),
            children: Vec::new(),
            comments: Vec::new(),
        }
    }
}

struct Parser<'a> {
    s: &'a str,
    tokens: Vec<Token>,
    at: usize,
}

impl Parser<'_> {
    fn peek(&self) -> Option<&Token> {
        self.tokens.get(self.at)
    }

    fn skip_comments(&mut self) {
        while self.peek().is_some_and(|t| t.kind == Kind::Comment) {
            self.at += 1;
        }
    }

    fn next(&mut self) -> Result<Token> {
        self.skip_comments();
        let token = self.peek().cloned();
        self.at += 1;
        token.ok_or_else(|| wrong(self.s, self.s.len(), "…"))
    }

    fn value(&mut self, depth: usize) -> Result<Node> {
        let token = self.next()?;
        let start = token.start;
        match token.kind {
            Kind::OpenObject | Kind::OpenArray if depth >= DEEPEST => {
                Err(wrong(self.s, start, "{{{…"))
            }
            Kind::OpenObject => {
                self.inside(Node::new(Shape::Object, token), Kind::CloseObject, depth)
            }
            Kind::OpenArray => self.inside(Node::new(Shape::Array, token), Kind::CloseArray, depth),
            Kind::String => Ok(Node::new(Shape::String, token)),
            Kind::Literal => Ok(Node::new(Shape::Other, token)),
            _ => Err(wrong(self.s, start, &self.s[start..token.end])),
        }
    }

    fn inside(&mut self, mut node: Node, close: Kind, depth: usize) -> Result<Node> {
        let mut pending: Vec<Token> = Vec::new();
        loop {
            let Some(token) = self.peek().cloned() else {
                return Err(wrong(
                    self.s,
                    node.token.start,
                    &self.s[node.token.start..node.token.end],
                ));
            };
            if token.kind == Kind::Comment {
                pending.push(token);
                self.at += 1;
                continue;
            }
            if token.kind == close {
                self.at += 1;
                node.end = token.end;
                return Ok(node);
            }
            if token.kind == Kind::Comma {
                self.at += 1;
                continue;
            }
            let start = token.start;
            if node.shape == Shape::Object {
                if !matches!(token.kind, Kind::String | Kind::Literal) {
                    return Err(wrong(self.s, start, &self.s[start..token.end]));
                }
                self.at += 1;
                if self.next()?.kind != Kind::Colon {
                    return Err(wrong(self.s, start, &self.s[start..token.end]));
                }
                node.names.push(token.text);
            }
            let mut value = self.value(depth + 1)?;
            // the comments right above it, and the one at the end of its line
            let mut next = start;
            let mut above = Vec::new();
            while let Some(c) = pending.pop() {
                if self.lines(c.end, next) > 1 {
                    break;
                }
                next = c.start;
                above.push(c.text);
            }
            pending.clear();
            above.reverse();
            value.comments = above;
            let mut comma = false;
            while let Some(t) = self.peek() {
                if t.kind == Kind::Comma && !comma {
                    comma = true;
                } else if t.kind == Kind::Comment && self.lines(value.end, t.start) == 0 {
                    value.comments.push(t.text.clone());
                } else {
                    break;
                }
                self.at += 1;
            }
            value.comments.retain(|c| !c.is_empty());
            node.children.push(value);
        }
    }

    fn lines(&self, from: usize, to: usize) -> usize {
        self.s[from..to.max(from)].matches('\n').count()
    }
}

fn parse(s: &str) -> Result<Option<Node>> {
    let mut p = Parser {
        s,
        tokens: lex(s)?,
        at: 0,
    };
    p.skip_comments();
    if p.peek().is_none() {
        return Ok(None);
    }
    let root = p.value(0)?;
    p.skip_comments();
    match p.peek() {
        Some(t) => Err(wrong(s, t.start, &s[t.start..t.end])),
        None => Ok(Some(root)),
    }
}

/// `{"menu.open": "Open"}` has keys, `{"id": 1, "text": "Open"}` has fields. For each path of an object, whether it has
/// keys.
fn classify(root: &Node) -> HashMap<String, bool> {
    let mut keys: HashMap<String, bool> = HashMap::new();
    let mut level = vec![(root, String::new(), false)];
    while !level.is_empty() {
        let mut objects: HashMap<&str, (Vec<&Node>, bool)> = HashMap::new();
        for (node, path, under) in &level {
            if node.shape == Shape::Object && !keys.contains_key(path) {
                let of = objects.entry(path).or_default();
                of.0.push(node);
                of.1 = *under;
            }
        }
        let found: Vec<(String, bool)> = objects
            .into_iter()
            .map(|(path, (nodes, under))| (path.to_owned(), has_keys(&nodes, under)))
            .collect();
        keys.extend(found);
        let mut next = Vec::new();
        for (node, path, _) in &level {
            match node.shape {
                Shape::Array => next.extend(
                    node.children
                        .iter()
                        .map(|c| (c, format!("{path}[]"), false)),
                ),
                Shape::Object => {
                    let is_keys = keys.get(path).copied().unwrap_or_default();
                    for (name, child) in node.names.iter().zip(&node.children) {
                        // ARB: what is said about a key, or about the file
                        if !(is_keys && name.starts_with('@')) {
                            next.push((child, child_path(path, name, is_keys), is_keys));
                        }
                    }
                }
                _ => {}
            }
        }
        level = next;
    }
    keys
}

fn has_keys(objects: &[&Node], under_keys: bool) -> bool {
    let mut names: HashMap<&str, usize> = HashMap::new();
    let mut total = 0;
    for o in objects {
        let mut own: Vec<&str> = o.names.iter().map(String::as_str).collect();
        own.sort_unstable();
        own.dedup();
        for name in own.into_iter().filter(|n| !n.starts_with('@')) {
            *names.entry(name).or_default() += 1;
            total += 1;
        }
    }
    if total == 0 {
        return false;
    }
    if let [o] = objects {
        // {"strings": {...}} is only a wrapper
        let wrapper =
            matches!(o.children.as_slice(), [c] if matches!(c.shape, Shape::Object | Shape::Array));
        return under_keys || !wrapper;
    }
    // fields: most of them have a name that other objects have too
    let repeated: usize = names.values().filter(|n| **n >= 2).sum();
    repeated * 2 <= total
}

fn child_path(path: &str, name: &str, is_keys: bool) -> String {
    if !is_keys {
        return format!("{path}/{}", name.replace('~', "~0").replace('/', "~1"));
    }
    if super::fields::last(path) == KEYS {
        path.to_owned()
    } else {
        format!("{path}/{KEYS}")
    }
}

/// The fields of a file.
pub(super) fn walk(s: &str) -> Result<Walk> {
    let mut walk = Walk::default();
    if let Some(root) = parse(s)? {
        let keys = classify(&root);
        let at = At {
            path: String::new(),
            key: String::new(),
            pointer: String::new(),
            named: false,
        };
        visit(&root, &at, &[], &keys, &mut walk);
    }
    Ok(walk)
}

/// Where the visit is.
struct At {
    path: String,
    /// `menu.items[2]`.
    key: String,
    /// The same, so that no two are equal.
    pointer: String,
    /// Its key is the name of the text.
    named: bool,
}

fn visit(
    node: &Node,
    at: &At,
    about: &[(String, String)],
    keys: &HashMap<String, bool>,
    walk: &mut Walk,
) {
    let child = |name: &str, is_keys: bool| At {
        path: child_path(&at.path, name, is_keys),
        key: if at.key.is_empty() {
            name.to_owned()
        } else {
            format!("{}.{name}", at.key)
        },
        pointer: format!(
            "{}/{}",
            at.pointer,
            name.replace('~', "~0").replace('/', "~1")
        ),
        named: is_keys,
    };
    match node.shape {
        Shape::Object if keys.get(&at.path).copied().unwrap_or_default() => {
            // the first one of each name; there can be a hundred thousand names, so they are not looked for one by one
            let mut about: HashMap<&str, &Node> = HashMap::new();
            for (name, c) in node.names.iter().zip(&node.children) {
                if let Some(of) = name.strip_prefix('@') {
                    about.entry(of).or_insert(c);
                }
            }
            for (name, c) in node.names.iter().zip(&node.children) {
                if !name.starts_with('@') {
                    let said = about.get(name.as_str()).map(|a| said_by(a));
                    visit(c, &child(name, true), &said.unwrap_or_default(), keys, walk);
                }
            }
        }
        Shape::Object => {
            let path = (!at.path.is_empty()).then(|| walk.path(&at.path));
            if let Some(path) = path {
                walk.events.push(Event::Open(path));
                extras(node, at, about, walk);
            }
            for (name, c) in node.names.iter().zip(&node.children) {
                visit(c, &child(name, false), &[], keys, walk);
            }
            walk.events.extend(path.map(Event::Close));
        }
        Shape::Array => {
            for (i, c) in node.children.iter().enumerate() {
                // the texts of a list under a name are like the others that have a name
                let one = at.named && matches!(c.shape, Shape::String | Shape::Other);
                let at = At {
                    path: if one {
                        at.path.clone()
                    } else {
                        format!("{}[]", at.path)
                    },
                    key: format!("{}[{i}]", at.key),
                    pointer: format!("{}/{i}", at.pointer),
                    named: at.named,
                };
                visit(c, &at, &[], keys, walk);
            }
        }
        _ if at.path.is_empty() => {}
        shape => {
            let path = walk.path(&at.path);
            walk.events.push(Event::Open(path));
            extras(node, at, about, walk);
            walk.events.push(Event::Value(Value {
                path,
                text: node.token.text.clone(),
                place: node.token.start..node.token.end,
                quote: node.token.quote,
                cdata: false,
                writable: shape == Shape::String,
                key: at.pointer.clone(),
            }));
            walk.events.push(Event::Close(path));
        }
    }
}

/// The name, the comments and what an `@name` says, as fields of a value.
fn extras(node: &Node, at: &At, about: &[(String, String)], walk: &mut Walk) {
    let mut push = |name: &str, text: String| {
        let path = walk.path(&format!("{}/{name}", at.path));
        walk.events.push(Event::Value(Value {
            path,
            text,
            ..Value::default()
        }));
    };
    if at.named {
        push("@key", at.key.clone());
    }
    if !node.comments.is_empty() {
        push("@comment", node.comments.join("\n"));
    }
    for (name, text) in about {
        push(name, text.clone());
    }
}

/// Flutter's ARB: `"@open": {"description": "..."}` is about `"open"`.
fn said_by(about: &Node) -> Vec<(String, String)> {
    if about.shape != Shape::Object {
        return Vec::new();
    }
    let mut out: Vec<(String, String)> = about
        .names
        .iter()
        .zip(&about.children)
        .filter(|(_, c)| matches!(c.shape, Shape::String | Shape::Other))
        .map(|(n, c)| (format!("@{n}"), c.token.text.clone()))
        .collect();
    if !about.comments.is_empty() {
        out.push(("@comment".into(), about.comments.join("\n")));
    }
    out
}

/// A string as the file writes them: with `\u00F1` if it did so before.
pub(super) fn put(file: &Decoded, v: &Value, new: &str) -> String {
    let quote = v.quote.unwrap_or('"');
    let old = file.text.get(v.place.clone()).unwrap_or_default();
    let ascii = writes_escapes(old);
    let mut out = String::with_capacity(new.len() + 2);
    out.push(quote);
    for c in new.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\u{8}' => out.push_str("\\b"),
            '\u{C}' => out.push_str("\\f"),
            c if c == quote => {
                out.push('\\');
                out.push(c);
            }
            c if c < ' ' || (!c.is_ascii() && (ascii || !file.has(c))) => {
                for unit in c.encode_utf16(&mut [0; 2]) {
                    out.push_str(&format!("\\u{unit:04x}"));
                }
            }
            c => out.push(c),
        }
    }
    out.push(quote);
    out
}

/// Whether it writes characters that are not English as `\u00F1`.
fn writes_escapes(raw: &str) -> bool {
    raw.match_indices("\\u").any(|(i, _)| {
        let slashes = raw[..i].len() - raw[..i].trim_end_matches('\\').len();
        let code = raw.get(i + 2..i + 6);
        slashes.is_multiple_of(2)
            && code
                .and_then(|h| u32::from_str_radix(h, 16).ok())
                .is_some_and(|c| c >= 0x80)
    })
}

#[cfg(test)]
mod tests {
    use super::super::{Change, Changes, Format, Options, Unit};
    use super::*;
    use crate::Text;

    fn read(s: &str) -> Vec<Unit> {
        Format::Json
            .read(s.as_bytes(), &Options::default())
            .unwrap()
            .units
    }

    fn seen(s: &str) -> Vec<(String, String, String, Option<u32>)> {
        read(s)
            .into_iter()
            .map(|u| {
                let note = u.notes.first().map(|n| n.text.clone()).unwrap_or_default();
                (u.id, u.source.spelled(), note, u.max_length)
            })
            .collect()
    }

    fn row(
        id: &str,
        text: &str,
        note: &str,
        max: Option<u32>,
    ) -> (String, String, String, Option<u32>) {
        (id.into(), text.into(), note.into(), max)
    }

    #[test]
    fn keys_and_values() {
        let s = "{\n  // the main menu\n  \"menu\": { \"open\": \"Open\", 'n': 3, \"list\": [\"One\", \"Two\"] },\n\
                 \n  \"quit\": \"Quit \\u00a9 \\uD83D\\uDE00\", // at the end\n}";
        assert_eq!(
            seen(s),
            [
                row("menu.open", "Open", "", None),
                row("menu.list[0]", "One", "", None),
                row("menu.list[1]", "Two", "", None),
                row("quit", "Quit © 😀", "at the end", None),
            ]
        );
    }

    #[test]
    fn records_chrome_and_flutter() {
        assert_eq!(
            seen(
                r#"[{"id":"a","text":"First one","comment":"Hi","maxLength":20},{"id":"b","text":"Second one"}]"#
            ),
            [
                row("a", "First one", "Hi", Some(20)),
                row("b", "Second one", "", None)
            ]
        );
        assert_eq!(
            seen(
                r#"{"open":{"message":"Open it","description":"A button"},"quit":{"message":"Quit"}}"#
            ),
            [
                row("open", "Open it", "A button", None),
                row("quit", "Quit", "", None)
            ]
        );
        assert_eq!(
            seen(
                r#"{"@@locale":"en","open":"Open it","@open":{"description":"A button"},"quit":"Quit"}"#
            ),
            [
                row("open", "Open it", "A button", None),
                row("quit", "Quit", "", None)
            ]
        );
    }

    #[test]
    fn only_the_translated_strings_change() {
        let s = "\u{FEFF}{ \"a\" : \"Open\",\r\n\"b\":\"\\u00d1u\", 'c':'It\\'s' , }\r\n";
        let units = read(s);
        let put = |to: &[&str]| {
            let changes: Changes = units
                .iter()
                .zip(to)
                .map(|(u, t)| (u.key.clone(), Change::of(Text::from(*t))))
                .collect();
            let out = Format::Json.write(
                s.as_bytes(),
                &Options::default(),
                &"es".parse().unwrap(),
                &changes,
            );
            String::from_utf8(out.unwrap()).unwrap()
        };
        assert_eq!(put(&["Open", "Ñu", "It's"]), s);
        assert_eq!(
            put(&["\"Año\"\n", "ñ😀", "'"]),
            "\u{FEFF}{ \"a\" : \"\\\"Año\\\"\\r\\n\",\r\n\"b\":\"\\u00f1\\ud83d\\ude00\", 'c':'\\'' , }\r\n"
        );
    }

    #[test]
    fn what_is_wrong_is_said() {
        for s in [
            "{",
            "{\"a\"}",
            "{\"a\": \"b",
            "[1] 2",
            "{\"a\": \"\\u12\"}",
            "{,:}",
        ] {
            assert_eq!(parse(s).unwrap_err().key, "json.wrong", "{s}");
        }
        let deep = "[".repeat(100_000);
        assert!(parse(&deep).is_err());
        assert!(walk("").unwrap().events.is_empty());
    }
}
