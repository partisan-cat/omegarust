// SPDX-License-Identifier: GPL-3.0-or-later
//! A progress report: how far each document is in each language, in words, and who has it; as a page to read, print or
//! send, and as a table. What it says is what the Java version's says (`ProgressReport`), as far as a project knows it.

use std::fmt::Write as _;

use super::{Project, Segment};
use crate::{
    Language, Result, files::csv_cell, message::text, tm::delta::words_in, workflow::Step,
};

/// Where a document is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum Stage {
    #[default]
    NotBegun,
    Translation,
    Review1,
    Review2,
    Done,
}

impl Stage {
    /// Its name among the texts.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::NotBegun => "progress.stage.not_begun",
            Self::Translation => "progress.stage.translation",
            Self::Review1 => "progress.stage.review1",
            Self::Review2 => "progress.stage.review2",
            Self::Done => "progress.stage.done",
        }
    }
}

/// Words, and how many of them are translated and confirmed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Words {
    pub segments: usize,
    pub all: usize,
    pub translated: usize,
    /// By the translator, reviewer 1 and reviewer 2; or by a later one of them.
    pub confirmed: [usize; 3],
}

impl Words {
    fn add(&mut self, other: &Self) {
        self.segments += other.segments;
        self.all += other.all;
        self.translated += other.translated;
        for (sum, new) in self.confirmed.iter_mut().zip(other.confirmed) {
            *sum += new;
        }
    }

    /// Percent, rounded down: 100 is all of it.
    #[must_use]
    pub fn percent(&self, part: usize) -> usize {
        (part * 100).checked_div(self.all).unwrap_or(100)
    }

    /// Where it is, if the project has as many steps as these.
    fn stage(&self, steps: usize) -> Stage {
        let stages = [Stage::Translation, Stage::Review1, Stage::Review2];
        if self.all > 0 && self.translated + self.confirmed[0] == 0 {
            return Stage::NotBegun;
        }
        let open = self.confirmed.iter().zip(stages).take(steps);
        let mut open = open.filter(|(done, _)| **done < self.all);
        open.next().map_or(Stage::Done, |(_, stage)| stage)
    }
}

/// A document, or a slice of it, in a language.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Line {
    pub document: String,
    pub language: Language,
    pub words: Words,
    pub stage: Stage,
    /// Who has it: the person of the slice, and those who have a translation kit that is not back.
    pub people: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProgressReport {
    pub project: String,
    pub client: String,
    pub source: Language,
    pub deadline: Option<i64>,
    pub by: String,
    /// How many steps confirm in this project: 1 to 3.
    pub steps: usize,
    pub lines: Vec<Line>,
    /// Of each language, in the project's order.
    pub totals: Vec<(Language, Words)>,
    pub total: Words,
}

fn count<'a>(segments: impl Iterator<Item = &'a Segment>) -> Words {
    let mut out = Words::default();
    for s in segments.filter(|s| !s.header) {
        let n = words_in(s.source.chars());
        out.segments += 1;
        out.all += n;
        if s.target().is_some_and(|t| !t.is_blank()) {
            out.translated += n;
        }
        for step in 0..3 {
            if s.confirmed[step..].iter().any(Option::is_some) {
                out.confirmed[step] += n;
            }
        }
    }
    out
}

