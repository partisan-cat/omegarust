// SPDX-License-Identifier: GPL-3.0-or-later
//! PO, the files of GNU gettext.
//!
//! What a segment is follows OmegaT's `PoFilter` (Copyright (C) 2000-2006 Keith Godfrey and Maxym Mykhalchuk;
//! 2006-2008 Thomas Huriaux, Martin Fleurke, Alex Buloichik and others; GPL-3.0-or-later). The reading and the
//! writing are new: only the `msgstr` lines of changed entries are touched.

use std::{ops::Range, sync::LazyLock};

use regex::Regex;

use super::{
    Change, Changes, Contents, Note, NoteKind, Options, Unit, edited, encoding::Decoded, normal,
    unique_keys,
};
use crate::{Error, Language, Result, Tag, TagKind, Text, language::MOST_PLURALS, text::Piece};

/// Placeholders of printf and its relatives, as OmegaT marks them.
static PRINTF: LazyLock<Option<Regex>> = LazyLock::new(|| {
    Regex::new(r"%([1-9]+\$)?([+-])?('.)?(-)?([0-9]*)(\.[0-9]*)?[bcdeEfFgGinopsuxX%]").ok()
});
/// The key of the header; no context can start like this, since `U+0004` parts it from the text.
pub(crate) const HEADER: &str = "\u{4}header";

/// A string of the file: its raw characters (escapes not undone) and the lines it takes, last line end not included.
#[derive(Debug, Default, Clone)]
struct Lines {
    raw: String,
    range: Range<usize>,
}

#[derive(Debug, Default)]
struct Entry {
    /// `#,` lines: where, and the flags.
    flags: Vec<(Range<usize>, String)>,
    /// `#|` lines, line ends included.
    old_lines: Vec<Range<usize>>,
    old_id: String,
    notes: Vec<(NoteKind, String)>,
    context: Option<Lines>,
    id: Option<Lines>,
    plural: Option<Lines>,
    /// The number of the form, and its text; no number when there is no plural.
    strs: Vec<(Option<u8>, Lines)>,
}

impl Entry {
    fn is_header(&self) -> bool {
        self.context.is_none() && self.id.as_ref().is_some_and(|i| i.raw.is_empty())
    }

    fn fuzzy(&self) -> bool {
        self.flags
            .iter()
            .any(|(_, f)| f.split(',').any(|f| f.trim() == "fuzzy"))
    }

    /// The text of a plural form, or of the entry (`None`).
    fn str(&self, form: Option<u8>) -> Option<&Lines> {
        self.strs
            .iter()
            .find(|(f, _)| f.unwrap_or(0) == form.unwrap_or(0))
            .map(|(_, l)| l)
    }

    /// Where the first line that is not a comment starts.
    fn start(&self) -> Option<usize> {
        self.context
            .as_ref()
            .or(self.id.as_ref())
            .map(|l| l.range.start)
    }

    fn end(&self) -> usize {
        [&self.context, &self.id, &self.plural]
            .into_iter()
            .flatten()
            .chain(self.strs.iter().map(|(_, l)| l))
            .map(|l| l.range.end)
            .max()
            .unwrap_or_default()
    }
}

/// Which string a line with nothing but `"..."` goes on with.
#[derive(Clone, Copy, PartialEq)]
enum In {
    Nothing,
    Context,
    Id,
    Plural,
    Str,
    OldId,
}

