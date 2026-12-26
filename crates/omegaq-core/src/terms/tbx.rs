// SPDX-License-Identifier: GPL-3.0-or-later
//! Term bases in TBX, of version 2 (`martif`) or 3 (`tbx`). A change goes into the file where the thing is; everything
//! else stays as it was, down to the spaces: other languages, attributes, what this program does not know.
//!
//! What TBX has no place for is written as an `admin` whose type begins with `x-omegaq-`; how a term is found, as the
//! `termNote` that the Java version writes too (`GlossaryTbxEditor`).

use std::ops::Range;

use super::{
    Status,
    entry::{Entry, Term, key},
};
use crate::{
    Error, Language, Result,
    formats::{
        encoding::Decoded,
        tree::Tree,
        xml::{escape, escape_attribute},
    },
};

const MATCHING: &str = "x-omegaq-matching";

/// An empty term base.
pub(super) const EMPTY: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
<martif type=\"TBX\" xml:lang=\"en\">\n\
\u{20} <martifHeader>\n\
\u{20}   <fileDesc>\n\
\u{20}     <sourceDesc>\n\
\u{20}       <p>OmegaQ</p>\n\
\u{20}     </sourceDesc>\n\
\u{20}   </fileDesc>\n\
\u{20} </martifHeader>\n\
\u{20} <text>\n\
\u{20}   <body>\n\
\u{20}   </body>\n\
\u{20} </text>\n\
</martif>\n";

/// Where the things of an entry are in the tree.
struct Places {
    entry: usize,
    /// The sets of the source and of the target language.
    sets: [Vec<usize>; 2],
    /// The elements of the terms, as they are in the entry.
    terms: [Vec<usize>; 2],
}

struct File<'a> {
    tree: Tree<'a>,
    /// Which characters its encoding has.
    decoded: &'a Decoded,
}

/// The fields that have an `admin` of ours.
const OWN: [&str; 5] = ["project", "client", "domain", "only-for", "image"];

fn own<'e>(entry: &'e mut Entry, name: &str) -> &'e mut String {
    match name {
        "project" => &mut entry.project,
        "client" => &mut entry.client,
        "domain" => &mut entry.domain,
        "only-for" => &mut entry.only_for,
        _ => &mut entry.image,
    }
}

impl<'a> File<'a> {
    fn new(decoded: &'a Decoded) -> Result<Self> {
        Ok(Self {
            tree: Tree::new(&decoded.text)?,
            decoded,
        })
    }

