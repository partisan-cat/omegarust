// SPDX-License-Identifier: GPL-3.0-or-later
//! The paragraphs of Office files. A paragraph is a row of runs, each with its own look. The look that most of the
//! paragraph has is that of its text; every other one is a pair of tags. What is no text, a picture, a note, a page
//! number, is a tag of its own.

use std::{collections::HashMap, ops::Range};

use super::{
    edited,
    inline::{Sound, for_each_tag, sound},
    normal,
    styles::Styles,
    tree::Tree,
    xml::{escape, local, value},
};
use crate::{Face, Language, TagKind, Text, Turn};

/// The names of the elements, which are not the same in each program.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Dialect {
    /// `<w:p>`
    Word,
    /// `<a:p>`: shapes, charts, diagrams, in all programs.
    Drawing,
    /// `<si>`, a string of a workbook.
    Sheet,
}

impl Dialect {
    fn run(self) -> &'static str {
        match self {
            Self::Word => "w:r",
            Self::Drawing => "a:r",
            Self::Sheet => "r",
        }
    }

    fn text(self) -> &'static str {
        match self {
            Self::Word => "w:t",
            Self::Drawing => "a:t",
            Self::Sheet => "t",
        }
    }

    fn look(self) -> &'static str {
        match self {
            Self::Word => "w:rPr",
            Self::Drawing => "a:rPr",
            Self::Sheet => "rPr",
        }
    }

    fn settings(self) -> &'static str {
        match self {
            Self::Word => "w:pPr",
            Self::Drawing => "a:pPr",
            Self::Sheet => "",
        }
    }
}

/// How a run looks.
#[derive(Debug, Default, Clone)]
struct Look {
    /// `<w:rPr>...</w:rPr>`, or nothing.
    raw: String,
    /// What of it people see, by name, besides its [`Face`].
    seen: Vec<(String, String)>,
    face: Face,
}

impl Look {
    fn is_like(&self, other: &Self) -> bool {
        self.face == other.face && self.seen == other.seen
    }
}

/// What the text around says about how a paragraph looks.
#[derive(Clone, Copy, Default)]
pub(super) struct Around<'s> {
    /// The styles of a Word document.
    pub styles: Option<&'s Styles>,
    /// The look of the cell.
    pub cell: Face,
}

/// A place of the file; with the look of a run if it has to be put in one.
type Piece = (Option<usize>, Range<usize>);

#[derive(Debug, Clone)]
enum Item {
    Text {
        text: String,
        look: usize,
        pieces: Vec<Piece>,
    },
    /// Something that is no text.
    Alone {
        pieces: Vec<Piece>,
        name: String,
        /// Nobody sees it: a bookmark.
        hidden: bool,
    },
    /// The start and the end of a link, a field, a control, by the number of the pair.
    Open {
        pieces: Vec<Piece>,
        name: String,
        pair: usize,
    },
    Close {
        pieces: Vec<Piece>,
        pair: usize,
    },
    /// `begin`, `separate` or `end` of a field, and what it does.
    Field {
        piece: Piece,
        what: String,
    },
    Instruction {
        piece: Piece,
        text: String,
    },
}

/// What a tag of the source does when it is written.
#[derive(Debug, Clone, Default)]
enum Action {
    #[default]
    Nothing,
    Look(usize),
    LookEnd,
    Item(usize),
    /// The start of a link or the like, and the look of the text in it.
    Open(usize, usize),
    Close(usize),
}

/// A paragraph.
#[derive(Debug, Default)]
pub(super) struct Paragraph {
    pub source: Text,
    node: usize,
    dialect: Option<Dialect>,
    looks: Vec<Look>,
    items: Vec<Item>,
    /// The items that the source is made of. The others stay before and after it.
    body: Range<usize>,
    /// The look of its text.
    base: usize,
    /// For each tag of the source.
    actions: Vec<Action>,
}

/// Fields whose result the program fills in by itself.
const COMPUTED: [&str; 22] = [
    "PAGE",
    "PAGEREF",
    "NUMPAGES",
    "SECTIONPAGES",
    "SECTION",
    "DATE",
    "TIME",
    "CREATEDATE",
    "SAVEDATE",
    "PRINTDATE",
    "SEQ",
    "NOTEREF",
    "FILENAME",
    "FILESIZE",
    "NUMWORDS",
    "NUMCHARS",
    "LISTNUM",
    "AUTONUM",
    "SYMBOL",
    "MERGEFIELD",
    "FORMTEXT",
    "XE",
];

struct Reader<'t, 'a> {
    tree: &'t Tree<'a>,
    dialect: Dialect,
    looks: Vec<Look>,
    by_raw: HashMap<&'a str, usize>,
    items: Vec<Item>,
    pairs: usize,
    styles: Option<&'t Styles>,
    /// The look of a run that says nothing.
    face: Face,
}

