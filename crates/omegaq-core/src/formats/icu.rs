// SPDX-License-Identifier: GPL-3.0-or-later
//! Messages in ICU's MessageFormat with plural or gender forms in them: `{count, plural, one {# file} other {# files}}`.
//! Each form is a whole sentence of its own to translate, with the text around it, and the message is put together again
//! with the forms that the other language needs.
//!
//! What cannot be cut without a doubt is not cut: two plurals beside each other, a plural in a plural, a choice. Such a
//! message stays one text, as it is in the file.

use std::ops::Range;

use crate::{
    Text,
    text::{Piece, TagKind},
};

/// The categories of numbers, in the order of their numbers in [`super::forms`].
pub const CATEGORIES: [&str; 6] = ["zero", "one", "two", "few", "many", "other"];
const OTHER: usize = 5;
/// A message with more forms than this stays one text.
const MOST: usize = 160;
/// Forms in forms in forms.
const DEEPEST: usize = 6;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// How many: "3 files".
    Plural,
    /// Which one: "the 3rd file".
    Ordinal,
    /// Any names: male, female, other.
    Select,
}

impl Kind {
    fn counts(self) -> bool {
        self != Self::Select
    }
}

/// How the apostrophe is used in a message.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Quotes {
    /// Twice for itself, where it could begin a quotation: what ICU itself needs.
    #[default]
    Needed,
    /// Always twice: the message does so.
    Always,
    /// It is a character like others: Flutter's files.
    Never,
}

#[derive(Clone, Debug)]
enum Node {
    /// As it is read, and where it is written.
    Text(String, Range<usize>),
    /// `#`, the number.
    Number(Range<usize>),
    /// The number where "#" does not say it any more: `{count, number}`.
    Spelled(String),
    /// `{name}`, `{when, date, short}`.
    Argument(Range<usize>),
    Forms(Forms),
}

#[derive(Clone, Debug)]
struct Forms {
    kind: Kind,
    name: String,
    /// From `{` to before the first form: `{count, plural, offset:1`.
    head: Range<usize>,
    /// `#` is not the number itself, but less.
    offset: bool,
    branches: Vec<Branch>,
    /// After the last form, with the `}`.
    tail: Range<usize>,
}

#[derive(Clone, Debug)]
struct Branch {
    /// The space before it.
    lead: Range<usize>,
    selector: String,
    /// The space between it and its `{`.
    gap: Range<usize>,
    nodes: Vec<Node>,
}

/// One choice on the way to a form.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Choice {
    pub name: String,
    pub selector: String,
}

/// A form of a message: a sentence to translate.
#[derive(Clone, Debug, PartialEq)]
pub struct Form {
    pub path: Vec<Choice>,
    /// The category of its number, if it depends on one: a place in [`CATEGORIES`], and whether it is an ordinal.
    pub category: Option<(usize, bool)>,
    /// The message has it, and it was not made here from "other".
    pub there: bool,
    pub text: Text,
}

impl Form {
    /// `gender: female, count: one`.
    pub fn name(&self) -> String {
        let all = self.path.iter();
        let all: Vec<String> = all.map(|c| format!("{}: {}", c.name, c.selector)).collect();
        all.join(", ")
    }
}

/// A message with forms.
#[derive(Clone, Debug)]
pub struct Message {
    written: String,
    nodes: Vec<Node>,
    quotes: Quotes,
}

/// The text of a form, and whether it is its own.
pub type New<'a> = &'a dyn Fn(&[Choice]) -> Option<(Text, bool)>;

struct Parser<'a> {
    text: &'a str,
    at: usize,
    quotes: Quotes,
}

fn space(c: char) -> bool {
    // Pattern_White_Space
    c.is_ascii_whitespace()
        || matches!(
            c,
            '\u{B}' | '\u{85}' | '\u{200E}' | '\u{200F}' | '\u{2028}' | '\u{2029}'
        )
}