    fn name(&self, id: usize) -> &'a str {
        self.tree.node(id).name
    }

    fn elements(&self, id: usize) -> impl Iterator<Item = usize> {
        let all = self.tree.node(id).children.iter().copied();
        all.filter(|&c| !self.name(c).is_empty())
    }

    /// Its characters, with one space for several.
    fn text(&self, id: usize) -> String {
        let characters = self.tree.characters(id);
        characters.split_whitespace().collect::<Vec<_>>().join(" ")
    }

    fn is(&self, id: usize, name: &str, kind: &str) -> bool {
        self.name(id) == name
            && (kind.is_empty() || self.tree.attribute(id, "type").as_deref() == Some(kind))
    }

    /// What is said about something: a child, alone or in a group such as `descripGrp`.
    fn said(&self, parent: usize, name: &str, kind: &str) -> Option<usize> {
        let group = format!("{name}Grp");
        self.elements(parent).find_map(|c| {
            if self.is(c, name, kind) {
                return Some(c);
            }
            let inner = (self.name(c) == group).then(|| self.elements(c))?;
            let mut inner = inner.filter(|&i| self.is(i, name, kind));
            inner.next()
        })
    }

    fn says(&self, parent: usize, name: &str, kind: &str) -> String {
        let found = self.said(parent, name, kind);
        found.map(|id| self.text(id)).unwrap_or_default()
    }

    fn entries(&self) -> Vec<usize> {
        let all = 1..self.tree.nodes.len();
        all.filter(|&i| matches!(self.name(i), "termEntry" | "conceptEntry"))
            .collect()
    }

    fn language(&self, set: usize) -> Option<Language> {
        let of = |name: &str| self.tree.attribute(set, name);
        of("xml:lang").or_else(|| of("lang"))?.parse().ok()
    }

    /// The sets of all languages of an entry.
    fn all_sets(&self, entry: usize) -> Vec<usize> {
        let all = self.elements(entry);
        all.filter(|&s| matches!(self.name(s), "langSet" | "langSec"))
            .collect()
    }

    /// The sets of a language, or else those of its other regions.
    fn sets(&self, entry: usize, language: &Language) -> Vec<usize> {
        let mut all = self.all_sets(entry);
        let of = |s: &usize| self.language(*s);
        if all.iter().any(|s| of(s).as_ref() == Some(language)) {
            all.retain(|s| of(s).as_ref() == Some(language));
        } else {
            all.retain(|s| of(s).is_some_and(|l| l.base() == language.base()));
        }
        all
    }

    /// The code for new sets of a language: without the region if that is how the file has it.
    fn code<'l>(&self, language: &'l Language) -> &'l str {
        let all = self.entries().into_iter().flat_map(|e| self.all_sets(e));
        let mut plain = false;
        for of in all.filter_map(|s| self.language(s)) {
            if &of == language {
                return language.code();
            }
            plain |= of.code() == language.base();
        }
        if plain {
            language.base()
        } else {
            language.code()
        }
    }

    /// The elements `term` of a set.
    fn terms(&self, set: usize) -> Vec<usize> {
        let mut out = Vec::new();
        for group in self.elements(set) {
            match self.name(group) {
                "tig" | "termSec" => out.extend(self.tree.child(group, "term")),
                "ntig" => {
                    let inner = self.tree.child(group, "termGrp");
                    out.extend(inner.and_then(|g| self.tree.child(g, "term")));
                }
                _ => {}
            }
        }
        out
    }

    /// The `tig`, `ntig` or `termSec` of a term.
    fn group_of(&self, term: usize) -> usize {
        let holder = self.tree.node(term).parent;
        if self.name(holder) == "termGrp" {
            self.tree.node(holder).parent
        } else {
            holder
        }
    }

    fn term(&self, id: usize) -> Term {
        let holder = self.tree.node(id).parent;
        let note = |kind: &str| self.says(holder, "termNote", kind);
        let mut term = Term::written(&self.text(id), &note(MATCHING), "");
        let status = note("administrativeStatus").to_lowercase();
        let says = |all: &[&str]| all.iter().any(|s| status.starts_with(s));
        if says(&["deprecated", "superseded", "forbidden", "notrecommended"]) {
            term.matching.status = Status::Forbidden;
        } else if says(&["admitted"]) {
            term.matching.status = Status::Allowed;
        }
        term.part_of_speech = note("partOfSpeech");
        term.gender = note("grammaticalGender");
        term.number = note("grammaticalNumber");
        term.example = self.says(self.group_of(id), "descrip", "context");
        term
    }

    /// Who did something to an entry, and when.
    fn done(&self, entry: usize, what: &[&str]) -> Option<(usize, String, String)> {
        what.iter().find_map(|what| {
            let mut all = self.elements(entry);
            let group = all.find(|&g| {
                self.name(g) == "transacGrp" && self.says(g, "transac", "").to_lowercase() == *what
            })?;
            let at = self.says(group, "date", "").replacen('T', " ", 1);
            // without the seconds
            let at = at.get(..16).map(str::to_owned).unwrap_or(at);
            Some((group, self.says(group, "transacNote", ""), at))
        })
    }

    /// An entry, if it has terms in both languages.
    fn entry(&self, id: usize, languages: [&Language; 2]) -> Option<(Entry, Places)> {
        let mut entry = Entry {
            id: self.tree.attribute(id, "id").unwrap_or_default(),
            subject: self.says(id, "descrip", "subjectField"),
            ..Entry::default()
        };
        let notes = self.elements(id).filter(|&n| self.name(n) == "note");
        let notes: Vec<String> = notes.map(|n| self.text(n)).collect();
        entry.note = notes.join(" ").trim().to_owned();
        for name in OWN {
            *own(&mut entry, name) = self.says(id, "admin", &format!("x-omegaq-{name}"));
        }
        if let Some((_, by, at)) = self.done(id, &["origination", "creation"]) {
            (entry.made_by, entry.made_on) = (by, at);
        }
        if let Some((_, by, at)) = self.done(id, &["modification"]) {
            (entry.changed_by, entry.changed_on) = (by, at);
        }
        let definition = self.says(id, "descrip", "definition");
        if !definition.is_empty() {
            let base = languages[0].base().to_owned();
            entry.definitions.insert(base, definition);
        }
        let sets = languages.map(|l| self.sets(id, l));
        let mut terms = [Vec::new(), Vec::new()];
        for side in 0..2 {
            for &set in &sets[side] {
                let definition = self.says(set, "descrip", "definition");
                if !definition.is_empty() {
                    let base = languages[side].base().to_owned();
                    entry.definitions.insert(base, definition);
                }
                for element in self.terms(set) {
                    let term = self.term(element);
                    let all = if side == 0 {
                        &mut entry.source
                    } else {
                        &mut entry.target
                    };
                    if !term.text.is_empty() && !all.iter().any(|t| t.text == term.text) {
                        all.push(term);
                        terms[side].push(element);
                    }
                }
            }
        }
        let places = Places {
            entry: id,
            sets,
            terms,
        };
        (!entry.source.is_empty() && !entry.target.is_empty()).then_some((entry, places))
    }

    fn escaped(&self, s: &str) -> String {
        let mut out = String::new();
        escape(s, |c| self.decoded.has(c), &mut out);
        out
    }

    fn element(&self, name: &str, kind: &str, value: &str) -> String {
        let value = self.escaped(value);
        if kind.is_empty() {
            format!("<{name}>{value}</{name}>")
        } else {
            format!("<{name} type=\"{kind}\">{value}</{name}>")
        }
    }

    /// The line break and the indent before an element, if it stands on a line of its own.
    fn space_before(&self, id: usize) -> &'a str {
        let before = &self.tree.text[..self.tree.node(id).place.start];
        let blank = &before[before.trim_end().len()..];
        blank.rfind('\n').map_or("", |i| {
            let from = if blank[..i].ends_with('\r') { i - 1 } else { i };
            &blank[from..]
        })
    }
}