impl<'a> Reader<'_, 'a> {
    fn look(&mut self, run: usize) -> usize {
        let look = self.tree.child(run, self.dialect.look());
        let raw = look.map_or("", |l| self.tree.raw(self.tree.node(l).place.clone()));
        if let Some(&i) = self.by_raw.get(raw) {
            return i;
        }
        let mut new = Look {
            raw: raw.to_owned(),
            seen: Vec::new(),
            face: self.face,
        };
        if let Some(look) = look {
            new.seen = seen(self.tree, look, self.dialect);
            if self.dialect == Dialect::Sheet {
                // it says all of its look
                new.face = Face::PLAIN;
            }
            let style = new.seen.iter().position(|(n, _)| n == "rStyle");
            if let (Some(styles), Some(at)) = (self.styles, style) {
                let name = value(&new.seen[at].1, "w:val").unwrap_or_default();
                let (face, more) = styles.in_run(&name, self.face);
                new.face = face;
                if !more {
                    new.seen.remove(at);
                }
            }
            let rtl = is_rtl(self.tree, look);
            let (on, off) = set_of(self.tree, look, self.dialect, rtl);
            new.face = new.face.and(on).without(off);
        }
        self.looks.push(new);
        self.by_raw.insert(raw, self.looks.len() - 1);
        self.looks.len() - 1
    }

    fn text(&mut self, text: &str, look: usize, piece: Piece) {
        if let Some(Item::Text {
            text: last,
            look: l,
            pieces,
        }) = self.items.last_mut()
            && *l == look
        {
            last.push_str(text);
            pieces.push(piece);
        } else if !text.is_empty() {
            self.items.push(Item::Text {
                text: text.to_owned(),
                look,
                pieces: vec![piece],
            });
        }
    }

    fn alone(&mut self, look: Option<usize>, node: usize, name: &str) {
        self.items.push(Item::Alone {
            pieces: vec![(look, self.tree.node(node).place.clone())],
            name: name.to_owned(),
            hidden: false,
        });
    }

    /// What is in a paragraph, or in something in it that has runs.
    fn children(&mut self, of: usize) {
        for &child in &self.tree.node(of).children {
            let node = self.tree.node(child);
            let name = node.name;
            if name.is_empty() || name == self.dialect.settings() {
                continue;
            }
            if name == self.dialect.run() {
                self.run(child);
                continue;
            }
            match (self.dialect, name) {
                (Dialect::Sheet, "t") => {
                    let text = self.characters(child);
                    let look = self.look(child);
                    self.text(&text, look, (None, node.place.clone()));
                }
                // how it is read, for Japanese: nothing a translation has
                (Dialect::Sheet, _) => {}
                (Dialect::Drawing, "a:br") => self.alone(None, child, "br"),
                (Dialect::Drawing, "a:endParaRPr") => self.items.push(Item::Alone {
                    pieces: vec![(None, node.place.clone())],
                    name: String::new(),
                    hidden: true,
                }),
                (Dialect::Drawing, "a:fld") => {
                    let kind = self.tree.attribute(child, "type").unwrap_or_default();
                    self.alone(None, child, &kind);
                }
                (Dialect::Drawing, _) => self.alone(None, child, local(name)),
                // tracked changes are taken as accepted
                (_, "w:del" | "w:moveFrom" | "w:proofErr") => {}
                (_, "w:ins" | "w:moveTo" | "w:smartTag" | "w:customXml") => self.children(child),
                (_, "w:hyperlink") => {
                    self.container(child, child, "link");
                }
                (_, "w:bdo" | "w:dir") => self.container(child, child, "direction"),
                (_, "w:sdt") => match self.tree.child(child, "w:sdtContent") {
                    Some(content) => self.container(child, content, "control"),
                    None => self.alone(None, child, "control"),
                },
                (_, "w:fldSimple") => {
                    let what = self.tree.attribute(child, "w:instr").unwrap_or_default();
                    let what = keyword(&what);
                    if COMPUTED.contains(&what.as_str()) {
                        self.alone(None, child, &what);
                    } else {
                        self.container(child, child, field_name(&what));
                    }
                }
                (_, "m:oMath" | "m:oMathPara") => self.alone(None, child, "formula"),
                (_, "w:commentRangeStart" | "w:commentRangeEnd") => {
                    self.alone(None, child, "comment");
                }
                (_, "w:bookmarkStart" | "w:bookmarkEnd") => {
                    self.alone(None, child, "bookmark");
                }
                _ => self.items.push(Item::Alone {
                    pieces: vec![(None, node.place.clone())],
                    name: local(name).to_owned(),
                    hidden: node.open == node.place,
                }),
            }
        }
    }

    /// An element with runs in it: `content` is where they are.
    fn container(&mut self, of: usize, content: usize, name: &str) {
        let (outer, inner) = (self.tree.node(of), self.tree.node(content));
        self.pairs += 1;
        let pair = self.pairs;
        self.items.push(Item::Open {
            pieces: vec![(None, outer.place.start..inner.open.end)],
            name: name.to_owned(),
            pair,
        });
        self.children(content);
        self.items.push(Item::Close {
            pieces: vec![(None, inner.inner.end..outer.place.end)],
            pair,
        });
    }

    fn characters(&self, id: usize) -> String {
        let text = self.tree.characters(id);
        if self.dialect == Dialect::Drawing
            || self.tree.attribute(id, "xml:space").as_deref() == Some("preserve")
        {
            text
        } else {
            text.trim_matches([' ', '\t', '\n', '\r']).to_owned()
        }
    }

    fn run(&mut self, run: usize) {
        let look = self.look(run);
        let hidden = self.looks[look].seen.iter().any(|(n, _)| n == "vanish");
        for &child in &self.tree.node(run).children {
            let name = self.tree.node(child).name;
            if name.is_empty() || name == self.dialect.look() {
                continue;
            }
            let piece = (Some(look), self.tree.node(child).place.clone());
            if name == self.dialect.text() && !hidden {
                let text = self.characters(child);
                self.text(&text, look, piece);
                continue;
            }
            match name {
                "w:noBreakHyphen" => self.text("\u{2011}", look, piece),
                "w:softHyphen" => self.text("\u{AD}", look, piece),
                "w:lastRenderedPageBreak" | "w:delText" | "w:delInstrText" => {}
                "w:fldChar" => {
                    let what = self.tree.attribute(child, "w:fldCharType");
                    self.items.push(Item::Field {
                        piece,
                        what: what.unwrap_or_default(),
                    });
                }
                "w:instrText" => self.items.push(Item::Instruction {
                    piece,
                    text: self.tree.characters(child),
                }),
                _ => {
                    let what = match local(name) {
                        "cr" => "br",
                        "br" => match self.tree.attribute(child, "w:type").as_deref() {
                            Some("page") => "page",
                            Some("column") => "column",
                            _ => "br",
                        },
                        "drawing" | "pict" | "AlternateContent" => "image",
                        "footnoteReference" | "footnoteRef" => "footnote",
                        "endnoteReference" | "endnoteRef" => "endnote",
                        "commentReference" | "annotationRef" => "comment",
                        "sym" => "symbol",
                        "t" => "hidden",
                        other => other,
                    };
                    self.alone(Some(look), child, what);
                }
            }
        }
    }

    /// Makes one item of each field, or two if its result is text.
    fn fields(&mut self) {
        let mut out: Vec<Item> = Vec::new();
        // where each open field starts in `out`, what it does, and its pair once it has a result
        let mut open: Vec<(usize, String, Option<usize>)> = Vec::new();
        for item in std::mem::take(&mut self.items) {
            match item {
                Item::Field { piece, what } if what == "begin" => {
                    open.push((out.len(), String::new(), None));
                    out.push(Item::Alone {
                        pieces: vec![piece],
                        name: "field".into(),
                        hidden: false,
                    });
                }
                Item::Instruction { piece, text } => {
                    if let Some((_, what, None)) = open.last_mut() {
                        what.push_str(&text);
                    }
                    out.push(Item::Alone {
                        pieces: vec![piece],
                        name: "field".into(),
                        hidden: false,
                    });
                }
                Item::Field { piece, what } if what == "separate" => {
                    let alone = Item::Alone {
                        pieces: vec![piece],
                        name: "field".into(),
                        hidden: false,
                    };
                    out.push(alone);
                    if let Some((start, what, pair @ None)) = open.last_mut() {
                        let what = keyword(what);
                        self.pairs += 1;
                        *pair = Some(self.pairs);
                        let pieces = pieces_of(&out.split_off(*start));
                        out.push(Item::Open {
                            pieces,
                            name: what,
                            pair: self.pairs,
                        });
                    }
                }
                Item::Field { piece, .. } => {
                    let Some((start, what, pair)) = open.pop() else {
                        out.push(Item::Alone {
                            pieces: vec![piece],
                            name: "field".into(),
                            hidden: false,
                        });
                        continue;
                    };
                    let what = keyword(&what);
                    if let Some(pair) = pair
                        && !COMPUTED.contains(&what.as_str())
                    {
                        if let Some(Item::Open { name, .. }) = out.get_mut(start) {
                            field_name(&what).clone_into(name);
                        }
                        out.push(Item::Close {
                            pieces: vec![piece],
                            pair,
                        });
                    } else {
                        let mut pieces = pieces_of(&out.split_off(start));
                        pieces.push(piece);
                        out.push(Item::Alone {
                            pieces,
                            name: what,
                            hidden: false,
                        });
                    }
                }
                other => out.push(other),
            }
        }
        // a field that goes on in the next paragraph
        for (start, _, _) in open {
            if let Some(Item::Open { pieces, .. }) = out.get(start) {
                out[start] = Item::Alone {
                    pieces: pieces.clone(),
                    name: "field".into(),
                    hidden: false,
                };
            }
        }
        self.items = out;
    }
}

/// All places of some items.
fn pieces_of(items: &[Item]) -> Vec<Piece> {
    items
        .iter()
        .flat_map(|i| match i {
            Item::Text { pieces, .. }
            | Item::Alone { pieces, .. }
            | Item::Open { pieces, .. }
            | Item::Close { pieces, .. } => pieces.clone(),
            Item::Field { piece, .. } | Item::Instruction { piece, .. } => vec![piece.clone()],
        })
        .collect()
}

