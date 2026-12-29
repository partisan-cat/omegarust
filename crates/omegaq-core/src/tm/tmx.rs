// SPDX-License-Identifier: GPL-3.0-or-later
//! TMX, the files by which TMs go from one program to another. They are read and written piece by piece, since they
//! can be larger than the memory.

use std::io::{BufRead, BufReader, Read, Write};

use encoding_rs::{Decoder, Encoding, UTF_8};
use quick_xml::{Reader, events::Event};

use super::{Context, Entry, EntryId, Memory};
use crate::{
    Error, Language, Result, Tag, TagKind, Text,
    formats::{
        normal,
        xml::{attribute, escape, reference},
    },
    text::Piece,
};

/// What came in with a TMX file.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Imported {
    /// Units with a source and a translation in the TM's languages.
    pub entries: usize,
    /// Units without one of the two languages, or with an empty text.
    pub left_out: usize,
}

/// Kinds of `prop` that are something the TM knows, in several programs.
const NAME: [&str; 4] = ["x-mmq-context", "x-context", "id", "x-segment-id"];
const BEFORE: [&str; 2] = ["x-context-pre", "prev"];
const AFTER: [&str; 2] = ["x-context-post", "next"];
const DOCUMENT: [&str; 2] = ["x-document", "file"];

/// The most bytes between two marks of the file, such as the text of a segment. A larger one would only fill the memory.
const PART: usize = 16 * 1024 * 1024;

/// Reads for a parser that takes in everything up to the next mark, however long that is.
struct Bounded<R> {
    from: R,
    left: usize,
}

impl<R: BufRead> Read for Bounded<R> {
    fn read(&mut self, to: &mut [u8]) -> std::io::Result<usize> {
        let n = self.fill_buf()?.read(to)?;
        self.consume(n);
        Ok(n)
    }
}

impl<R: BufRead> BufRead for Bounded<R> {
    fn fill_buf(&mut self) -> std::io::Result<&[u8]> {
        if self.left == 0 {
            return Err(std::io::Error::other("> 16 MB"));
        }
        self.from.fill_buf()
    }

    fn consume(&mut self, n: usize) {
        // each mark begins anew
        let ended = self
            .from
            .fill_buf()
            .is_ok_and(|b| b.get(..n).is_some_and(|b| b.contains(&b'>')));
        self.left = if ended {
            PART
        } else {
            self.left.saturating_sub(n)
        };
        self.from.consume(n);
    }
}

/// Reads any encoding as UTF-8.
struct AsUtf8<R> {
    from: R,
    decoder: Decoder,
    raw: Vec<u8>,
    ready: Vec<u8>,
    at: usize,
    ended: bool,
}

impl<R: Read> AsUtf8<R> {
    fn new(mut from: R) -> std::io::Result<Self> {
        // enough for a byte order mark and the first line
        let mut raw = vec![0; 256];
        let mut n = 0;
        while n < raw.len() {
            match from.read(&mut raw[n..])? {
                0 => break,
                more => n += more,
            }
        }
        raw.truncate(n);
        let encoding = match Encoding::for_bom(&raw) {
            Some((encoding, _)) => encoding,
            None => declared(&raw).unwrap_or(UTF_8),
        };
        let mut out = Self {
            from,
            decoder: encoding.new_decoder_with_bom_removal(),
            raw,
            ready: Vec::new(),
            at: 0,
            ended: false,
        };
        out.decode(n == 0);
        Ok(out)
    }

    fn decode(&mut self, last: bool) {
        let most = self
            .decoder
            .max_utf8_buffer_length(self.raw.len())
            .unwrap_or(self.raw.len() * 3 + 16);
        self.ready.resize(most, 0);
        let (.., written, _) = self
            .decoder
            .decode_to_utf8(&self.raw, &mut self.ready, last);
        self.ready.truncate(written);
        self.at = 0;
        self.ended = last;
    }
}

/// The encoding that the first line of an XML file names.
fn declared(start: &[u8]) -> Option<&'static Encoding> {
    let line = String::from_utf8_lossy(start);
    let line = line.split_once("?>")?.0;
    let value = line.split_once("encoding")?.1.trim_start();
    let value = value.strip_prefix('=')?.trim_start();
    let quote = value.chars().next()?;
    let name = value[1..].split(quote).next()?;
    // without a byte order mark these letters could not be read, so it is not that
    Encoding::for_label(name.as_bytes()).filter(|e| e.output_encoding() == *e || *e == UTF_8)
}

