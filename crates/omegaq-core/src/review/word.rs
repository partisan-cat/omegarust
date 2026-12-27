// SPDX-License-Identifier: GPL-3.0-or-later
//! A review file for Word: tracked changes are Word's own, comments and highlights too, and each tag is locked.

use std::{collections::HashMap, fmt::Write as _, ops::Range};

use super::{
    About, Back, COLOURS, Key, Options, Piece, Row, comment_lines, escaped, moment, status,
};
use crate::{
    Result, Text,
    formats::{
        package::{Package, made_of},
        xml::{self, Token, Tokens, local},
    },
    message::text as say,
    text::Piece as Part,
    tm::tmx::time,
    tracked::Mark,
};

const NAMESPACE: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
const RELATIONS: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const START: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n";
/// Hidden before the role of a column.
const COLUMN: &str = "OQC:";
/// Who the comments in the file are by that were there already.
const OURS: &str = "OmegaQ";

const COLOUR_NAMES: [&str; 5] = [
    "review.colour.1",
    "review.colour.2",
    "review.colour.3",
    "review.colour.4",
    "review.colour.5",
];

/// How a run looks, in the order that Word wants.
#[derive(Clone, Copy, Default)]
struct Look<'a> {
    bold: bool,
    colour: Option<&'a str>,
    size: Option<u8>,
    shade: Option<u32>,
    rtl: bool,
    language: Option<&'a str>,
}

impl Look<'_> {
    fn written(self) -> String {
        let mut out = String::new();
        if self.bold {
            out += "<w:b/>";
        }
        if let Some(c) = self.colour {
            let _ = write!(out, "<w:color w:val=\"{c}\"/>");
        }
        if let Some(s) = self.size {
            let _ = write!(out, "<w:sz w:val=\"{s}\"/><w:szCs w:val=\"{s}\"/>");
        }
        if let Some(c) = self.shade {
            let _ = write!(
                out,
                "<w:shd w:val=\"clear\" w:color=\"auto\" w:fill=\"{c:06X}\"/>"
            );
        }
        if self.rtl {
            out += "<w:rtl/>";
        }
        if let Some(l) = self.language {
            let l = escaped(l);
            let _ = write!(out, "<w:lang w:val=\"{l}\" w:bidi=\"{l}\"/>");
        }
        if out.is_empty() {
            out
        } else {
            format!("<w:rPr>{out}</w:rPr>")
        }
    }
}

/// Runs for some characters; `element` is `w:t`, or `w:delText` for what was taken out.
fn run(text: &str, look: Look<'_>, element: &str) -> String {
    if text.is_empty() {
        return String::new();
    }
    let mut out = format!("<w:r>{}", look.written());
    for (i, line) in text.split('\n').enumerate() {
        if i > 0 {
            out += "<w:br/>";
        }
        for (j, part) in line.split('\t').enumerate() {
            if j > 0 {
                out += "<w:tab/>";
            }
            if !part.is_empty() {
                let part = escaped(part);
                let _ = write!(out, "<{element} xml:space=\"preserve\">{part}</{element}>");
            }
        }
    }
    out + "</w:r>"
}

fn hidden(text: &str) -> String {
    let text = escaped(text);
    format!("<w:r><w:rPr><w:vanish/><w:sz w:val=\"2\"/></w:rPr><w:t>{text}</w:t></w:r>")
}

/// A piece of a translation or a source.
struct Shown<'a> {
    text: &'a Text,
    /// Where it begins in the whole text.
    from: usize,
    highlights: &'a [(Range<usize>, u8)],
    look: Look<'a>,
    /// Tags can be locked only outside of tracked changes.
    lock: bool,
    element: &'a str,
}