fn keyword(instruction: &str) -> String {
    instruction
        .split_whitespace()
        .next()
        .unwrap_or_default()
        .to_ascii_uppercase()
}

fn field_name(keyword: &str) -> &str {
    match keyword {
        "HYPERLINK" => "link",
        "REF" => "reference",
        "TOC" => "contents",
        _ => "field",
    }
}

fn is_on(tree: &Tree<'_>, id: usize) -> bool {
    let v = tree
        .attribute(id, "w:val")
        .or_else(|| tree.attribute(id, "val"));
    !matches!(v.as_deref(), Some("0" | "false" | "none" | "auto" | "off"))
}

fn is_rtl(tree: &Tree<'_>, look: usize) -> bool {
    tree.child(look, "w:rtl").is_some_and(|id| is_on(tree, id))
}

/// Which faces a look says are on, and which off. Arabic and Hebrew have their own bold and italics.
pub(super) fn set_of(tree: &Tree<'_>, look: usize, dialect: Dialect, rtl: bool) -> (Face, Face) {
    let (mut on, mut off) = (Face::PLAIN, Face::PLAIN);
    let mut say = |face: Face, is: bool| {
        if is {
            on = on.and(face);
        } else {
            off = off.and(face);
        }
    };
    if dialect == Dialect::Drawing {
        let tag = tree.raw(tree.node(look).open.clone());
        for (name, face) in [
            ("b", Face::BOLD),
            ("i", Face::ITALIC),
            ("u", Face::UNDERLINED),
            ("strike", Face::STRUCK),
        ] {
            if let Some(v) = value(tag, name) {
                let no = matches!(v.as_str(), "0" | "false" | "none" | "noStrike");
                say(face, !no);
            }
        }
        return (on, off);
    }
    for &child in &tree.node(look).children {
        let face = match (local(tree.node(child).name), rtl) {
            ("b", false) | ("bCs", true) => Face::BOLD,
            ("i", false) | ("iCs", true) => Face::ITALIC,
            ("u", _) => Face::UNDERLINED,
            ("strike", _) => Face::STRUCK,
            _ => continue,
        };
        say(face, is_on(tree, child));
    }
    (on, off)
}

/// What of a look people see besides its [`Face`]: name and value. What only programs need is left out, so that runs
/// that look the same are one.
pub(super) fn seen(tree: &Tree<'_>, look: usize, dialect: Dialect) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = Vec::new();
    let tag = tree.raw(tree.node(look).open.clone());
    if dialect == Dialect::Drawing {
        if let Some(v) = value(tag, "u").filter(|v| v != "none" && v != "sng") {
            out.push(("underline".into(), v));
        }
        for name in ["sz", "cap", "baseline"] {
            if let Some(v) = value(tag, name)
                && !matches!(v.as_str(), "0" | "false" | "none" | "noStrike")
            {
                out.push((name.into(), v));
            }
        }
    }
    let on = |id: usize| is_on(tree, id);
    let rtl = is_rtl(tree, look);
    for &child in &tree.node(look).children {
        let node = tree.node(child);
        let name = local(node.name);
        // Arabic and Hebrew have their own size
        let name = match (name, rtl) {
            ("szCs", false) | ("sz", true) => continue,
            ("szCs", true) => "sz",
            (n, _) => n,
        };
        match name {
            "b" | "bCs" | "i" | "iCs" | "strike" => {}
            "u" => {
                let how = tree.attribute(child, "w:val");
                let how = how.or_else(|| tree.attribute(child, "val"));
                if let Some(how) = how.filter(|h| on(child) && h != "single") {
                    out.push(("underline".into(), how));
                }
            }
            "" | "lang" | "noProof" | "webHidden" | "rtl" | "cs" | "spacing" | "kern" | "w"
            | "rPrChange" | "ins" | "del" | "moveFrom" | "moveTo" | "snapToGrid" | "family"
            | "charset" | "scheme" | "ea" | "sym" | "specVanish" | "fitText"
            | "eastAsianLayout" | "extLst" | "em" => {}
            "rFonts" => {
                let of = if rtl { "w:cs" } else { "w:ascii" };
                let theme = if rtl { "w:cstheme" } else { "w:asciiTheme" };
                let font = tree
                    .attribute(child, theme)
                    .or_else(|| tree.attribute(child, of));
                if let Some(font) = font {
                    out.push(("font".into(), font));
                }
            }
            "latin" | "rFont" => {
                let font = tree
                    .attribute(child, "typeface")
                    .or_else(|| tree.attribute(child, "val"));
                out.push(("font".into(), font.unwrap_or_default()));
            }
            _ if on(child) => {
                let raw = tree.raw(node.place.clone());
                out.push((name.into(), raw.to_owned()));
            }
            _ => {}
        }
    }
    out.sort();
    out
}

/// The names of the tags around a look that differs from the text around it: what it does, in a word or two.
fn names_of(look: &Look, base: &Look) -> (String, String) {
    let word = |(name, raw): &(String, String)| -> String {
        match name.as_str() {
            "sz" => "size".into(),
            "dstrike" => "strike".into(),
            "baseline" if raw.starts_with('-') => "sub".into(),
            "baseline" => "sup".into(),
            "vertAlign" if raw.contains("subscript") => "sub".into(),
            "vertAlign" => "sup".into(),
            "solidFill" | "gradFill" => "color".into(),
            "shd" => "highlight".into(),
            "hlinkClick" => "link".into(),
            "rStyle" => value(raw, "w:val").unwrap_or_else(|| "style".into()),
            other => other.to_owned(),
        }
    };
    let turn = Turn::between(base.face, look.face);
    if look.seen == base.seen {
        return (turn.code(false), turn.code(true));
    }
    let mut out: Vec<String> = look
        .seen
        .iter()
        .filter(|p| !base.seen.contains(p))
        .map(word)
        .collect();
    if out.is_empty() {
        // only less than the others
        out = base
            .seen
            .iter()
            .filter(|p| !look.seen.contains(p))
            .map(|p| format!("no-{}", word(p)))
            .collect();
    }
    out.dedup();
    out.truncate(3);
    let face = turn.code(false);
    let name = format!("{} {}", out.join(" "), face.trim_matches(['<', '>']));
    let name = name.trim();
    (format!("<{name}>"), format!("</{name}>"))
}

impl Paragraph {
    /// Reads a paragraph; `None` if it has no text.
    pub fn read(
        tree: &Tree<'_>,
        node: usize,
        dialect: Dialect,
        around: Around<'_>,
    ) -> Option<Self> {
        let of_style = around.styles.map(|s| s.of_paragraph(tree, node));
        let mut reader = Reader {
            tree,
            styles: around.styles,
            face: of_style.unwrap_or(around.cell),
            dialect,
            looks: Vec::new(),
            by_raw: HashMap::new(),
            items: Vec::new(),
            pairs: 0,
        };
        reader.children(node);
        reader.fields();
        let mut p = Self {
            node,
            dialect: Some(dialect),
            looks: reader.looks,
            items: reader.items,
            ..Self::default()
        };
        p.body = p.text_part()?;
        p.base = p.most(p.body.clone());
        p.build();
        p.source = std::mem::take(&mut p.source).composed();
        Some(p)
    }

    /// How its text looks, where no tag says something else.
    pub fn face(&self) -> Face {
        self.looks
            .get(self.base)
            .map(|l| l.face)
            .unwrap_or_default()
    }