impl Project {
    /// How far the project is, document by document. `away` says that somebody has a kit since then: "Eva, since
    /// 2026-12-27"; the caller knows how dates are written.
    ///
    /// # Errors
    /// When the file cannot be read.
    pub fn progress_report(&self, day: &dyn Fn(i64) -> String) -> Result<ProgressReport> {
        let mut lines = Vec::new();
        let mut totals = Vec::new();
        let mut total = Words::default();
        let kits = self.kits()?;
        let documents = self.documents()?;
        let slices = self.slices()?;
        for language in self.targets() {
            let mut sum = Words::default();
            for d in &documents {
                let all = self.segments(d.id, language)?;
                let away = |slice: Option<&str>| {
                    let has = |p: &crate::kit::Part| {
                        p.document == d.id
                            && (p.slice.is_none() || slice.is_none() || p.slice.as_deref() == slice)
                    };
                    let mine = kits
                        .iter()
                        .filter(|k| k.back.is_none() && k.language == *language);
                    let mine = mine.filter(|k| k.parts.iter().any(has));
                    mine.map(|k| text("progress.away", &[&k.person, &day(k.at)]))
                        .collect::<Vec<String>>()
                };
                let Some(of) = slices.get(&d.id) else {
                    let words = count(all.iter());
                    sum.add(&words);
                    lines.push(Line {
                        document: d.name.clone(),
                        language: language.clone(),
                        words,
                        stage: Stage::default(),
                        people: away(None),
                    });
                    continue;
                };
                let place = |i: usize| -> Option<usize> {
                    let first = of.get(i)?.first;
                    all.iter().position(|s| s.unit == first)
                };
                for (i, slice) in of.iter().enumerate() {
                    let from = if i == 0 { 0 } else { place(i).unwrap_or(0) };
                    let to = place(i + 1).unwrap_or(all.len());
                    let words = count(all.get(from..to).unwrap_or_default().iter());
                    sum.add(&words);
                    let person = slice.people.get(language.code()).cloned();
                    let mut people: Vec<String> = person.into_iter().collect();
                    people.extend(away(Some(&slice.name)));
                    lines.push(Line {
                        document: format!("{} [{}/{}]", d.name, slice.name, of.len()),
                        language: language.clone(),
                        words,
                        stage: Stage::default(),
                        people,
                    });
                }
            }
            total.add(&sum);
            totals.push((language.clone(), sum));
        }
        // reviewers count if they have confirmed anything
        let steps = total.confirmed.iter().rposition(|n| *n > 0).unwrap_or(0) + 1;
        for line in &mut lines {
            line.stage = line.words.stage(steps);
        }
        Ok(ProgressReport {
            project: self.name().to_owned(),
            client: self.details()?.client,
            source: self.source().clone(),
            deadline: self.deadline()?,
            by: self.person().to_owned(),
            steps,
            lines,
            totals,
            total,
        })
    }
}

pub(super) fn escaped(s: &str) -> String {
    let mut out = String::new();
    for c in s.chars() {
        match c {
            '&' => out += "&amp;",
            '<' => out += "&lt;",
            '>' => out += "&gt;",
            '"' => out += "&quot;",
            c => out.push(c),
        }
    }
    out
}

pub(super) const STYLE: &str = "\
body{font:14px/1.45 'Segoe UI',system-ui,sans-serif;color:#1d2327;background:#fff;margin:32px auto;max-width:1040px;padding:0 24px}\
h1{font-size:24px;margin:0 0 4px}h2{font-size:16px;margin:28px 0 8px}p{margin:0;color:#59636e}\
table{border-collapse:collapse;width:100%;margin-top:8px}th,td{text-align:left;padding:7px 10px;border-bottom:1px solid #dfe3e8;vertical-align:top}\
th{font-size:12px;font-weight:600;color:#59636e}td.n,th.n{text-align:right;font-variant-numeric:tabular-nums;width:104px}\
tr.sum td{font-weight:600}.bar{height:5px;border-radius:3px;background:#e4e8ec;margin-top:4px}\
.bar i{display:block;height:5px;border-radius:3px;background:#1f8a7a}.done{color:#1f6f43}\
@media print{body{margin:0;max-width:none}tr{break-inside:avoid}.bar,.bar i{print-color-adjust:exact;-webkit-print-color-adjust:exact}}";

impl ProgressReport {
    /// The heads of the numbers: "Translated", and each step that confirms.
    #[must_use]
    pub fn heads(&self) -> Vec<String> {
        let steps = Step::ALL.into_iter().take(self.steps);
        let confirmed = steps.map(|s| text("progress.confirmed", &[&text(s.key(), &[])]));
        std::iter::once(text("progress.translated", &[]))
            .chain(confirmed)
            .collect()
    }

    /// The percents that belong to [`Self::heads`].
    #[must_use]
    pub fn percents(&self, words: &Words) -> Vec<usize> {
        let steps = words.confirmed.iter().take(self.steps);
        std::iter::once(&words.translated)
            .chain(steps)
            .map(|n| words.percent(*n))
            .collect()
    }

