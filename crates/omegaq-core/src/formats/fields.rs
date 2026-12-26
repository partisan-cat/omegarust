// SPDX-License-Identifier: GPL-3.0-or-later
//! Files made of fields, JSON and XML: which field is the text, which its name, a comment, a length limit.
//!
//! A person can say what each field is ([`Fields`]); until then it is guessed from the names of the fields and from what
//! is in them. The rules come from OmegaQ's Java version (`XmlStructure`, `XmlRecords`).

use std::{
    collections::{HashMap, HashSet},
    ops::Range,
    sync::LazyLock,
};

use serde::{Deserialize, Serialize};

use super::{Change, Changes, Note, NoteKind, Unit, edited, normal, unique_keys};
use crate::{Text, limits::Room};

/// What a field is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Role {
    /// A text to translate.
    Translate,
    /// The name of the record's texts.
    Id,
    /// Something for the translator to read.
    Comment,
    /// The most characters that the translation may have.
    MaxLength,
    /// The most pixels that it may be wide.
    MaxWidth,
    /// The name of the text style that it is shown in.
    Style,
    #[default]
    Ignore,
}

impl Role {
    pub const ALL: [Self; 7] = [
        Self::Translate,
        Self::Id,
        Self::Comment,
        Self::MaxLength,
        Self::MaxWidth,
        Self::Style,
        Self::Ignore,
    ];
}

/// What the fields of a file are.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Fields {
    /// The path of what makes one record; `None` when each field stands alone.
    pub record: Option<String>,
    /// The fields by their path in the record; `.` is the record itself.
    pub roles: Vec<(String, Role)>,
}

impl Fields {
    #[must_use]
    pub fn role(&self, path: &str) -> Role {
        self.roles
            .iter()
            .find(|(p, _)| p == path)
            .map(|(_, r)| *r)
            .unwrap_or_default()
    }

    fn relative<'a>(&self, path: &'a str) -> Option<&'a str> {
        let Some(record) = &self.record else {
            return Some(path);
        };
        match path.strip_prefix(record.as_str())? {
            "" => Some("."),
            rest => rest.strip_prefix('/'),
        }
    }
}

/// A field, for a window or a list: what it was taken for and what is in it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Field {
    pub path: String,
    pub role: Role,
    pub count: usize,
    pub example: String,
}

/// A value found in a file.
#[derive(Debug, Clone, Default)]
pub(super) struct Value {
    /// As an index of [`Walk::paths`].
    pub path: usize,
    pub text: String,
    /// Where it is, with its quotation marks if it has them.
    pub place: Range<usize>,
    pub quote: Option<char>,
    /// It is a `<![CDATA[ ]]>`.
    pub cdata: bool,
    pub writable: bool,
    /// What tells it from every other one, where the format has such a thing.
    pub key: String,
}

#[derive(Debug)]
pub(super) enum Event {
    Open(usize),
    Value(Value),
    Close(usize),
}

/// A file as its fields, in order.
#[derive(Debug, Default)]
pub(super) struct Walk {
    pub paths: Vec<String>,
    by_path: HashMap<String, usize>,
    pub events: Vec<Event>,
}

impl Walk {
    pub fn path(&mut self, path: &str) -> usize {
        if let Some(&i) = self.by_path.get(path) {
            return i;
        }
        self.paths.push(path.to_owned());
        self.by_path.insert(path.to_owned(), self.paths.len() - 1);
        self.paths.len() - 1
    }
}

/// How many texts of a field are looked at.
const SAMPLES: usize = 500;

/// A path of the file.
#[derive(Debug, Default)]
struct Node<'a> {
    count: usize,
    has_elements: bool,
    has_attributes: bool,
    attribute: bool,
    texts: Vec<&'a str>,
}

struct Structure<'a> {
    walk: &'a Walk,
    /// By path, in the order they are met.
    nodes: Vec<Node<'a>>,
    order: Vec<usize>,
}

fn parent(path: &str) -> Option<&str> {
    path.rsplit_once('/').map(|(p, _)| p)
}