    /// The items from the first text to the last one, without the links that go around all of it.
    fn text_part(&self) -> Option<Range<usize>> {
        let is_text = |i: &Item| matches!(i, Item::Text { text, .. } if !text.trim().is_empty());
        let first = self.items.iter().position(is_text)?;
        let last = self.items.iter().rposition(is_text)?;
        // a pair with one half inside comes in whole
        let (mut start, mut end) = (first, last + 1);
        loop {
            let before = start..end;
            for i in 0..self.items.len() {
                let (Item::Open { pair, .. } | Item::Close { pair, .. }) = &self.items[i] else {
                    continue;
                };
                if !(start..end).contains(&i) {
                    continue;
                }
                let other = self.items.iter().enumerate().position(|(j, o)| {
                    j != i
                        && matches!(o, Item::Open { pair: p, .. } | Item::Close { pair: p, .. } if p == pair)
                });
                if let Some(other) = other {
                    start = start.min(other);
                    end = end.max(other + 1);
                }
            }
            if before == (start..end) {
                return Some(start..end);
            }
        }
    }

    /// The look that most characters have, not counting those inside a link or the like.
    fn most(&self, range: Range<usize>) -> usize {
        let mut depth = 0;
        // how many characters look like this, and the first look of them
        type Seen<'s> = (Face, &'s [(String, String)]);
        let mut own: HashMap<Seen<'_>, (usize, usize)> = HashMap::new();
        let mut all = own.clone();
        for item in &self.items[range] {
            match item {
                Item::Open { .. } => depth += 1,
                Item::Close { .. } => depth -= 1,
                Item::Text { text, look, .. } => {
                    let n = text.chars().filter(|c| !c.is_whitespace()).count();
                    let seen = (self.looks[*look].face, self.looks[*look].seen.as_slice());
                    if depth == 0 {
                        own.entry(seen).or_insert((0, *look)).0 += n;
                    }
                    all.entry(seen).or_insert((0, *look)).0 += n;
                }
                _ => {}
            }
        }
        let best = |of: &HashMap<_, (usize, usize)>| {
            of.values()
                .filter(|(n, _)| *n > 0)
                .max_by_key(|(n, look)| (*n, std::cmp::Reverse(*look)))
                .map(|(_, look)| *look)
        };
        best(&own).or_else(|| best(&all)).unwrap_or_default()
    }

    /// The source and what its tags do.
    fn build(&mut self) {
        let mut source = Text::default();
        let mut actions = Vec::new();
        let mut number = 0;
        // the look of the text in each link, and the number of its tags
        let mut around: Vec<(usize, u32)> = vec![(self.base, 0)];
        // the look that differs, if one is open
        let mut open: Option<(usize, u32, String)> = None; // with the code of its end
        let body = self.body.clone();
        // spaces at the ends of a pair go outside it, where nobody has to think of them
        let mut spaces = String::new();
        // a space shows that it is underlined, where the text around it is not
        let shows = |look: usize, base: usize| {
            let (look, base) = (&self.looks[look], &self.looks[base]);
            let turn = Turn::between(base.face, look.face);
            let line = Face::UNDERLINED.and(Face::STRUCK);
            let changed = turn.on.and(turn.off);
            changed.without(changed.without(line)) != Face::PLAIN
                || look
                    .seen
                    .iter()
                    .any(|(n, _)| matches!(n.as_str(), "dstrike" | "highlight" | "shd"))
        };
        for i in body.clone() {
            let base = around.last().map_or(self.base, |b| b.0);
            let same = |a: usize, b: usize| self.looks[a].is_like(&self.looks[b]);
            let current = open.as_ref().map_or(base, |o| o.0);
            // what the next text looks like
            let next = match &self.items[i] {
                Item::Text { text, look, .. } => {
                    if text.trim().is_empty() && !shows(*look, base) {
                        current
                    } else {
                        *look
                    }
                }
                Item::Alone { hidden: true, .. } => current,
                Item::Alone { .. } => {
                    let mut rest = self.items[i + 1..body.end].iter();
                    let after = rest.find(|i| !matches!(i, Item::Alone { .. }));
                    match after {
                        Some(Item::Text { look, .. }) if same(*look, current) => current,
                        _ => base,
                    }
                }
                _ => base,
            };
            if !same(next, current) {
                if let Some((look, n, end)) = open.take() {
                    if shows(look, base) {
                        source.push_str(&std::mem::take(&mut spaces));
                    }
                    source.push_numbered(TagKind::Close, &end, n);
                    actions.push(Action::LookEnd);
                }
                source.push_str(&std::mem::take(&mut spaces));
                if !same(next, base) {
                    if let Item::Text { text, .. } = &self.items[i]
                        && !shows(next, base)
                    {
                        let text = normal(text);
                        let lead = text.len() - text.trim_start_matches(' ').len();
                        source.push_str(&text[..lead]);
                    }
                    number += 1;
                    let (code, end) = names_of(&self.looks[next], &self.looks[base]);
                    source.push_numbered(TagKind::Open, &code, number);
                    actions.push(Action::Look(next));
                    open = Some((next, number, end));
                }
            }
            match &self.items[i] {
                Item::Text { text, .. } => {
                    source.push_str(&std::mem::take(&mut spaces));
                    let text = normal(text);
                    let opened = open.as_ref().is_some_and(|o| !same(o.0, current));
                    let text = if opened && !shows(next, base) {
                        text.trim_start_matches(' ')
                    } else {
                        &text
                    };
                    let end = text.trim_end_matches(' ').len();
                    source.push_str(&text[..end]);
                    text[end..].clone_into(&mut spaces);
                }
                Item::Alone { hidden: true, .. }
                | Item::Field { .. }
                | Item::Instruction { .. } => {}
                Item::Alone { name, .. } => {
                    source.push_str(&std::mem::take(&mut spaces));
                    number += 1;
                    source.push_numbered(TagKind::Alone, &format!("<{name}/>"), number);
                    actions.push(Action::Item(i));
                }
                Item::Open { name, pair, .. } => {
                    source.push_str(&std::mem::take(&mut spaces));
                    number += 1;
                    source.push_numbered(TagKind::Open, &format!("<{name}>"), number);
                    let end = self.items[i..body.end]
                        .iter()
                        .position(|x| matches!(x, Item::Close { pair: p, .. } if p == pair))
                        .map_or(body.end, |e| i + e);
                    let look = self.most(i + 1..end);
                    actions.push(Action::Open(i, look));
                    around.push((look, number));
                }
                Item::Close { pair, .. } => {
                    let name = self.items[..i].iter().find_map(|x| match x {
                        Item::Open { name, pair: p, .. } if p == pair => Some(name.as_str()),
                        _ => None,
                    });
                    source.push_str(&std::mem::take(&mut spaces));
                    let n = if around.len() > 1 { around.pop() } else { None };
                    let code = format!("</{}>", name.unwrap_or_default());
                    source.push_numbered(TagKind::Close, &code, n.map_or(0, |n| n.1));
                    actions.push(Action::Close(i));
                }
            }
        }
        if let Some((_, n, end)) = open {
            source.push_numbered(TagKind::Close, &end, n);
            actions.push(Action::LookEnd);
        }
        source.push_str(&spaces);
        self.actions = for_each_tag(&source, actions);
        self.source = source;
    }

    /// Where the paragraph is in the file.
    pub fn place(&self, tree: &Tree<'_>) -> Range<usize> {
        tree.node(self.node).inner.clone()
    }

    /// The inside of the paragraph with a translation. `inside` are the changes of the texts that are in it, in a text
    /// box for example.
    pub fn write(
        &self,
        tree: &Tree<'_>,
        new: &Text,
        target: &Language,
        has: &dyn Fn(char) -> bool,
        inside: &[(Range<usize>, String)],
    ) -> String {
        let dialect = self.dialect.unwrap_or(Dialect::Word);
        let mut w = Writer {
            p: self,
            tree,
            dialect,
            target,
            has,
            inside,
            out: String::new(),
            waiting: String::new(),
            look: self.looks[self.base].clone(),
            runs: self.looks.iter().any(|l| !l.raw.is_empty()),
        };
        w.settings();
        for item in &self.items[..self.body.start] {
            w.item(item);
        }
        // what nobody sees goes to the start
        for item in &self.items[self.body.clone()] {
            if matches!(item, Item::Alone { hidden: true, .. }) {
                w.item(item);
            }
        }
        let mut looks = vec![self.looks[self.base].clone()];
        let pieces = sound(new, self.source.tags(), true, None);
        w.runs |= pieces.iter().any(|p| matches!(p, Sound::Face(..)));
        for piece in pieces {
            let i = match piece {
                Sound::Chars(s) | Sound::Literal(s) => {
                    w.waiting.push_str(&s);
                    continue;
                }
                Sound::Face(turn, starts) => {
                    w.flush();
                    if starts {
                        looks.push(w.look.turned(turn, dialect));
                    } else {
                        looks.pop();
                    }
                    w.look = looks.last().unwrap_or(&self.looks[self.base]).clone();
                    continue;
                }
                Sound::Tag(i) | Sound::Changed(i, _) => i,
            };
            w.flush();
            match &self.actions[i] {
                Action::Nothing => {}
                Action::Look(look) => looks.push(self.looks[*look].clone()),
                Action::LookEnd => drop(looks.pop()),
                Action::Item(i) => w.item(&self.items[*i]),
                Action::Open(i, look) => {
                    w.item(&self.items[*i]);
                    looks.push(self.looks[*look].clone());
                }
                Action::Close(i) => {
                    looks.pop();
                    w.item(&self.items[*i]);
                }
            }
            w.look = looks.last().unwrap_or(&self.looks[self.base]).clone();
        }
        w.flush();
        for item in &self.items[self.body.end..] {
            w.item(item);
        }
        w.out
    }
}

