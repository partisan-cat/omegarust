// SPDX-License-Identifier: GPL-3.0-or-later
//! The LQA report: an Excel file with the errors, each translation before and after LQA with the differences in colour,
//! and a second sheet with the score.

use std::{collections::HashMap, fmt::Write as _};

use super::{
    DocumentId, Project, Segment, SegmentId,
    lqa::{Lqa, LqaError, Score, State},
};
use crate::{
    Language, Result, Text,
    formats::{package::made_of, table::letters},
    message::text as say,
    review::escaped,
    tm::delta::{Part, difference},
};

const MAIN: &str = "http://schemas.openxmlformats.org/spreadsheetml/2006/main";
const RELATIONS: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const START: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n";
/// The most characters that a cell of Excel takes.
const MOST: usize = 32_767;
const NEW: &str = "FF1F6F43";
const GONE: &str = "FFB3261E";

/// An error, or a segment that LQA has changed without recording one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Line {
    pub document: String,
    pub segment: SegmentId,
    /// Its place in the document, from 1.
    pub number: usize,
    /// The string's name or context.
    pub name: String,
    pub source: Text,
    pub before: Text,
    /// The translation now; of an open error with a correction, that one.
    pub after: Text,
    pub error: Option<LqaError>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Report {
    pub project: String,
    pub client: String,
    pub source: Language,
    pub language: Language,
    pub lines: Vec<Line>,
    pub score: Score,
    pub lqa: Lqa,
}

impl Project {
    /// The texts that segments of a document had before LQA first changed them.
    pub(super) fn before_lqa(
        &self,
        document: DocumentId,
        language: &Language,
        segments: &[Segment],
    ) -> Result<HashMap<SegmentId, (i64, Text)>> {
        let of = self.target(language)?;
        let had = self.texts_of(document, of)?;
        let came = self.came_with(document, of)?;
        let mut out = HashMap::new();
        for s in segments {
            let Some(texts) = had.get(&s.id) else {
                continue;
            };
            let Some(at) = texts.iter().position(|h| h.is_lqa()) else {
                continue;
            };
            let before = match at.checked_sub(1) {
                Some(i) => Some(&texts[i].text),
                None => came.get(&s.unit),
            };
            let before = before.cloned().unwrap_or_default();
            out.insert(s.id, (texts[at].at, before));
        }
        Ok(out)
    }

    /// Everything that LQA has found or changed in some documents.
    ///
    /// # Errors
    /// When the language is not of the project, or the file cannot be read.
    pub fn lqa_report(&self, documents: &[DocumentId], language: &Language) -> Result<Report> {
        let (score, _) = self.lqa_score(documents, language)?;
        let mut lines = Vec::new();
        for d in self.documents()? {
            if !documents.contains(&d.id) {
                continue;
            }
            let segments = self.segments(d.id, language)?;
            let mut errors = self.lqa_errors_in(d.id, language)?;
            let mut changed = self.before_lqa(d.id, language, &segments)?;
            for (i, s) in segments.iter().enumerate() {
                let own = errors.remove(&s.id).unwrap_or_default();
                let first = changed.remove(&s.id);
                if own.is_empty() && first.is_none() {
                    continue;
                }
                let now = s.target().cloned().unwrap_or_default();
                let first = first.map(|(_, text)| text);
                let line = |before: Text, after: Text, error: Option<LqaError>| Line {
                    document: d.name.clone(),
                    segment: s.id,
                    number: i + 1,
                    name: if s.name.is_empty() {
                        s.context.clone()
                    } else {
                        s.name.clone()
                    },
                    source: s.source.clone(),
                    before,
                    after,
                    error,
                };
                if own.is_empty() {
                    lines.push(line(first.unwrap_or_default(), now, None));
                    continue;
                }
                for e in own {
                    let before = e.before.clone().or_else(|| first.clone());
                    let open = e.proposal.clone().filter(|_| e.state == State::Open);
                    lines.push(line(
                        before.unwrap_or_else(|| now.clone()),
                        open.unwrap_or_else(|| now.clone()),
                        Some(e),
                    ));
                }
            }
        }
        Ok(Report {
            project: self.name().to_owned(),
            client: self.details()?.client,
            source: self.source().clone(),
            language: language.clone(),
            lines,
            score,
            lqa: self.lqa().clone(),
        })
    }
}