pub(super) fn last(path: &str) -> &str {
    path.rsplit_once('/').map_or(path, |(_, l)| l)
}

impl<'a> Structure<'a> {
    fn of(walk: &'a Walk) -> Self {
        let mut s = Self {
            walk,
            nodes: walk.paths.iter().map(|_| Node::default()).collect(),
            order: Vec::new(),
        };
        let mut seen = vec![false; walk.paths.len()];
        for event in &walk.events {
            let (path, value) = match event {
                Event::Open(p) => (*p, None),
                Event::Value(v) => (v.path, Some(v)),
                Event::Close(_) => continue,
            };
            let name = &walk.paths[path];
            let above = parent(name).and_then(|p| walk.by_path.get(p)).copied();
            if !std::mem::replace(&mut seen[path], true) {
                s.order.push(path);
            }
            let Some(v) = value else {
                s.nodes[path].count += 1;
                if let Some(above) = above {
                    s.nodes[above].has_elements = true;
                }
                continue;
            };
            let node = &mut s.nodes[path];
            if last(name).starts_with('@') {
                node.attribute = true;
                node.count += 1;
                if let Some(above) = above {
                    s.nodes[above].has_attributes = true;
                }
            }
            let text = v.text.trim();
            let node = &mut s.nodes[path];
            if !text.is_empty() && node.texts.len() < SAMPLES {
                node.texts.push(text);
            }
        }
        s
    }

    fn path(&self, node: usize) -> &'a str {
        &self.walk.paths[node]
    }

    /// What can be a record: what repeats and has fields of its own, the most frequent first.
    fn records(&self) -> Vec<usize> {
        let mut out: Vec<usize> = self
            .order
            .iter()
            .copied()
            .filter(|&n| {
                let n = &self.nodes[n];
                !n.attribute && n.count >= 2 && (n.has_elements || n.has_attributes)
            })
            .collect();
        out.sort_by_key(|&n| std::cmp::Reverse(self.nodes[n].count));
        out
    }

    /// The fields of a record, by their path in it.
    fn fields(&self, record: Option<&str>) -> Vec<(String, usize)> {
        let of = Fields {
            record: record.map(str::to_owned),
            roles: Vec::new(),
        };
        self.order
            .iter()
            .copied()
            .filter(|&n| self.nodes[n].attribute || !self.nodes[n].has_elements)
            .filter_map(|n| Some((of.relative(self.path(n))?.to_owned(), n)))
            .filter(|(p, n)| p != "." || !self.nodes[*n].texts.is_empty())
            .collect()
    }

    fn guess(&self, record: Option<&str>) -> Fields {
        let fields = self.fields(record);
        let mut has_id = false;
        let mut roles: Vec<(String, Role)> = Vec::new();
        for (path, node) in &fields {
            let mut role = self.role(path, *node, record.is_some());
            if role == Role::Id {
                if has_id || record.is_none() {
                    role = Role::Ignore;
                }
                has_id = true;
            }
            roles.push((path.clone(), role));
        }
        if record.is_some() && !has_id {
            // none is called an id: one that is code and never the same
            let id = roles.iter().zip(&fields).position(|((_, role), (_, n))| {
                let texts = &self.nodes[*n].texts;
                let different = texts.iter().collect::<HashSet<_>>().len();
                *role == Role::Ignore
                    && texts.len() >= 2
                    && share(texts, |t| !is_prose(t)) > 0.9
                    && different * 10 > texts.len() * 9
            });
            if let Some(i) = id {
                roles[i].1 = Role::Id;
            }
        }
        if !roles.iter().any(|(_, r)| *r == Role::Translate) {
            // none is called a text: the one with the most of it
            let mut best = (0.0, None);
            for (i, ((_, role), (_, n))) in roles.iter().zip(&fields).enumerate() {
                let prose = share(&self.nodes[*n].texts, is_prose);
                if *role == Role::Ignore && prose > best.0 {
                    best = (prose, Some(i));
                }
            }
            if let Some(i) = best.1 {
                roles[i].1 = Role::Translate;
            }
        }
        Fields {
            record: record.map(str::to_owned),
            roles,
        }
    }

    fn role(&self, path: &str, node: usize, in_records: bool) -> Role {
        let name = last(self.path(node)).trim_start_matches('@');
        let name = name.split_once(':').map_or(name, |(_, n)| n);
        let name: String = name
            .to_lowercase()
            .chars()
            .filter(char::is_ascii_lowercase)
            .collect();
        let name = name.as_str();
        let node = &self.nodes[node];
        let texts = &node.texts;
        let pixels = name.contains("pixel") || name.ends_with("px") || name.ends_with("maxwidth");
        if pixels && share(texts, is_number) >= 0.9 {
            return Role::MaxWidth;
        }
        if ["textstyle", "fontstyle"].contains(&name) {
            return Role::Style;
        }
        if LIMITS.contains(&name) || name.starts_with("maxlen") || name.ends_with("limit") {
            return if share(texts, is_number) >= 0.9 {
                Role::MaxLength
            } else {
                Role::Ignore
            };
        }
        let id = name.len() > 2 && (name.ends_with("id") || name.ends_with("key"));
        if in_records && (IDS.contains(&name) || id) {
            return Role::Id;
        }
        if COMMENTS.contains(&name) || name.ends_with("comment") || name.ends_with("note") {
            return Role::Comment;
        }
        if NOTHING.contains(&name) || texts.is_empty() {
            return Role::Ignore;
        }
        let prose = share(texts, is_prose);
        let (least, words) = if TEXTS.contains(&name) || path == "." {
            (0.3, 0.0)
        } else if node.attribute {
            (0.8, 0.5)
        } else {
            (0.5, 0.2)
        };
        if prose >= least && share(texts, |t| t.trim().contains(' ')) >= words {
            Role::Translate
        } else {
            Role::Ignore
        }
    }
}