struct Writer<'w, 'a> {
    p: &'w Paragraph,
    tree: &'w Tree<'a>,
    dialect: Dialect,
    target: &'w Language,
    has: &'w dyn Fn(char) -> bool,
    inside: &'w [(Range<usize>, String)],
    out: String,
    /// Characters that share a run.
    waiting: String,
    look: Look,
    /// Not only characters, as Excel writes a text with one look.
    runs: bool,
}

impl Writer<'_, '_> {
    fn settings(&mut self) {
        let raw = self
            .tree
            .child(self.p.node, self.dialect.settings())
            .map(|s| self.tree.raw(self.tree.node(s).place.clone()));
        let rtl = self.target.is_rtl();
        self.out.push_str(&match self.dialect {
            Dialect::Word => word_settings(raw.unwrap_or_default(), rtl),
            Dialect::Drawing => drawing_settings(raw.unwrap_or_default(), rtl),
            Dialect::Sheet => String::new(),
        });
    }

    fn look_of(&self, raw: &str) -> String {
        match self.dialect {
            Dialect::Word => word_look(raw, self.target.is_rtl()),
            Dialect::Drawing => drawing_look(raw, self.target),
            Dialect::Sheet => raw.to_owned(),
        }
    }

    fn item(&mut self, item: &Item) {
        match item {
            Item::Text { pieces, .. }
            | Item::Alone { pieces, .. }
            | Item::Open { pieces, .. }
            | Item::Close { pieces, .. } => {
                for (look, range) in pieces {
                    let inside = self
                        .inside
                        .iter()
                        .filter(|(r, _)| range.start <= r.start && r.end <= range.end)
                        .map(|(r, s)| (r.start - range.start..r.end - range.start, s.clone()))
                        .collect();
                    let raw = edited(self.tree.raw(range.clone()), inside);
                    match look {
                        Some(look) => {
                            let look = self.look_of(&self.p.looks[*look].raw);
                            let run = self.dialect.run();
                            self.out.push_str(&format!("<{run}>{look}{raw}</{run}>"));
                        }
                        None => self.out.push_str(&raw),
                    }
                }
            }
            Item::Field { .. } | Item::Instruction { .. } => {}
        }
    }

    /// Writes the characters that wait, in a run.
    fn flush(&mut self) {
        let text = std::mem::take(&mut self.waiting);
        if text.is_empty() {
            return;
        }
        let look = self.look_of(&self.look.raw);
        let run = self.dialect.run();
        let escaped = |s: &str| {
            let mut out = String::new();
            escape(s, self.has, &mut out);
            out
        };
        match self.dialect {
            Dialect::Sheet => {
                let t = format!("<t xml:space=\"preserve\">{}</t>", escaped(&text));
                // one look only: without runs, as Excel writes it
                if self.runs {
                    self.out.push_str(&format!("<{run}>{look}{t}</{run}>"));
                } else {
                    self.out.push_str(&t);
                }
            }
            Dialect::Drawing => {
                for (i, line) in text.split(['\n', '\u{B}']).enumerate() {
                    if i > 0 {
                        self.out.push_str(&format!("<a:br>{look}</a:br>"));
                    }
                    if !line.is_empty() {
                        let t = escaped(line);
                        self.out
                            .push_str(&format!("<a:r>{look}<a:t>{t}</a:t></a:r>"));
                    }
                }
            }
            Dialect::Word => {
                self.out.push_str("<w:r>");
                self.out.push_str(&look);
                for part in text.split_inclusive(['\n', '\t']) {
                    let line = part.trim_end_matches(['\n', '\t']);
                    if !line.is_empty() {
                        let t = escaped(line);
                        self.out
                            .push_str(&format!("<w:t xml:space=\"preserve\">{t}</w:t>"));
                    }
                    if part.ends_with('\n') {
                        self.out.push_str("<w:br/>");
                    } else if part.ends_with('\t') {
                        self.out.push_str("<w:tab/>");
                    }
                }
                self.out.push_str("</w:r>");
            }
        }
    }
}

impl Look {
    /// This look with something on or off that the source did not have.
    fn turned(&self, turn: Turn, dialect: Dialect) -> Self {
        let mut raw = self.raw.clone();
        for (face, name) in Face::ALL {
            let on = turn.on.has(face);
            if !on && !turn.off.has(face) {
                continue;
            }
            raw = match dialect {
                Dialect::Word => word_face(&raw, name, on),
                Dialect::Drawing => {
                    let mut raw = if raw.is_empty() {
                        "<a:rPr/>".to_owned()
                    } else {
                        raw
                    };
                    let end = raw.find('>').map_or(raw.len(), |i| i + 1);
                    let mut tag = raw[..end].to_owned();
                    let (attribute, value) = match (name, on) {
                        ("s", true) => ("strike", "sngStrike"),
                        ("s", false) => ("strike", "noStrike"),
                        ("u", true) => ("u", "sng"),
                        ("u", false) => ("u", "none"),
                        (n, true) => (n, "1"),
                        (n, false) => (n, "0"),
                    };
                    super::memoq::set(&mut tag, attribute, value);
                    raw.replace_range(..end, &tag);
                    raw
                }
                Dialect::Sheet => {
                    let name = if name == "s" { "strike" } else { name };
                    let raw = without(&raw, &[name]);
                    if on {
                        put_in_order(&raw, "rPr", &format!("<{name}/>"), &AFTER_SHEET_FACE)
                    } else if raw.is_empty() {
                        // or it would be the look of the cell
                        "<rPr><sz val=\"11\"/></rPr>".to_owned()
                    } else {
                        raw
                    }
                }
            };
        }
        Self {
            raw,
            seen: self.seen.clone(),
            face: turn.turned(self.face),
        }
    }
}