fn entries(text: &str) -> Vec<Entry> {
    let mut out: Vec<Entry> = Vec::new();
    let mut e = Entry::default();
    let mut inside = In::Nothing;
    let mut at = 0;
    for full in text.split_inclusive('\n') {
        let start = at;
        at += full.len();
        let line = full.trim();
        let end = start + full.trim_end_matches(['\n', '\r']).len();

        // a comment, a context or an id after a translation starts the next entry
        let next = line.is_empty()
            || (!e.strs.is_empty()
                && (line.starts_with('#')
                    || line.starts_with("msgctxt")
                    || (line.starts_with("msgid") && !line.starts_with("msgid_plural"))))
            || line.starts_with("#~");
        if next {
            let done = std::mem::take(&mut e);
            if done.id.is_some() {
                out.push(done);
            }
            inside = In::Nothing;
        }
        if line.is_empty() || line.starts_with("#~") {
            continue;
        }

        if let Some(comment) = line.strip_prefix('#') {
            let kind = comment.chars().next();
            let rest = comment.get(1..).unwrap_or_default();
            inside = match kind {
                Some(',') => {
                    e.flags.push((start..at, rest.to_owned()));
                    In::Nothing
                }
                Some('|') => {
                    e.old_lines.push(start..at);
                    let rest = rest.trim_start();
                    if let Some(s) = rest.strip_prefix("msgid ").and_then(quoted) {
                        e.old_id.push_str(s);
                        In::OldId
                    } else {
                        if let (In::OldId, Some(s)) = (inside, quoted(rest)) {
                            e.old_id.push_str(s);
                            In::OldId
                        } else {
                            In::Nothing
                        }
                    }
                }
                Some('.') => {
                    e.notes.push((NoteKind::Developer, rest.trim().to_owned()));
                    In::Nothing
                }
                Some(':') => {
                    e.notes.push((NoteKind::Reference, rest.trim().to_owned()));
                    In::Nothing
                }
                Some(c) if c.is_whitespace() => {
                    e.notes.push((NoteKind::Translator, rest.trim().to_owned()));
                    In::Nothing
                }
                _ => In::Nothing,
            };
            continue;
        }

        if line.starts_with('"') {
            let into = match inside {
                In::Context => e.context.as_mut(),
                In::Id => e.id.as_mut(),
                In::Plural => e.plural.as_mut(),
                In::Str => e.strs.last_mut().map(|(_, l)| l),
                In::Nothing | In::OldId => None,
            };
            if let (Some(l), Some(s)) = (into, quoted(line)) {
                l.raw.push_str(s);
                l.range.end = end;
            }
            continue;
        }

        let word = line
            .split(|c: char| c.is_whitespace() || c == '[' || c == '"')
            .next();
        let word = word.unwrap_or_default();
        let mut rest = &line[word.len()..];
        let mut form = None;
        if word == "msgstr" && rest.starts_with('[') {
            let Some((number, after)) = rest[1..].split_once(']') else {
                continue;
            };
            form = number.trim().parse::<u8>().ok();
            if form.is_none() {
                continue;
            }
            rest = after;
        }
        let Some(s) = quoted(rest) else {
            continue;
        };
        let lines = Lines {
            raw: s.to_owned(),
            range: start..end,
        };
        inside = match word {
            "msgctxt" => {
                e.context = Some(lines);
                In::Context
            }
            "msgid" => {
                e.id = Some(lines);
                In::Id
            }
            "msgid_plural" => {
                e.plural = Some(lines);
                In::Plural
            }
            "msgstr" => {
                e.strs.push((form, lines));
                In::Str
            }
            _ => In::Nothing,
        };
    }
    if e.id.is_some() {
        out.push(e);
    }
    out
}

/// What is between the first and the last quotation mark, if the line is that and nothing else.
fn quoted(s: &str) -> Option<&str> {
    let s = s.trim();
    (s.len() >= 2).then(|| s.strip_prefix('"')?.strip_suffix('"'))?
}

/// The text of a string: `\n`, `\t`, `\"` and `\\` undone, other escapes and placeholders as tags.
fn unescape(raw: &str) -> Text {
    let mut out = Text::default();
    let mut plain = String::new();
    let mut chars = raw.chars().peekable();
    while let Some(c) = chars.next() {
        if c != '\\' {
            plain.push(c);
            continue;
        }
        match chars.next() {
            Some('n') => plain.push('\n'),
            Some('t') => plain.push('\t'),
            Some('"') => plain.push('"'),
            Some('\\') => plain.push('\\'),
            Some(e) => {
                let mut code = format!("\\{e}");
                let more: fn(&char) -> bool = match e {
                    'x' => char::is_ascii_hexdigit,
                    '0'..='7' => |c| ('0'..='7').contains(c),
                    _ => |_| false,
                };
                let most = if e == 'x' { 2 } else { 4 };
                while let Some(d) = chars.next_if(|c| more(c) && code.len() < 2 + most) {
                    code.push(d);
                }
                out.push_str(&normal(&std::mem::take(&mut plain)));
                out.push_tag(TagKind::Literal, &code);
            }
            None => plain.push('\\'),
        }
    }
    out.push_str(&normal(&plain));
    out.with_literals(|s| {
        PRINTF
            .as_ref()
            .map(|p| p.find_iter(s).map(|m| m.range()).collect())
            .unwrap_or_default()
    })
    .renumbered()
}

fn escape(text: &Text) -> String {
    let mut out = String::new();
    for piece in text.pieces() {
        match piece {
            // an escape of the file, as it was
            Piece::Tag(Tag { code, .. }) if code.starts_with('\\') => out.push_str(code),
            Piece::Tag(Tag { code: s, .. }) => escape_into(s, &mut out),
            Piece::Chars(s) => escape_into(s, &mut out),
        }
    }
    out
}

fn escape_into(s: &str, out: &mut String) {
    for c in s.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            '\r' => out.push_str("\\r"),
            c => out.push(c),
        }
    }
}

/// `msgstr "..."`; a text of several lines has a line of the file for each, as gettext writes it.
fn msgstr(form: Option<u8>, raw: &str, eol: &str) -> String {
    let mut out = match form {
        Some(n) => format!("msgstr[{n}] \""),
        None => "msgstr \"".to_owned(),
    };
    // an escaped "\" before an "n" is not a line end
    let mut cuts = Vec::new();
    let mut escaped = false;
    for (i, c) in raw.char_indices() {
        if escaped && c == 'n' {
            cuts.push(i + 1);
        }
        escaped = c == '\\' && !escaped;
    }
    cuts.retain(|&c| c < raw.len());
    if cuts.is_empty() {
        out.push_str(raw);
    } else {
        let mut at = 0;
        for cut in cuts.into_iter().chain([raw.len()]) {
            out.push('"');
            out.push_str(eol);
            out.push('"');
            out.push_str(&raw[at..cut]);
            at = cut;
        }
    }
    out.push('"');
    out
}