impl Parser<'_> {
    fn peek(&self) -> Option<char> {
        self.text[self.at..].chars().next()
    }

    fn step(&mut self, c: char) {
        self.at += c.len_utf8();
    }

    fn spaces(&mut self) -> Range<usize> {
        let from = self.at;
        while let Some(c) = self.peek().filter(|c| space(*c)) {
            self.step(c);
        }
        from..self.at
    }

    fn word(&mut self) -> &str {
        let from = self.at;
        while let Some(c) = self.peek() {
            if space(c) || "{},'#|<>".contains(c) {
                break;
            }
            self.step(c);
        }
        &self.text[from..self.at]
    }

    /// Text and arguments up to the `}` that ends them, or the end of the message.
    fn nodes(&mut self, inside: bool, counted: bool, depth: usize) -> Option<Vec<Node>> {
        let mut out = Vec::new();
        let (mut text, mut from) = (String::new(), self.at);
        loop {
            let c = self.peek();
            let ends = match c {
                None => !inside,
                Some('}') => inside,
                _ => false,
            };
            let breaks = matches!(c, None | Some('{' | '}')) || (c == Some('#') && counted);
            if breaks {
                if !text.is_empty() || self.at > from {
                    out.push(Node::Text(std::mem::take(&mut text), from..self.at));
                }
                match c {
                    _ if ends => return Some(out),
                    Some('{') => out.push(self.argument(depth)?),
                    Some('#') => {
                        out.push(Node::Number(self.at..self.at + 1));
                        self.at += 1;
                    }
                    // a bracket too many, or one too few
                    _ => return None,
                }
                from = self.at;
                continue;
            }
            let c = c?;
            self.step(c);
            if c != '\'' || self.quotes == Quotes::Never {
                text.push(c);
                continue;
            }
            match self.peek() {
                Some('\'') => {
                    self.at += 1;
                    text.push('\'');
                }
                Some(q) if "{}".contains(q) || (q == '#' && counted) => {
                    // up to the next single one, or the end of the message
                    while let Some(c) = self.peek() {
                        self.step(c);
                        if c != '\'' {
                            text.push(c);
                        } else if self.peek() == Some('\'') {
                            self.at += 1;
                            text.push('\'');
                        } else {
                            break;
                        }
                    }
                }
                _ => text.push('\''),
            }
        }
    }

    /// What begins with a `{`.
    fn argument(&mut self, depth: usize) -> Option<Node> {
        let from = self.at;
        self.at += 1;
        self.spaces();
        let name = self.word().to_owned();
        if name.is_empty() {
            return None;
        }
        self.spaces();
        if self.peek()? == '}' {
            self.at += 1;
            return Some(Node::Argument(from..self.at));
        }
        if self.peek()? != ',' {
            return None;
        }
        self.at += 1;
        self.spaces();
        let kind = match self.word() {
            "plural" => Kind::Plural,
            "selectordinal" => Kind::Ordinal,
            "select" => Kind::Select,
            "" | "choice" => return None,
            _ => return self.rest(from),
        };
        self.spaces();
        if self.peek()? != ',' {
            return None;
        }
        self.at += 1;
        if depth >= DEEPEST {
            return None;
        }
        let mut head = from..self.at;
        let mut offset = false;
        let mut lead = self.spaces();
        if kind.counts() && self.text[self.at..].starts_with("offset:") {
            self.at += "offset:".len();
            self.spaces();
            if self.word().parse::<i64>().is_err() {
                return None;
            }
            offset = true;
            head = from..self.at;
            lead = self.spaces();
        }
        let mut branches: Vec<Branch> = Vec::new();
        while self.peek()? != '}' {
            let selector = self.word().to_owned();
            let known = !kind.counts()
                || CATEGORIES.contains(&selector.as_str())
                || selector
                    .strip_prefix('=')
                    .is_some_and(|n| n.parse::<f64>().is_ok());
            if selector.is_empty() || !known || branches.iter().any(|b| b.selector == selector) {
                return None;
            }
            let gap = self.spaces();
            if self.peek()? != '{' {
                return None;
            }
            self.at += 1;
            // "#" is the number in the forms of a plural themselves, and not in those of a select in them
            let nodes = self.nodes(true, kind.counts(), depth + 1)?;
            self.at += 1;
            branches.push(Branch {
                lead,
                selector,
                gap,
                nodes,
            });
            lead = self.spaces();
        }
        self.at += 1;
        branches
            .iter()
            .any(|b| b.selector == "other")
            .then_some(())?;
        Some(Node::Forms(Forms {
            kind,
            name,
            head,
            offset,
            branches,
            tail: lead.start..self.at,
        }))
    }

    /// The rest of a simple argument: `, date, yyyy 'at' {...}`.
    fn rest(&mut self, from: usize) -> Option<Node> {
        let mut open = 1;
        let mut quoted = false;
        while let Some(c) = self.peek() {
            self.step(c);
            match c {
                '\'' => quoted = !quoted,
                '{' if !quoted => open += 1,
                '}' if !quoted => {
                    open -= 1;
                    if open == 0 {
                        return Some(Node::Argument(from..self.at));
                    }
                }
                _ => {}
            }
        }
        None
    }
}