impl Shown<'_> {
    fn written(&self) -> String {
        let mut out = String::new();
        let mut at = self.from;
        let shade = |at: usize| {
            let here = self.highlights.iter().find(|(r, _)| r.contains(&at));
            here.and_then(|(_, n)| COLOURS.get(usize::from(*n).checked_sub(1)?).copied())
        };
        for part in self.text.pieces() {
            match part {
                Part::Chars(s) => {
                    let end = at + s.len();
                    let mut cuts = vec![at, end];
                    let edges = self.highlights.iter().flat_map(|(r, _)| [r.start, r.end]);
                    cuts.extend(edges.filter(|e| (at..end).contains(e)));
                    cuts.sort_unstable();
                    cuts.dedup();
                    for w in cuts.windows(2) {
                        let look = Look {
                            shade: shade(w[0]),
                            ..self.look
                        };
                        let part = s.get(w[0] - at..w[1] - at).unwrap_or_default();
                        out += &run(part, look, self.element);
                    }
                    at = end;
                }
                Part::Tag(tag) => {
                    let look = Look {
                        colour: Some("C0504D"),
                        shade: shade(at),
                        ..self.look
                    };
                    let mut one = Text::default();
                    one.push_numbered(tag.kind, &tag.code, tag.number);
                    let run = run(&one.spelled(), look, self.element);
                    if self.lock {
                        let _ = write!(
                            out,
                            "<w:sdt><w:sdtPr><w:lock w:val=\"sdtContentLocked\"/>\
                             <w:tag w:val=\"omegaq-tag\"/></w:sdtPr><w:sdtContent>{run}</w:sdtContent></w:sdt>"
                        );
                    } else {
                        out += &run;
                    }
                    at += crate::text::PLACE.len_utf8();
                }
            }
        }
        out
    }
}

fn mark(m: &Mark, next: &mut u32) -> String {
    *next += 1;
    let (by, at) = (escaped(&m.by), moment(m.at));
    format!(" w:id=\"{next}\" w:author=\"{by}\" w:date=\"{at}\"")
}

/// The translation's cell.
fn target(
    row: &Row,
    about: &About,
    options: Options,
    next: &mut u32,
    comments: &mut String,
) -> String {
    let highlights: Vec<_> = (row.highlights.iter().filter(|h| h.0))
        .map(|h| (h.1.clone(), h.2))
        .collect();
    let look = Look {
        rtl: about.target.is_rtl(),
        language: Some(about.target.code()),
        ..Look::default()
    };
    let mut out = String::new();
    *next += 1;
    let open_to_all = *next;
    if options.protect && !row.locked {
        let _ = write!(
            out,
            "<w:permStart w:id=\"{open_to_all}\" w:edGrp=\"everyone\"/>"
        );
    }
    let mut noted = Vec::new();
    for (by, at, text) in &row.comments {
        *next += 1;
        noted.push(*next);
        let _ = write!(out, "<w:commentRangeStart w:id=\"{next}\"/>");
        let _ = write!(
            comments,
            "<w:comment w:id=\"{next}\" w:author=\"{OURS}\" w:initials=\"OQ\" w:date=\"{}\"><w:p>{}</w:p></w:comment>",
            moment(*at),
            run(&format!("{by}: {text}"), Look::default(), "w:t")
        );
    }
    let mut from = 0;
    for piece in row.target.pieces() {
        let plain = piece.added.is_none() && piece.taken.is_none();
        let taken = piece.taken.is_some();
        let inside = Shown {
            text: &piece.text,
            from,
            highlights: if taken { &[] } else { &highlights },
            look,
            lock: plain,
            element: if taken { "w:delText" } else { "w:t" },
        };
        let mut inside = inside.written();
        if let Some(m) = &piece.taken {
            inside = format!("<w:del{}>{inside}</w:del>", mark(m, next));
        } else {
            from += piece.text.chars().len();
        }
        if let Some(m) = &piece.added {
            inside = format!("<w:ins{}>{inside}</w:ins>", mark(m, next));
        }
        out += &inside;
    }
    for id in noted {
        let _ = write!(
            out,
            "<w:commentRangeEnd w:id=\"{id}\"/><w:r><w:rPr><w:rStyle w:val=\"CommentReference\"/></w:rPr>\
             <w:commentReference w:id=\"{id}\"/></w:r>"
        );
    }
    if options.protect && !row.locked {
        let _ = write!(out, "<w:permEnd w:id=\"{open_to_all}\"/>");
    }
    out
}

