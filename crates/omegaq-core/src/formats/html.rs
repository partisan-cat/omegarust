// SPDX-License-Identifier: GPL-3.0-or-later
//! HTML as people write it: tags that are not closed, attributes without quotation marks, entities. Only what was
//! translated is written; the rest of the page stays as it is.

use std::ops::Range;

use super::{
    Changes, Options, Unit, edited,
    encoding::Decoded,
    fields::replaced,
    inline::{Sound, for_each_tag, sound},
    inside::is_like,
    normal, xml,
};
use crate::{Face, Language, Result, Tag, TagKind, Text, Turn};

/// Elements that end a paragraph. All others, also those that nobody knows, stand in the text.
const BLOCKS: [&str; 94] = [
    "address",
    "article",
    "aside",
    "audio",
    "base",
    "blockquote",
    "body",
    "canvas",
    "caption",
    "center",
    "circle",
    "clippath",
    "col",
    "colgroup",
    "dd",
    "defs",
    "details",
    "dialog",
    "dir",
    "div",
    "dl",
    "dt",
    "ellipse",
    "embed",
    "fieldset",
    "figcaption",
    "figure",
    "footer",
    "foreignobject",
    "form",
    "frame",
    "frameset",
    "g",
    "h1",
    "h2",
    "h3",
    "h4",
    "h5",
    "h6",
    "head",
    "header",
    "hgroup",
    "hr",
    "html",
    "iframe",
    "legend",
    "li",
    "line",
    "lineargradient",
    "link",
    "main",
    "mask",
    "menu",
    "meta",
    "nav",
    "noframes",
    "noscript",
    "object",
    "ol",
    "optgroup",
    "option",
    "p",
    "param",
    "path",
    "polygon",
    "polyline",
    "pre",
    "rect",
    "script",
    "search",
    "section",
    "select",
    "slot",
    "source",
    "stop",
    "style",
    "summary",
    "svg",
    "symbol",
    "table",
    "tbody",
    "td",
    "template",
    "text",
    "textarea",
    "tfoot",
    "th",
    "thead",
    "title",
    "tr",
    "track",
    "ul",
    "use",
    "video",
];
/// Elements that have no end.
const VOID: [&str; 16] = [
    "area", "base", "br", "col", "embed", "frame", "hr", "img", "input", "link", "meta", "param",
    "source", "spacer", "track", "wbr",
];
/// Attributes that people read.
const ATTRIBUTES: [&str; 7] = [
    "title",
    "alt",
    "placeholder",
    "aria-label",
    "aria-description",
    "label",
    "summary",
];
/// What a `<meta>` may say to people, by its name.
const META: [&str; 10] = [
    "description",
    "keywords",
    "og:title",
    "og:description",
    "og:site_name",
    "twitter:title",
    "twitter:description",
    "og:image:alt",
    "twitter:image:alt",
    "application-name",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Text,
    Start,
    Empty,
    End,
    /// A comment, a DOCTYPE, `<?php ?>`.
    Other,
}

#[derive(Debug, Clone)]
struct Token {
    kind: Kind,
    place: Range<usize>,
    /// In small letters.
    name: String,
}

/// The end of a tag that starts here: the `>` that is not in an attribute's value.
fn end_of_tag(text: &str, from: usize) -> usize {
    let mut quote = None;
    let mut value = false;
    for (i, c) in text[from..].char_indices() {
        match (quote, c) {
            (Some(q), c) if c == q => quote = None,
            (Some(_), _) => {}
            (None, '"' | '\'') if value => quote = Some(c),
            (None, '>') => return from + i + 1,
            (None, '=') => {
                value = true;
                continue;
            }
            (None, c) if c.is_ascii_whitespace() => continue,
            _ => {}
        }
        value = false;
    }
    text.len()
}