fn blank(node: &Node) -> bool {
    matches!(node, Node::Text(s, _) if s.chars().all(space))
}

/// The one group of forms among these, and the places around it that have text: `None` if there are more.
fn only_forms(nodes: &[Node]) -> Option<Option<usize>> {
    let mut all = nodes.iter().enumerate();
    let first = all.find(|(_, n)| matches!(n, Node::Forms(_)));
    let more = all.any(|(_, n)| matches!(n, Node::Forms(_)));
    (!more).then_some(first.map(|(i, _)| i))
}

/// The nodes around some forms, as they are written in them. In those of a select, "#" is a character.
fn into_forms(nodes: &[Node], f: &Forms, counted: Option<&str>) -> Vec<Node> {
    let spelled = |n: &Node| match (n, counted) {
        (Node::Number(_), Some(name)) if f.kind == Kind::Select => {
            Node::Spelled(format!("{{{name}, number}}"))
        }
        _ => n.clone(),
    };
    nodes.iter().map(spelled).collect()
}

/// Whether all can be cut: nowhere two groups beside each other, nor a plural in a plural. `counted` says that this is
/// somewhere in a plural, and `offset` that "#" here is not the number itself.
fn can_be_cut(nodes: &[Node], counted: bool, offset: bool) -> bool {
    let Some(at) = only_forms(nodes) else {
        return false;
    };
    let Some(Node::Forms(f)) = at.map(|i| &nodes[i]) else {
        return true;
    };
    let counts = f.kind.counts();
    let has_number = nodes.iter().any(|n| matches!(n, Node::Number(_)));
    !(counts && counted)
        && (counts || !offset || !has_number)
        && f.branches
            .iter()
            .all(|b| can_be_cut(&b.nodes, counted || counts, counts && f.offset))
}

/// What is known on the way down to a form.
#[derive(Clone, Default)]
struct Way<'a> {
    path: Vec<Choice>,
    category: Option<(usize, bool)>,
    there: bool,
    before: Vec<Node>,
    after: Vec<Node>,
    /// The number that "#" is here.
    counted: Option<&'a str>,
}

impl Message {
    /// Reads a message; `None` if it has no forms, or cannot be cut.
    pub fn read(written: &str, never_quoted: bool) -> Option<Self> {
        // quick, as most texts have none
        if !written.contains('{') || !(written.contains("plural") || written.contains("select")) {
            return None;
        }
        let quotes = if never_quoted {
            Quotes::Never
        } else if written.contains("''") {
            Quotes::Always
        } else {
            Quotes::Needed
        };
        let mut parser = Parser {
            text: written,
            at: 0,
            quotes,
        };
        let nodes = parser.nodes(false, false, 0)?;
        only_forms(&nodes)??;
        let out = Self {
            written: written.to_owned(),
            nodes,
            quotes,
        };
        (can_be_cut(&out.nodes, false, false) && out.forms().len() <= MOST).then_some(out)
    }

    /// All forms: those that the message has, and for each category of numbers that it does not have, the text of
    /// "other".
    pub fn forms(&self) -> Vec<Form> {
        let mut out = Vec::new();
        self.walk(
            &self.nodes,
            Way {
                there: true,
                ..Way::default()
            },
            &mut out,
        );
        out
    }