fn paragraph(runs: &str) -> String {
    format!("<w:p>{runs}</w:p>")
}

/// What stands above the table.
fn heading(rows: &[Row], about: &About) -> String {
    let small = Look {
        size: Some(18),
        ..Look::default()
    };
    let bold = Look {
        bold: true,
        ..small
    };
    let line = |key: &str, value: &str| {
        run(&format!("{}: ", say(key, &[])), bold, "w:t")
            + &run(&format!("{value}     "), small, "w:t")
    };
    let title = Look {
        bold: true,
        size: Some(28),
        ..Look::default()
    };
    let languages = format!("{} > {}", about.source, about.target);
    let day = moment(about.at);
    let day = day.split('T').next().unwrap_or_default();
    let mut out = paragraph(&run(&say("review.title", &[]), title, "w:t"));
    out += &paragraph(
        &[
            line("review.project", &about.project),
            line("review.document", &about.document),
            line("review.languages", &languages),
            line("review.made", &format!("{day}, {}", about.person)),
        ]
        .concat(),
    );
    if rows.iter().any(|r| !r.highlights.is_empty()) {
        let mut legend = run(&format!("{}: ", say("review.highlights", &[])), bold, "w:t");
        for (name, colour) in COLOUR_NAMES.iter().zip(COLOURS) {
            let look = Look {
                shade: Some(colour),
                ..small
            };
            legend += &run(&say(name, &[]), look, "w:t");
            legend += &run("  ", small, "w:t");
        }
        out += &paragraph(&legend);
    }
    let grey = Look {
        colour: Some("666666"),
        size: Some(16),
        ..Look::default()
    };
    out + &paragraph(&run(&say("review.help", &[]), grey, "w:t"))
}