impl<R: Read> Read for AsUtf8<R> {
    fn read(&mut self, out: &mut [u8]) -> std::io::Result<usize> {
        while self.at == self.ready.len() && !self.ended {
            self.raw.resize(64 * 1024, 0);
            let n = self.from.read(&mut self.raw)?;
            self.raw.truncate(n);
            self.decode(n == 0);
        }
        let n = out.len().min(self.ready.len() - self.at);
        out[..n].copy_from_slice(&self.ready[self.at..self.at + n]);
        self.at += n;
        Ok(n)
    }
}

/// One language of a unit.
#[derive(Default)]
struct Variant {
    language: Option<Language>,
    text: Option<Text>,
    who: Who,
    props: Vec<(String, String)>,
}

/// Who made it and when.
#[derive(Clone, Default)]
struct Who {
    created_by: String,
    created_at: i64,
    changed_by: String,
    changed_at: i64,
}

impl Who {
    fn of(e: &quick_xml::events::BytesStart<'_>) -> Self {
        let get = |name| attribute(e, name).unwrap_or_default();
        Self {
            created_by: get("creationid"),
            created_at: time(&get("creationdate")).unwrap_or_default(),
            changed_by: get("changeid"),
            changed_at: time(&get("changedate")).unwrap_or_default(),
        }
    }
}

/// `20261225T093000Z` or `2026-12-25T09:30:00Z` as milliseconds since 1970.
#[must_use]
pub fn time(s: &str) -> Option<i64> {
    let digits: String = s.chars().filter(char::is_ascii_digit).collect();
    if digits.len() < 8 {
        return None;
    }
    let n = |from: usize, to: usize| {
        digits
            .get(from..to)
            .map_or(Some(0), |d| d.parse::<i64>().ok())
    };
    let (year, month, day) = (n(0, 4)?, n(4, 6)?, n(6, 8)?);
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return None;
    }
    // days since 1970, counting years from March so that the leap day is the last one
    let y = if month <= 2 { year - 1 } else { year };
    let era = y.div_euclid(400);
    let of_era = y.rem_euclid(400);
    let of_year = (153 * ((month + 9) % 12) + 2) / 5 + day - 1;
    let days = era * 146_097 + of_era * 365 + of_era / 4 - of_era / 100 + of_year - 719_468;
    Some((((days * 24 + n(8, 10)?) * 60 + n(10, 12)?) * 60 + n(12, 14)?) * 1000)
}

/// The other way round.
#[must_use]
pub fn stamp(ms: i64) -> String {
    let (y, m, d, seconds) = date(ms);
    format!(
        "{y:04}{m:02}{d:02}T{:02}{:02}{:02}Z",
        seconds / 3600,
        seconds / 60 % 60,
        seconds % 60
    )
}

/// Year, month, day (UTC) and the seconds of the day.
#[must_use]
pub fn date(ms: i64) -> (i64, i64, i64, i64) {
    let seconds = ms.div_euclid(1000);
    let days = seconds.div_euclid(86_400) + 719_468;
    let era = days.div_euclid(146_097);
    let of_era = days.rem_euclid(146_097);
    let years = (of_era - of_era / 1460 + of_era / 36_524 - of_era / 146_096) / 365;
    let of_year = of_era - (365 * years + years / 4 - years / 100);
    let m = (5 * of_year + 2) / 153;
    let month = if m < 10 { m + 3 } else { m - 9 };
    let year = years + era * 400 + i64::from(month <= 2);
    (
        year,
        month,
        of_year - (153 * m + 2) / 5 + 1,
        seconds.rem_euclid(86_400),
    )
}

/// How well a file's language is the one wanted: 0 not at all.
fn fits(wanted: &Language, is: Option<&Language>) -> u8 {
    match is {
        Some(l) if l == wanted => 3,
        // "es" for es-AR, before es-MX
        Some(l) if l.same_base(wanted) && l.code() == l.base() => 2,
        Some(l) if l.same_base(wanted) => 1,
        _ => 0,
    }
}