fn tokens(text: &str) -> Vec<Token> {
    let mut out: Vec<Token> = Vec::new();
    let mut at = 0;
    let bytes = text.as_bytes();
    let mut push = |kind, place: Range<usize>, name: &str| {
        if !place.is_empty() {
            out.push(Token {
                kind,
                place,
                name: name.to_ascii_lowercase(),
            });
        }
    };
    while at < text.len() {
        let Some(start) = text[at..].find('<').map(|i| at + i) else {
            push(Kind::Text, at..text.len(), "");
            break;
        };
        let rest = &text[start..];
        let next = bytes.get(start + 1).copied().unwrap_or(b' ');
        let after = bytes.get(start + 2).copied().unwrap_or(b' ');
        let (kind, end) = if rest.starts_with("<!--") {
            // "<!-->" is a whole one too
            let end = rest[2..].find("-->").map_or(text.len(), |e| start + e + 5);
            (Kind::Other, end)
        } else if rest.starts_with("<?") {
            let end = rest.find("?>").map(|e| start + e + 2);
            (Kind::Other, end.unwrap_or_else(|| end_of_tag(text, start)))
        } else if rest.starts_with("<!") {
            (Kind::Other, end_of_tag(text, start))
        } else if next.is_ascii_alphabetic() {
            let end = end_of_tag(text, start);
            let empty = text[start..end].ends_with("/>");
            (if empty { Kind::Empty } else { Kind::Start }, end)
        } else if next == b'/' && after.is_ascii_alphabetic() {
            (Kind::End, end_of_tag(text, start))
        } else {
            // a "<" that is only that
            push(Kind::Text, at..start + 1, "");
            at = start + 1;
            continue;
        };
        push(Kind::Text, at..start, "");
        let name = if kind == Kind::Other {
            ""
        } else {
            xml::tag_name(&text[start..end])
        };
        let kind = if kind == Kind::Start && VOID.iter().any(|v| v.eq_ignore_ascii_case(name)) {
            Kind::Empty
        } else {
            kind
        };
        push(kind, start..end, name);
        at = end;
        // what is in these is no HTML
        let raw = ["script", "style", "xmp", "title", "textarea"];
        if kind == Kind::Start && raw.iter().any(|r| r.eq_ignore_ascii_case(name)) {
            let close = format!("</{}", name.to_ascii_lowercase());
            let end = find_ignoring_case(&text[at..], &close).map_or(text.len(), |e| at + e);
            let name = name.to_ascii_lowercase();
            let hidden = matches!(name.as_str(), "script" | "style" | "xmp");
            push(
                if hidden { Kind::Other } else { Kind::Text },
                at..end,
                &name,
            );
            at = end;
        }
    }
    out
}

fn find_ignoring_case(text: &str, what: &str) -> Option<usize> {
    text.match_indices('<').map(|(i, _)| i).find(|&i| {
        text.get(i..i + what.len())
            .is_some_and(|s| s.eq_ignore_ascii_case(what))
    })
}

/// The attributes of a tag: name, and where the value is, without its quotation marks.
fn attributes(tag: &str) -> Vec<(String, Range<usize>)> {
    let mut out = Vec::new();
    let space = |c: char| c.is_ascii_whitespace();
    let Some(mut at) = tag.find(space) else {
        return out;
    };
    loop {
        let rest = &tag[at..];
        at += rest.len() - rest.trim_start_matches(|c| space(c) || c == '/').len();
        let rest = &tag[at..];
        let end = rest
            .find(|c: char| space(c) || matches!(c, '=' | '>' | '/'))
            .unwrap_or(rest.len());
        if end == 0 {
            return out;
        }
        let name = rest[..end].to_ascii_lowercase();
        at += end;
        let rest = tag[at..].trim_start_matches(space);
        let Some(value) = rest.strip_prefix('=') else {
            continue;
        };
        let value = value.trim_start_matches(space);
        let from = tag.len() - value.len();
        let quote = value.chars().next().filter(|c| matches!(c, '"' | '\''));
        let range = if let Some(q) = quote {
            let end = value[1..].find(q).map_or(tag.len(), |e| from + 1 + e);
            at = (end + 1).min(tag.len());
            from + 1..end
        } else {
            let end = value.find(|c| space(c) || c == '>').unwrap_or(value.len());
            at = from + end;
            from..from + end
        };
        out.push((name, range));
    }
}