pub(super) fn write(rows: &[Row], about: &About, options: Options) -> Result<Vec<u8>> {
    let mut comments = String::new();
    let mut next = 0;
    // role, width, title
    let title = |key: &str, l: &crate::Language| say(key, &[l.code()]);
    let mut columns = vec![
        ("number", 700, "#".to_owned()),
        ("name", 1500, say("review.name", &[])),
        ("source", 4600, title("review.source", &about.source)),
        ("target", 4600, title("review.target", &about.target)),
        ("comment", 1500, say("review.comment", &[])),
        ("status", 1100, say("review.status", &[])),
    ];
    if !options.names {
        columns.retain(|c| c.0 != "name");
        for c in &mut columns {
            if matches!(c.0, "source" | "target") {
                c.1 += 750;
            }
        }
    }
    let mut body = heading(rows, about);
    body += "<w:tbl><w:tblPr><w:tblStyle w:val=\"TableGrid\"/><w:tblW w:w=\"0\" w:type=\"auto\"/><w:tblBorders>";
    for side in ["top", "left", "bottom", "right", "insideH", "insideV"] {
        let _ = write!(
            body,
            "<w:{side} w:val=\"single\" w:sz=\"4\" w:space=\"0\" w:color=\"999999\"/>"
        );
    }
    body += "</w:tblBorders><w:tblLayout w:type=\"fixed\"/></w:tblPr><w:tblGrid>";
    for (_, width, _) in &columns {
        let _ = write!(body, "<w:gridCol w:w=\"{width}\"/>");
    }
    body += "</w:tblGrid><w:tr><w:trPr><w:tblHeader/></w:trPr>";
    let cell = |width: u32, fill: Option<&str>, rtl: bool, inside: &str| {
        let fill = fill.map_or(String::new(), |f| {
            format!("<w:shd w:val=\"clear\" w:color=\"auto\" w:fill=\"{f}\"/>")
        });
        let rtl = if rtl { "<w:pPr><w:bidi/></w:pPr>" } else { "" };
        format!(
            "<w:tc><w:tcPr><w:tcW w:w=\"{width}\" w:type=\"dxa\"/>{fill}</w:tcPr><w:p>{rtl}{inside}</w:p></w:tc>"
        )
    };
    let bold = Look {
        bold: true,
        ..Look::default()
    };
    for (role, width, name) in &columns {
        let inside = run(name, bold, "w:t") + &hidden(&format!("{COLUMN}{role}"));
        body += &cell(*width, Some("E8E8E8"), false, &inside);
    }
    body += "</w:tr>";
    let small = Look {
        size: Some(16),
        ..Look::default()
    };
    for row in rows {
        body += "<w:tr><w:trPr><w:cantSplit/></w:trPr>";
        for (role, width, _) in &columns {
            let (rtl, inside) = match *role {
                "number" => {
                    let number = run(&row.number.to_string(), small, "w:t");
                    (false, number + &hidden(&row.key.written()))
                }
                "name" => {
                    let grey = Look {
                        colour: Some("666666"),
                        ..small
                    };
                    (false, run(&row.name, grey, "w:t"))
                }
                "source" => {
                    let highlights: Vec<_> = (row.highlights.iter().filter(|h| !h.0))
                        .map(|h| (h.1.clone(), h.2))
                        .collect();
                    let rtl = about.source.is_rtl();
                    let shown = Shown {
                        text: &row.source,
                        from: 0,
                        highlights: &highlights,
                        look: Look {
                            rtl,
                            language: Some(about.source.code()),
                            ..Look::default()
                        },
                        lock: false,
                        element: "w:t",
                    };
                    (rtl, shown.written())
                }
                "target" => (
                    about.target.is_rtl(),
                    target(row, about, options, &mut next, &mut comments),
                ),
                "comment" => (false, run(&comment_lines(row), small, "w:t")),
                _ => (false, run(&status(row), small, "w:t")),
            };
            body += &cell(*width, row.locked.then_some("F2F2F2"), rtl, &inside);
        }
        body += "</w:tr>";
    }
    body += "</w:tbl><w:p/><w:sectPr><w:pgSz w:w=\"16838\" w:h=\"11906\" w:orient=\"landscape\"/><w:pgMar \
             w:top=\"1000\" w:right=\"1000\" w:bottom=\"1000\" w:left=\"1000\" w:header=\"500\" w:footer=\"500\" \
             w:gutter=\"0\"/></w:sectPr>";
    let protect = if options.protect {
        "<w:documentProtection w:edit=\"readOnly\" w:enforcement=\"1\"/>"
    } else {
        ""
    };
    let mut parts = vec![
        ("word/document.xml", "document.main", document(&body)),
        (
            "word/styles.xml",
            "styles",
            STYLES.replace("{0}", NAMESPACE),
        ),
        (
            "word/settings.xml",
            "settings",
            format!(
                "<w:settings xmlns:w=\"{NAMESPACE}\"><w:trackRevisions/>{protect}</w:settings>"
            ),
        ),
    ];
    if !comments.is_empty() {
        let comments = format!("<w:comments xmlns:w=\"{NAMESPACE}\">{comments}</w:comments>");
        parts.push(("word/comments.xml", "comments", comments));
    }
    package(&parts)
}

fn document(body: &str) -> String {
    format!(
        "<w:document xmlns:w=\"{NAMESPACE}\" xmlns:r=\"{RELATIONS}\"><w:body>{body}</w:body></w:document>"
    )
}

