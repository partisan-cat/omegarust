// SPDX-License-Identifier: GPL-3.0-or-later
//! A review file as XLIFF, for other translation programs: a unit for each segment, with its key as the name. Each tag
//! is an inline code that has its own text, so that any program shows it and gives it back.

use std::{collections::HashMap, fmt::Write as _};

use super::{About, Back, KIT, Key, Kind, More, Piece, Row, comment_lines, escaped, status};
use crate::{
    Result, Tag, Text,
    formats::{
        Format, Options as Reading,
        xml::{self, Token, Tokens, local, value},
    },
    text::Piece as Part,
    tm::{Offer, shelf::From},
};

/// The states of a segment that nobody, the translator, and the reviewers confirmed.
const OLD: [&str; 4] = ["new", "translated", "signed-off", "final"];
const NEW: [&str; 4] = ["initial", "translated", "reviewed", "final"];

/// How far a row is confirmed.
fn level(row: &Row) -> usize {
    row.steps.iter().rposition(|d| *d).map_or(0, |n| n + 1)
}

/// The tags of a row, each with its number: those of the source, and what else the translation has.
struct Codes(Vec<Tag>);

impl Codes {
    fn of(row: &Row, target: &Text) -> Self {
        let mut out: Vec<Tag> = row.source.tags().to_vec();
        let more = target
            .tags()
            .iter()
            .filter(|t| !row.source.tags().contains(t));
        out.extend(more.cloned());
        Self(out)
    }

    fn written(&self, text: &Text, two: bool) -> String {
        let mut used: HashMap<usize, usize> = HashMap::new();
        let mut out = String::new();
        for part in text.pieces() {
            match part {
                Part::Chars(s) => out += &escaped(s),
                Part::Tag(tag) => {
                    let n = self.0.iter().position(|t| t == tag).unwrap_or_default();
                    let times = used.entry(n).or_default();
                    *times += 1;
                    let again = if *times > 1 {
                        format!("-{times}")
                    } else {
                        String::new()
                    };
                    let n = n + 1;
                    let mut one = Text::default();
                    one.push_numbered(tag.kind, &tag.code, tag.number);
                    let name = escaped(&one.spelled());
                    if two {
                        let _ = write!(
                            out,
                            "<ph id=\"t{n}{again}\" dataRef=\"d{n}\" disp=\"{name}\"/>"
                        );
                    } else {
                        let code = escaped(&tag.code);
                        let _ = write!(
                            out,
                            "<ph id=\"t{n}{again}\" equiv-text=\"{name}\">{code}</ph>"
                        );
                    }
                }
            }
        }
        out
    }
}

/// A text of a match: its tags are what they are, as they are not those of the segment.
fn foreign(text: &Text) -> String {
    let mut out = String::new();
    for (n, part) in text.pieces().enumerate() {
        match part {
            Part::Chars(s) => out += &escaped(s),
            Part::Tag(tag) => {
                let _ = write!(out, "<ph id=\"m{n}\">{}</ph>", escaped(&tag.code));
            }
        }
    }
    out
}

/// The matches of a segment, for programs that show those of the file.
fn matches(offers: &[Offer]) -> String {
    let mut out = String::new();
    for o in offers {
        let from = match &o.from {
            From::Project => String::new(),
            From::Memory(name) => format!(" origin=\"{}\"", escaped(name)),
        };
        let e = &o.found.entry;
        let _ = write!(
            out,
            "        <alt-trans match-quality=\"{}\"{from}>\n          <source xml:space=\"preserve\">{}</source>\n          \
             <target xml:space=\"preserve\">{}</target>\n        </alt-trans>\n",
            o.found.rate.min(100),
            foreign(&e.source),
            foreign(&e.target)
        );
    }
    out
}