/// Characters with their entities undone.
fn unescaped(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut rest = raw;
    while let Some(at) = rest.find('&') {
        out.push_str(&rest[..at]);
        rest = &rest[at + 1..];
        let end = rest
            .find(|c: char| !(c.is_ascii_alphanumeric() || c == '#'))
            .unwrap_or(rest.len());
        let name = &rest[..end];
        let closed = rest[end..].starts_with(';');
        let found = if let Some(n) = name.strip_prefix('#') {
            let code = match n.strip_prefix(['x', 'X']) {
                Some(h) => u32::from_str_radix(h, 16).ok(),
                None => n.parse().ok(),
            };
            code.and_then(char::from_u32).map(|c| c.to_string())
        } else if closed {
            quick_xml::escape::resolve_html5_entity(name).map(str::to_owned)
        } else {
            None
        };
        match found {
            Some(s) => {
                out.push_str(&s);
                rest = &rest[end + usize::from(closed)..];
            }
            None => out.push('&'),
        }
    }
    out.push_str(rest);
    out
}

fn escaped(s: &str, scan: &Scan, quote: Option<char>, out: &mut String) {
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '\u{A0}' if scan.nbsp => out.push_str("&nbsp;"),
            '"' if quote == Some('"') => out.push_str("&quot;"),
            '\'' if quote == Some('\'') => out.push_str("&#39;"),
            c if scan.file.has(c) => out.push(c),
            c => out.push_str(&format!("&#{};", u32::from(c))),
        }
    }
}

enum Place {
    /// A paragraph, and where each tag of its source is.
    Text(Range<usize>, Vec<Range<usize>>),
    /// The value of an attribute; without quotation marks if there are none.
    Attribute(Range<usize>, Option<char>),
}

impl Place {
    fn range(&self) -> &Range<usize> {
        match self {
            Self::Text(r, _) | Self::Attribute(r, _) => r,
        }
    }
}

struct Scan {
    file: Decoded,
    units: Vec<(Unit, Place)>,
    /// The page's language, and where `dir` is or can go.
    lang: Option<Range<usize>>,
    dir: Option<Range<usize>>,
    html: Option<Range<usize>>,
    /// It writes `&nbsp;`.
    nbsp: bool,
}

/// A paragraph being read.
#[derive(Default)]
struct Open {
    pieces: Vec<Token>,
    /// The block it started in: a heading is bold.
    block: String,
}

fn decode(bytes: &[u8], options: &Options) -> Result<Decoded> {
    let start = String::from_utf8_lossy(&bytes[..bytes.len().min(4096)]).to_ascii_lowercase();
    let said = start.find("<meta").and_then(|i| {
        let rest = &start[i..];
        let rest = &rest[rest.find("charset")? + 7..];
        let rest = rest.trim_start().strip_prefix('=')?;
        let rest = rest.trim_start_matches([' ', '"', '\'']);
        let end = rest.find([' ', '"', '\'', ';', '>', '/'])?;
        Some(rest[..end].to_owned())
    });
    let declared = options.encoding.clone().or(said);
    if declared.is_some() {
        return Decoded::new(bytes, declared.as_deref());
    }
    Decoded::new(bytes, xml_encoding(&start).as_deref())
        .or_else(|e| Decoded::new(bytes, Some("windows-1252")).map_err(|_| e))
}

/// XHTML may say it as XML does.
fn xml_encoding(start: &str) -> Option<String> {
    let (declaration, _) = start.trim_start().strip_prefix("<?xml")?.split_once("?>")?;
    let declaration = format!("<?xml{declaration}");
    xml::attribute_place(&declaration, "encoding").map(|r| declaration[r].to_owned())
}