const STYLES: &str = "<w:styles xmlns:w=\"{0}\"><w:docDefaults><w:rPrDefault><w:rPr><w:rFonts w:ascii=\"Calibri\" \
    w:hAnsi=\"Calibri\" w:eastAsia=\"Calibri\" w:cs=\"Calibri\"/><w:sz w:val=\"20\"/><w:szCs w:val=\"20\"/></w:rPr>\
    </w:rPrDefault><w:pPrDefault><w:pPr><w:spacing w:after=\"40\"/></w:pPr></w:pPrDefault></w:docDefaults>\
    <w:style w:type=\"paragraph\" w:default=\"1\" w:styleId=\"Normal\"><w:name w:val=\"Normal\"/></w:style>\
    <w:style w:type=\"table\" w:styleId=\"TableGrid\"><w:name w:val=\"Table Grid\"/><w:tblPr><w:tblCellMar><w:left \
    w:w=\"80\" w:type=\"dxa\"/><w:right w:w=\"80\" w:type=\"dxa\"/></w:tblCellMar></w:tblPr></w:style>\
    <w:style w:type=\"character\" w:styleId=\"CommentReference\"><w:name w:val=\"annotation reference\"/><w:rPr>\
    <w:sz w:val=\"16\"/></w:rPr></w:style></w:styles>";

/// The parts with what says what they are.
fn package(parts: &[(&str, &str, String)]) -> Result<Vec<u8>> {
    let mut types = String::from(
        "<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\"><Default Extension=\"rels\" \
         ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/><Default Extension=\"xml\" \
         ContentType=\"application/xml\"/>",
    );
    let relations = "http://schemas.openxmlformats.org/package/2006/relationships";
    let mut of_document = format!("<Relationships xmlns=\"{relations}\">");
    for (i, (name, kind, _)) in parts.iter().enumerate() {
        let _ = write!(
            types,
            "<Override PartName=\"/{name}\" ContentType=\"application/vnd.openxmlformats-officedocument.\
             wordprocessingml.{kind}+xml\"/>"
        );
        if i > 0 {
            let file = name.trim_start_matches("word/");
            let _ = write!(
                of_document,
                "<Relationship Id=\"rId{i}\" Type=\"{RELATIONS}/{kind}\" Target=\"{file}\"/>"
            );
        }
    }
    let whole = format!(
        "<Relationships xmlns=\"{relations}\"><Relationship Id=\"rId1\" Type=\"{RELATIONS}/officeDocument\" \
         Target=\"word/document.xml\"/></Relationships>"
    );
    let mut all = vec![
        ("[Content_Types].xml".to_owned(), types + "</Types>"),
        ("_rels/.rels".to_owned(), whole),
        (
            "word/_rels/document.xml.rels".to_owned(),
            of_document + "</Relationships>",
        ),
    ];
    all.extend(parts.iter().map(|(n, _, c)| ((*n).to_owned(), c.clone())));
    for (_, contents) in &mut all {
        contents.insert_str(0, START);
    }
    made_of(&all)
}

// ---------------------------------------------------------------------- back

#[derive(Default)]
struct Cell {
    hidden: String,
    pieces: Vec<Piece>,
    notes: Vec<String>,
}

impl Cell {
    fn text(&self) -> String {
        let shown = self.pieces.iter().filter(|p| p.taken.is_none());
        shown.map(|p| p.text.as_str()).collect()
    }
}

/// Word's own highlighter.
fn marker(name: &str) -> Option<u32> {
    Some(match name.to_ascii_lowercase().as_str() {
        "yellow" => 0xFF_FF_00,
        "green" => 0x00_FF_00,
        "cyan" => 0x00_FF_FF,
        "magenta" => 0xFF_00_FF,
        "blue" => 0x00_00_FF,
        "red" => 0xFF_00_00,
        "darkblue" => 0x00_00_80,
        "darkcyan" => 0x00_80_80,
        "darkgreen" => 0x00_80_00,
        "darkmagenta" => 0x80_00_80,
        "darkred" => 0x80_00_00,
        "darkyellow" => 0x80_80_00,
        "darkgray" => 0x80_80_80,
        "lightgray" => 0xC0_C0_C0,
        _ => return None,
    })
}

fn attribute(tag: &str, name: &str) -> Option<String> {
    let all = xml::attributes(tag);
    let (full, _) = all.into_iter().find(|(n, _)| local(n) == name)?;
    xml::value(tag, full)
}

fn is_on(tag: &str) -> bool {
    !matches!(
        attribute(tag, "val").as_deref(),
        Some("0" | "false" | "none" | "off")
    )
}