/// The `charset` of the header.
static CHARSET: LazyLock<Option<regex::bytes::Regex>> = LazyLock::new(|| {
    regex::bytes::Regex::new(r#"(?i)"\s*Content-Type:[^"\n]*charset=([A-Za-z0-9_.:-]+)"#).ok()
});

/// The file's text, by the `charset` of its header.
fn decode(bytes: &[u8]) -> Result<Decoded> {
    let declared = CHARSET
        .as_ref()
        .and_then(|r| r.captures(bytes))
        .and_then(|c| String::from_utf8(c[1].to_vec()).ok())
        // the word a new template has there
        .filter(|c| !c.eq_ignore_ascii_case("CHARSET"));
    Decoded::new(bytes, declared.as_deref())
}

/// The new file, in its own encoding; in UTF-8, and its header says so, when that one lacks a character.
fn encode(file: &Decoded, text: String) -> Vec<u8> {
    if let Ok(bytes) = file.encode(&text) {
        return bytes;
    }
    let mut out = text.into_bytes();
    let place = CHARSET
        .as_ref()
        .and_then(|r| r.captures(&out)?.get(1))
        .map(|m| m.range());
    // where the header says nothing, the file is UTF-8 as it is
    if let Some(place) = place {
        out.splice(place, *b"UTF-8");
    }
    out
}

/// The units of an entry.
fn units(entry: &Entry, options: &Options) -> Vec<Unit> {
    let Some(id) = &entry.id else {
        return Vec::new();
    };
    if entry.is_header() {
        // "%10" in the rule for plurals is no placeholder
        let source = entry
            .str(None)
            .map(|s| Text::from(unescape(&s.raw).spelled().as_str()))
            .unwrap_or_default();
        return if options.po_header {
            vec![Unit {
                key: HEADER.to_owned(),
                // the only unit of a PO file that has a name
                id: "header".to_owned(),
                source,
                whole: true,
                ..Unit::default()
            }]
        } else {
            Vec::new()
        };
    }
    let context = entry
        .context
        .as_ref()
        .map(|c| unescape(&c.raw).spelled())
        .unwrap_or_default();
    let mut notes: Vec<Note> = Vec::new();
    for kind in [
        NoteKind::Translator,
        NoteKind::Developer,
        NoteKind::Reference,
    ] {
        let lines: Vec<&str> = entry
            .notes
            .iter()
            .filter(|(k, _)| *k == kind)
            .map(|(_, t)| t.as_str())
            .collect();
        if !lines.is_empty() {
            notes.push(Note {
                kind,
                text: normal(&lines.join("\n")),
            });
        }
    }
    let mut singular = unescape(&id.raw);
    let mut plural = entry.plural.as_ref().map(|p| unescape(&p.raw));
    // where there is no text yet, the name is shown: then somebody sees that it is missing
    let text = |form| entry.str(form).filter(|s| !s.raw.is_empty());
    let mut name = String::new();
    if options.po_names {
        if let Some(s) = text(None) {
            name = singular.spelled();
            singular = unescape(&s.raw);
        }
        if let (Some(p), Some(s)) = (&mut plural, text(Some(1)).or(text(None))) {
            *p = unescape(&s.raw);
        }
    }
    let forms: Vec<Option<u8>> = match plural {
        Some(_) => (0..MOST_PLURALS).map(Some).collect(),
        None => vec![None],
    };
    forms
        .into_iter()
        .map(|form| {
            let mut key = format!("{context}\u{4}{}", id.raw);
            if let Some(n) = form {
                key.push('\u{4}');
                key.push_str(&n.to_string());
            }
            let mut notes = notes.clone();
            if let (Some(0), Some(p)) = (form, &plural) {
                notes.insert(
                    0,
                    Note {
                        kind: NoteKind::Plural,
                        text: p.spelled(),
                    },
                );
            }
            let source = match (&plural, form) {
                (Some(p), Some(1..)) => p,
                _ => &singular,
            };
            Unit {
                key,
                id: name.clone(),
                context: context.clone(),
                form,
                source: source.clone(),
                target: text(form)
                    .filter(|_| !options.po_names)
                    .map(|s| unescape(&s.raw).numbered_like(source)),
                fuzzy: entry.fuzzy() && !options.po_names,
                previous: (!options.po_names && !entry.old_id.is_empty())
                    .then(|| unescape(&entry.old_id).spelled()),
                notes,
                ..Unit::default()
            }
        })
        .collect()
}

struct Scan {
    file: Decoded,
    entries: Vec<(Entry, Vec<Unit>)>,
}

fn scan(bytes: &[u8], options: &Options) -> Result<Scan> {
    let file = decode(bytes)?;
    let mut entries: Vec<(Entry, Vec<Unit>)> = entries(&file.text)
        .into_iter()
        .map(|e| {
            let units = units(&e, options);
            (e, units)
        })
        .collect();
    if entries.is_empty() && !file.text.trim().is_empty() {
        return Err(Error::new("po.wrong", &[]));
    }
    // only the first entry without an id is the header
    let mut header = false;
    entries.retain(|(e, _)| !(e.is_header() && std::mem::replace(&mut header, true)));
    unique_keys(
        entries
            .iter_mut()
            .flat_map(|(_, units)| units.iter_mut().map(|u| &mut u.key)),
    );
    Ok(Scan { file, entries })
}

/// The value of a line of the header, and where it is.
fn field<'a>(header: &'a str, name: &str) -> Option<(Range<usize>, &'a str)> {
    let mut at = 0;
    for line in header.split_inclusive('\n') {
        if let Some(value) = line
            .get(..name.len())
            .filter(|n| n.eq_ignore_ascii_case(name))
            .and_then(|_| line[name.len()..].strip_prefix(':'))
        {
            let lead = value.len() - value.trim_start_matches([' ', '\t']).len();
            let start = at + name.len() + 1 + lead;
            let value = value[lead..].trim_end();
            return Some((start..start + value.len(), value));
        }
        at += line.len();
    }
    None
}