const IDS: [&str; 14] = [
    "key",
    "id",
    "name",
    "code",
    "uid",
    "guid",
    "identifier",
    "resname",
    "stringid",
    "textid",
    "token",
    "ref",
    "msgid",
    "msgctxt",
];
const COMMENTS: [&str; 16] = [
    "comment",
    "comments",
    "note",
    "notes",
    "description",
    "desc",
    "hint",
    "remark",
    "remarks",
    "info",
    "context",
    "devnote",
    "developernote",
    "explanation",
    "instructions",
    "screenshot",
];
const LIMITS: [&str; 12] = [
    "maxlen",
    "maxlength",
    "maxchars",
    "maxcharacters",
    "charlimit",
    "characterlimit",
    "charactercount",
    "limit",
    "length",
    "maxsize",
    "maxwidth",
    "max",
];
const TEXTS: [&str; 25] = [
    "value",
    "text",
    "string",
    "translation",
    "source",
    "target",
    "content",
    "message",
    "msg",
    "label",
    "title",
    "body",
    "caption",
    "tooltip",
    "msgstr",
    "english",
    "en",
    "phrase",
    "sentence",
    "dialogue",
    "dialog",
    "line",
    "subtitle",
    "header",
    "summary",
];
const NOTHING: [&str; 38] = [
    "lang",
    "language",
    "locale",
    "xmllang",
    "type",
    "version",
    "date",
    "modified",
    "created",
    "author",
    "status",
    "state",
    "color",
    "colour",
    "font",
    "size",
    "width",
    "height",
    "x",
    "y",
    "index",
    "order",
    "count",
    "enabled",
    "visible",
    "hidden",
    "translate",
    "approved",
    "file",
    "path",
    "url",
    "href",
    "src",
    "image",
    "icon",
    "sound",
    "audio",
    "speaker",
];

fn share(texts: &[&str], test: impl Fn(&str) -> bool) -> f64 {
    if texts.is_empty() {
        return 0.0;
    }
    let n = texts.iter().filter(|t| test(t)).count();
    #[expect(clippy::cast_precision_loss, reason = "there are at most 500")]
    let share = n as f64 / texts.len() as f64;
    share
}