/// The rows; `None` when it is another kind of package.
pub(super) fn read(bytes: &[u8]) -> Result<Option<Vec<Back>>> {
    let mut package = Package::open(bytes)?;
    let Some(document) = package.part("word/document.xml")? else {
        return Ok(None);
    };
    let notes = match package.part("word/comments.xml")? {
        Some(part) => comments(&xml::decode(&part)?.text)?,
        None => HashMap::new(),
    };
    rows(&xml::decode(&document)?.text, &notes).map(Some)
}

type Notes = HashMap<String, (String, i64, String)>;

fn comments(text: &str) -> Result<Notes> {
    let mut out = Notes::new();
    let mut tokens = Tokens::new(text);
    let mut one: Option<(String, String, i64, String)> = None;
    let mut inside = false;
    while let Some((token, _)) = tokens.next()? {
        match token {
            Token::Start { name, tag, empty } => match local(name) {
                "comment" => {
                    let get = |n| attribute(tag, n).unwrap_or_default();
                    let at = time(&get("date")).unwrap_or_default();
                    one = Some((get("id"), get("author"), at, String::new()));
                }
                "t" => inside = !empty,
                "p" | "br" => {
                    if let Some(one) = one.as_mut().filter(|o| !o.3.is_empty()) {
                        one.3.push('\n');
                    }
                }
                _ => {}
            },
            Token::Text { text, .. } if inside => {
                if let Some(one) = &mut one {
                    one.3 += &text;
                }
            }
            Token::End { name } => match local(name) {
                "t" => inside = false,
                "comment" => {
                    if let Some((id, by, at, text)) = one.take() {
                        out.insert(id, (by, at, text.trim().to_owned()));
                    }
                }
                _ => {}
            },
            _ => {}
        }
    }
    Ok(out)
}

/// What is known while the table is read.
#[derive(Default)]
struct State {
    /// The tables one is in: those inside a cell are not ours.
    depth: usize,
    cells: Vec<Cell>,
    in_cell: bool,
    paragraphs: usize,
    /// The changes one is in: whether something was taken out, and by whom.
    marks: Vec<(bool, Mark)>,
    /// Reading how a run looks.
    looks: bool,
    hidden: bool,
    colour: Option<u32>,
    /// Reading its characters.
    characters: bool,
}

impl State {
    fn put(&mut self, text: &str) {
        if !self.in_cell || text.is_empty() {
            return;
        }
        let (hidden, colour) = (self.hidden, self.colour);
        let of = |taken: bool| {
            let mut all = self.marks.iter().rev();
            all.find(|(t, _)| *t == taken).map(|(_, m)| m.clone())
        };
        let (added, taken) = (of(false), of(true));
        let Some(cell) = self.cells.last_mut() else {
            return;
        };
        if hidden {
            cell.hidden += text;
            return;
        }
        match cell.pieces.last_mut() {
            Some(p) if (&p.added, &p.taken, p.colour) == (&added, &taken, colour) => p.text += text,
            _ => cell.pieces.push(Piece {
                text: text.to_owned(),
                added,
                taken,
                colour,
            }),
        }
    }