/// A cell's text, in pieces that can have a colour.
type Pieces = Vec<(Option<&'static str>, String)>;

fn plain(text: &str) -> Pieces {
    vec![(None, text.to_owned())]
}

/// The pieces of one of two texts, with what the other one has not in colour.
fn coloured(pieces: &[(Part, Text)], own: Part, colour: &'static str) -> Pieces {
    let of = pieces.iter().filter(|(p, _)| *p == Part::Same || *p == own);
    of.map(|(p, t)| ((*p == own).then_some(colour), t.spelled()))
        .collect()
}

fn cell(out: &mut String, column: u32, row: usize, pieces: &Pieces, style: u8) {
    let name = letters(column);
    if pieces.iter().all(|(_, t)| t.is_empty()) {
        let _ = write!(out, "<c r=\"{name}{row}\" s=\"{style}\"/>");
        return;
    }
    let _ = write!(
        out,
        "<c r=\"{name}{row}\" s=\"{style}\" t=\"inlineStr\"><is>"
    );
    let mut left = MOST;
    let alone = pieces.len() == 1 && pieces[0].0.is_none();
    for (colour, text) in pieces {
        let text: String = text.chars().take(left).collect();
        left -= text.chars().count();
        if text.is_empty() {
            continue;
        }
        let text = format!("<t xml:space=\"preserve\">{}</t>", escaped(&text));
        if alone {
            out.push_str(&text);
            continue;
        }
        let look = colour.map_or(String::new(), |c| {
            let strike = if c == GONE { "<strike/>" } else { "<b/>" };
            format!("{strike}<color rgb=\"{c}\"/>")
        });
        let _ = write!(
            out,
            "<r><rPr>{look}<sz val=\"11\"/><rFont val=\"Calibri\"/></rPr>{text}</r>"
        );
    }
    out.push_str("</is></c>");
}

fn number(out: &mut String, column: u32, row: usize, n: f64, style: u8) {
    let name = letters(column);
    let _ = write!(out, "<c r=\"{name}{row}\" s=\"{style}\"><v>{n}</v></c>");
}

/// The styles: 0 plain, 1 a heading, 2 text, 3 text from right to left, 4 bold, 5 percent.
fn styles() -> String {
    let xf = |number: u16, font: u8, fill: u8, more: &str| {
        format!(
            "<xf numFmtId=\"{number}\" fontId=\"{font}\" fillId=\"{fill}\" borderId=\"0\" xfId=\"0\" \
             applyNumberFormat=\"1\" applyFont=\"1\" applyFill=\"1\" applyAlignment=\"1\"><alignment \
             vertical=\"top\" wrapText=\"1\"{more}/></xf>"
        )
    };
    format!(
        "<styleSheet xmlns=\"{MAIN}\"><fonts count=\"3\"><font><sz val=\"11\"/><name val=\"Calibri\"/></font><font>\
         <b/><sz val=\"11\"/><color rgb=\"FFFFFFFF\"/><name val=\"Calibri\"/></font><font><b/><sz val=\"11\"/><name \
         val=\"Calibri\"/></font></fonts><fills count=\"3\"><fill><patternFill patternType=\"none\"/></fill><fill>\
         <patternFill patternType=\"gray125\"/></fill><fill><patternFill patternType=\"solid\"><fgColor \
         rgb=\"FF1F5C55\"/></patternFill></fill></fills><borders count=\"1\"><border><left/><right/><top/><bottom/>\
         <diagonal/></border></borders><cellStyleXfs count=\"1\"><xf numFmtId=\"0\" fontId=\"0\" fillId=\"0\" \
         borderId=\"0\"/></cellStyleXfs><cellXfs count=\"6\"><xf numFmtId=\"0\" fontId=\"0\" fillId=\"0\" \
         borderId=\"0\" xfId=\"0\"/>{}{}{}{}{}</cellXfs><cellStyles count=\"1\"><cellStyle name=\"Normal\" xfId=\"0\" builtinId=\"0\"/></cellStyles></styleSheet>",
        xf(0, 1, 2, ""),
        xf(0, 0, 0, ""),
        xf(0, 0, 0, " horizontal=\"right\" readingOrder=\"2\""),
        xf(0, 2, 0, ""),
        xf(10, 2, 0, ""),
    )
}

enum Value {
    Number(f64),
    Words(String),
}

impl Report {
    fn errors(&self) -> String {
        let code = |key: &str, l: &Language| say(key, &[l.code()]);
        let titles = [
            (say("lqa.report.document", &[]), 22),
            (say("lqa.report.number", &[]), 8),
            (say("lqa.report.name", &[]), 24),
            (code("lqa.report.source", &self.source), 45),
            (code("lqa.report.before", &self.language), 45),
            (code("lqa.report.after", &self.language), 45),
            (say("lqa.report.category", &[]), 18),
            (say("lqa.report.severity", &[]), 11),
            (say("lqa.report.note", &[]), 40),
            (say("lqa.report.state", &[]), 12),
            (say("lqa.report.answer", &[]), 30),
            (say("lqa.report.by", &[]), 16),
        ];
        let mut out = format!(
            "<worksheet xmlns=\"{MAIN}\"><sheetPr><pageSetUpPr fitToPage=\"1\"/></sheetPr><sheetViews><sheetView \
             workbookViewId=\"0\"><pane ySplit=\"1\" topLeftCell=\"A2\" activePane=\"bottomLeft\" state=\"frozen\"/>\
             </sheetView></sheetViews><cols>"
        );
        for (n, (_, width)) in (1..).zip(&titles) {
            let _ = write!(
                out,
                "<col min=\"{n}\" max=\"{n}\" width=\"{width}\" customWidth=\"1\"/>"
            );
        }
        out += "</cols><sheetData><row r=\"1\">";
        for (n, (name, _)) in (0_u32..).zip(&titles) {
            cell(&mut out, n, 1, &plain(name), 1);
        }
        out += "</row>";
        let style = |l: &Language| if l.is_rtl() { 3 } else { 2 };
        for (i, l) in self.lines.iter().enumerate() {
            let r = i + 2;
            let _ = write!(out, "<row r=\"{r}\">");
            let pieces = difference(&l.after, &l.before).pieces;
            let e = l.error.as_ref();
            let of = |get: &dyn Fn(&LqaError) -> String| plain(&e.map(get).unwrap_or_default());
            cell(&mut out, 0, r, &plain(&l.document), 2);
            #[expect(
                clippy::cast_precision_loss,
                reason = "a document has not so many segments"
            )]
            number(&mut out, 1, r, l.number as f64, 2);
            let state = e.map_or(State::Corrected, |e| e.state);
            let cells = [
                (plain(&l.name), 2),
                (plain(&l.source.spelled()), style(&self.source)),
                (coloured(&pieces, Part::Gone, GONE), style(&self.language)),
                (coloured(&pieces, Part::New, NEW), style(&self.language)),
                (of(&|e| e.category.clone()), 2),
                (of(&|e| say(e.severity.key(), &[])), 2),
                (of(&|e| e.note.clone()), 2),
                (plain(&say(state.key(), &[])), 2),
                (of(&|e| e.answer.clone()), 2),
                (of(&|e| e.by.clone()), 2),
            ];
            for (n, (pieces, style)) in (2_u32..).zip(&cells) {
                cell(&mut out, n, r, pieces, *style);
            }
            out += "</row>";
        }
        let _ = write!(
            out,
            "</sheetData><autoFilter ref=\"A1:L{}\"/><pageSetup orientation=\"landscape\" fitToHeight=\"0\"/></worksheet>",
            self.lines.len() + 1
        );
        out
    }

    #[allow(clippy::cast_precision_loss)]
    fn summary(&self, language: &str, at: &str) -> String {
        let mut out = format!(
            "<worksheet xmlns=\"{MAIN}\"><cols><col min=\"1\" max=\"1\" width=\"30\" customWidth=\"1\"/><col min=\"2\" \
             max=\"5\" width=\"16\" customWidth=\"1\"/></cols><sheetData>"
        );
        let mut row = 0;
        let mut line = |cells: &[(Value, u8)]| {
            row += 1;
            let _ = write!(out, "<row r=\"{row}\">");
            for (n, (value, style)) in (0_u32..).zip(cells) {
                match value {
                    Value::Number(v) => number(&mut out, n, row, *v, *style),
                    Value::Words(t) => cell(&mut out, n, row, &plain(t), *style),
                }
            }
            out += "</row>";
        };
        let s = &self.score;
        let head = |key: &str| (Value::Words(say(key, &[])), 4);
        line(&[
            head("lqa.report.project"),
            (Value::Words(self.project.clone()), 2),
        ]);
        if !self.client.is_empty() {
            line(&[
                head("lqa.report.client"),
                (Value::Words(self.client.clone()), 2),
            ]);
        }
        line(&[
            head("lqa.report.language"),
            (Value::Words(language.to_owned()), 2),
        ]);
        line(&[head("lqa.report.date"), (Value::Words(at.to_owned()), 2)]);
        line(&[]);
        let passed = if s.passed {
            "lqa.report.passed"
        } else {
            "lqa.report.failed"
        };
        line(&[
            head("lqa.report.score"),
            (Value::Number(s.score), 5),
            (Value::Words(say(passed, &[])), 4),
        ]);
        line(&[head("lqa.report.pass"), (Value::Number(self.lqa.pass), 5)]);
        line(&[head("lqa.report.words"), (Value::Number(s.words as f64), 2)]);
        line(&[head("lqa.report.points"), (Value::Number(s.points), 2)]);
        for (key, n) in [
            ("lqa.report.errors", s.errors),
            ("lqa.report.open", s.open),
            ("lqa.report.rejected", s.rejected),
        ] {
            line(&[head(key), (Value::Number(n as f64), 2)]);
        }
        line(&[]);
        let mut titles = vec![(Value::Words(say("lqa.report.category", &[])), 1)];
        titles.extend(super::Severity::ALL.map(|s| (Value::Words(say(s.key(), &[])), 1)));
        line(&titles);
        for (name, counts) in &s.kinds {
            let mut cells = vec![(Value::Words(name.clone()), 2)];
            cells.extend(counts.map(|n| (Value::Number(n as f64), 2)));
            line(&cells);
        }
        out + "</sheetData></worksheet>"
    }

    /// The report as an Excel file. The caller knows how languages and dates are written.
    ///
    /// # Errors
    /// When the file cannot be made.
    pub fn excel(&self, language: &str, at: &str) -> Result<Vec<u8>> {
        let relations = "http://schemas.openxmlformats.org/package/2006/relationships";
        let types = "application/vnd.openxmlformats-officedocument.spreadsheetml";
        let sheet = |n: u8| {
            format!(
                "<Override PartName=\"/xl/worksheets/sheet{n}.xml\" ContentType=\"{types}.worksheet+xml\"/>"
            )
        };
        let last = self.lines.len() + 1;
        let names = [say("lqa.report.sheet", &[]), say("lqa.report.summary", &[])];
        let names = names.map(|n| escaped(&n));
        let parts = [
            (
                "[Content_Types].xml",
                format!(
                    "<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\"><Default \
                     Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/>\
                     <Default Extension=\"xml\" ContentType=\"application/xml\"/><Override \
                     PartName=\"/xl/workbook.xml\" ContentType=\"{types}.sheet.main+xml\"/><Override \
                     PartName=\"/xl/styles.xml\" ContentType=\"{types}.styles+xml\"/>{}{}</Types>",
                    sheet(1),
                    sheet(2)
                ),
            ),
            (
                "_rels/.rels",
                format!(
                    "<Relationships xmlns=\"{relations}\"><Relationship Id=\"rId1\" \
                     Type=\"{RELATIONS}/officeDocument\" Target=\"xl/workbook.xml\"/></Relationships>"
                ),
            ),
            (
                "xl/workbook.xml",
                format!(
                    "<workbook xmlns=\"{MAIN}\" xmlns:r=\"{RELATIONS}\"><sheets><sheet name=\"{0}\" sheetId=\"1\" \
                     r:id=\"rId1\"/><sheet name=\"{1}\" sheetId=\"2\" r:id=\"rId2\"/></sheets><definedNames>\
                     <definedName name=\"_xlnm._FilterDatabase\" localSheetId=\"0\" \
                     hidden=\"1\">'{0}'!$A$1:$L${last}</definedName></definedNames></workbook>",
                    names[0], names[1]
                ),
            ),
            (
                "xl/_rels/workbook.xml.rels",
                format!(
                    "<Relationships xmlns=\"{relations}\"><Relationship Id=\"rId1\" Type=\"{RELATIONS}/worksheet\" \
                     Target=\"worksheets/sheet1.xml\"/><Relationship Id=\"rId2\" Type=\"{RELATIONS}/worksheet\" \
                     Target=\"worksheets/sheet2.xml\"/><Relationship Id=\"rId3\" Type=\"{RELATIONS}/styles\" \
                     Target=\"styles.xml\"/></Relationships>"
                ),
            ),
            ("xl/styles.xml", styles()),
            ("xl/worksheets/sheet1.xml", self.errors()),
            ("xl/worksheets/sheet2.xml", self.summary(language, at)),
        ];
        let parts: Vec<(String, String)> = parts
            .into_iter()
            .map(|(name, contents)| (name.to_owned(), START.to_owned() + &contents))
            .collect();
        made_of(&parts)
    }
}