#[expect(clippy::unwrap_used, reason = "tested below")]
static NUMBER: LazyLock<regex::Regex> =
    LazyLock::new(|| regex::Regex::new(r"^[+-]?\d+(?:[.,]\d+)?$").unwrap());
/// One word that is code: with an underscore, a dot, a slash, or capitals inside.
#[expect(clippy::unwrap_used, reason = "tested below")]
static CODE: LazyLock<regex::Regex> = LazyLock::new(|| {
    regex::Regex::new(r"^(?-u:[\w.:/\\#\-])*(?-u:[_.:/\\#]|[a-z][A-Z])(?-u:[\w.:/\\#\-])*$")
        .unwrap()
});

fn is_number(t: &str) -> bool {
    NUMBER.is_match(t)
}

/// For people: letters, and words with spaces or one that is not code.
fn is_prose(t: &str) -> bool {
    let yes_no = ["true", "false", "yes", "no", "on", "off", "0", "1"];
    t.contains(char::is_alphabetic)
        && !yes_no.iter().any(|w| t.eq_ignore_ascii_case(w))
        && !is_number(t)
        && (t.contains(' ') || !CODE.is_match(t))
}

/// What the fields of a file seem to be.
pub(super) fn guess(walk: &Walk) -> Fields {
    let s = Structure::of(walk);
    let record = s.records().first().map(|&n| s.path(n));
    s.guess(record)
}

/// The same with a record that a person chose.
pub(super) fn guess_for(walk: &Walk, record: Option<&str>) -> Fields {
    Structure::of(walk).guess(record)
}

/// The paths that can be a record.
pub(super) fn records(walk: &Walk) -> Vec<String> {
    let s = Structure::of(walk);
    s.records()
        .into_iter()
        .map(|n| s.path(n).to_owned())
        .collect()
}

/// The fields of the file with what is in them.
pub(super) fn list(walk: &Walk, fields: &Fields) -> Vec<Field> {
    let s = Structure::of(walk);
    s.fields(fields.record.as_deref())
        .into_iter()
        .map(|(path, n)| Field {
            role: fields.role(&path),
            path,
            count: s.nodes[n].count.max(s.nodes[n].texts.len()),
            example: s.nodes[n].texts.first().copied().unwrap_or_default().into(),
        })
        .collect()
}

/// What looks like text and is in no record, so that nobody misses it.
pub(super) fn left_out(walk: &Walk, fields: &Fields) -> Vec<Field> {
    let s = Structure::of(walk);
    s.order
        .iter()
        .copied()
        .filter(|&n| {
            let node = &s.nodes[n];
            (node.attribute || !node.has_elements)
                && fields.relative(s.path(n)).is_none()
                && s.role(s.path(n), n, true) == Role::Translate
        })
        .map(|n| Field {
            path: s.path(n).to_owned(),
            role: Role::Ignore,
            count: s.nodes[n].count,
            example: s.nodes[n].texts.first().copied().unwrap_or_default().into(),
        })
        .collect()
}

/// The units of a file, and the value where each one is.
pub(super) fn units<'a>(walk: &'a Walk, fields: &Fields) -> Vec<(Unit, &'a Value)> {
    let roles: Vec<Option<(&str, Role)>> = walk
        .paths
        .iter()
        .map(|p| {
            let path = fields.relative(p)?;
            Some((path, fields.role(path)))
        })
        .collect();
    let mut out = Vec::new();
    let mut open: Option<Vec<&Value>> = None;
    let mut depth = 0;
    for event in &walk.events {
        let record = |p: usize| fields.record.as_ref() == Some(&walk.paths[p]);
        match event {
            Event::Open(p) if record(*p) => {
                // a record inside itself belongs to the outer one
                depth += 1;
                open.get_or_insert_default();
            }
            Event::Value(v) => match &mut open {
                Some(values) => values.push(v),
                None if fields.record.is_none() => one_record(&[v], &roles, &mut out),
                None => {}
            },
            Event::Close(p) if record(*p) => {
                depth -= 1;
                if depth == 0
                    && let Some(values) = open.take()
                {
                    one_record(&values, &roles, &mut out);
                }
            }
            _ => {}
        }
    }
    unique_keys(out.iter_mut().map(|(u, _)| &mut u.key));
    out
}