/// A unit as an entry, if it has both languages.
fn entry(
    of_unit: Who,
    props: Vec<(String, String)>,
    variants: Vec<Variant>,
    tm: &Memory,
) -> Option<Entry> {
    let best = |wanted: &Language| {
        let all = variants.iter().enumerate();
        all.map(|(i, v)| (fits(wanted, v.language.as_ref()), std::cmp::Reverse(i)))
            .filter(|(n, _)| *n > 0)
            .max()
            .map(|(_, i)| i.0)
    };
    let (s, t) = (best(tm.source_language())?, best(tm.target_language())?);
    if s == t {
        return None;
    }
    let mut texts = Vec::new();
    let mut all = props;
    let mut who = of_unit;
    for (i, v) in variants.into_iter().enumerate() {
        if i == s || i == t {
            all.extend(v.props);
            texts.push((i, v.text?));
        }
        if i == t {
            // the translation's own data are the ones that count
            let or = |new: String, old: &mut String| {
                if !new.is_empty() {
                    *old = new;
                }
            };
            or(v.who.created_by, &mut who.created_by);
            or(v.who.changed_by, &mut who.changed_by);
            who.created_at = if v.who.created_at > 0 {
                v.who.created_at
            } else {
                who.created_at
            };
            who.changed_at = if v.who.changed_at > 0 {
                v.who.changed_at
            } else {
                who.changed_at
            };
        }
    }
    if s > t {
        texts.reverse();
    }
    let (Some((_, target)), Some((_, source))) = (texts.pop(), texts.pop()) else {
        return None;
    };
    if source.is_blank() || target.is_blank() {
        return None;
    }
    let mut take = |names: &[&str]| -> Option<String> {
        let at = names
            .iter()
            .find_map(|n| all.iter().position(|(kind, _)| kind == n))?;
        Some(all.remove(at).1)
    };
    let context = Context {
        name: take(&NAME).unwrap_or_default(),
        before: take(&BEFORE).map(|s| plain(&s)),
        after: take(&AFTER).map(|s| plain(&s)),
    };
    let document = take(&DOCUMENT).unwrap_or_default();
    if who.changed_at == 0 {
        who.changed_at = who.created_at;
    }
    if who.changed_by.is_empty() {
        who.changed_by.clone_from(&who.created_by);
    }
    Some(Entry {
        target: target.numbered_like(&source),
        source,
        context,
        document,
        created_by: who.created_by,
        created_at: who.created_at,
        changed_by: who.changed_by,
        changed_at: who.changed_at,
        more: all,
    })
}

/// memoQ has the texts around as `<seg>...</seg>`, written as XML inside XML.
fn plain(s: &str) -> String {
    let t = s.trim();
    let Some(inside) = t
        .strip_prefix("<seg>")
        .and_then(|t| t.strip_suffix("</seg>"))
    else {
        return normal(s);
    };
    normal(&quick_xml::escape::unescape(inside).unwrap_or(inside.into()))
}

/// The languages of a TMX file, as codes: the one translated from, and the others in the order they come. Only its
/// first units are read.
///
/// # Errors
/// When the file cannot be read or is not TMX.
pub fn languages(from: impl Read) -> Result<(String, Vec<String>)> {
    /// Enough to have seen them all in the files that there are.
    const UNITS: usize = 200;
    let utf8 = AsUtf8::new(from)?;
    let mut xml = Reader::from_reader(BufReader::with_capacity(64 * 1024, utf8));
    let wrong = |e: &dyn std::fmt::Display| Error::new("tmx.wrong", &[e]);
    let mut buffer = Vec::new();
    let mut source = String::new();
    let mut all: Vec<String> = Vec::new();
    let mut units = 0;
    loop {
        buffer.clear();
        match xml.read_event_into(&mut buffer).map_err(|e| wrong(&e))? {
            Event::Start(e) | Event::Empty(e) => match e.name().as_ref() {
                "header" => source = attribute(&e, "srclang").unwrap_or_default(),
                "tu" => units += 1,
                "tuv" => {
                    let code = attribute(&e, "xml:lang").or_else(|| attribute(&e, "lang"));
                    let code = code.and_then(|c| c.parse::<Language>().ok());
                    if let Some(code) = code.map(|c| c.to_string())
                        && !all.contains(&code)
                    {
                        all.push(code);
                    }
                }
                _ => {}
            },
            Event::Eof => break,
            _ if units > UNITS => break,
            _ => {}
        }
    }
    // "*all*": any of them; then the first one
    let named: Option<Language> = source.parse().ok();
    let at = named
        .and_then(|l| {
            all.iter()
                .position(|c| c.parse::<Language>().is_ok_and(|c| c.same_base(&l)))
        })
        .unwrap_or(0);
    if all.is_empty() {
        return Err(wrong(&"tuv"));
    }
    let source = all.remove(at);
    Ok((source, all))
}

