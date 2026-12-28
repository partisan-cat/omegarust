// SPDX-License-Identifier: GPL-3.0-or-later
//! What became of the translations: each one as it is now, against the translator's last text (so: what the reviewers
//! changed) or against the one that it had at a moment, with the words that came and went and how much that is. After
//! the Java version (`TranslationComparison`).

use std::{collections::HashMap, fmt::Write as _};

use rusqlite::params;

use super::{
    DocumentId, Project, SegmentId,
    edit::LQA,
    progress::{STYLE, escaped},
    text_from,
};
use crate::{
    Language, Result, Text,
    files::csv_cell,
    message::text,
    tm::delta::{Part, difference},
    workflow::Step,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Against {
    /// The last text of this step: with the translator, all that was changed after them.
    Step(Step),
    /// The text that each segment had at a moment, in milliseconds since 1970.
    Moment(i64),
}

/// A segment whose translation is another one now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Line {
    pub document: DocumentId,
    pub segment: SegmentId,
    /// Its place in the document, from 1.
    pub number: usize,
    pub source: Text,
    pub before: Text,
    /// Empty: the document came with it.
    pub before_by: String,
    pub after: Text,
    pub after_by: String,
    pub after_at: i64,
    /// Characters added, taken out or changed, and that as a part of the longer text.
    pub characters: usize,
    pub percent: usize,
    pub pieces: Vec<(Part, Text)>,
}

/// What one person changed.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Share {
    pub name: String,
    pub segments: usize,
    percents: usize,
}