/// The entries that have terms in both languages.
pub(super) fn read(decoded: &Decoded, source: &Language, target: &Language) -> Result<Vec<Entry>> {
    let file = File::new(decoded)?;
    let all = file.entries().into_iter();
    Ok(all
        .filter_map(|id| Some(file.entry(id, [source, target])?.0))
        .collect())
}

/// What is to be written, and where.
struct Edits(Vec<(Range<usize>, String)>);

impl Edits {
    fn replace(&mut self, place: Range<usize>, new: String) {
        self.0.push((place, new));
    }

    /// Takes an element out, with the line that it stands on.
    fn remove(&mut self, file: &File<'_>, id: usize) {
        let place = file.tree.node(id).place.clone();
        self.replace(
            place.start - file.space_before(id).len()..place.end,
            String::new(),
        );
    }

    fn after(&mut self, file: &File<'_>, id: usize, new: &str) {
        let end = file.tree.node(id).place.end;
        self.replace(end..end, format!("{}{new}", file.space_before(id)));
    }

    fn before(&mut self, file: &File<'_>, id: usize, new: &str) {
        // before its line, which may be taken out too
        let space = file.space_before(id);
        let start = file.tree.node(id).place.start - space.len();
        self.replace(start..start, format!("{space}{new}"));
    }

    /// Says something else about something. `next` is what a new one stands before.
    fn say(
        &mut self,
        file: &File<'_>,
        parent: usize,
        (name, kind): (&str, &str),
        value: &str,
        next: impl Fn(&str) -> bool,
    ) {
        let there = file.said(parent, name, kind);
        let value = value.trim();
        match there {
            Some(id) if value.is_empty() => {
                // with its group, if that says something about nothing then
                let group = file.tree.node(id).parent;
                self.remove(file, if group == parent { id } else { group });
            }
            Some(id) => {
                let node = file.tree.node(id);
                if node.open == node.place {
                    self.replace(node.place.clone(), file.element(name, kind, value));
                } else {
                    self.replace(node.inner.clone(), file.escaped(value));
                }
            }
            None if value.is_empty() => {}
            None => {
                let new = file.element(name, kind, value);
                let mut all = file.elements(parent);
                match all.find(|&c| next(file.name(c))) {
                    Some(at) => self.before(file, at, &new),
                    None => match file.elements(parent).last() {
                        Some(last) => self.after(file, last, &new),
                        None => {
                            let end = file.tree.node(parent).inner.end;
                            self.replace(end..end, new);
                        }
                    },
                }
            }
        }
    }