/// Puts the units of a TMX file in a TM: all, or none if the file is damaged.
///
/// # Errors
/// When the file cannot be read to its end, or is not TMX.
pub fn import(from: impl Read, tm: &mut Memory) -> Result<Imported> {
    let utf8 = AsUtf8::new(from)?;
    let mut xml = Reader::from_reader(Bounded {
        from: BufReader::with_capacity(64 * 1024, utf8),
        left: PART,
    });
    tm.together(|tm| read(&mut xml, tm))
}

fn read(xml: &mut Reader<impl BufRead>, tm: &mut Memory) -> Result<Imported> {
    let wrong = |e: &dyn std::fmt::Display| Error::new("tmx.wrong", &[e]);
    let mut out = Imported::default();
    let mut buffer = Vec::new();
    let mut is_tmx = false;
    let mut unit = (Who::default(), Vec::new(), Vec::<Variant>::new());
    let mut kind: Option<String> = None;
    let mut chars = String::new();
    loop {
        buffer.clear();
        let event = xml.read_event_into(&mut buffer).map_err(|e| wrong(&e))?;
        match event {
            Event::Start(e) => match e.name().as_ref() {
                "tmx" => is_tmx = true,
                "tu" => unit = (Who::of(&e), Vec::new(), Vec::new()),
                "tuv" => unit.2.push(Variant {
                    language: attribute(&e, "xml:lang")
                        .or_else(|| attribute(&e, "lang"))
                        .and_then(|l| l.parse().ok()),
                    who: Who::of(&e),
                    ..Variant::default()
                }),
                "prop" => {
                    kind = Some(attribute(&e, "type").unwrap_or_default());
                    chars.clear();
                }
                "note" => {
                    kind = Some("note".to_owned());
                    chars.clear();
                }
                "seg" => {
                    let text = seg(xml).map_err(|e| wrong(&e))?;
                    if let Some(v) = unit.2.last_mut() {
                        v.text = Some(text);
                    }
                }
                _ => {}
            },
            Event::Text(t) if kind.is_some() => {
                chars.push_str(&t.xml10_content());
            }
            Event::CData(t) if kind.is_some() => {
                chars.push_str(&t.xml10_content());
            }
            Event::GeneralRef(r) if kind.is_some() => {
                chars.push_str(&reference(&r).unwrap_or_default());
            }
            Event::End(e) => match e.name().as_ref() {
                "prop" | "note" => {
                    if let Some(kind) = kind.take() {
                        let prop = (kind, std::mem::take(&mut chars));
                        match unit.2.last_mut() {
                            Some(v) => v.props.push(prop),
                            None => unit.1.push(prop),
                        }
                    }
                }
                "tu" => {
                    let (who, props, variants) = std::mem::take(&mut unit);
                    match entry(who, props, variants, tm) {
                        Some(e) => {
                            tm.add(&e)?;
                            out.entries += 1;
                        }
                        None => out.left_out += 1,
                    }
                }
                _ => {}
            },
            Event::Eof if is_tmx => break,
            Event::Eof => return Err(wrong(&"tmx")),
            _ => {}
        }
    }
    if !unit.2.is_empty() {
        // it ends in the middle of a unit
        return Err(wrong(&"tu"));
    }
    Ok(out)
}