/// Everything that a font of a workbook can have.
const AFTER_SHEET_FACE: [&str; 15] = [
    "b",
    "i",
    "strike",
    "condense",
    "extend",
    "outline",
    "shadow",
    "u",
    "vertAlign",
    "sz",
    "color",
    "rFont",
    "family",
    "charset",
    "scheme",
];

fn word_face(raw: &str, name: &str, on: bool) -> String {
    let (names, code): (&[&str], &str) = match (name, on) {
        ("b", true) => (&["w:b", "w:bCs"], "<w:b/><w:bCs/>"),
        ("b", false) => (&["w:b", "w:bCs"], "<w:b w:val=\"0\"/><w:bCs w:val=\"0\"/>"),
        ("i", true) => (&["w:i", "w:iCs"], "<w:i/><w:iCs/>"),
        ("i", false) => (&["w:i", "w:iCs"], "<w:i w:val=\"0\"/><w:iCs w:val=\"0\"/>"),
        ("u", true) => (&["w:u"], "<w:u w:val=\"single\"/>"),
        ("u", false) => (&["w:u"], "<w:u w:val=\"none\"/>"),
        (_, true) => (&["w:strike"], "<w:strike/>"),
        (_, false) => (&["w:strike"], "<w:strike w:val=\"0\"/>"),
    };
    let raw = without(raw, names);
    let at = WORD_LOOK
        .iter()
        .position(|n| names.contains(n))
        .unwrap_or(0);
    put_in_order(&raw, "w:rPr", code, &WORD_LOOK[at..])
}

/// What a look of Word has, in its order.
const WORD_LOOK: [&str; 39] = [
    "w:rStyle",
    "w:rFonts",
    "w:b",
    "w:bCs",
    "w:i",
    "w:iCs",
    "w:caps",
    "w:smallCaps",
    "w:strike",
    "w:dstrike",
    "w:outline",
    "w:shadow",
    "w:emboss",
    "w:imprint",
    "w:noProof",
    "w:snapToGrid",
    "w:vanish",
    "w:webHidden",
    "w:color",
    "w:spacing",
    "w:w",
    "w:kern",
    "w:position",
    "w:sz",
    "w:szCs",
    "w:highlight",
    "w:u",
    "w:effect",
    "w:bdr",
    "w:shd",
    "w:fitText",
    "w:vertAlign",
    "w:rtl",
    "w:cs",
    "w:em",
    "w:lang",
    "w:eastAsianLayout",
    "w:specVanish",
    "w:rPrChange",
];

/// Puts an element in another one, before the first of `before` that is there: Word wants them in its order.
fn put_in_order(raw: &str, parent: &str, new: &str, before: &[&str]) -> String {
    if raw.is_empty() {
        return format!("<{parent}>{new}</{parent}>");
    }
    let Ok(tree) = Tree::new(raw) else {
        return raw.to_owned();
    };
    let Some(&top) = tree.node(0).children.first() else {
        return raw.to_owned();
    };
    let node = tree.node(top);
    if node.open == node.place {
        return format!("{}>{new}</{parent}>", raw.trim_end_matches("/>"));
    }
    let at = node
        .children
        .iter()
        .find(|&&c| before.contains(&tree.node(c).name))
        .map_or(node.inner.end, |&c| tree.node(c).place.start);
    format!("{}{new}{}", &raw[..at], &raw[at..])
}

/// Takes out the elements of these names that are right inside the first one.
fn without(raw: &str, names: &[&str]) -> String {
    if !names.iter().any(|n| raw.contains(n)) {
        return raw.to_owned();
    }
    let Ok(tree) = Tree::new(raw) else {
        return raw.to_owned();
    };
    let Some(&top) = tree.node(0).children.first() else {
        return raw.to_owned();
    };
    let edits = tree
        .node(top)
        .children
        .iter()
        .filter(|&&c| names.contains(&tree.node(c).name))
        .map(|&c| (tree.node(c).place.clone(), String::new()))
        .collect();
    edited(raw, edits)
}

const AFTER_BIDI: [&str; 18] = [
    "w:adjustRightInd",
    "w:snapToGrid",
    "w:spacing",
    "w:ind",
    "w:contextualSpacing",
    "w:mirrorIndents",
    "w:suppressOverlap",
    "w:jc",
    "w:textDirection",
    "w:textAlignment",
    "w:textboxTightWrap",
    "w:outlineLvl",
    "w:divId",
    "w:cnfStyle",
    "w:rPr",
    "w:sectPr",
    "w:pPrChange",
    "w:pPr",
];
const AFTER_RTL: [&str; 7] = [
    "w:cs",
    "w:em",
    "w:lang",
    "w:eastAsianLayout",
    "w:specVanish",
    "w:oMath",
    "w:rPrChange",
];

/// The settings of a paragraph of Word, for the direction of the language.
fn word_settings(raw: &str, rtl: bool) -> String {
    let raw = without(raw, &["w:bidi"]);
    if rtl {
        put_in_order(&raw, "w:pPr", "<w:bidi/>", &AFTER_BIDI)
    } else {
        raw
    }
}

/// The look of a run of Word: its language is the one of the document now. Arabic and Hebrew have a bold, italics and
/// size of their own, which must be those that the text had.
fn word_look(raw: &str, rtl: bool) -> String {
    const TWICE: [(&str, &str); 3] = [("w:b", "w:bCs"), ("w:i", "w:iCs"), ("w:sz", "w:szCs")];
    let was = {
        let tree = Tree::new(raw).ok();
        tree.is_some_and(|t| {
            let rtl = t.all("w:rtl").first().map(|&id| t.attribute(id, "w:val"));
            rtl.is_some_and(|v| !matches!(v.as_deref(), Some("0" | "false" | "off")))
        })
    };
    let mut raw = without(raw, &["w:lang", "w:rtl", "w:rPrChange"]);
    if was != rtl {
        for (latin, other) in TWICE {
            let (from, to) = if rtl { (latin, other) } else { (other, latin) };
            raw = without(&raw, &[to]);
            let copy = Tree::new(&raw).ok().and_then(|t| {
                let &id = t.all(from).first()?;
                let place = t.node(id).place.clone();
                // "<w:b" and what follows the name
                let copy = format!("<{to}{}", &raw[place.start + 1 + from.len()..place.end]);
                let at = if rtl { place.end } else { place.start };
                Some((at..at, copy))
            });
            if let Some(copy) = copy {
                raw = edited(&raw, vec![copy]);
            }
        }
    }
    if rtl {
        return put_in_order(&raw, "w:rPr", "<w:rtl/>", &AFTER_RTL);
    }
    raw
}