fn scan(bytes: &[u8], options: &Options) -> Result<Scan> {
    let file = decode(bytes, options)?;
    let text = file.text.as_str();
    let mut scan = Scan {
        units: Vec::new(),
        lang: None,
        dir: None,
        html: None,
        nbsp: text.contains("&nbsp;"),
        file: file.clone(),
    };
    let tokens = tokens(text);
    let mut open = Open::default();
    let mut pre = 0_usize;
    let mut i = 0;
    while let Some(token) = tokens.get(i) {
        i += 1;
        let name = token.name.as_str();
        let block = BLOCKS.binary_search(&name).is_ok();
        let tag = &text[token.place.clone()];
        match token.kind {
            Kind::Text => {
                open.pieces.push(token.clone());
                continue;
            }
            Kind::Other if name.is_empty() => {
                open.pieces.push(token.clone());
                continue;
            }
            Kind::Other => continue,
            Kind::Start | Kind::Empty => {
                let attributes = attributes(tag);
                let get = |n: &str| {
                    let of = attributes.iter().find(|(a, _)| a == n);
                    of.map(|(_, r)| unescaped(&tag[r.clone()]))
                };
                if token.kind == Kind::Start && get("translate").is_some_and(|t| t == "no") {
                    // to its end, as one piece
                    let mut depth = 1;
                    while depth > 0
                        && let Some(t) = tokens.get(i)
                    {
                        i += 1;
                        if t.name == name && t.kind == Kind::Start {
                            depth += 1;
                        } else if t.name == name && t.kind == Kind::End {
                            depth -= 1;
                        }
                    }
                    let end = tokens[i - 1].place.end;
                    if block {
                        flush(&mut open, &mut scan, pre > 0);
                    } else {
                        open.pieces.push(Token {
                            kind: Kind::Empty,
                            place: token.place.start..end,
                            name: name.to_owned(),
                        });
                    }
                    continue;
                }
                let at = |r: &Range<usize>| token.place.start + r.start..token.place.start + r.end;
                if name == "html" && token.kind == Kind::Start {
                    scan.html = Some(token.place.clone());
                    let of = |n: &str| attributes.iter().find(|(a, _)| a == n).map(|(_, r)| at(r));
                    scan.lang = of("lang");
                    scan.dir = of("dir");
                }
                let meta = || {
                    let what = get("name").or_else(|| get("property"));
                    what.is_some_and(|w| META.contains(&w.to_ascii_lowercase().as_str()))
                };
                let button = || {
                    get("type").is_some_and(|t| {
                        ["submit", "button", "reset"].contains(&t.to_ascii_lowercase().as_str())
                    })
                };
                if block {
                    flush(&mut open, &mut scan, pre > 0);
                    name.clone_into(&mut open.block);
                }
                for (attribute, r) in &attributes {
                    let read = ATTRIBUTES.contains(&attribute.as_str())
                        || attribute == "content" && name == "meta" && meta()
                        || attribute == "value" && name == "input" && button();
                    let value = unescaped(&tag[r.clone()]);
                    if !read || value.trim().is_empty() {
                        continue;
                    }
                    let quote = tag[..r.start].chars().next_back();
                    scan.units.push((
                        Unit {
                            source: Text::from(normal(&value).as_str()),
                            context: attribute.clone(),
                            ..Unit::default()
                        },
                        Place::Attribute(at(r), quote.filter(|q| matches!(q, '"' | '\''))),
                    ));
                }
                if token.kind == Kind::Start && matches!(name, "pre" | "textarea") {
                    pre += 1;
                }
            }
            Kind::End => {
                if block {
                    flush(&mut open, &mut scan, pre > 0);
                    open.block.clear();
                }
                if matches!(name, "pre" | "textarea") {
                    pre = pre.saturating_sub(1);
                }
            }
        }
        if !block {
            open.pieces.push(token.clone());
        }
    }
    flush(&mut open, &mut scan, pre > 0);
    // attributes come before the paragraph they are in, and paragraphs in the order of the page
    scan.units.sort_by_key(|(_, p)| p.range().start);
    for (i, (unit, _)) in scan.units.iter_mut().enumerate() {
        unit.key = (i + 1).to_string();
    }
    Ok(scan)
}