    fn done(mut self, text: &str) -> String {
        // several at one place stay in their order
        self.0.sort_by_key(|(place, _)| place.start);
        let mut out = String::with_capacity(text.len() + 256);
        let mut at = 0;
        for (place, new) in self.0 {
            if place.start >= at {
                out.push_str(&text[at..place.start]);
                at = place.end;
            }
            out.push_str(&new);
        }
        out.push_str(&text[at..]);
        out
    }
}

/// What TBX says about a status that is not the usual one.
fn status(term: &Term) -> &'static str {
    match term.matching.status {
        Status::Forbidden => "deprecatedTerm-admn-sts",
        Status::Allowed => "admittedTerm-admn-sts",
        Status::Preferred => "",
    }
}

/// What is said about a term, in the order in which it is written.
fn notes(term: &Term) -> [(&'static str, String); 5] {
    let mut matching = term.matching.clone();
    matching.status = Status::Preferred;
    [
        ("partOfSpeech", term.part_of_speech.clone()),
        ("grammaticalGender", term.gender.clone()),
        ("grammaticalNumber", term.number.clone()),
        ("administrativeStatus", status(term).to_owned()),
        (MATCHING, matching.cell()),
    ]
}

/// Whether the file is of version 3.
fn is_new(file: &File<'_>) -> bool {
    let mut roots = file.elements(0);
    roots.next().is_some_and(|r| file.name(r) == "tbx")
}

/// A term with what is said about it. `line` is its line break and indent, `in_` what each level adds.
fn new_term(file: &File<'_>, term: &Term, line: &str, in_: &str) -> String {
    let group = if is_new(file) { "termSec" } else { "tig" };
    let inner = format!("{line}{in_}");
    let mut out = format!("<{group}>{inner}{}", file.element("term", "", &term.text));
    for (kind, value) in notes(term) {
        if !value.is_empty() {
            out += &inner;
            out += &file.element("termNote", kind, &value);
        }
    }
    if !term.example.trim().is_empty() {
        out += &inner;
        out += &file.element("descrip", "context", &term.example);
    }
    out + line + &format!("</{group}>")
}

fn new_set(
    file: &File<'_>,
    entry: &Entry,
    side: usize,
    language: &Language,
    line: &str,
    in_: &str,
) -> String {
    let name = if is_new(file) { "langSec" } else { "langSet" };
    let inner = format!("{line}{in_}");
    let code = escape_attribute(file.code(language), '"', |_| true);
    let mut out = format!("<{name} xml:lang=\"{code}\">");
    if let Some(definition) = entry.definitions.get(language.base()) {
        out += &inner;
        out += &file.element("descrip", "definition", definition);
    }
    let terms = if side == 0 {
        &entry.source
    } else {
        &entry.target
    };
    for term in terms {
        out += &inner;
        out += &new_term(file, term, &inner, in_);
    }
    out + line + &format!("</{name}>")
}

fn transaction(file: &File<'_>, what: &str, by: &str, at: &str, line: &str, in_: &str) -> String {
    let inner = format!("{line}{in_}");
    [
        "<transacGrp>".to_owned(),
        inner.clone(),
        file.element("transac", "transactionType", what),
        inner.clone(),
        file.element("transacNote", "responsibility", by),
        inner,
        file.element("date", "", &date(at)),
        line.to_owned(),
        "</transacGrp>".to_owned(),
    ]
    .concat()
}

/// `2026-12-26 14:05` as TBX writes it.
fn date(at: &str) -> String {
    let at = at.trim().replacen(' ', "T", 1);
    if at.len() == 16 { at + ":00" } else { at }
}

fn new_entry(
    file: &File<'_>,
    entry: &Entry,
    languages: [&Language; 2],
    line: &str,
    in_: &str,
) -> String {
    let name = if is_new(file) {
        "conceptEntry"
    } else {
        "termEntry"
    };
    let inner = format!("{line}{in_}");
    let id = escape_attribute(&entry.id, '"', |_| true);
    let mut parts = Vec::new();
    if !entry.subject.trim().is_empty() {
        parts.push(file.element("descrip", "subjectField", &entry.subject));
    }
    let mut copy = entry.clone();
    for name in OWN {
        let value = own(&mut copy, name);
        if !value.trim().is_empty() {
            parts.push(file.element("admin", &format!("x-omegaq-{name}"), value));
        }
    }
    for (what, by, at) in [
        ("origination", &entry.made_by, &entry.made_on),
        ("modification", &entry.changed_by, &entry.changed_on),
    ] {
        if !at.is_empty() {
            parts.push(transaction(file, what, by, at, &inner, in_));
        }
    }
    if !entry.note.trim().is_empty() {
        parts.push(file.element("note", "", &entry.note));
    }
    for (side, language) in languages.into_iter().enumerate() {
        parts.push(new_set(file, entry, side, language, &inner, in_));
    }
    let mut out = format!("<{name} id=\"{id}\">");
    for part in parts {
        out += &inner;
        out += &part;
    }
    out + line + &format!("</{name}>")
}

/// The ID of a new entry: the next number after the highest with these letters before it.
fn free_id(file: &File<'_>, letters: &str) -> String {
    let entries = file.entries().into_iter();
    let numbers = entries.filter_map(|e| {
        let id = file.tree.attribute(e, "id")?;
        id.strip_prefix(letters)?.parse::<u32>().ok()
    });
    let highest = numbers.max().unwrap_or(0);
    format!("{letters}{}", u64::from(highest) + 1)
}

/// The text of the file with these entries more.
pub(super) fn with_new(
    decoded: &Decoded,
    entries: &[Entry],
    languages: [&Language; 2],
    letters: &str,
) -> Result<String> {
    let file = File::new(decoded)?;
    let damaged = || Error::new("terms.tbx", &[]);
    let body = file.tree.all("body").first().copied().ok_or_else(damaged)?;
    let node = file.tree.node(body);
    let last = file.entries().last().copied();
    // the lines of the others are the model
    let above = file.space_before(body);
    let (line, in_) = match last {
        Some(last) => {
            let line = file.space_before(last);
            (line.to_owned(), line.strip_prefix(above).unwrap_or(""))
        }
        None => (format!("{above}  "), "  "),
    };
    let in_ = if above.is_empty() { "" } else { in_ };
    let line = if above.is_empty() && last.is_none() {
        String::new()
    } else {
        line
    };
    let mut new = String::new();
    let mut id = free_id(&file, letters);
    for entry in entries {
        let mut entry = entry.clone();
        if entry.id.is_empty() {
            entry.id.clone_from(&id);
            let next = id.strip_prefix(letters).and_then(|n| n.parse::<u64>().ok());
            id = format!("{letters}{}", next.unwrap_or(0) + 1);
        }
        new += &line;
        new += &new_entry(&file, &entry, languages, &line, in_);
    }
    let mut edits = Edits(Vec::new());
    match last {
        Some(last) => {
            let end = file.tree.node(last).place.end;
            edits.replace(end..end, new);
        }
        None if node.open == node.place => {
            edits.replace(node.place.clone(), format!("<body>{new}{above}</body>"));
        }
        None => edits.replace(node.inner.clone(), format!("{new}{above}")),
    }
    Ok(edits.done(&decoded.text))
}

/// The text of the file with an entry changed, or without it. Without it, the terms of other languages stay.
pub(super) fn with_changed(
    decoded: &Decoded,
    was: &Entry,
    new: Option<&Entry>,
    languages: [&Language; 2],
) -> Result<String> {
    let file = File::new(decoded)?;
    let mut all = file.entries().into_iter();
    let found = all.find_map(|id| file.entry(id, languages).filter(|(e, _)| e == was));
    let (_, places) = found.ok_or_else(|| Error::new("term.changed", &[]))?;
    let mut edits = Edits(Vec::new());
    match new {
        Some(new) => change(&file, &places, was, new, languages, &mut edits),
        None => {
            let [source, target] = &places.sets;
            let mut others = file.all_sets(places.entry);
            others.retain(|s| !source.contains(s) && !target.contains(s));
            if others.is_empty() {
                edits.remove(&file, places.entry);
            } else {
                for &set in target {
                    edits.remove(&file, set);
                }
            }
        }
    }
    Ok(edits.done(&decoded.text))
}

fn change(
    file: &File<'_>,
    places: &Places,
    was: &Entry,
    new: &Entry,
    languages: [&Language; 2],
    edits: &mut Edits,
) {
    let entry = places.entry;
    let is_set = |name: &str| matches!(name, "langSet" | "langSec");
    if was.subject != new.subject {
        let what = ("descrip", "subjectField");
        edits.say(file, entry, what, &new.subject, is_set);
    }
    let (mut old_own, mut new_own) = (was.clone(), new.clone());
    for name in OWN {
        let value = own(&mut new_own, name);
        if own(&mut old_own, name) != value {
            let kind = format!("x-omegaq-{name}");
            edits.say(file, entry, ("admin", &kind), value, is_set);
        }
    }
    if was.note != new.note {
        let mut notes = file.elements(entry).filter(|&n| file.name(n) == "note");
        let _ = notes.next();
        // the first one gets the text, which was that of all
        for note in notes {
            edits.remove(file, note);
        }
        edits.say(file, entry, ("note", ""), &new.note, is_set);
    }
    // the indent of a level is that of a set in its entry
    let sets = file.all_sets(entry);
    let line = sets
        .first()
        .map_or("", |&s| file.space_before(s))
        .to_owned();
    let in_ = line
        .strip_prefix(file.space_before(entry))
        .unwrap_or_default();
    let who = (&new.changed_by, &new.changed_on);
    match file.done(entry, &["modification"]) {
        Some((group, by, at)) => {
            if by != *who.0 {
                edits.say(file, group, ("transacNote", ""), who.0, |n| n == "date");
            }
            if at != *who.1 {
                edits.say(file, group, ("date", ""), &date(who.1), |_| false);
            }
        }
        None => {
            let text = transaction(file, "modification", who.0, who.1, &line, in_);
            let mut all = file.elements(entry);
            if let Some(next) = all.find(|&c| file.name(c) == "note" || is_set(file.name(c))) {
                edits.before(file, next, &text);
            }
        }
    }
    for (side, language) in languages.into_iter().enumerate() {
        let of = |e: &'_ Entry| e.definitions.get(language.base()).cloned();
        let of = |e: &Entry| of(e).unwrap_or_default();
        if of(was) != of(new) {
            let what = ("descrip", "definition");
            let own = places.sets[side]
                .iter()
                .find(|&&s| file.said(s, what.0, what.1).is_some());
            let common = side == 0 && file.said(entry, what.0, what.1).is_some();
            let parent = match (own, places.sets[side].first()) {
                (Some(&s), _) => s,
                (None, _) if common => entry,
                (None, Some(&s)) => s,
                (None, None) => continue,
            };
            let next = |n: &str| is_set(n) || matches!(n, "tig" | "ntig" | "termSec");
            edits.say(file, parent, what, &of(new), next);
        }
        let (old, new) = if side == 0 {
            (&was.source, &new.source)
        } else {
            (&was.target, &new.target)
        };
        change_terms(
            file,
            &places.sets[side],
            &places.terms[side],
            old,
            new,
            edits,
        );
    }
}

fn change_terms(
    file: &File<'_>,
    sets: &[usize],
    places: &[usize],
    old: &[Term],
    new: &[Term],
    edits: &mut Edits,
) {
    // a term is the one with its text; those left are what others were changed into, one after the other
    let mut from: Vec<Option<usize>> = new
        .iter()
        .map(|n| old.iter().position(|o| key(&o.text) == key(&n.text)))
        .collect();
    let mut left: Vec<usize> = (0..old.len())
        .filter(|i| !from.contains(&Some(*i)))
        .collect();
    for f in from.iter_mut().filter(|f| f.is_none()) {
        if !left.is_empty() {
            *f = Some(left.remove(0));
        }
    }
    for &i in &left {
        edits.remove(file, file.group_of(places[i]));
    }
    for (term, from) in new.iter().zip(from) {
        let Some(from) = from else {
            // after the last one of the first set
            let last = sets.first().and_then(|&s| file.terms(s).last().copied());
            if let Some(last) = last {
                let group = file.group_of(last);
                let line = file.space_before(group);
                let above = file.space_before(file.tree.node(group).parent);
                let in_ = line.strip_prefix(above).unwrap_or_default();
                edits.after(file, group, &new_term(file, term, line, in_));
            }
            continue;
        };
        let (place, was) = (places[from], &old[from]);
        let holder = file.tree.node(place).parent;
        if was.text != term.text {
            let node = file.tree.node(place);
            edits.replace(node.inner.clone(), file.escaped(&term.text));
        }
        for ((kind, old), (_, new)) in notes(was).into_iter().zip(notes(term)) {
            if old != new {
                let after = |n: &str| !matches!(n, "term" | "termNote" | "termNoteGrp");
                edits.say(file, holder, ("termNote", kind), &new, after);
            }
        }
        if was.example != term.example {
            let what = ("descrip", "context");
            edits.say(file, file.group_of(place), what, &term.example, |_| false);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::terms::{Base, By};

    const FILE: &str = "<?xml version='1.0'?>\r\n<!-- ours -->\r\n<martif type='TBX'><text><body>\r\n\
\t<termEntry id='c1'>\r\n\t\t<descrip type='subjectField'>Weapons</descrip>\r\n\t\t<note>Old &amp; new</note>\r\n\
\t\t<langSet xml:lang='en-US'>\r\n\t\t\t<tig><term id='t1'>sword</term></tig>\r\n\t\t</langSet>\r\n\
\t\t<langSet xml:lang='es'>\r\n\t\t\t<ntig><termGrp><term>espada</term><termNote type='partOfSpeech'>noun</termNote>\
</termGrp></ntig>\r\n\t\t\t<tig><term>sable</term><termNote type='administrativeStatus'>deprecatedTerm-admn-sts</termNote>\
</tig>\r\n\t\t</langSet>\r\n\t\t<langSet xml:lang='de'><tig><term>Schwert</term></tig></langSet>\r\n\t</termEntry>\r\n\
</body></text></martif>\r\n";

    const BY: By<'_> = By {
        person: "Ana & Co",
        at: "2026-12-26 10:00",
    };

    struct Place(std::path::PathBuf);

    impl Place {
        fn new(name: &str, text: &str) -> Self {
            let name = format!("omegaq-tbx-{name}-{}.tbx", std::process::id());
            let path = std::env::temp_dir().join(name);
            std::fs::write(&path, text).unwrap();
            Self(path)
        }

        fn open(&self) -> Base {
            Base::open(&self.0, &"en".parse().unwrap(), &"es".parse().unwrap()).unwrap()
        }

        fn text(&self) -> String {
            std::fs::read_to_string(&self.0).unwrap()
        }
    }

    impl Drop for Place {
        fn drop(&mut self) {
            let _ = std::fs::remove_file(&self.0);
        }
    }

    #[test]
    fn a_change_stays_in_its_place() {
        let place = Place::new("change", FILE);
        let mut base = place.open();
        let was = base.entries[0].clone();
        assert_eq!(
            (was.subject.as_str(), was.note.as_str()),
            ("Weapons", "Old & new")
        );
        assert!(was.target[1].matching.is_forbidden());
        let mut new = was.clone();
        new.target[0].text = "espadón <1>".into();
        new.target[0].gender = "masculine".into();
        new.target[1].matching.status = Status::Preferred;
        new.target.push(Term::typed("tizona"));
        new.note = String::new();
        new.client = "Acme".into();
        base.change(&was, &new, BY).unwrap();
        let expected = FILE
            .replace("espada", "espadón &lt;1&gt;")
            .replace(
                "noun</termNote>",
                "noun</termNote><termNote type=\"grammaticalGender\">masculine</termNote>",
            )
            .replace(
                "<termNote type='administrativeStatus'>deprecatedTerm-admn-sts</termNote></tig>",
                "</tig>\r\n\t\t\t<tig>\r\n\t\t\t\t<term>tizona</term>\r\n\t\t\t\t\
                 <termNote type=\"x-omegaq-matching\">match=prefix</termNote>\r\n\t\t\t</tig>",
            )
            .replace(
                "\t\t<note>Old &amp; new</note>\r\n",
                "\t\t<transacGrp>\r\n\t\t\t<transac type=\"transactionType\">modification</transac>\r\n\
                 \t\t\t<transacNote type=\"responsibility\">Ana &amp; Co</transacNote>\r\n\
                 \t\t\t<date>2026-12-26T10:00:00</date>\r\n\t\t</transacGrp>\r\n\
                 \t\t<admin type=\"x-omegaq-client\">Acme</admin>\r\n",
            );
        let text = place.text();
        for line in expected.lines() {
            assert!(text.contains(line), "{line}\n{text}");
        }
        assert_eq!(text.lines().count(), expected.lines().count());
        // it is read as it was written
        let e = &base.entries[0];
        new.changed_by = BY.person.into();
        new.changed_on = BY.at.into();
        assert_eq!(*e, new);
        assert_eq!(place.open().entries[0], new);
        // the old one is not there any more
        assert_eq!(base.change(&was, &new, BY).unwrap_err().key, "term.changed");
        // once more: now there is a note about the change
        let was = new.clone();
        new.source[0].text = "blade".into();
        let later = By {
            person: "Bea",
            at: "2026-12-27 11:00",
        };
        base.change(&was, &new, later).unwrap();
        assert!(place.text().contains("<term id='t1'>blade</term>"));
        assert_eq!(place.text().matches("transacGrp").count(), 2);
        assert_eq!(base.entries[0].changed_by, "Bea");
        new.target.remove(0);
        let was = base.entries[0].clone();
        base.change(&was, &new, later).unwrap();
        assert!(!place.text().contains("ntig"));
        assert_eq!(base.entries[0].target.len(), 2);
    }

    #[test]
    fn entries_come_and_go() {
        let place = Place::new("new", FILE);
        let mut base = place.open();
        let mut entry = Entry {
            source: vec![Term::typed("bow")],
            target: vec![Term::typed("arco")],
            note: "Not a ship's".into(),
            only_for: "PS".into(),
            ..Entry::default()
        };
        entry.definitions.insert("es".into(), "Un arma".into());
        entry.target[0].example = "Tensá el arco".into();
        base.add(&entry, BY).unwrap();
        let added = base.entries[1].clone();
        assert!(added.id.starts_with("omegaq-t") && added.id.ends_with("-1"));
        assert_eq!(
            (&added.made_by, &added.made_on),
            (&"Ana & Co".into(), &BY.at.into())
        );
        let same = Entry {
            id: String::new(),
            made_by: String::new(),
            made_on: String::new(),
            ..added.clone()
        };
        assert_eq!(same, entry);
        // as the rest of the file has it, not `es-AR`
        assert!(place.text().contains("<langSet xml:lang=\"es\">"));
        assert!(
            place
                .text()
                .starts_with("<?xml version='1.0'?>\r\n<!-- ours -->")
        );
        base.remove(&added).unwrap();
        assert_eq!(place.text(), FILE);
        // German stays
        let first = base.entries[0].clone();
        base.remove(&first).unwrap();
        assert!(base.entries.is_empty());
        assert!(place.text().contains("sword") && place.text().contains("Schwert"));
        assert!(!place.text().contains("espada"));
    }

    #[test]
    fn a_new_file_and_one_of_version_3() {
        let place = Place::new("all", FILE);
        let base = place.open();
        let to = Place::new("copy", "");
        base.save_as(&to.0).unwrap();
        let copy = to.open();
        assert_eq!(copy.entries, base.entries);
        assert!(!to.text().contains("Schwert"));
        std::fs::remove_file(&to.0).unwrap();
        Base::create(&to.0).unwrap();
        let mut empty = to.open();
        assert!(empty.entries.is_empty());
        empty.add(&base.entries[0], BY).unwrap();
        assert_eq!(empty.entries.len(), 1);

        let v3 = "<tbx><text><body/></text></tbx>";
        let place = Place::new("v3", v3);
        let mut base = place.open();
        base.add(&copy.entries[0], BY).unwrap();
        assert!(place.text().contains("<conceptEntry") && place.text().contains("<termSec>"));
        let again = place.open();
        assert_eq!(again.entries[0].target, copy.entries[0].target);
        let e = again.entries[0].clone();
        base.remove(&e).unwrap();
        assert_eq!(place.text(), "<tbx><text><body></body></text></tbx>");
    }
}