    fn walk<'a>(&'a self, nodes: &'a [Node], way: Way<'a>, out: &mut Vec<Form>) {
        let forms = nodes.iter().position(|n| matches!(n, Node::Forms(_)));
        let Some((at, f)) = forms.and_then(|i| match &nodes[i] {
            Node::Forms(f) => Some((i, f)),
            _ => None,
        }) else {
            let all = way.before.iter().chain(nodes).chain(way.after.iter().rev());
            out.push(Form {
                text: self.text(all),
                path: way.path,
                category: way.category,
                there: way.there,
            });
            return;
        };
        let mut next = way.clone();
        // only spaces around the forms stay where they are, if no text comes to stand after them
        let moved = !way.before.is_empty() || !way.after.is_empty();
        if moved || nodes.iter().enumerate().any(|(i, n)| i != at && !blank(n)) {
            next.before.extend(into_forms(&nodes[..at], f, way.counted));
            next.after.extend(
                into_forms(&nodes[at + 1..], f, way.counted)
                    .into_iter()
                    .rev(),
            );
        }
        next.counted = f.kind.counts().then_some(f.name.as_str());
        let mut go = |selector: &str, branch: &'a Branch, category: Option<usize>, there: bool| {
            let mut way = next.clone();
            way.path.push(Choice {
                name: f.name.clone(),
                selector: selector.to_owned(),
            });
            if let Some(c) = category {
                way.category = Some((c, f.kind == Kind::Ordinal));
            }
            way.there &= there;
            self.walk(&branch.nodes, way, out);
        };
        let category = |s: &str| {
            CATEGORIES
                .iter()
                .position(|c| *c == s)
                .filter(|_| f.kind.counts())
        };
        for b in f
            .branches
            .iter()
            .filter(|b| category(&b.selector).is_none())
        {
            go(&b.selector, b, None, true);
        }
        if !f.kind.counts() {
            return;
        }
        let of = |s: &str| f.branches.iter().find(|b| b.selector == s);
        for (i, name) in CATEGORIES.iter().enumerate() {
            if let Some(b) = of(name).or_else(|| of(CATEGORIES[OTHER])) {
                go(name, b, Some(i), of(name).is_some());
            }
        }
    }

    fn text<'a>(&self, nodes: impl Iterator<Item = &'a Node>) -> Text {
        let mut out = Text::default();
        for n in nodes {
            match n {
                Node::Text(s, _) => out.push_str(s),
                Node::Number(_) => out.push_tag(TagKind::Literal, "#"),
                Node::Spelled(s) => out.push_tag(TagKind::Literal, s),
                Node::Argument(r) => out.push_tag(TagKind::Literal, &self.written[r.clone()]),
                Node::Forms(_) => {}
            }
        }
        out
    }

    /// The message with other texts in its forms. `new` gives the text of a form, and whether it is really its own or
    /// only that of "other"; with `None` it stays as it is. A category that the message does not have comes in when it
    /// is needed and has a text of its own; one that is not needed goes. `needed` are the categories of the language,
    /// cardinal and ordinal.
    pub fn with(&self, needed: [[bool; 6]; 2], new: New<'_>) -> String {
        let writer = Writer {
            message: self,
            needed,
            new,
        };
        writer.nodes(&self.nodes, &mut Vec::new(), &[], &[], None)
    }
}

struct Writer<'a> {
    message: &'a Message,
    needed: [[bool; 6]; 2],
    new: New<'a>,
}