fn drawing_settings(raw: &str, rtl: bool) -> String {
    let was = value(raw, "rtl").is_some_and(|v| v == "1" || v == "true");
    if was == rtl {
        return raw.to_owned();
    }
    let mut out = if raw.is_empty() {
        "<a:pPr/>".to_owned()
    } else {
        raw.to_owned()
    };
    let end = out.find('>').map_or(out.len(), |i| i + 1);
    let mut tag = out[..end].to_owned();
    super::memoq::set(&mut tag, "rtl", if rtl { "1" } else { "0" });
    match value(&tag, "algn").as_deref() {
        None | Some("l") if rtl => super::memoq::set(&mut tag, "algn", "r"),
        Some("r") if !rtl => super::memoq::set(&mut tag, "algn", "l"),
        _ => {}
    }
    out.replace_range(..end, &tag);
    out
}

fn drawing_look(raw: &str, target: &Language) -> String {
    let mut out = if raw.is_empty() {
        "<a:rPr/>".to_owned()
    } else {
        raw.to_owned()
    };
    let end = out.find('>').map_or(out.len(), |i| i + 1);
    let mut tag = out[..end].to_owned();
    super::memoq::set(&mut tag, "lang", target.code());
    out.replace_range(..end, &tag);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(inside: &str) -> (String, Paragraph) {
        let xml = format!("<w:p>{inside}</w:p>");
        let tree = Tree::new(&xml).unwrap();
        let p = Paragraph::read(&tree, 1, Dialect::Word, Around::default()).unwrap();
        (xml.clone(), p)
    }

    fn write(xml: &str, p: &Paragraph, to: &str, language: &str) -> String {
        let tree = Tree::new(xml).unwrap();
        let new = Text::from_spelled(to, &p.source);
        p.write(&tree, &new, &language.parse().unwrap(), &|_| true, &[])
    }

    #[test]
    fn looks_are_tags() {
        let (xml, p) = read(
            "<w:pPr><w:jc w:val=\"left\"/></w:pPr><w:bookmarkStart w:id=\"0\"/><w:r w:rsidR=\"1\"><w:t>Please see</w:t></w:r>\
             <w:r><w:rPr><w:lang w:val=\"en-US\"/></w:rPr><w:t xml:space=\"preserve\"> the </w:t></w:r><w:proofErr/>\
             <w:r><w:rPr><w:b/></w:rPr><w:t>bold</w:t></w:r><w:r><w:t xml:space=\"preserve\"> </w:t></w:r>\
             <w:r><w:rPr><w:b/><w:noProof/></w:rPr><w:t>text</w:t><w:tab/></w:r>\
             <w:hyperlink r:id=\"rId1\"><w:r><w:rPr><w:rStyle w:val=\"Hyperlink\"/></w:rPr><w:t>here</w:t></w:r></w:hyperlink>\
             <w:r><w:t>.</w:t></w:r><w:bookmarkEnd w:id=\"0\"/>",
        );
        assert_eq!(
            p.source.spelled(),
            "Please see the <g1>bold text</g1><x2/><g3>here</g3>."
        );
        let codes: Vec<_> = p.source.tags().iter().map(|t| t.code.as_str()).collect();
        assert_eq!(codes, ["<b>", "</b>", "<tab/>", "<link>", "</link>"]);
        assert_eq!(
            write(&xml, &p, "<g3>Aquí</g3>: <g1>ñ</g1>", "es"),
            "<w:pPr><w:jc w:val=\"left\"/></w:pPr><w:bookmarkStart w:id=\"0\"/>\
             <w:hyperlink r:id=\"rId1\"><w:r><w:rPr><w:rStyle w:val=\"Hyperlink\"/></w:rPr>\
             <w:t xml:space=\"preserve\">Aquí</w:t></w:r></w:hyperlink><w:r><w:t xml:space=\"preserve\">: </w:t></w:r>\
             <w:r><w:rPr><w:b/></w:rPr><w:t xml:space=\"preserve\">ñ</w:t></w:r><w:bookmarkEnd w:id=\"0\"/>"
        );
        let arabic = write(&xml, &p, "ا <g1>ب</g1>", "ar");
        assert!(
            arabic.starts_with("<w:pPr><w:bidi/><w:jc w:val=\"left\"/></w:pPr>"),
            "{arabic}"
        );
        assert!(
            arabic
                .contains("<w:r><w:rPr><w:rtl/></w:rPr><w:t xml:space=\"preserve\">ا </w:t></w:r>")
        );
        assert!(arabic.contains("<w:rPr><w:b/><w:bCs/><w:rtl/></w:rPr>"));
    }

    #[test]
    fn bold_from_and_into_arabic() {
        let arabic = "<w:rPr><w:b/><w:iCs w:val=\"1\"/><w:sz w:val=\"20\"/><w:szCs w:val=\"24\"/><w:rtl/><w:lang w:val=\"x\"/></w:rPr>";
        assert_eq!(
            word_look(arabic, false),
            "<w:rPr><w:i w:val=\"1\"/><w:iCs w:val=\"1\"/><w:sz w:val=\"24\"/><w:szCs w:val=\"24\"/></w:rPr>"
        );
        assert_eq!(
            word_look("<w:rPr><w:bCs/><w:sz w:val=\"20\"/></w:rPr>", true),
            "<w:rPr><w:sz w:val=\"20\"/><w:szCs w:val=\"20\"/><w:rtl/></w:rPr>"
        );
        // Arabic stays as it is
        assert_eq!(
            word_look("<w:rPr><w:b/><w:rtl/></w:rPr>", true),
            "<w:rPr><w:b/><w:rtl/></w:rPr>"
        );
        assert_eq!(word_look("", true), "<w:rPr><w:rtl/></w:rPr>");
        assert_eq!(word_look("", false), "");
    }

    #[test]
    fn fields_and_changes() {
        let field = |what: &str, result: &str| {
            format!(
                "<w:r><w:fldChar w:fldCharType=\"begin\"/></w:r><w:r><w:instrText> {what} \\h </w:instrText></w:r>\
                 <w:r><w:fldChar w:fldCharType=\"separate\"/></w:r><w:r><w:t>{result}</w:t></w:r>\
                 <w:r><w:fldChar w:fldCharType=\"end\"/></w:r>"
            )
        };
        let (xml, p) = read(&format!(
            "<w:r><w:t xml:space=\"preserve\">Page </w:t></w:r>{}<w:ins><w:r><w:t xml:space=\"preserve\"> of </w:t></w:r></w:ins>\
             <w:del><w:r><w:delText>x</w:delText></w:r></w:del>{}",
            field("PAGE", "7"),
            field("HYPERLINK \"u\"", "this")
        ));
        assert_eq!(p.source.spelled(), "Page <x1/> of <g2>this</g2>");
        let codes: Vec<_> = p.source.tags().iter().map(|t| t.code.as_str()).collect();
        assert_eq!(codes, ["<PAGE/>", "<link>", "</link>"]);
        let out = write(&xml, &p, "<g2>Esta</g2>: <x1/>", "es");
        assert!(!out.contains("w:del") && !out.contains(">x<"));
        assert_eq!(out.matches("fldCharType=\"begin\"").count(), 2);
        assert!(out.find("Esta").unwrap() < out.find(" PAGE ").unwrap());
        // a link around everything stays outside
        let (_, p) = read("<w:hyperlink><w:r><w:t>All</w:t></w:r></w:hyperlink>");
        assert_eq!(p.source.spelled(), "All");
    }

    #[test]
    fn slides_and_sheets() {
        let xml = "<a:p><a:pPr algn=\"l\"/><a:r><a:rPr lang=\"en-US\" b=\"1\"/><a:t>One</a:t></a:r><a:br/>\
                   <a:r><a:rPr lang=\"en-GB\" dirty=\"0\" b=\"1\"/><a:t>two</a:t></a:r><a:fld type=\"slidenum\"><a:t>3</a:t></a:fld>\
                   <a:endParaRPr lang=\"en-US\"/></a:p>";
        let tree = Tree::new(xml).unwrap();
        let p = Paragraph::read(&tree, 1, Dialect::Drawing, Around::default()).unwrap();
        assert_eq!(p.source.spelled(), "One<x1/>two");
        let new = Text::from("a & b\nc");
        let out = p.write(&tree, &new, &"he".parse().unwrap(), &|_| true, &[]);
        assert_eq!(
            out,
            "<a:pPr algn=\"r\" rtl=\"1\"/><a:r><a:rPr lang=\"he\" b=\"1\"/><a:t>a &amp; b</a:t></a:r><a:br><a:rPr lang=\"he\" \
             b=\"1\"/></a:br><a:r><a:rPr lang=\"he\" b=\"1\"/><a:t>c</a:t></a:r><a:fld type=\"slidenum\"><a:t>3</a:t></a:fld>\
             <a:endParaRPr lang=\"en-US\"/>"
        );
        let xml = "<si><t>One</t><rPh sb=\"0\"><t>x</t></rPh></si>";
        let tree = Tree::new(xml).unwrap();
        let p = Paragraph::read(&tree, 1, Dialect::Sheet, Around::default()).unwrap();
        let out = p.write(&tree, &" ñ".into(), &"es".parse().unwrap(), &|_| true, &[]);
        assert_eq!(out, "<t xml:space=\"preserve\"> ñ</t>");
    }

    /// Reads a paragraph, puts bold and the like where the source has none, and gives the runs.
    fn with_faces(
        xml: &str,
        dialect: Dialect,
        around: Around<'_>,
        to: &str,
    ) -> (Paragraph, String) {
        let tree = Tree::new(xml).unwrap();
        let p = Paragraph::read(&tree, 1, dialect, around).unwrap();
        let mut known = p.source.clone();
        for (n, turn) in [
            (7, Turn::between(Face::PLAIN, Face::BOLD)),
            (8, Turn::between(p.face(), Face::PLAIN)),
            (
                9,
                Turn::between(Face::PLAIN, Face::UNDERLINED.and(Face::STRUCK)),
            ),
        ] {
            known.push_numbered(TagKind::Open, &turn.code(false), n);
            known.push_numbered(TagKind::Close, &turn.code(true), n);
        }
        let new = Text::from_spelled(to, &known);
        let out = p.write(&tree, &new, &"es".parse().unwrap(), &|_| true, &[]);
        (p, out)
    }

    #[test]
    fn looks_that_the_source_does_not_have() {
        let xml = "<w:p><w:r><w:rPr><w:rFonts w:ascii=\"A\"/><w:sz w:val=\"20\"/></w:rPr><w:t>Save it</w:t></w:r></w:p>";
        let (_, out) = with_faces(
            xml,
            Dialect::Word,
            Around::default(),
            "a <g7>b</g7> <g9>c</g9> </g7><g7>d",
        );
        assert!(out.contains("<w:rFonts w:ascii=\"A\"/><w:b/><w:bCs/><w:sz w:val=\"20\"/></w:rPr><w:t xml:space=\"preserve\">b<"), "{out}");
        assert!(out.contains("<w:strike/><w:sz w:val=\"20\"/><w:u w:val=\"single\"/></w:rPr><w:t xml:space=\"preserve\">c<"), "{out}");
        assert!(
            out.ends_with("<w:sz w:val=\"20\"/></w:rPr><w:t xml:space=\"preserve\"> d</w:t></w:r>"),
            "{out}"
        );

        let xml = "<a:p><a:r><a:t>Save</a:t></a:r></a:p>";
        let (_, out) = with_faces(
            xml,
            Dialect::Drawing,
            Around::default(),
            "a<g7>b</g7><g9>c</g9>",
        );
        assert!(out.contains("<a:rPr b=\"1\" lang=\"es\"/><a:t>b<"), "{out}");
        assert!(
            out.contains("<a:rPr u=\"sng\" strike=\"sngStrike\" lang=\"es\"/><a:t>c<"),
            "{out}"
        );

        // the look of the cell is that of what says nothing
        let xml = "<si><t>Save</t></si>";
        let bold = Around {
            cell: Face::BOLD,
            ..Around::default()
        };
        let (p, out) = with_faces(xml, Dialect::Sheet, bold, "a <g8>b</g8>");
        assert_eq!(p.face(), Face::BOLD);
        assert_eq!(
            out,
            "<r><t xml:space=\"preserve\">a </t></r><r><rPr><sz val=\"11\"/></rPr><t xml:space=\"preserve\">b</t></r>"
        );
        let xml = "<si><r><t>All </t></r><r><rPr><b/><sz val=\"9\"/></rPr><t>b</t></r><r><rPr><sz val=\"9\"/></rPr><t> no</t></r></si>";
        let (p, out) = with_faces(xml, Dialect::Sheet, bold, "<g9>x</g9>");
        let codes: Vec<_> = p.source.tags().iter().map(|t| t.code.as_str()).collect();
        assert_eq!(codes, ["<size>", "</size>", "<size no-b>", "</size no-b>"]);
        assert_eq!(
            out,
            "<r><rPr><strike/><u/></rPr><t xml:space=\"preserve\">x</t></r>"
        );
    }

    #[test]
    fn looks_of_the_styles() {
        let styles = "<w:styles><w:style w:styleId=\"H\"><w:rPr><w:b/><w:sz w:val=\"40\"/></w:rPr></w:style>\
                      <w:style w:styleId=\"Strong\"><w:rPr><w:b/></w:rPr></w:style><w:style w:styleId=\"Nothing\"/>\
                      <w:style w:styleId=\"Red\"><w:rPr><w:color w:val=\"FF0000\"/><w:i/></w:rPr></w:style></w:styles>";
        let styles = Styles::read(&Tree::new(styles).unwrap());
        let read = |settings: &str| {
            let run = |style: &str, text: &str| {
                format!(
                    "<w:r><w:rPr><w:rStyle w:val=\"{style}\"/></w:rPr><w:t xml:space=\"preserve\">{text}</w:t></w:r>"
                )
            };
            let xml = format!(
                "<w:p>{settings}<w:r><w:t xml:space=\"preserve\">Some long text </w:t></w:r>{}{}{}</w:p>",
                run("Nothing", "and more "),
                run("Strong", "strong "),
                run("Red", "red")
            );
            let around = Around {
                styles: Some(&styles),
                ..Around::default()
            };
            let p = Paragraph::read(&Tree::new(&xml).unwrap(), 1, Dialect::Word, around).unwrap();
            let codes = p.source.tags().iter().map(|t| t.code.clone());
            (p.face().names(), codes.collect::<Vec<_>>())
        };
        let (face, codes) = read("");
        assert_eq!((face.as_str(), codes.len()), ("", 4));
        assert_eq!((codes[0].as_str(), codes[2].as_str()), ("<b>", "<Red i>"));
        let (face, codes) = read("<w:pPr><w:pStyle w:val=\"H\"/></w:pPr>");
        // strong in bold is not bold, as Word does it
        assert_eq!((face.as_str(), codes[0].as_str()), ("b", "<no-b>"));
    }
}