    fn start(&mut self, name: &str, tag: &str, empty: bool) {
        match local(name) {
            "tbl" => self.depth += 1,
            "tr" if self.depth == 1 => self.cells.clear(),
            "tc" if self.depth == 1 => {
                self.cells.push(Cell::default());
                (self.in_cell, self.paragraphs) = (true, 0);
            }
            "p" if self.in_cell => {
                (self.hidden, self.colour) = (false, None);
                if self.paragraphs > 0 {
                    self.put("\n");
                }
                self.paragraphs += 1;
            }
            kind @ ("ins" | "del" | "moveTo" | "moveFrom") if !empty => {
                let by = attribute(tag, "author").unwrap_or_default();
                let at = attribute(tag, "date").and_then(|d| time(&d));
                let at = at.unwrap_or_default();
                let taken = matches!(kind, "del" | "moveFrom");
                self.marks.push((taken, Mark { by, at }));
            }
            "r" => (self.hidden, self.colour) = (false, None),
            "rPr" => self.looks = !empty,
            "vanish" if self.looks => self.hidden = is_on(tag),
            "shd" if self.looks => {
                let fill = attribute(tag, "fill").unwrap_or_default();
                let fill = (fill.len() == 6).then(|| u32::from_str_radix(&fill, 16).ok());
                self.colour = fill.flatten().filter(|c| *c != 0xFF_FF_FF).or(self.colour);
            }
            "highlight" if self.looks => {
                let name = attribute(tag, "val").unwrap_or_default();
                self.colour = marker(&name).or(self.colour);
            }
            "t" | "delText" => self.characters = !empty,
            "br" | "cr" if !self.looks => self.put("\n"),
            "tab" if !self.looks && self.characters_may_be() => self.put("\t"),
            "noBreakHyphen" => self.put("\u{2011}"),
            "softHyphen" => self.put("\u{AD}"),
            "commentRangeStart" | "commentReference" => {
                if let (Some(cell), Some(id)) = (self.cells.last_mut(), attribute(tag, "id"))
                    && self.in_cell
                    && !cell.notes.contains(&id)
                {
                    cell.notes.push(id);
                }
            }
            _ => {}
        }
    }

    /// Not the tab stops of a paragraph.
    fn characters_may_be(&self) -> bool {
        self.in_cell && self.paragraphs > 0
    }
}

fn rows(text: &str, notes: &Notes) -> Result<Vec<Back>> {
    let mut out = Vec::new();
    let mut tokens = Tokens::new(text);
    let mut state = State::default();
    let mut target = None;
    let mut in_paragraph_look = 0_usize;
    while let Some((token, _)) = tokens.next()? {
        match token {
            Token::Start { name, tag, empty } => {
                if local(name) == "pPr" && !empty {
                    in_paragraph_look += 1;
                }
                // how a paragraph looks has the same names and is none of ours
                if in_paragraph_look == 0 {
                    state.start(name, tag, empty);
                }
            }
            Token::Text { text, .. } if state.characters => state.put(&text),
            Token::End { name } => match local(name) {
                "pPr" => in_paragraph_look = in_paragraph_look.saturating_sub(1),
                _ if in_paragraph_look > 0 => {}
                "tbl" => {
                    state.depth = state.depth.saturating_sub(1);
                }
                "ins" | "del" | "moveTo" | "moveFrom" => {
                    state.marks.pop();
                }
                "rPr" => state.looks = false,
                "t" | "delText" => state.characters = false,
                "tc" if state.depth == 1 => state.in_cell = false,
                "tr" if state.depth == 1 => {
                    let cells = std::mem::take(&mut state.cells);
                    let role = |c: &Cell| {
                        let at = c.hidden.find(COLUMN)?;
                        Some(c.hidden[at + COLUMN.len()..].trim() == "target")
                    };
                    if let Some(at) = cells.iter().position(|c| role(c) == Some(true)) {
                        target = Some(at);
                        continue;
                    }
                    let key = cells.iter().find_map(|c| Key::read(&c.hidden));
                    let cell = target.and_then(|at| cells.get(at));
                    if let (Some(key), Some(cell)) = (key, cell) {
                        out.push(back(key, cell, notes));
                    }
                }
                _ => {}
            },
            _ => {}
        }
    }
    Ok(out)
}

fn back(key: Key, cell: &Cell, notes: &Notes) -> Back {
    let comments = cell.notes.iter().filter_map(|id| notes.get(id));
    // those that went out with the file are there already
    let comments = comments.filter(|(by, _, text)| by != OURS && !text.is_empty());
    Back {
        key,
        // a cell that somebody emptied keeps a paragraph
        pieces: if cell.text().trim_matches('\n').is_empty()
            && cell.pieces.iter().all(|p| p.taken.is_none())
        {
            Vec::new()
        } else {
            cell.pieces.clone()
        },
        comments: comments.cloned().collect(),
        level: None,
        has_marks: true,
    }
}