impl Scan {
    fn header(&self) -> Option<(&Entry, String)> {
        self.entries
            .iter()
            .map(|(e, _)| e)
            .find(|e| e.is_header())
            .and_then(|e| Some((e, unescape(&e.str(None)?.raw).spelled())))
    }

    fn language(&self) -> Option<Language> {
        let (_, header) = self.header()?;
        field(&header, "Language")?.1.parse().ok()
    }
}

/// How many forms the header says there are.
fn count_in(header: &str) -> Option<u8> {
    let (_, value) = field(header, "Plural-Forms")?;
    let (_, rest) = value.split_once("nplurals")?;
    let digits: String = rest
        .trim_start()
        .strip_prefix('=')?
        .trim_start()
        .chars()
        .take_while(char::is_ascii_digit)
        .collect();
    digits
        .parse()
        .ok()
        .filter(|n| (1..=MOST_PLURALS).contains(n))
}

/// How the header says it, if a person typed it or the file was already for this language.
fn own_plurals<'a>(header: &str, given: &'a str, target: &Language) -> Option<&'a str> {
    let (_, value) = field(given, "Plural-Forms")?;
    count_in(given)?;
    let typed = field(header, "Plural-Forms").is_none_or(|(_, old)| old != value);
    (typed || is_for(header, target)).then_some(value)
}

fn is_for(header: &str, target: &Language) -> bool {
    field(header, "Language")
        .and_then(|(_, l)| l.parse::<Language>().ok())
        .is_some_and(|l| l.same_base(target))
}

/// The plural forms of the translated file: `given` is the header's translation, or the header itself.
fn plurals_for(header: &str, given: &str, target: &Language) -> u8 {
    own_plurals(header, given, target)
        .and_then(|_| count_in(given))
        .or_else(|| target.plurals().map(|p| p.count))
        .or_else(|| count_in(given))
        .unwrap_or(2)
}

/// The header for a language: `given`, with the `Language` and the `Plural-Forms` that nobody typed.
fn header_for(header: &str, given: &str, target: &Language) -> String {
    let own = own_plurals(header, given, target).is_some();
    let mut out = given.to_owned();
    let mut code = target.gettext();
    // "es" typed for es-AR is what somebody wants
    let typed = given != header && is_for(given, target);
    match field(&out, "Language") {
        Some(_) if typed => {}
        Some((range, old)) => {
            if old.contains('-') {
                code = code.replace('_', "-");
            }
            out.replace_range(range, &code);
        }
        None => match field(&out, "Language-Team") {
            Some((range, _)) => out.insert_str(range.end, &format!("\nLanguage: {code}")),
            None => add_line(&mut out, &format!("Language: {code}")),
        },
    }
    if let (false, Some(plurals)) = (own, target.plurals()) {
        match field(&out, "Plural-Forms") {
            Some((range, _)) => out.replace_range(range, &plurals.to_string()),
            None => add_line(&mut out, &format!("Plural-Forms: {plurals}")),
        }
    }
    out
}

fn add_line(header: &mut String, line: &str) {
    if !header.is_empty() && !header.ends_with('\n') {
        header.push('\n');
    }
    header.push_str(line);
    header.push('\n');
}

pub(super) fn read(bytes: &[u8], options: &Options) -> Result<Contents> {
    let scan = scan(bytes, options)?;
    let language = scan.language();
    let (source_language, target_language) = if options.po_names {
        (language, None)
    } else {
        (None, language)
    };
    Ok(Contents {
        units: scan.entries.into_iter().flat_map(|(_, u)| u).collect(),
        source_language,
        target_language,
    })
}