pub(super) fn write(rows: &[Row], about: &About, kind: Kind, more: Option<More<'_>>) -> String {
    let (from, to) = (escaped(about.source.code()), escaped(about.target.code()));
    let document = escaped(&about.document);
    let note = escaped(&format!("{}: {}", about.project, about.person));
    let mut out = String::from("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n");
    let two = kind != Kind::Xliff12;
    let kit = more.map(|m| escaped(m.kit)).unwrap_or_default();
    if two {
        let kit = if kit.is_empty() {
            kit
        } else {
            format!("      <note category=\"{KIT}\">{kit}</note>\n")
        };
        let version = if kind == Kind::Xliff20 { "2.0" } else { "2.2" };
        let _ = write!(
            out,
            "<xliff xmlns=\"urn:oasis:names:tc:xliff:document:{version}\" version=\"{version}\" srcLang=\"{from}\" \
             trgLang=\"{to}\">\n  <file id=\"f1\" original=\"{document}\">\n    <notes>\n      <note>{note}</note>\n{kit}    \
             </notes>\n"
        );
    } else {
        let kit = if kit.is_empty() {
            kit
        } else {
            format!(" build-num=\"{kit}\"")
        };
        let _ = write!(
            out,
            "<xliff version=\"1.2\" xmlns=\"urn:oasis:names:tc:xliff:document:1.2\">\n  <file original=\"{document}\" \
             source-language=\"{from}\" target-language=\"{to}\" datatype=\"plaintext\" product-name=\"OmegaQ\"{kit}>\n    \
             <header>\n      <note>{note}</note>\n    </header>\n    <body>\n"
        );
    }
    for row in rows {
        let target = row.target.text();
        let codes = Codes::of(row, &target);
        let source = codes.written(&row.source, two);
        let key = row.key.written();
        let name = if row.name.is_empty() {
            String::new()
        } else {
            let attribute = if two { "name" } else { "resname" };
            format!(" {attribute}=\"{}\"", escaped(&row.name))
        };
        let locked = if row.locked { " translate=\"no\"" } else { "" };
        let mut about = vec![format!("#{}", row.number)];
        about.extend(Some(status(row)).filter(|s| !s.is_empty()));
        about.extend(Some(comment_lines(row)).filter(|s| !s.is_empty()));
        let about = escaped(&about.join("\n"));
        let translated = codes.written(&target, two);
        if two {
            let _ = write!(
                out,
                "    <unit id=\"{key}\"{name}{locked}>\n      <notes>\n        <note>{about}</note>\n      </notes>\n"
            );
            if !codes.0.is_empty() {
                out += "      <originalData>\n";
                for (n, tag) in codes.0.iter().enumerate() {
                    let _ = writeln!(
                        out,
                        "        <data id=\"d{}\" xml:space=\"preserve\">{}</data>",
                        n + 1,
                        escaped(&tag.code)
                    );
                }
                out += "      </originalData>\n";
            }
            let state = NEW[if target.is_empty() { 0 } else { level(row) }];
            let _ = write!(
                out,
                "      <segment state=\"{state}\">\n        <source xml:space=\"preserve\">{source}</source>\n"
            );
            if !target.is_empty() {
                let _ = writeln!(
                    out,
                    "        <target xml:space=\"preserve\">{translated}</target>"
                );
            }
            out += "      </segment>\n    </unit>\n";
        } else {
            let _ = write!(
                out,
                "      <trans-unit id=\"{key}\"{name}{locked}>\n        <source xml:space=\"preserve\">{source}</source>\n"
            );
            // also an empty one: a program that finds a state sets it
            let state = OLD[if target.is_empty() { 0 } else { level(row) }];
            let _ = writeln!(
                out,
                "        <target xml:space=\"preserve\" state=\"{state}\">{translated}</target>"
            );
            // the matches come before the notes, as the standard has them
            let offers = more.and_then(|m| m.offers.get(&row.key.segment));
            out += &matches(offers.map_or(&[], Vec::as_slice));
            let _ = write!(out, "        <note>{about}</note>\n      </trans-unit>\n");
        }
    }
    out + if two {
        "  </file>\n</xliff>\n"
    } else {
        "    </body>\n  </file>\n</xliff>\n"
    }
}