impl Share {
    #[must_use]
    pub fn percent(&self) -> usize {
        average(self.percents, self.segments)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Comparison {
    pub project: String,
    pub language: Language,
    pub against: Against,
    pub documents: Vec<(DocumentId, String)>,
    /// So many segments have a translation now, and one to compare it with.
    pub compared: usize,
    pub lines: Vec<Line>,
    /// By who wrote the text that there is now; who changed most comes first.
    pub people: Vec<Share>,
}

fn average(sum: usize, of: usize) -> usize {
    (sum + of / 2).checked_div(of).unwrap_or(0)
}

/// A text that a segment had.
pub(super) struct Had {
    pub at: i64,
    by: String,
    step: Option<i64>,
    pub text: Text,
}

impl Had {
    pub fn is_lqa(&self) -> bool {
        self.step == Some(LQA)
    }
}

/// How many characters must be added, taken out or changed to get from one to the other.
fn distance(a: &str, b: &str) -> usize {
    let (mut a, mut b): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
    while a.last().is_some() && a.last() == b.last() {
        a.pop();
        b.pop();
    }
    let same = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
    let (a, b) = (&a[same..], &b[same..]);
    let mut line: Vec<usize> = (0..=a.len()).collect();
    for (j, y) in b.iter().enumerate() {
        let mut before = std::mem::replace(&mut line[0], j + 1);
        for (i, x) in a.iter().enumerate() {
            let new = (before + usize::from(x != y))
                .min(line[i] + 1)
                .min(line[i + 1] + 1);
            before = std::mem::replace(&mut line[i + 1], new);
        }
    }
    line[a.len()]
}

impl Project {
    /// The texts that the segments of a document had, the oldest first.
    pub(super) fn texts_of(
        &self,
        document: DocumentId,
        language: i64,
    ) -> Result<HashMap<SegmentId, Vec<Had>>> {
        let mut q = self.db.prepare_cached(
            "SELECT h.segment, h.at, coalesce(p.name, ''), h.step, h.text, h.tags FROM history h \
             JOIN segments s ON s.id = h.segment JOIN units u ON u.id = s.unit \
             LEFT JOIN people p ON p.id = h.person \
             WHERE u.document = ? AND h.language = ? AND h.what <> 'source' AND h.text IS NOT NULL ORDER BY h.id",
        )?;
        let mut rows = q.query(params![document, language])?;
        let mut out: HashMap<SegmentId, Vec<Had>> = HashMap::new();
        while let Some(r) = rows.next()? {
            let text = text_from(r.get(4)?, r.get::<_, Option<String>>(5)?.as_deref())?;
            out.entry(r.get(0)?).or_default().push(Had {
                at: r.get(1)?,
                by: r.get(2)?,
                step: r.get(3)?,
                text,
            });
        }
        Ok(out)
    }

    /// The translations that a document came with, by unit.
    pub(super) fn came_with(
        &self,
        document: DocumentId,
        language: i64,
    ) -> Result<HashMap<i64, Text>> {
        let mut q = self.db.prepare_cached(
            "SELECT f.unit, f.text, f.tags FROM file_translations f JOIN units u ON u.id = f.unit \
             WHERE u.document = ? AND f.language = ? AND f.placed = 1",
        )?;
        let mut rows = q.query(params![document, language])?;
        let mut out = HashMap::new();
        while let Some(r) = rows.next()? {
            let text = text_from(r.get(1)?, r.get::<_, Option<String>>(2)?.as_deref())?;
            // a segment has no white space around it
            let chars = text.chars();
            let from = chars.len() - chars.trim_start().len();
            let to = chars.trim_end().len().max(from);
            out.insert(r.get(0)?, text.slice(from..to));
        }
        Ok(out)
    }

    /// Compares the translations of some documents with earlier ones.
    ///
    /// # Errors
    /// When the language is not of the project, or the file cannot be read.
    pub fn compare(
        &self,
        documents: &[DocumentId],
        language: &Language,
        against: Against,
    ) -> Result<Comparison> {
        let of = self.target(language)?;
        let mut out = Comparison {
            project: self.name().to_owned(),
            language: language.clone(),
            against,
            documents: Vec::new(),
            compared: 0,
            lines: Vec::new(),
            people: Vec::new(),
        };
        for d in self.documents()? {
            if !documents.contains(&d.id) {
                continue;
            }
            out.documents.push((d.id, d.name.clone()));
            let mut q = (self.db).prepare_cached("SELECT added_at FROM documents WHERE id = ?")?;
            let added: i64 = q.query_row([d.id], |r| r.get(0))?;
            let had = self.texts_of(d.id, of)?;
            let came = self.came_with(d.id, of)?;
            let segments = self.segments(d.id, language)?;
            let mut in_unit: HashMap<i64, usize> = HashMap::new();
            for s in &segments {
                *in_unit.entry(s.unit).or_default() += 1;
            }
            for (i, s) in segments.iter().enumerate() {
                let Some(now) = s.translation.as_ref().filter(|t| !t.is_blank()) else {
                    continue;
                };
                if s.header {
                    continue;
                }
                let texts = had.get(&s.id).map(Vec::as_slice).unwrap_or_default();
                let first = || {
                    let alone = in_unit.get(&s.unit) == Some(&1);
                    let text = came.get(&s.unit).filter(|_| alone);
                    text.map(|t| (t, ""))
                };
                let before: Option<(&Text, &str)> = match against {
                    Against::Step(step) => {
                        let n = step as i64 + 1;
                        let own = texts.iter().rev().find(|h| h.step == Some(n));
                        // with nothing of that step, the first text that there was
                        own.map(|h| (&h.text, h.by.as_str()))
                            .or_else(first)
                            .or_else(|| texts.first().map(|h| (&h.text, h.by.as_str())))
                    }
                    Against::Moment(at) => {
                        let then = texts.iter().rev().find(|h| h.at <= at);
                        then.map(|h| (&h.text, h.by.as_str())).or_else(|| {
                            // it had it from the beginning, if the document was there
                            first().filter(|_| added <= at)
                        })
                    }
                };
                // never changed since it came
                let before = before.or_else(|| {
                    let still = texts.is_empty() && matches!(against, Against::Step(_));
                    still.then_some((now, ""))
                });
                let Some((before, by)) = before else { continue };
                out.compared += 1;
                let (was, is) = (before.spelled(), now.spelled());
                if was == is {
                    continue;
                }
                let characters = distance(&was, &is);
                let longer = was.chars().count().max(is.chars().count()).max(1);
                let last = texts.last();
                out.lines.push(Line {
                    document: d.id,
                    segment: s.id,
                    number: i + 1,
                    source: s.source.clone(),
                    before: before.clone(),
                    before_by: by.to_owned(),
                    after: now.clone(),
                    after_by: last.map(|h| h.by.clone()).unwrap_or_default(),
                    after_at: last.map_or(0, |h| h.at),
                    characters,
                    percent: average(100 * characters, longer),
                    pieces: difference(now, before).pieces,
                });
            }
        }
        for line in &out.lines {
            let at = out.people.iter().position(|p| p.name == line.after_by);
            let at = at.unwrap_or_else(|| {
                out.people.push(Share {
                    name: line.after_by.clone(),
                    ..Share::default()
                });
                out.people.len() - 1
            });
            out.people[at].segments += 1;
            out.people[at].percents += line.percent;
        }
        out.people
            .sort_by(|a, b| (b.segments, &a.name).cmp(&(a.segments, &b.name)));
        Ok(out)
    }
}

impl Comparison {
    /// The average of the segments that were changed.
    #[must_use]
    pub fn percent(&self) -> usize {
        average(self.lines.iter().map(|l| l.percent).sum(), self.lines.len())
    }

    fn document(&self, id: DocumentId) -> &str {
        let found = self.documents.iter().find(|(d, _)| *d == id);
        found.map_or("", |(_, name)| name)
    }

    /// "12 of 140 segments were changed, 18% of the text on average", and the same for each person.
    #[must_use]
    pub fn summary(&self) -> Vec<String> {
        let (n, all) = (self.lines.len(), self.compared);
        if n == 0 {
            return vec![text("compare.nothing", &[&all.to_string()])];
        }
        let numbers = [n, all, self.percent()].map(|n| n.to_string());
        let mut out = vec![text(
            "compare.changed",
            &numbers.each_ref().map(String::as_str),
        )];
        for p in &self.people {
            let name = if p.name.is_empty() { "?" } else { &p.name };
            out.push(text(
                "compare.person",
                &[name, &p.segments.to_string(), &p.percent().to_string()],
            ));
        }
        out
    }

    /// A table for Excel. What came is between `{+` and `+}`, what went between `{-` and `-}`.
    #[must_use]
    pub fn csv(&self) -> String {
        let heads = [
            text("compare.document", &[]),
            text("compare.number", &[]),
            text("compare.source", &[]),
            text("compare.before", &[]),
            text("compare.before_by", &[]),
            text("compare.after", &[]),
            text("compare.after_by", &[]),
            text("compare.percent", &[]),
            text("compare.characters", &[]),
            text("compare.changes", &[]),
        ];
        let row = |cells: &[String]| {
            let cells: Vec<String> = cells.iter().map(|c| csv_cell(c)).collect();
            cells.join(",") + "\r\n"
        };
        let mut out = format!("\u{FEFF}{}", row(&heads));
        for l in &self.lines {
            let mut marked = String::new();
            for (part, piece) in &l.pieces {
                let piece = piece.spelled();
                match part {
                    Part::Same => marked += &piece,
                    Part::Gone => marked += &format!("{{-{piece}-}}"),
                    Part::New => marked += &format!("{{+{piece}+}}"),
                }
            }
            out += &row(&[
                self.document(l.document).to_owned(),
                l.number.to_string(),
                l.source.spelled(),
                l.before.spelled(),
                l.before_by.clone(),
                l.after.spelled(),
                l.after_by.clone(),
                l.percent.to_string(),
                l.characters.to_string(),
                marked,
            ]);
        }
        out
    }

    /// A page of its own, to read, print or send. `about` says what is compared, and when: the caller knows how
    /// languages and dates are written.
    #[must_use]
    pub fn html(&self, about: &str) -> String {
        const MORE: &str = "ins{background:#d8f0de;color:#14532d;text-decoration:none;border-radius:2px;padding:0 1px}\
            del{background:#fbe0df;color:#8f1d1d;border-radius:2px;padding:0 1px}\
            td{white-space:pre-wrap;overflow-wrap:anywhere}td.n,th.n{width:52px}td.w,th.w{width:150px}";
        let title = escaped(&text("compare.title", &[&self.project]));
        let mut out = format!(
            "<!DOCTYPE html>\n<html lang=\"en\"><head><meta charset=\"utf-8\"><meta name=\"viewport\" \
             content=\"width=device-width\"><title>{title}</title><style>{STYLE}{MORE}</style></head><body>\n\
             <h1>{title}</h1>\n<p>{}</p>\n",
            escaped(about)
        );
        for line in self.summary() {
            let _ = writeln!(out, "<p>{}</p>", escaped(&line));
        }
        for (id, name) in &self.documents {
            let mut lines = self.lines.iter().filter(|l| l.document == *id).peekable();
            if lines.peek().is_none() {
                continue;
            }
            let _ = writeln!(
                out,
                "<h2>{}</h2>\n<table><thead><tr><th class=\"n\">#</th><th>{}</th><th>{}</th><th class=\"n\">%</th>\
                 <th class=\"w\">{}</th></tr></thead><tbody>",
                escaped(name),
                escaped(&text("compare.source", &[])),
                escaped(&text("compare.changes", &[])),
                escaped(&text("compare.after_by", &[])),
            );
            for l in lines {
                let _ = write!(
                    out,
                    "<tr><td class=\"n\">{}</td><td>{}</td><td>",
                    l.number,
                    escaped(&l.source.spelled())
                );
                for (part, piece) in &l.pieces {
                    let piece = escaped(&piece.spelled());
                    let _ = match part {
                        Part::Same => write!(out, "{piece}"),
                        Part::Gone => write!(out, "<del>{piece}</del>"),
                        Part::New => write!(out, "<ins>{piece}</ins>"),
                    };
                }
                let _ = writeln!(
                    out,
                    "</td><td class=\"n\">{}</td><td class=\"w\">{}</td></tr>",
                    l.percent,
                    escaped(&l.after_by)
                );
            }
            out += "</tbody></table>\n";
        }
        out + "</body></html>\n"
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn how_far_two_texts_are() {
        for (a, b, n) in [
            ("", "", 0),
            ("casa", "casas", 1),
            ("la casa", "las casas", 2),
            ("kitten", "sitting", 3),
            ("", "año", 3),
            ("道具箱", "道具", 1),
        ] {
            assert_eq!(distance(a, b), n, "{a} {b}");
            assert_eq!(distance(b, a), n);
        }
        assert_eq!((average(5, 2), average(0, 0)), (3, 0));
    }
}