fn one_record<'a>(
    values: &[&'a Value],
    roles: &[Option<(&str, Role)>],
    out: &mut Vec<(Unit, &'a Value)>,
) {
    let mut ids: Vec<&str> = Vec::new();
    let mut comments: Vec<&str> = Vec::new();
    let mut max_length = None;
    let mut room = Room::default();
    let mut texts: Vec<(&str, &Value)> = Vec::new();
    for v in values {
        let Some((path, role)) = roles[v.path] else {
            continue;
        };
        let text = v.text.trim();
        match role {
            Role::Translate => texts.push((path, v)),
            Role::Id if !text.is_empty() => ids.push(text),
            Role::Comment if !text.is_empty() => comments.push(text),
            Role::MaxLength if max_length.is_none() => max_length = limit(text),
            Role::MaxWidth if room.width.is_none() => room.width = limit(text),
            Role::Style if room.style.is_none() && !text.is_empty() => {
                room.style = Some(text.to_owned());
            }
            _ => {}
        }
    }
    let id = ids.join(" / ");
    let one = texts.len() == 1;
    for (path, v) in texts {
        if v.text.trim().is_empty() || !v.writable {
            continue;
        }
        let id = match (one, id.is_empty()) {
            (true, _) => id.clone(),
            (false, true) => path.to_owned(),
            (false, false) => format!("{id} / {path}"),
        };
        let key = if !v.key.is_empty() {
            v.key.clone()
        } else if id.is_empty() {
            path.to_owned()
        } else {
            id.clone()
        };
        out.push((
            Unit {
                key,
                id,
                source: Text::from(normal(&v.text).as_str()),
                notes: (!comments.is_empty())
                    .then(|| Note {
                        kind: NoteKind::Developer,
                        text: normal(&comments.join("\n")),
                    })
                    .into_iter()
                    .collect(),
                max_length,
                room: room.clone(),
                ..Unit::default()
            },
            v,
        ));
    }
}

/// A length limit as people write it: "20", "20.0", "20 characters".
pub(super) fn limit(text: &str) -> Option<u32> {
    let digits: String = text
        .trim()
        .chars()
        .take_while(char::is_ascii_digit)
        .collect();
    digits.parse().ok().filter(|n| *n > 0)
}

/// The text with the changed values in it. `put` writes one as the format needs it.
pub(super) fn write(
    text: &str,
    walk: &Walk,
    fields: &Fields,
    changes: &Changes,
    put: impl Fn(&Value, &str) -> String,
) -> String {
    let crlf = text.contains("\r\n");
    let edits = units(walk, fields)
        .into_iter()
        .filter_map(|(unit, v)| {
            let new = replaced(&unit, changes)?.written();
            let new = if v.text.contains("\r\n") || (crlf && !v.text.contains('\n')) {
                new.replace('\n', "\r\n")
            } else {
                new
            };
            Some((v.place.clone(), put(v, &new)))
        })
        .collect();
    edited(text, edits)
}

/// The text that takes the place of the source, if there is one and it is another.
pub(super) fn replaced<'a>(unit: &Unit, changes: &'a Changes) -> Option<&'a Text> {
    let Change { parts, .. } = changes.get(&unit.key)?;
    parts
        .first()?
        .as_ref()
        .filter(|t| t.written() != unit.source.written())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_prose() {
        for t in ["Quit", "Save file", "¿Qué?", "true love"] {
            assert!(is_prose(t), "{t}");
        }
        for t in [
            "_txt_Quit",
            "ui.menu",
            "menuOpen",
            "12",
            "1,5",
            "TRUE",
            "—",
            "",
        ] {
            assert!(!is_prose(t), "{t}");
        }
        assert_eq!(limit("20 characters"), Some(20));
        assert_eq!((limit("-1"), limit("0"), limit("")), (None, None, None));
    }
}