/// How far each unit is confirmed, as the file says.
fn levels(text: &str) -> Result<HashMap<String, u8>> {
    let mut out = HashMap::new();
    let mut tokens = Tokens::new(text);
    let mut unit = String::new();
    // a match has a state of its own
    let mut within = false;
    while let Some((token, _)) = tokens.next()? {
        let (name, tag) = match token {
            Token::Start { name, tag, .. } => (name, tag),
            Token::End { name, .. } => {
                within &= local(name) != "alt-trans";
                continue;
            }
            _ => continue,
        };
        match local(name) {
            "unit" | "trans-unit" => {
                unit = value(tag, "id").unwrap_or_default();
                if value(tag, "approved").as_deref() == Some("yes") {
                    out.insert(unit.clone(), 1);
                }
            }
            "alt-trans" => within = true,
            "segment" | "target" if !within => {
                if let Some(state) = value(tag, "state") {
                    let level = match state.as_str() {
                        "translated" | "needs-review-translation" => 1,
                        "signed-off" | "reviewed" => 2,
                        "final" => 3,
                        _ => 0,
                    };
                    let now: &mut u8 = out.entry(unit.clone()).or_default();
                    *now = level.max(*now);
                }
            }
            _ => {}
        }
    }
    Ok(out)
}

/// A text of the file, spelled out with the names of OmegaQ's own tags.
fn spelled(text: &Text, names: &HashMap<String, String>) -> String {
    let mut out = String::new();
    for part in text.pieces() {
        match part {
            Part::Chars(s) => out += s,
            Part::Tag(tag) => {
                // of `t2-2`, a second one, the first is meant
                let id = value(&tag.code, "id").unwrap_or_default();
                let id = id.split('-').next().unwrap_or_default().to_owned();
                match names.get(&id) {
                    Some(name) => out += name,
                    // a tag of the other program: what it has inside, if anything
                    None if tag.kind.is_text() => out += &tag.code,
                    None => {}
                }
            }
        }
    }
    out
}

pub(super) fn read(bytes: &[u8]) -> Result<Vec<Back>> {
    let text = xml::decode(bytes)?.text;
    let levels = levels(&text)?;
    // the names of the tags are in the file itself: another program may have left them out of the translation
    let mut names: HashMap<String, HashMap<String, String>> = HashMap::new();
    let mut tokens = Tokens::new(&text);
    let mut unit = String::new();
    while let Some((token, _)) = tokens.next()? {
        if let Token::Start { name, tag, .. } = token {
            match local(name) {
                "unit" | "trans-unit" => unit = value(tag, "id").unwrap_or_default(),
                "ph" => {
                    let id = value(tag, "id").unwrap_or_default();
                    let name = value(tag, "equiv-text").or_else(|| value(tag, "disp"));
                    if let (Some(name), false) = (name, id.contains('-')) {
                        let of_unit = names.entry(unit.clone()).or_default();
                        of_unit.entry(id).or_insert(name);
                    }
                }
                _ => {}
            }
        }
    }
    let contents = Format::Xliff.read(bytes, &Reading::default())?;
    let none = HashMap::new();
    let mut out = Vec::new();
    for u in contents.units {
        let Some(key) = Key::read(&u.key) else {
            continue;
        };
        let id = u.key.rsplit('\u{4}').next().unwrap_or_default();
        let names = names.get(id).unwrap_or(&none);
        let whole = if u.parts.is_empty() {
            u.target.as_ref().map(|t| spelled(t, names))
        } else {
            // the other program cut it: all of its parts, or it is not finished
            let parts = u.parts.iter().map(|p| p.target.as_ref());
            let parts: Option<Vec<String>> = parts.map(|t| Some(spelled(t?, names))).collect();
            parts.map(|p| p.concat())
        };
        // an empty one clears nothing
        let Some(text) = whole.filter(|t| !t.trim().is_empty()) else {
            continue;
        };
        out.push(Back {
            key,
            pieces: vec![Piece {
                text,
                ..Piece::default()
            }],
            comments: Vec::new(),
            level: Some(levels.get(id).copied().unwrap_or(0)),
            has_marks: false,
        });
    }
    Ok(out)
}