/// The text of a segment and its tags, up to `</seg>`.
fn seg(xml: &mut Reader<impl BufRead>) -> std::result::Result<Text, String> {
    let said = |e: &dyn std::fmt::Display| e.to_string();
    let mut out = Text::default();
    let mut plain = String::new();
    let mut code = String::new();
    // the tag being read: its kind and number; and how deep inside it we are
    let mut tag: Option<(TagKind, u32)> = None;
    let mut depth = 0_u32;
    // of each open pair its `i` and number
    let mut open: Vec<(String, u32)> = Vec::new();
    let mut marked: Vec<u32> = Vec::new();
    let mut next = 0;
    let mut buffer = Vec::new();
    loop {
        buffer.clear();
        match xml.read_event_into(&mut buffer).map_err(|e| said(&e))? {
            Event::Start(e) if tag.is_none() => {
                out.push_str(&normal(&std::mem::take(&mut plain)));
                let i = attribute(&e, "i").unwrap_or_default();
                next += 1;
                let begin = match e.name().as_ref() {
                    "bpt" => {
                        open.push((i, next));
                        TagKind::Open
                    }
                    "ept" => {
                        if let Some(at) = open.iter().rposition(|(o, _)| *o == i) {
                            tag = Some((TagKind::Close, open.remove(at).1));
                            continue;
                        }
                        TagKind::End
                    }
                    "it" if attribute(&e, "pos").as_deref() == Some("end") => TagKind::End,
                    "it" => TagKind::Begin,
                    "hi" => {
                        // what it marks is text
                        let code = format!("<{}>", &*e);
                        out.push_numbered(TagKind::Open, &code, next);
                        marked.push(next);
                        continue;
                    }
                    _ => TagKind::Alone,
                };
                tag = Some((begin, next));
            }
            Event::Start(_) => depth += 1,
            Event::Empty(e) if tag.is_none() => {
                out.push_str(&normal(&std::mem::take(&mut plain)));
                next += 1;
                let (kind, number) = match e.name().as_ref() {
                    "bpt" => {
                        open.push((attribute(&e, "i").unwrap_or_default(), next));
                        (TagKind::Open, next)
                    }
                    "ept" => {
                        let i = attribute(&e, "i").unwrap_or_default();
                        match open.iter().rposition(|(o, _)| *o == i) {
                            Some(at) => (TagKind::Close, open.remove(at).1),
                            None => (TagKind::End, next),
                        }
                    }
                    "it" if attribute(&e, "pos").as_deref() == Some("end") => (TagKind::End, next),
                    "it" => (TagKind::Begin, next),
                    _ => (TagKind::Alone, next),
                };
                out.push_numbered(kind, &format!("<{}/>", &*e), number);
            }
            Event::End(e) => {
                if tag.is_some() && depth > 0 {
                    depth -= 1;
                } else if let Some((kind, number)) = tag.take() {
                    out.push_numbered(kind, &std::mem::take(&mut code), number);
                } else if e.name().as_ref() == "hi" {
                    out.push_str(&normal(&std::mem::take(&mut plain)));
                    if let Some(number) = marked.pop() {
                        out.push_numbered(TagKind::Close, "</hi>", number);
                    }
                } else {
                    out.push_str(&normal(&plain));
                    return Ok(out.renumbered());
                }
            }
            Event::Text(t) => {
                let s = t.xml10_content();
                if tag.is_some() { &mut code } else { &mut plain }.push_str(&s);
            }
            Event::CData(t) => {
                let s = t.xml10_content();
                if tag.is_some() { &mut code } else { &mut plain }.push_str(&s);
            }
            Event::GeneralRef(r) => {
                let s = reference(&r).unwrap_or_default();
                if tag.is_some() { &mut code } else { &mut plain }.push_str(&s);
            }
            Event::Eof => return Err("</seg>".to_owned()),
            _ => {}
        }
    }
}

/// Writes a TM as TMX 1.4, with its contexts as memoQ writes them. Gives how many entries it has.
///
/// # Errors
/// When the TM cannot be read or the file cannot be written.
pub fn export(tm: &Memory, to: impl Write) -> Result<usize> {
    write(languages_of(tm), to, |each| tm.each(|m| each(&m.entry)))
}

/// Entries that are in no TM, as TMX.
///
/// # Errors
/// When the file cannot be written.
pub fn export_entries(
    entries: &[Entry],
    source: &Language,
    target: &Language,
    to: impl Write,
) -> Result<usize> {
    write([source, target], to, |each| {
        for e in entries {
            each(e)?;
        }
        Ok(())
    })
}

fn languages_of(tm: &Memory) -> [&Language; 2] {
    [tm.source_language(), tm.target_language()]
}

/// The same with only some entries.
///
/// # Errors
/// As [`export`].
pub fn export_some(tm: &Memory, ids: &[EntryId], to: impl Write) -> Result<usize> {
    write(languages_of(tm), to, |each| {
        for &id in ids {
            if let Some(m) = tm.get(id)? {
                each(&m.entry)?;
            }
        }
        Ok(())
    })
}