    /// A table for Excel. `language` gives the name of one.
    #[must_use]
    pub fn csv(&self, language: &dyn Fn(&Language) -> String) -> String {
        let mut heads = vec![
            text("progress.document", &[]),
            text("progress.language", &[]),
            text("progress.stage", &[]),
            text("progress.segments", &[]),
            text("progress.words", &[]),
        ];
        heads.extend(self.heads().iter().map(|h| format!("{h} (%)")));
        heads.push(text("progress.people", &[]));
        let row = |cells: Vec<String>| {
            let cells: Vec<String> = cells.iter().map(|c| csv_cell(c)).collect();
            cells.join(",") + "\r\n"
        };
        let numbers = |w: &Words| {
            let mut out = vec![w.segments.to_string(), w.all.to_string()];
            out.extend(self.percents(w).iter().map(ToString::to_string));
            out
        };
        let mut out = format!("\u{FEFF}{}", row(heads));
        for l in &self.lines {
            let mut cells = vec![
                l.document.clone(),
                language(&l.language),
                text(l.stage.name(), &[]),
            ];
            cells.extend(numbers(&l.words));
            cells.push(l.people.join("; "));
            out += &row(cells);
        }
        for (of, words) in &self.totals {
            let mut cells = vec![text("progress.total", &[]), language(of), String::new()];
            cells.extend(numbers(words));
            out += &row(cells);
        }
        out
    }

    /// A page of its own, to read, print or send. `at` is when it is made, `deadline` when the project has to be done.
    #[must_use]
    pub fn html(&self, at: &str, deadline: &str, language: &dyn Fn(&Language) -> String) -> String {
        let title = escaped(&text("progress.title", &[&self.project]));
        let mut out = format!(
            "<!DOCTYPE html>\n<html lang=\"en\"><head><meta charset=\"utf-8\"><meta name=\"viewport\" \
             content=\"width=device-width\"><title>{title}</title><style>{STYLE}</style></head><body>\n<h1>{title}</h1>\n"
        );
        let mut about = vec![text("progress.made", &[at, &self.by])];
        if !self.client.is_empty() {
            about.insert(0, self.client.clone());
        }
        if !deadline.is_empty() {
            about.push(text("progress.deadline", &[deadline]));
        }
        let _ = writeln!(out, "<p>{}</p>", escaped(&about.join(" · ")));
        let heads = self.heads();
        let head = |first: &[String], last: Option<String>| {
            let mut row = String::from("<table><thead><tr>");
            for h in first {
                let _ = write!(row, "<th>{}</th>", escaped(h));
            }
            let _ = write!(
                row,
                "<th class=\"n\">{}</th>",
                escaped(&text("progress.words", &[]))
            );
            for h in &heads {
                let _ = write!(row, "<th class=\"n\">{}</th>", escaped(h));
            }
            if let Some(last) = last {
                let _ = write!(row, "<th>{}</th>", escaped(&last));
            }
            row + "</tr></thead><tbody>\n"
        };
        let numbers = |w: &Words| {
            let mut row = format!("<td class=\"n\">{}</td>", w.all);
            for p in self.percents(w) {
                let _ = write!(
                    row,
                    "<td class=\"n\">{p}%<div class=\"bar\"><i style=\"width:{p}%\"></i></div></td>"
                );
            }
            row
        };
        out += &head(&[text("progress.language", &[])], None);
        for (of, words) in &self.totals {
            let _ = writeln!(
                out,
                "<tr><td>{}</td>{}</tr>",
                escaped(&language(of)),
                numbers(words)
            );
        }
        if self.totals.len() > 1 {
            let all = escaped(&text("progress.total", &[]));
            let _ = writeln!(
                out,
                "<tr class=\"sum\"><td>{all}</td>{}</tr>",
                numbers(&self.total)
            );
        }
        out += "</tbody></table>\n";
        let first = [text("progress.document", &[]), text("progress.stage", &[])];
        for (of, _) in &self.totals {
            let _ = writeln!(out, "<h2>{}</h2>", escaped(&language(of)));
            out += &head(&first, Some(text("progress.people", &[])));
            for l in self.lines.iter().filter(|l| l.language == *of) {
                let done = if l.stage == Stage::Done {
                    " class=\"done\""
                } else {
                    ""
                };
                let _ = writeln!(
                    out,
                    "<tr><td>{}</td><td{done}>{}</td>{}<td>{}</td></tr>",
                    escaped(&l.document),
                    escaped(&text(l.stage.name(), &[])),
                    numbers(&l.words),
                    escaped(&l.people.join("; "))
                );
            }
            out += "</tbody></table>\n";
        }
        let _ = writeln!(
            out,
            "<p style=\"margin-top:20px\">{}</p>",
            escaped(&text("progress.note", &[]))
        );
        out + "</body></html>\n"
    }
}