/// Ends a paragraph: what was read of it is a unit, without the tags that only surround it.
fn flush(open: &mut Open, scan: &mut Scan, pre: bool) {
    let mut pieces = std::mem::take(&mut open.pieces);
    let text = scan.file.text.as_str();
    let blank = |t: &Token| t.kind == Kind::Text && text[t.place.clone()].trim_ascii().is_empty();
    if !pieces
        .iter()
        .any(|t| t.kind == Kind::Text && !unescaped(&text[t.place.clone()]).trim().is_empty())
    {
        return;
    }
    let bold = ["h1", "h2", "h3", "h4", "h5", "h6", "th"].contains(&open.block.as_str());
    let mut face = if bold { Face::BOLD } else { Face::PLAIN };
    // each start with its end
    let mut pairs: Vec<Option<usize>> = pair(&pieces);
    loop {
        let first = pieces.iter().position(|t| !blank(t)).unwrap_or(0);
        let last = pieces.iter().rposition(|t| !blank(t)).unwrap_or(0);
        let outside = |t: &Token| matches!(t.kind, Kind::Other | Kind::Empty);
        let cut = if outside(&pieces[first]) {
            first + 1..pieces.len()
        } else if outside(&pieces[last]) {
            0..last
        } else if pieces[first].kind == Kind::Start && pairs[first] == Some(last) {
            // what is around all of it is no tag, but it is seen
            if let Some(turn) = Turn::of_code(&text[pieces[first].place.clone()]) {
                face = turn.turned(face);
            }
            first + 1..last
        } else if first > 0 || last + 1 < pieces.len() {
            first..last + 1
        } else {
            break;
        };
        if cut == (0..pieces.len()) {
            break;
        }
        pieces = pieces[cut].to_vec();
        pairs = pair(&pieces);
    }
    let (Some(first), Some(last)) = (pieces.first(), pieces.last()) else {
        return;
    };
    let (mut start, mut end) = (first.place.start, last.place.end);
    if !pre {
        if first.kind == Kind::Text {
            let t = &text[first.place.clone()];
            start += t.len() - t.trim_ascii_start().len();
        }
        if last.kind == Kind::Text {
            let t = &text[last.place.clone()];
            end -= t.len() - t.trim_ascii_end().len();
        }
    }
    let mut source = Text::default();
    let mut places = Vec::new();
    let mut number = 0;
    let mut numbers = vec![0; pieces.len()];
    let mut space = false;
    for (i, piece) in pieces.iter().enumerate() {
        let raw = &text[piece.place.start.max(start)..piece.place.end.min(end)];
        if piece.kind == Kind::Text {
            if pre {
                source.push_str(&normal(&unescaped(raw)));
                continue;
            }
            let mut out = String::with_capacity(raw.len());
            for c in raw.chars() {
                if c.is_ascii_whitespace() {
                    if !space {
                        out.push(' ');
                    }
                    space = true;
                } else {
                    space = false;
                    out.push(c);
                }
            }
            source.push_str(&normal(&unescaped(&out)));
            continue;
        }
        let half = |alone, whole| if pairs[i].is_some() { whole } else { alone };
        let kind = match piece.kind {
            Kind::Start => half(TagKind::Begin, TagKind::Open),
            Kind::End => half(TagKind::End, TagKind::Close),
            _ => TagKind::Alone,
        };
        numbers[i] = match pairs[i].filter(|_| kind == TagKind::Close) {
            Some(start) => numbers[start],
            None => {
                number += 1;
                number
            }
        };
        // a space after a picture is one more
        space &= kind != TagKind::Alone;
        source.push_numbered(kind, raw, numbers[i]);
        places.push(piece.place.clone());
    }
    let places = for_each_tag(&source, places);
    scan.units.push((
        Unit {
            source: source.composed(),
            face,
            ..Unit::default()
        },
        Place::Text(start..end, places),
    ));
}