fn write(
    [source, target]: [&Language; 2],
    to: impl Write,
    all: impl FnOnce(&mut dyn FnMut(&Entry) -> Result<bool>) -> Result<()>,
) -> Result<usize> {
    let mut to = std::io::BufWriter::new(to);
    let quoted = |s: &str| {
        let mut out = String::new();
        escape(s, |_| true, &mut out);
        out.replace('"', "&quot;")
    };
    let (source, target) = (source.code(), target.code());
    write!(
        to,
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!DOCTYPE tmx SYSTEM \"tmx14.dtd\">\n<tmx version=\"1.4\">\n\
         <header creationtool=\"OmegaQ\" creationtoolversion=\"{}\" segtype=\"sentence\" o-tmf=\"OmegaQ\" \
         adminlang=\"en\" srclang=\"{source}\" datatype=\"plaintext\"/>\n<body>\n",
        env!("CARGO_PKG_VERSION")
    )?;
    let mut count = 0;
    all(&mut |e| {
        let mut unit = String::from("<tu");
        for (name, value) in [
            ("creationid", e.created_by.clone()),
            (
                "creationdate",
                if e.created_at > 0 {
                    stamp(e.created_at)
                } else {
                    String::new()
                },
            ),
            ("changeid", e.changed_by.clone()),
            (
                "changedate",
                if e.changed_at > 0 {
                    stamp(e.changed_at)
                } else {
                    String::new()
                },
            ),
        ] {
            if !value.is_empty() {
                unit.push_str(&format!(" {name}=\"{}\"", quoted(&value)));
            }
        }
        unit.push_str(">\n");
        let mut prop = |kind: &str, value: &str| {
            let (open, close) = if kind == "note" {
                ("<note>".to_owned(), "</note>")
            } else {
                (format!("<prop type=\"{}\">", quoted(kind)), "</prop>")
            };
            unit.push_str(&open);
            escape(value, |_| true, &mut unit);
            unit.push_str(close);
            unit.push('\n');
        };
        if !e.document.is_empty() {
            prop(DOCUMENT[0], &e.document);
        }
        if !e.context.name.is_empty() {
            prop(NAME[0], &e.context.name);
        }
        for (kind, around) in [(BEFORE[0], &e.context.before), (AFTER[0], &e.context.after)] {
            if let Some(around) = around {
                let mut inside = String::new();
                escape(around, |_| true, &mut inside);
                prop(kind, &format!("<seg>{inside}</seg>"));
            }
        }
        for (kind, value) in &e.more {
            prop(kind, value);
        }
        for (language, text) in [(source, &e.source), (target, &e.target)] {
            unit.push_str(&format!("<tuv xml:lang=\"{language}\"><seg>"));
            write_seg(text, &mut unit);
            unit.push_str("</seg></tuv>\n");
        }
        unit.push_str("</tu>\n");
        to.write_all(unit.as_bytes())?;
        count += 1;
        Ok(true)
    })?;
    to.write_all(b"</body>\n</tmx>\n")?;
    to.flush()?;
    Ok(count)
}