impl Writer<'_> {
    fn nodes(
        &self,
        nodes: &[Node],
        path: &mut Vec<Choice>,
        before: &[Node],
        after: &[Node],
        counted: Option<&str>,
    ) -> String {
        let raw = |r: &Range<usize>| &self.message.written[r.clone()];
        let forms = nodes.iter().enumerate().find_map(|(i, n)| match n {
            Node::Forms(f) => Some((i, f)),
            _ => None,
        });
        let Some((at, f)) = forms else {
            let all: Vec<&Node> = before.iter().chain(nodes).chain(after).collect();
            let own = self.message.text(all.iter().copied());
            let new = (self.new)(path).map(|(text, _)| text);
            let moved = !before.is_empty() || !after.is_empty();
            return match new.filter(|t| *t != own) {
                Some(new) => self.quoted(&new, counted.is_some()),
                // it stands beside other text now, and "#" may have been a character where it was
                None if moved => self.quoted(&own, counted.is_some()),
                None => all
                    .iter()
                    .map(|n| match n {
                        Node::Text(_, r) | Node::Number(r) | Node::Argument(r) => raw(r),
                        Node::Spelled(s) => s,
                        Node::Forms(_) => "",
                    })
                    .collect(),
            };
        };
        let moved = !before.is_empty() || !after.is_empty();
        let around = moved || nodes.iter().enumerate().any(|(i, n)| i != at && !blank(n));
        let outside = |nodes: &[Node]| -> String {
            let blanks = nodes.iter().filter(|_| !around);
            blanks
                .map(|n| match n {
                    Node::Text(_, r) => raw(r),
                    _ => "",
                })
                .collect()
        };
        let mut into: Vec<Node> = before.to_vec();
        let mut then: Vec<Node> = Vec::new();
        if around {
            into.extend(into_forms(&nodes[..at], f, counted));
            then.extend(into_forms(&nodes[at + 1..], f, counted));
        }
        then.extend_from_slice(after);
        let counts = f.kind.counts();
        let needed = &self.needed[usize::from(f.kind == Kind::Ordinal)];
        let mut out = outside(&nodes[..at]);
        out.push_str(raw(&f.head));
        let one = |selector: &str, like: &Branch, path: &mut Vec<Choice>| {
            path.push(Choice {
                name: f.name.clone(),
                selector: selector.to_owned(),
            });
            let body = self.nodes(
                &like.nodes,
                path,
                &into,
                &then,
                counts.then_some(f.name.as_str()),
            );
            path.pop();
            let lead = raw(&like.lead);
            format!("{lead}{selector}{}{{{body}}}", raw(&like.gap))
        };
        for b in &f.branches {
            let category = CATEGORIES.iter().position(|c| *c == b.selector);
            let category = category.filter(|_| counts);
            if category == Some(OTHER) {
                for (i, name) in CATEGORIES.iter().enumerate() {
                    let there = f.branches.iter().any(|b| b.selector == *name);
                    if needed[i] && !there && self.has(b, f, name, path) {
                        out.push_str(&one(name, b, path));
                    }
                }
            }
            if category.is_none_or(|c| c == OTHER || needed[c]) {
                out.push_str(&one(&b.selector, b, path));
            }
        }
        out.push_str(raw(&f.tail));
        out.push_str(&outside(&nodes[at + 1..]));
        out
    }

    /// Whether there is a text for a category that the message does not have.
    fn has(&self, like: &Branch, f: &Forms, name: &str, path: &mut Vec<Choice>) -> bool {
        path.push(Choice {
            name: f.name.clone(),
            selector: name.to_owned(),
        });
        let out = self.any(&like.nodes, path);
        path.pop();
        out
    }

    fn any(&self, nodes: &[Node], path: &mut Vec<Choice>) -> bool {
        let forms = nodes.iter().find_map(|n| match n {
            Node::Forms(f) => Some(f),
            _ => None,
        });
        let Some(f) = forms else {
            return (self.new)(path).is_some_and(|(_, own)| own);
        };
        f.branches.iter().any(|b| self.has(b, f, &b.selector, path))
    }

    /// A text as it is written in a message.
    fn quoted(&self, text: &Text, counted: bool) -> String {
        // pieces that are written as they are, and characters
        let mut chars: Vec<(char, bool)> = Vec::new();
        for piece in text.pieces() {
            match piece {
                Piece::Tag(t) if t.kind == TagKind::Literal && is_argument(&t.code) => {
                    chars.extend(t.code.chars().map(|c| (c, true)));
                }
                Piece::Tag(t) => chars.extend(t.code.chars().map(|c| (c, false))),
                Piece::Chars(s) => chars.extend(s.chars().map(|c| (c, false))),
            }
        }
        let quotes = self.message.quotes;
        let special = |c: char| "{}".contains(c) || (c == '#' && counted);
        let mut out = String::new();
        let mut i = 0;
        while let Some(&(c, raw)) = chars.get(i) {
            i += 1;
            if raw || quotes == Quotes::Never {
                out.push(c);
            } else if special(c) {
                // all that comes after it and needs quoting too is in the same quotation: two of them beside each other
                // would have an apostrophe between them
                out.push('\'');
                out.push(c);
                let more = |(c, raw): &&(char, bool)| !raw && (special(*c) || *c == '\'');
                while let Some(&(c, _)) = chars.get(i).filter(more) {
                    out.push_str(if c == '\'' { "''" } else { "" });
                    out.extend((c != '\'').then_some(c));
                    i += 1;
                }
                out.push('\'');
            } else if c == '\'' {
                let next = chars.get(i).map(|(c, _)| *c);
                // at the end comes the bracket that closes the form
                let could_quote = next.is_none_or(|c| "{}#|'".contains(c));
                let twice = quotes == Quotes::Always || could_quote;
                out.push_str(if twice { "''" } else { "'" });
                // the next one must be written in the same way
                while twice && let Some((_, false)) = chars.get(i).filter(|(c, _)| *c == '\'') {
                    out.push_str("''");
                    i += 1;
                }
            } else {
                out.push(c);
            }
        }
        out
    }
}