/// The elements for a look that the source does not have.
fn elements(turn: Turn, start: bool) -> String {
    let normal = [
        (Face::BOLD, "font-weight:normal"),
        (Face::ITALIC, "font-style:normal"),
        (
            Face::UNDERLINED.and(Face::STRUCK),
            "text-decoration:none;display:inline-block",
        ),
    ];
    let normal: Vec<&str> = normal
        .iter()
        .filter(|(f, _)| !f.without(turn.off).has(*f))
        .map(|(_, s)| *s)
        .collect();
    let mut names: Vec<&str> = Vec::new();
    names.extend((!normal.is_empty()).then_some("span"));
    let on = Face::ALL.iter().filter(|(f, _)| turn.on.has(*f));
    names.extend(on.map(|(_, n)| *n));
    if !start {
        names.reverse();
        return names.iter().map(|n| format!("</{n}>")).collect();
    }
    let opened = names.iter().map(|n| match *n {
        "span" => format!("<span style=\"{}\">", normal.join(";")),
        n => format!("<{n}>"),
    });
    opened.collect()
}

/// For each piece that is half of a pair, the other half.
fn pair(pieces: &[Token]) -> Vec<Option<usize>> {
    let mut out = vec![None; pieces.len()];
    let mut open: Vec<usize> = Vec::new();
    for (i, piece) in pieces.iter().enumerate() {
        match piece.kind {
            Kind::Start => open.push(i),
            Kind::End => {
                if let Some(at) = open.iter().rposition(|&o| pieces[o].name == piece.name) {
                    out[open[at]] = Some(i);
                    out[i] = Some(open[at]);
                    open.truncate(at);
                }
            }
            _ => {}
        }
    }
    out
}

pub(super) fn read(bytes: &[u8], options: &Options) -> Result<(Vec<Unit>, Option<Language>)> {
    let scan = scan(bytes, options)?;
    let language = scan
        .lang
        .and_then(|r| scan.file.text[r].trim().parse().ok());
    Ok((scan.units.into_iter().map(|(u, _)| u).collect(), language))
}