/// Whether the ids look like names and the translations like the texts themselves.
pub(super) fn has_names(bytes: &[u8]) -> bool {
    let Ok(scan) = scan(bytes, &Options::default()) else {
        return false;
    };
    let (mut names, mut all) = (0, 0);
    for (entry, _) in scan.entries.iter().filter(|(e, _)| !e.is_header()) {
        let (Some(id), Some(s)) = (&entry.id, entry.str(None)) else {
            continue;
        };
        if s.raw.is_empty() {
            continue;
        }
        all += 1;
        names += usize::from(id.raw != s.raw && is_name(&id.raw));
    }
    all > 0 && names * 10 >= all * 9
}

/// "menu.open", "MENU_OPEN", "menuOpen", "4711": not something to read.
fn is_name(id: &str) -> bool {
    let inside = |s: &str| {
        let mut before = None;
        s.chars().any(|c| {
            let camel = before.is_some_and(char::is_lowercase) && c.is_uppercase();
            let joins = before.is_some_and(char::is_alphanumeric) && "._-/:#[".contains(c);
            before = Some(c);
            camel || joins || c.is_ascii_digit()
        })
    };
    !id.is_empty()
        && !id.contains(char::is_whitespace)
        && !id.ends_with(['.', '!', '?', ':', '…'])
        && (inside(id) || (id.len() > 1 && !id.contains(char::is_lowercase)))
}

pub(super) fn plural_forms(bytes: &[u8], header: Option<&str>, target: &Language) -> Result<u8> {
    let scan = scan(bytes, &Options::default())?;
    let original = scan.header().map(|(_, h)| h).unwrap_or_default();
    Ok(plurals_for(&original, header.unwrap_or(&original), target))
}

pub(super) fn write(
    bytes: &[u8],
    options: &Options,
    target: &Language,
    changes: &Changes,
) -> Result<Vec<u8>> {
    let scan = scan(bytes, options)?;
    let text = &scan.file.text;
    let eol = if text.contains("\r\n") { "\r\n" } else { "\n" };
    let header = scan.header().map(|(_, h)| h).unwrap_or_default();
    let given = changes
        .get(HEADER)
        .and_then(|c| c.parts.first()?.as_ref())
        .map(Text::spelled);
    let count = plurals_for(&header, given.as_deref().unwrap_or(&header), target);
    // the entries need as many forms as the header will say
    let recount = count_in(&header) != Some(count);
    // translations into another language do not stay among the new ones
    // (but where they are the source, a text that nobody translated is better than its name)
    let foreign = !options.po_names && scan.language().is_some_and(|l| !l.same_base(target));
    let mut edits = Vec::new();
    for (entry, units) in scan.entries.iter().filter(|(e, _)| !e.is_header()) {
        write_entry(
            entry,
            units,
            changes,
            (count, recount),
            foreign,
            eol,
            &mut edits,
        );
    }
    if (given.is_some() || !edits.is_empty())
        && let Some((entry, _)) = scan.header()
        && let Some(old) = entry.str(None)
    {
        let new = header_for(&header, given.as_deref().unwrap_or(&header), target);
        if new != header {
            let raw = escape(&Text::from(new.as_str()));
            edits.push((old.range.clone(), msgstr(None, &raw, eol)));
        }
    }
    Ok(encode(&scan.file, edited(text, edits)))
}