/// `#`, or something in curly brackets.
fn is_argument(code: &str) -> bool {
    code == "#" || (code.starts_with('{') && code.ends_with('}'))
}

#[cfg(test)]
mod tests {
    use super::*;

    const ENGLISH: [bool; 6] = [false, true, false, false, false, true];
    const RUSSIAN: [bool; 6] = [false, true, false, true, true, true];
    const JAPANESE: [bool; 6] = [false, false, false, false, false, true];

    fn told(message: &str) -> Vec<String> {
        let m = Message::read(message, false).unwrap();
        let few = |f: &Form| f.category.is_some_and(|(c, _)| c == 3);
        let forms = m.forms().into_iter().filter(|f| f.there || few(f));
        forms
            .map(|f| format!("{} = {}", f.name(), f.text.written()))
            .collect()
    }

    /// With the forms that `needed` says, each with its name before it.
    fn named(message: &str, needed: [bool; 6]) -> String {
        let m = Message::read(message, false).unwrap();
        let forms = m.forms();
        m.with([needed; 2], &|path| {
            let form = forms.iter().find(|f| f.path == path)?;
            let mut text = Text::from(path.last()?.selector.trim_start_matches('='));
            text.push_str(">");
            text.push_text(&form.text);
            Some((text, true))
        })
    }

    #[test]
    fn forms_are_whole_sentences() {
        assert_eq!(
            told("{count, plural, one {# file} other {# files}}"),
            [
                "count: one = # file",
                "count: few = # files",
                "count: other = # files"
            ]
        );
        assert_eq!(
            told(
                "You have {n, plural, offset:1 =0 {no guests} one {{name} and # more} other {{name} and # more}} here."
            ),
            [
                "n: =0 = You have no guests here.",
                "n: one = You have {name} and # more here.",
                "n: few = You have {name} and # more here.",
                "n: other = You have {name} and # more here."
            ]
        );
        assert_eq!(
            told(
                "{who, select, male {He found {n, plural, one {a coin} other {# coins}}.} other {They left.}}"
            ),
            [
                "who: male, n: one = He found a coin.",
                "who: male, n: few = He found # coins.",
                "who: male, n: other = He found # coins.",
                "who: other = They left."
            ]
        );
        // apostrophes and brackets that are characters
        assert_eq!(
            told("{n, plural, one {It''s '{'one'}' #} other {They're '#'{n} '''}'''}}"),
            [
                "n: one = It's {one} #",
                "n: few = They're #{n} '}'",
                "n: other = They're #{n} '}'"
            ]
        );
    }

    #[test]
    fn what_is_left_whole() {
        for m in [
            "nothing",
            "{name}",
            "{n, number}",
            "{n, plural, one {x}}",
            "{n, plural, one {x} other {y}",
            "{n, plural, one {x} other {y}}}",
            "{n, choice, 0#no|1#one}",
            "{n, plural, some {x} other {y}}",
            "{a, plural, one {x} other {y}} and {b, plural, one {x} other {y}}",
            "{a, plural, one {x} other {{b, plural, one {x} other {y}}}}",
            "{n, plural, one {x} one {z} other {y}}",
            "select {one} of the plural {two}",
            "{n, plural other {y}}",
            "{n, plural, =a {x} other {y}}",
            "",
            "{",
            "}",
            "'{plural",
        ] {
            assert!(Message::read(m, false).is_none(), "{m}");
        }
    }