pub(super) fn write(
    bytes: &[u8],
    options: &Options,
    target: &Language,
    changes: &Changes,
) -> Result<Vec<u8>> {
    let scan = scan(bytes, options)?;
    let text = scan.file.text.as_str();
    let mut edits: Vec<(Range<usize>, String)> = Vec::new();
    if let Some(lang) = &scan.lang {
        edits.push((lang.clone(), target.code().to_owned()));
    }
    if let Some(html) = &scan.html {
        let dir = if target.is_rtl() { "rtl" } else { "ltr" };
        match &scan.dir {
            Some(r) => edits.push((r.clone(), dir.to_owned())),
            None if target.is_rtl() => {
                let at = html.end - 1;
                edits.push((at..at, " dir=\"rtl\"".to_owned()));
            }
            None => {}
        }
    }
    for (unit, place) in &scan.units {
        if let Place::Attribute(range, quote) = place
            && let Some(new) = replaced(unit, changes)
        {
            let mut out = String::new();
            escaped(&new.written(), &scan, quote.or(Some('"')), &mut out);
            if quote.is_none() {
                out = format!("\"{out}\"");
            }
            edits.push((range.clone(), out));
        }
    }
    let mut attributes = edits.clone();
    attributes.sort_by_key(|(r, _)| r.start);
    // those inside a tag
    let in_tag = |at: &Range<usize>| {
        let first = attributes.partition_point(|(r, _)| r.start < at.start);
        let end = at.end;
        let all = attributes.iter().skip(first);
        all.take_while(move |(r, _)| r.start <= end)
            .filter(move |(r, _)| r.end <= end)
    };
    let mut texts: Vec<(Range<usize>, String)> = Vec::new();
    for (unit, place) in &scan.units {
        let Place::Text(range, tags) = place else {
            continue;
        };
        let Some(new) = replaced(unit, changes) else {
            continue;
        };
        let known: &[Tag] = unit.source.tags();
        let mut out = String::new();
        let like = |a: &str, b: &str| is_like(a, b, false).is_ok();
        for piece in sound(new, known, true, Some(like)) {
            match piece {
                Sound::Chars(s) | Sound::Literal(s) => escaped(&s, &scan, None, &mut out),
                Sound::Face(turn, starts) => out.push_str(&elements(turn, starts)),
                Sound::Tag(i) => {
                    // with the attributes that are translated
                    let at = &tags[i];
                    let inside = in_tag(at)
                        .map(|(r, s)| (r.start - at.start..r.end - at.start, s.clone()))
                        .collect();
                    out.push_str(&edited(&text[at.clone()], inside));
                }
                Sound::Changed(i, mut code) => {
                    // the attributes that are translated, where it still has the source's
                    let at = &tags[i];
                    for (r, new) in in_tag(at) {
                        let old = &text[r.clone()];
                        if !old.trim().is_empty() && code.matches(old).count() == 1 {
                            code = code.replacen(old, new, 1);
                        }
                    }
                    out.push_str(&code);
                }
            }
        }
        texts.push((range.clone(), out));
    }
    // what is in a paragraph went there with it; the paragraphs are in the order of the page
    texts.sort_by_key(|(r, _)| r.start);
    edits.retain(|(r, _)| {
        let after = texts.partition_point(|(t, _)| t.start <= r.start);
        let before = after.checked_sub(1).and_then(|i| texts.get(i));
        before.is_none_or(|(t, _)| r.end > t.end)
    });
    edits.append(&mut texts);
    scan.file.encode(&edited(text, edits))
}

#[cfg(test)]
mod tests {
    use super::super::{Format, tests::fill};
    use super::*;

    const PAGE: &str = "<!DOCTYPE html>\n<html lang=en><head><meta charset=\"utf-8\"><title>A &amp; B</title>\n\
                        <meta name=\"description\" content=\"About it\"><style>p { a: b }</style></head>\n<body>\n\
                        <p class=x>One <b>two\n  three</b>&nbsp;<img src=a alt=\"A 'cat'\"> four<br>five\n\
                        <div><a href=\"?a=1&b=2\" title='Go > on'> Click  here </a></div><script>if (a<b) {}</script>\n\
                        <pre>  x\n   y</pre><p> <!-- no --> </p><p>a < b & c</p><i translate=\"no\">Brand</i>\n\
                        <p>Buy <i translate=no>Brand <i>x</i></i> now</p><input type=submit value=Send></body></html>";

    #[test]
    fn paragraphs_of_a_page() {
        assert!(BLOCKS.is_sorted());
        let (units, language) = read(PAGE.as_bytes(), &Options::default()).unwrap();
        let seen: Vec<_> = units.iter().map(|u| u.source.spelled()).collect();
        assert_eq!(
            seen,
            [
                "A & B",
                "About it",
                "One <g1>two three</g1>\u{A0}<x2/> four<x3/>five",
                "A 'cat'",
                "Go > on",
                "Click here",
                "  x\n   y",
                "a < b & c",
                "Buy <x1/> now",
                "Send",
            ]
        );
        assert_eq!(language, "en".parse().ok());
        assert_eq!(
            units[8].source.tags()[0].code,
            "<i translate=no>Brand <i>x</i></i>"
        );
    }