fn write_seg(text: &Text, out: &mut String) {
    let paired = |t: &Tag, other: TagKind| {
        let all = text.tags().iter();
        all.clone().any(|o| o.kind == other && o.number == t.number)
    };
    for piece in text.pieces() {
        let t = match piece {
            Piece::Chars(s) => {
                escape(s, |_| true, out);
                continue;
            }
            Piece::Tag(t) => t,
        };
        let n = t.number;
        let (open, close) = match t.kind {
            // other programs have "%s" as text too
            TagKind::Literal | TagKind::Marked => (String::new(), ""),
            TagKind::Open if paired(t, TagKind::Close) => {
                (format!("<bpt i=\"{n}\" x=\"{n}\">"), "</bpt>")
            }
            TagKind::Close if paired(t, TagKind::Open) => (format!("<ept i=\"{n}\">"), "</ept>"),
            TagKind::Open | TagKind::Begin => (format!("<it pos=\"begin\" x=\"{n}\">"), "</it>"),
            TagKind::Close | TagKind::End => (format!("<it pos=\"end\" x=\"{n}\">"), "</it>"),
            TagKind::Alone => (format!("<ph x=\"{n}\">"), "</ph>"),
        };
        out.push_str(&open);
        escape(&t.code, |_| true, out);
        out.push_str(close);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn memory() -> Memory {
        Memory::temporary(&"en".parse().unwrap(), &"es-AR".parse().unwrap()).unwrap()
    }

    fn all(m: &Memory) -> Vec<Entry> {
        let mut out = Vec::new();
        m.each(|m| {
            out.push(m.entry);
            Ok(true)
        })
        .unwrap();
        out
    }

    const FILE: &str = "<?xml version='1.0' encoding='utf-8'?>\n<!DOCTYPE tmx SYSTEM 'x.dtd'>\n<tmx version='1.4'>\
        <header srclang='en-US'/><body>\
        <tu creationid='Ana' creationdate='20260102T030405Z'><prop type='x-mmq-context'>menu.open</prop>\
        <prop type='x-context-pre'>&lt;seg&gt;File &amp;amp; more&lt;/seg&gt;</prop><note>Look &amp; see</note>\
        <tuv xml:lang='es-MX'><seg>Méx</seg></tuv>\
        <tuv xml:lang='es' changedate='20260203T000000Z' changeid='Leo'><seg>Abrir <bpt i='4'>&lt;b&gt;</bpt>\
        <ph>&lt;br/&gt;</ph>e&#769;l<ept i='4'>&lt;/b&gt;</ept> %s</seg></tuv>\
        <tuv xml:lang='en-US'><seg>Open <bpt i='1' type='bold'>&lt;b&gt;</bpt>it<ept i='1'>&lt;/b&gt;</ept>\
        <ph x='2'>&lt;br/&gt;</ph> %s</seg></tuv></tu>\
        <tu><tuv xml:lang='en'><seg>Only English</seg></tuv></tu>\
        <tu><tuv xml:lang='en'><seg>Empty</seg></tuv><tuv xml:lang='es-AR'><seg></seg></tuv></tu>\
        </body></tmx>";

    #[test]
    fn what_a_unit_says() {
        let mut m = memory();
        let done = import(FILE.as_bytes(), &mut m).unwrap();
        assert_eq!((done.entries, done.left_out), (1, 2));
        let e = &all(&m)[0];
        assert_eq!(e.source.spelled(), "Open <g1>it</g1><x2/> %s");
        assert_eq!(e.target.spelled(), "Abrir <g1><x2/>él</g1> %s");
        assert_eq!(e.target.tags()[0].code, "<b>");
        assert_eq!(e.context.name, "menu.open");
        assert_eq!(e.context.before.as_deref(), Some("File & more"));
        assert_eq!(
            (e.created_by.as_str(), e.changed_by.as_str()),
            ("Ana", "Leo")
        );
        assert_eq!(stamp(e.created_at), "20260102T030405Z");
        assert_eq!(stamp(e.changed_at), "20260203T000000Z");
        assert_eq!(e.more, [("note".to_owned(), "Look & see".to_owned())]);

        // out and in again
        let mut out = Vec::new();
        assert_eq!(export(&m, &mut out).unwrap(), 1);
        let mut other = memory();
        import(out.as_slice(), &mut other).unwrap();
        assert_eq!(all(&other), all(&m));
    }

    #[test]
    fn other_encodings_and_damaged_files() {
        let utf16: Vec<u8> = "\u{FEFF}"
            .encode_utf16()
            .chain(FILE.replace("utf-8", "utf-16").encode_utf16())
            .flat_map(u16::to_le_bytes)
            .collect();
        let mut m = memory();
        assert_eq!(import(utf16.as_slice(), &mut m).unwrap().entries, 1);
        assert!(all(&m)[0].target.spelled().contains("él"));
        let mut m = memory();
        let latin = FILE
            .replace("utf-8", "iso-8859-1")
            .replace("Abrir", "A\u{F1}o");
        let latin: Vec<u8> = latin
            .chars()
            .map(|c| u8::try_from(u32::from(c)).unwrap())
            .collect();
        import(latin.as_slice(), &mut m).unwrap();
        assert!(all(&m)[0].target.spelled().starts_with("Año"));
        for (i, _) in FILE.char_indices() {
            let mut m = memory();
            // it may be fine without its last characters, but it never comes in halves
            if import(&FILE.as_bytes()[..i], &mut m).is_err() {
                assert!(m.is_empty().unwrap(), "{i}");
            }
        }
        assert!(import(&b"<html/>"[..], &mut memory()).is_err());
        assert!(import(&b""[..], &mut memory()).is_err());
    }

    #[test]
    fn times() {
        for s in [
            "19700101T000000Z",
            "20000229T235959Z",
            "20261231T120000Z",
            "19691231T235959Z",
        ] {
            assert_eq!(stamp(time(s).unwrap()), s);
        }
        assert_eq!(time("19700102T000000Z"), Some(86_400_000));
        assert!(time("2026").is_none() && time("20261301T000000Z").is_none());
    }
}