fn write_entry(
    entry: &Entry,
    units: &[Unit],
    changes: &Changes,
    (count, recount): (u8, bool),
    foreign: bool,
    eol: &str,
    edits: &mut Vec<(Range<usize>, String)>,
) {
    let units = || units.iter().filter(|u| u.form.unwrap_or(0) < count);
    let new: Vec<(&Unit, Option<&Change>)> = units().map(|u| (u, changes.get(&u.key))).collect();
    let changed = new.iter().any(|(_, c)| c.is_some());
    let recount = recount && entry.plural.is_some();
    if !changed && !foreign && !recount {
        return;
    }
    let mut added = String::new();
    // with names, a form without a translation has the source
    let names = units().any(|u| !u.id.is_empty());
    for (unit, change) in &new {
        // a translation taken out is an empty one
        let raw = change.map(|c| {
            c.parts
                .first()
                .and_then(Option::as_ref)
                .map(escape)
                .unwrap_or_default()
        });
        match (entry.str(unit.form), raw) {
            // as it was, whatever way it is written
            (Some(old), Some(raw)) if escape(&unescape(&old.raw)) == raw => {}
            (Some(old), Some(raw)) => edits.push((old.range.clone(), msgstr(unit.form, &raw, eol))),
            (Some(old), None) if foreign => {
                edits.push((old.range.clone(), msgstr(unit.form, "", eol)));
            }
            (Some(_), None) => {}
            (None, None) if !changed && !recount => {}
            (None, raw) => {
                added.push_str(eol);
                let raw = raw.filter(|r| !r.is_empty() || !names).unwrap_or_else(|| {
                    if names {
                        escape(&unit.source)
                    } else {
                        String::new()
                    }
                });
                added.push_str(&msgstr(unit.form, &raw, eol));
            }
        }
    }
    // forms that the target language does not have
    for (_, lines) in entry.strs.iter().filter(|(f, _)| f.unwrap_or(0) >= count) {
        // with the line end before it
        let start = lines.range.start - eol.len().min(lines.range.start);
        edits.push((start..lines.range.end, String::new()));
    }
    if !added.is_empty() {
        edits.push((entry.end()..entry.end(), added));
    }

    let done = new.iter().all(|(u, c)| match c {
        Some(c) => c.complete,
        None => !entry.fuzzy() && u.target.is_some() && !foreign,
    });
    let has_text = |c: &Change| c.parts.iter().any(Option::is_some);
    let partial = new
        .iter()
        .any(|(_, c)| c.is_some_and(|c| !c.complete && has_text(c)));
    if (done && changed) || (foreign && !changed) {
        for (range, flags) in &entry.flags {
            let keep: Vec<&str> = flags
                .split(',')
                .map(str::trim)
                .filter(|f| !f.is_empty() && *f != "fuzzy")
                .collect();
            if keep.len() < flags.split(',').count() && flags.contains("fuzzy") {
                let line = if keep.is_empty() {
                    String::new()
                } else {
                    format!("#, {}{eol}", keep.join(", "))
                };
                edits.push((range.clone(), line));
            }
        }
        edits.extend(entry.old_lines.iter().map(|r| (r.clone(), String::new())));
    } else if partial && !entry.fuzzy() {
        // half a translation must not be used by the program as if it were whole
        match (entry.flags.first(), entry.start()) {
            (Some((range, flags)), _) => {
                edits.push((range.clone(), format!("#, fuzzy, {}{eol}", flags.trim())));
            }
            (None, Some(start)) => edits.push((start..start, format!("#, fuzzy{eol}"))),
            (None, None) => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::formats::Format;

    const FILE: &str = concat!(
        "msgid \"\"\nmsgstr \"\"\n\"Language: es_ES\\n\"\n",
        "\"Content-Type: text/plain; charset=UTF-8\\n\"\n",
        "\"Plural-Forms: nplurals=2; plural=(n != 1);\\n\"\n\n",
        "#. Note\n#: a.c:1\n#, fuzzy, c-format\n#| msgid \"Old %s\"\nmsgctxt \"menu\"\nmsgid \"Open %s\"\n",
        "msgstr \"Abrir %s\"\n\n",
        "msgid \"%d file\"\nmsgid_plural \"%d files\"\nmsgstr[0] \"%d archivo\"\nmsgstr[1] \"\"\n\n",
        "msgid \"\"\n\"One\\n\"\n\"Two\"\nmsgstr \"\"\n#~ msgid \"Gone\"\n#~ msgstr \"x\"\n",
        "msgid \"Last \\r\\x1b \\\\ \\\"q\\\"\"\nmsgstr \"\""
    );

    fn es() -> Language {
        "es-ES".parse().unwrap()
    }

    fn change(text: &str, complete: bool) -> Change {
        Change {
            parts: vec![Some(Text::from(text))],
            complete,
            level: 0,
        }
    }

    fn written(file: &str, target: &str, changes: &[(&str, Change)]) -> String {
        let options = Options::default();
        let units = read(file.as_bytes(), &options).unwrap().units;
        let changes = changes
            .iter()
            .map(|(source, c)| {
                let (source, form) = source.split_once('#').unwrap_or((source, "0"));
                let unit = units
                    .iter()
                    .find(|u| {
                        u.source.spelled() == source
                            && u.form.unwrap_or(0) == form.parse::<u8>().unwrap()
                    })
                    .unwrap();
                (unit.key.clone(), c.clone())
            })
            .collect();
        String::from_utf8(
            write(
                file.as_bytes(),
                &options,
                &target.parse().unwrap(),
                &changes,
            )
            .unwrap(),
        )
        .unwrap()
    }

    #[test]
    fn what_is_in_an_entry() {
        let c = read(FILE.as_bytes(), &Options::default()).unwrap();
        assert_eq!(c.target_language, Some(es()));
        assert!(c.units[0].source.chars().starts_with("Language: es_ES\n"));
        let open = &c.units[1];
        assert_eq!((open.context.as_str(), open.fuzzy), ("menu", true));
        assert_eq!(open.source.tags().len(), 1);
        assert_eq!(open.previous.as_deref(), Some("Old %s"));
        assert_eq!(open.target.as_ref().unwrap().spelled(), "Abrir %s");
        assert_eq!(open.notes[0].text, "Note");
        // every form a language may need
        let files: Vec<_> = c.units.iter().filter(|u| u.form.is_some()).collect();
        assert_eq!(files.len(), usize::from(MOST_PLURALS));
        assert_eq!(files[0].source.spelled(), "%d file");
        assert_eq!(files[5].source.spelled(), "%d files");
        assert_eq!(files[1].target, None);
        let last = c.units.last().unwrap();
        assert_eq!(last.source.spelled(), "Last \\r\\x1b \\ \"q\"");
        assert_eq!(escape(&last.source), "Last \\r\\x1b \\\\ \\\"q\\\"");
        let no_header = Options {
            po_header: false,
            ..Options::default()
        };
        assert_eq!(
            read(FILE.as_bytes(), &no_header).unwrap().units.len(),
            c.units.len() - 1
        );
    }

    #[test]
    fn only_the_changed_entry_changes() {
        let out = written(FILE, "es-ES", &[("One\nTwo", change("Uno\nDos", true))]);
        let expected = FILE.replace(
            "\"Two\"\nmsgstr \"\"\n",
            "\"Two\"\nmsgstr \"\"\n\"Uno\\n\"\n\"Dos\"\n",
        );
        assert_eq!(out, expected);
        // the last line of the file has no line end, and keeps having none
        let out = written(
            FILE,
            "es-ES",
            &[("Last \\r\\x1b \\ \"q\"", change("\"Fin\"\\", true))],
        );
        assert!(out.ends_with("msgstr \"\\\"Fin\\\"\\\\\""));
    }

    #[test]
    fn a_translated_guess_is_no_guess_any_more() {
        let out = written(FILE, "es-ES", &[("Open %s", change("Abra %s", true))]);
        assert!(out.contains(
            "#: a.c:1\n#, c-format\nmsgctxt \"menu\"\nmsgid \"Open %s\"\nmsgstr \"Abra %s\"\n"
        ));
        let out = written(FILE, "es-ES", &[("Open %s", change("Abra", false))]);
        assert!(out.contains("#, fuzzy, c-format\n#| msgid"));
        let out = written(FILE, "es-ES", &[("One\nTwo", change("Uno\nTwo", false))]);
        assert!(out.contains("#, fuzzy\nmsgid \"\"\n\"One\\n\""));
    }

    #[test]
    fn plural_forms_of_the_target() {
        assert_eq!(plural_forms(FILE.as_bytes(), None, &es()), Ok(2));
        let three = "Language: es\nPlural-Forms: nplurals=3; plural=x;\n";
        assert_eq!(plural_forms(FILE.as_bytes(), Some(three), &es()), Ok(3));
        let out = written(
            FILE,
            "es-ES",
            &[("%d files#1", change("%d archivos", true))],
        );
        assert!(out.contains("msgstr[0] \"%d archivo\"\nmsgstr[1] \"%d archivos\"\n\n"));
        // Arabic has six, and what was in Spanish goes
        let out = written(FILE, "ar", &[("%d files#5", change("%d x", true))]);
        assert!(out.contains("\"Language: ar\\n\"\n"));
        assert!(out.contains("nplurals=6;"));
        assert!(out.contains("msgstr[0] \"\"\nmsgstr[1] \"\"\nmsgstr[2] \"\"\nmsgstr[3] \"\"\nmsgstr[4] \"\"\nmsgstr[5] \"%d x\"\n\n"));
        assert!(!out.contains("Abrir"));
        // Japanese has one
        let out = written(FILE, "ja", &[("%d file", change("%d 件", true))]);
        assert!(out.contains("msgid_plural \"%d files\"\nmsgstr[0] \"%d 件\"\n\n"));
        assert!(out.contains("nplurals=1; plural=0;"));
    }

    /// An English file whose header is translated in its segment, as OmegaQ's users do.
    #[test]
    fn what_was_typed_in_the_header_stays() {
        let file = "msgid \"\"\nmsgstr \"\"\n\"Language: en\\n\"\n\"Plural-Forms: nplurals=2; plural=(n != 1);\\n\"\n\n\
                    msgid \"%d a\"\nmsgid_plural \"%d b\"\nmsgstr[0] \"\"\nmsgstr[1] \"\"\n";
        let options = Options::default();
        let header = |typed: &str, target: &str| {
            let changes = Changes::from([(HEADER.to_owned(), change(typed, true))]);
            let out = write(
                file.as_bytes(),
                &options,
                &target.parse().unwrap(),
                &changes,
            );
            String::from_utf8(out.unwrap()).unwrap()
        };
        let out = header(
            "Language: es\nX: Ana\nPlural-Forms: nplurals=3; plural=y;\n",
            "es-AR",
        );
        assert!(out.contains(
            "\"Language: es\\n\"\n\"X: Ana\\n\"\n\"Plural-Forms: nplurals=3; plural=y;\\n\"\n"
        ));
        assert!(out.ends_with("msgstr[1] \"\"\nmsgstr[2] \"\"\n"), "{out}");
        // only the language was typed: the rule is still the English one, so the right one goes in
        let out = header(
            "Language: ja\nPlural-Forms: nplurals=2; plural=(n != 1);\n",
            "ja",
        );
        assert!(
            out.contains("nplurals=1; plural=0;") && !out.contains("msgstr[1]"),
            "{out}"
        );
        // and neither
        let out = header("X: Ana\n", "ar");
        assert!(
            out.contains("X: Ana\\n\"\n\"Language: ar\\n\"\n\"Plural-Forms: nplurals=6;"),
            "{out}"
        );
    }

    #[test]
    fn line_ends_and_encoding_stay() {
        let file = FILE.replace('\n', "\r\n");
        let out = written(&file, "es-ES", &[("One\nTwo", change("Uno\nDos", true))]);
        assert_eq!(out.matches('\n').count(), out.matches("\r\n").count());
        let mut latin = FILE.replace("UTF-8", "ISO-8859-1").into_bytes();
        latin.extend_from_slice(b"\n\nmsgid \"x\"\nmsgstr \"\xF1\"\n");
        let options = Options::default();
        let units = read(&latin, &options).unwrap().units;
        let x = units.last().unwrap();
        assert_eq!(x.target.as_ref().unwrap().chars(), "ñ");
        let changes = |t: &str| Changes::from([(x.key.clone(), change(t, true))]);
        let out = write(&latin, &options, &es(), &changes("é")).unwrap();
        assert!(out.ends_with(b"msgstr \"\xE9\"\n"));
        // Latin-1 has no such character
        let out = write(&latin, &options, &es(), &changes("字")).unwrap();
        let out = String::from_utf8(out).unwrap();
        assert!(out.contains("charset=UTF-8\\n") && out.ends_with("msgstr \"字\"\n"));
    }

    #[test]
    fn a_header_that_lacks_everything() {
        let bare = "msgid \"\"\nmsgstr \"\"\n\nmsgid \"a\"\nmsgstr \"\"\n";
        let out = written(bare, "fr", &[("a", change("b", true))]);
        assert!(out.starts_with("msgid \"\"\nmsgstr \"\"\n\"Language: fr\\n\"\n\"Plural-Forms: nplurals=2; plural=(n > 1);\\n\"\n\n"));
        assert!(read(b"not a PO file\n", &Options::default()).is_err());
        assert!(read(b"", &Options::default()).unwrap().units.is_empty());
    }

    /// The other kind of PO: the ids are names, and the English text is where a translation would be.
    #[test]
    fn names_as_ids() {
        let file = "msgid \"\"\nmsgstr \"\"\n\"Language: en\\n\"\n\"Plural-Forms: nplurals=2; plural=(n != 1);\\n\"\n\n\
                    msgctxt \"m\"\nmsgid \"menu.open\"\nmsgstr \"Open %s\"\n\n#, fuzzy\nmsgid \"MENU_CLOSE\"\nmsgstr \"Close\"\n\n\
                    msgid \"files\"\nmsgid_plural \"files.n\"\nmsgstr[0] \"%d file\"\nmsgstr[1] \"%d files\"\n\n\
                    msgid \"menu.missing\"\nmsgstr \"\"\n";
        let options = Format::Po.suggested(file.as_bytes());
        assert!(!options.po_names, "one in four is only a word");
        let many = file.replace("\"files\"", "\"files.1\"");
        let options = Format::Po.suggested(many.as_bytes());
        assert!(options.po_names && !has_names(FILE.as_bytes()));
        let c = Format::Po.read(file.as_bytes(), &options).unwrap();
        assert_eq!(c.source_language, "en".parse().ok());
        assert_eq!(c.target_language, None);
        let open = &c.units[1];
        assert_eq!(
            (open.id.as_str(), open.source.spelled().as_str()),
            ("menu.open", "Open %s")
        );
        assert_eq!(
            (open.target.is_none(), open.fuzzy, open.context.as_str()),
            (true, false, "m")
        );
        assert!(!c.units[2].fuzzy);
        let forms: Vec<_> = c.units[3..6].iter().map(|u| u.source.spelled()).collect();
        assert_eq!(forms, ["%d file", "%d files", "%d files"]);
        assert_eq!(c.units.last().unwrap().source.chars(), "menu.missing");

        let changes = Changes::from([(open.key.clone(), change("Abrir %s", true))]);
        let to = |code: &str| {
            let out = write(file.as_bytes(), &options, &code.parse().unwrap(), &changes);
            String::from_utf8(out.unwrap()).unwrap()
        };
        let expected = file
            .replace("Open %s", "Abrir %s")
            .replace("Language: en", "Language: es_AR");
        assert_eq!(to("es-AR"), expected);
        // what is not translated stays in English, also where Arabic needs more forms
        assert!(to("ar").contains("msgstr[1] \"%d files\"\nmsgstr[2] \"%d files\"\n"));
        assert!(to("ar").contains("#, fuzzy\nmsgid \"MENU_CLOSE\"\nmsgstr \"Close\""));
        assert!(!to("ja").contains("msgstr[1]"));
    }

    #[test]
    fn equal_entries_are_kept_apart() {
        let twice = "msgid \"a\"\nmsgstr \"\"\nmsgid \"a\"\nmsgstr \"\"\n";
        let units = read(twice.as_bytes(), &Options::default()).unwrap().units;
        assert_ne!(units[0].key, units[1].key);
    }
}