    #[test]
    fn what_is_written() {
        let to = [
            "ñ <x>",
            "Sobre",
            "Uno<x2/> <g1>dos</g1>",
            "Un \"gato\"",
            "Sigue",
            "Haz clic",
            "z",
            "\u{A0}",
            "<x1/>!",
            "Enviar",
        ];
        let out = String::from_utf8(fill(Format::Html, PAGE.as_bytes(), &to)).unwrap();
        let expected = PAGE
            .replace("lang=en", "lang=es")
            .replace("A &amp; B", "ñ &lt;x&gt;")
            .replace("About it", "Sobre")
            .replace(
                "One <b>two\n  three</b>&nbsp;<img src=a alt=\"A 'cat'\"> four<br>five",
                "Uno<img src=a alt=\"Un &quot;gato&quot;\"> <b>dos</b>",
            )
            .replace("Go > on", "Sigue")
            .replace("Click  here", "Haz clic")
            .replace("  x\n   y", "z")
            .replace("a < b & c", "&nbsp;")
            .replace(
                "Buy <i translate=no>Brand <i>x</i></i> now",
                "<i translate=no>Brand <i>x</i></i>!",
            )
            .replace("value=Send", "value=\"Enviar\"");
        assert_eq!(out, expected);
        let c = Format::Html
            .read(PAGE.as_bytes(), &Options::default())
            .unwrap();
        let changes = [(c.units[0].key.clone(), super::super::Change::of("x".into()))];
        let out = write(
            PAGE.as_bytes(),
            &Options::default(),
            &"ar".parse().unwrap(),
            &changes.into(),
        );
        assert!(
            String::from_utf8(out.unwrap())
                .unwrap()
                .contains("<html lang=ar dir=\"rtl\">")
        );
    }

    #[test]
    fn encodings_of_pages() {
        let old = b"<meta http-equiv=\"Content-Type\" content=\"text/html; charset=iso-8859-1\"><p>\xF1</p>";
        let (units, _) = read(old, &Options::default()).unwrap();
        assert_eq!(units[0].source.chars(), "ñ");
        let out = fill(Format::Html, old, &["字\u{E1}"]);
        assert!(out.ends_with(b"<p>&#23383;\xE1</p>"));
        let (units, _) = read(b"<p>\x93a\x94", &Options::default()).unwrap();
        assert_eq!(units[0].source.chars(), "“a”");
    }

    #[test]
    fn how_a_page_looks() {
        let page = "<h1>Title</h1><p><strong class=\"a\">All <i>of</i> it</strong></p><table><tr><th>Name<td>Price</table><p>Plain</p>";
        let units = read(page.as_bytes(), &Options::default()).unwrap().0;
        let faces: Vec<_> = units.iter().map(|u| u.face.names()).collect();
        assert_eq!(faces, ["b", "b", "b", "", ""]);
        // bold where the source has none, and not bold in bold
        let mut new = Text::from("a ");
        new.push_numbered(TagKind::Open, "<b s>", 5);
        new.push_str("b");
        new.push_numbered(TagKind::Close, "</b s>", 5);
        let mut not = Text::default();
        not.push_numbered(TagKind::Open, "<no-b>", 5);
        not.push_str("T");
        not.push_numbered(TagKind::Close, "</no-b>", 5);
        let change = super::super::Change::of;
        let changes = Changes::from([
            (units[4].key.clone(), change(new)),
            (units[0].key.clone(), change(not)),
        ]);
        let out = write(
            page.as_bytes(),
            &Options::default(),
            &"es".parse().unwrap(),
            &changes,
        );
        let out = String::from_utf8(out.unwrap()).unwrap();
        assert!(out.ends_with("<p>a <b><s>b</s></b></p>"), "{out}");
        assert!(
            out.starts_with("<h1><span style=\"font-weight:normal\">T</span></h1>"),
            "{out}"
        );
    }
}