    #[test]
    fn nothing_changes_by_itself() {
        for m in [
            "{count, plural, one {# file} other {# files}}",
            "{count,plural,\n  =0 {none}\n  one{# file}\n  other {# files}\n}",
            "  { n , plural , offset:1 one {It''s '{'one'}' #} other{They're '#'{n} '''}'''} }\n",
            "You have {n, plural, one {# file} other {# files}} in {place}. That's #1.",
            "{who, select, male {He} female {She} other {They}} left at {when, time, 'at' HH}",
        ] {
            let read = Message::read(m, false).unwrap();
            let same = read.with([ENGLISH; 2], &|_| None);
            if m.starts_with("You") || m.contains("left at") {
                // the text around goes into the forms, and nothing else changes
                let again = Message::read(&same, false).unwrap();
                let of = |m: &Message| -> Vec<String> {
                    m.forms().iter().map(|f| f.text.written()).collect()
                };
                assert_eq!(of(&read), of(&again));
            } else {
                assert_eq!(same, m);
            }
        }
        // "#" is a character outside of a plural, and must stay one in it
        let m = Message::read("Room #1: {n, plural, one {# bed} other {# beds}}", false).unwrap();
        assert_eq!(
            m.with([ENGLISH; 2], &|_| None),
            "{n, plural, one {Room '#'1: # bed} other {Room '#'1: # beds}}"
        );
    }

    #[test]
    fn other_languages_have_other_forms() {
        let m = "{n, plural, =0 {none} one {# file} other {# files}}";
        assert_eq!(
            named(m, RUSSIAN),
            "{n, plural, =0 {0>none} one {one># file} few {few># files} many {many># files} other {other># files}}"
        );
        assert_eq!(
            named(m, JAPANESE),
            "{n, plural, =0 {0>none} other {other># files}}"
        );
        // a select between them
        let m = "{n,plural, one{{g, select, male{he} other{it}}} other{{g, select, male{they} other{those}}}}";
        assert_eq!(
            named(m, [false, true, false, true, false, true]),
            "{n,plural, one{{g, select, male{male>he} other{other>it}}} \
             few{{g, select, male{male>they} other{other>those}}} \
             other{{g, select, male{male>they} other{other>those}}}}"
        );
        // only what has a text of its own comes in
        let m = Message::read("{n, plural, one {a} other {b}}", false).unwrap();
        let new = m.with([RUSSIAN; 2], &|path| {
            Some((Text::from("x"), path[0].selector != "many"))
        });
        assert_eq!(new, "{n, plural, one {x} few {x} other {x}}");
    }

    #[test]
    fn apostrophes_are_written_so_that_they_are_read_again() {
        let texts = [
            "l'eau",
            "l'",
            "'",
            "''",
            "'{'",
            "it's {ok}",
            "{'}",
            "}'",
            "#'#",
            "a '' b",
            "'#",
            "{}{}''{}",
            "a'b'c",
            "'''",
            "{''",
            "''}",
        ];
        for (message, never) in [
            ("{n, plural, one {a #} other {b #}}", false),
            ("{n, plural, one {it''s #} other {b #}}", false),
            ("{g, select, male {a} other {b}}", false),
            ("{n, plural, one {a #} other {b #}}", true),
        ] {
            let m = Message::read(message, never).unwrap();
            for t in texts {
                if never && t.contains(['{', '}', '#']) {
                    continue;
                }
                // also beside an argument, and beside the number
                for with in ["", "{x}", "#"] {
                    if with == "#" && message.contains("select") {
                        continue;
                    }
                    let mut text = Text::from(t);
                    if !with.is_empty() {
                        text.push_tag(TagKind::Literal, with);
                        text.push_str(t);
                    }
                    let new = m.with([ENGLISH; 2], &|_| Some((text.clone(), true)));
                    let again = Message::read(&new, never).unwrap_or_else(|| panic!("{new}"));
                    for f in again.forms().iter().filter(|f| f.there) {
                        assert_eq!(f.text, text, "{new}");
                    }
                }
            }
        }
        // what needs no doubling is not doubled
        let m = Message::read("{n, plural, one {a} other {b}}", false).unwrap();
        let new = m.with([ENGLISH; 2], &|_| Some(("l'eau d'ici".into(), true)));
        assert_eq!(new, "{n, plural, one {l'eau d'ici} other {l'eau d'ici}}");
    }
}
