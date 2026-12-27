// SPDX-License-Identifier: GPL-3.0-or-later
//! A review file for Excel: the texts as they are now, without tracked changes and highlights. The keys are in a hidden
//! column.

use std::fmt::Write as _;

use super::{About, Back, Key, Options, Piece, Row, comment_lines, escaped, status};
use crate::{
    Result,
    formats::{package::made_of, sheets, table::letters},
    message::text as say,
};

const MAIN: &str = "http://schemas.openxmlformats.org/spreadsheetml/2006/main";
const RELATIONS: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const START: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n";
/// The most characters that a cell of Excel takes.
const MOST: usize = 32_767;

/// A name that Excel accepts for a sheet.
fn sheet_name(document: &str) -> String {
    let name = document.rsplit(['/', '\\']).next().unwrap_or_default();
    let name: String = name
        .chars()
        .map(|c| if "[]:*?/\\'".contains(c) { '_' } else { c })
        .take(31)
        .collect();
    if name.trim().is_empty() {
        "OmegaQ".to_owned()
    } else {
        name
    }
}

/// The styles: 0 plain, 1 a title, 2 text, 3 text that can be changed, and 4 and 5 the same from right to left.
fn styles() -> String {
    let cell = |more: &str, locked: bool| {
        let locked = if locked {
            ""
        } else {
            "<protection locked=\"0\"/>"
        };
        format!(
            "<xf numFmtId=\"49\" fontId=\"0\" fillId=\"0\" borderId=\"0\" xfId=\"0\" applyNumberFormat=\"1\" \
             applyAlignment=\"1\" applyProtection=\"1\"><alignment vertical=\"top\" wrapText=\"1\"{more}/>{locked}</xf>"
        )
    };
    let rtl = " horizontal=\"right\" readingOrder=\"2\"";
    format!(
        "<styleSheet xmlns=\"{MAIN}\"><fonts count=\"2\"><font><sz val=\"11\"/><name val=\"Calibri\"/></font><font>\
         <b/><sz val=\"11\"/><name val=\"Calibri\"/></font></fonts><fills count=\"2\"><fill><patternFill \
         patternType=\"none\"/></fill><fill><patternFill patternType=\"gray125\"/></fill></fills><borders count=\"1\">\
         <border><left/><right/><top/><bottom/><diagonal/></border></borders><cellStyleXfs count=\"1\"><xf \
         numFmtId=\"0\" fontId=\"0\" fillId=\"0\" borderId=\"0\"/></cellStyleXfs><cellXfs count=\"6\"><xf \
         numFmtId=\"0\" fontId=\"0\" fillId=\"0\" borderId=\"0\" xfId=\"0\"/><xf numFmtId=\"0\" fontId=\"1\" \
         fillId=\"0\" borderId=\"0\" xfId=\"0\" applyFont=\"1\"/>{}{}{}{}</cellXfs></styleSheet>",
        cell("", true),
        cell("", false),
        cell(rtl, true),
        cell(rtl, false),
    )
}

fn cell(out: &mut String, column: u32, row: usize, text: &str, style: u8) {
    let text: String = text.chars().take(MOST).collect();
    let (name, text) = (letters(column), escaped(&text));
    if text.is_empty() {
        let _ = write!(out, "<c r=\"{name}{row}\" s=\"{style}\"/>");
    } else {
        let _ = write!(
            out,
            "<c r=\"{name}{row}\" s=\"{style}\" t=\"inlineStr\"><is><t xml:space=\"preserve\">{text}</t></is></c>"
        );
    }
}

pub(super) fn write(rows: &[Row], about: &About, options: Options) -> Result<Vec<u8>> {
    let title = |key: &str, l: &crate::Language| say(key, &[l.code()]);
    let mut titles = vec![
        ("OmegaQ".to_owned(), 5),
        ("#".to_owned(), 6),
        (title("review.source", &about.source), 60),
        (title("review.target", &about.target), 60),
        (say("review.comment", &[]), 30),
        (say("review.status", &[]), 18),
    ];
    if options.names {
        titles.insert(2, (say("review.name", &[]), 20));
    }
    let mut sheet = format!(
        "<worksheet xmlns=\"{MAIN}\"><sheetPr><pageSetUpPr fitToPage=\"1\"/></sheetPr><sheetViews><sheetView workbookViewId=\"0\"><pane ySplit=\"1\" \
         topLeftCell=\"A2\" activePane=\"bottomLeft\" state=\"frozen\"/></sheetView></sheetViews><cols>"
    );
    for (n, (_, width)) in titles.iter().enumerate() {
        let hidden = if n == 0 { " hidden=\"1\"" } else { "" };
        let n = n + 1;
        let _ = write!(
            sheet,
            "<col min=\"{n}\" max=\"{n}\" width=\"{width}\" customWidth=\"1\"{hidden}/>"
        );
    }
    sheet += "</cols><sheetData><row r=\"1\">";
    for (n, (name, _)) in (0_u32..).zip(&titles) {
        cell(&mut sheet, n, 1, name, 1);
    }
    sheet += "</row>";
    for (i, row) in rows.iter().enumerate() {
        let r = i + 2;
        let _ = write!(sheet, "<row r=\"{r}\">");
        let open = u8::from(!row.locked);
        let rtl = |l: &crate::Language| if l.is_rtl() { 2 } else { 0 };
        let mut cells = vec![
            (row.key.written(), 0),
            (row.number.to_string(), 2),
            (row.source.spelled(), 2 + rtl(&about.source)),
            (row.target.text().spelled(), 2 + open + rtl(&about.target)),
            (comment_lines(row), 3),
            (status(row), 2),
        ];
        if options.names {
            cells.insert(2, (row.name.clone(), 2));
        }
        for (n, (text, style)) in (0_u32..).zip(&cells) {
            cell(&mut sheet, n, r, text, *style);
        }
        sheet += "</row>";
    }
    sheet += "</sheetData>";
    if options.protect {
        sheet += "<sheetProtection sheet=\"1\" objects=\"1\" scenarios=\"1\" formatColumns=\"0\" formatRows=\"0\" \
                  autoFilter=\"0\" sort=\"0\"/>";
    }
    sheet += "<pageSetup orientation=\"landscape\" fitToHeight=\"0\"/></worksheet>";
    let relations = "http://schemas.openxmlformats.org/package/2006/relationships";
    let types = "application/vnd.openxmlformats-officedocument.spreadsheetml";
    let parts = [
        (
            "[Content_Types].xml",
            format!(
                "<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\"><Default \
                 Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/><Default \
                 Extension=\"xml\" ContentType=\"application/xml\"/><Override PartName=\"/xl/workbook.xml\" \
                 ContentType=\"{types}.sheet.main+xml\"/><Override PartName=\"/xl/styles.xml\" \
                 ContentType=\"{types}.styles+xml\"/><Override PartName=\"/xl/worksheets/sheet1.xml\" \
                 ContentType=\"{types}.worksheet+xml\"/></Types>"
            ),
        ),
        (
            "_rels/.rels",
            format!(
                "<Relationships xmlns=\"{relations}\"><Relationship Id=\"rId1\" Type=\"{RELATIONS}/officeDocument\" \
                 Target=\"xl/workbook.xml\"/></Relationships>"
            ),
        ),
        (
            "xl/workbook.xml",
            format!(
                "<workbook xmlns=\"{MAIN}\" xmlns:r=\"{RELATIONS}\"><sheets><sheet name=\"{}\" sheetId=\"1\" \
                 r:id=\"rId1\"/></sheets></workbook>",
                escaped(&sheet_name(&about.document))
            ),
        ),
        (
            "xl/_rels/workbook.xml.rels",
            format!(
                "<Relationships xmlns=\"{relations}\"><Relationship Id=\"rId1\" Type=\"{RELATIONS}/worksheet\" \
                 Target=\"worksheets/sheet1.xml\"/><Relationship Id=\"rId2\" Type=\"{RELATIONS}/styles\" \
                 Target=\"styles.xml\"/></Relationships>"
            ),
        ),
        ("xl/styles.xml", styles()),
        ("xl/worksheets/sheet1.xml", sheet),
    ];
    let parts: Vec<(String, String)> = parts
        .into_iter()
        .map(|(name, contents)| (name.to_owned(), START.to_owned() + &contents))
        .collect();
    made_of(&parts)
}

pub(super) fn read(bytes: &[u8]) -> Result<Vec<Back>> {
    let grid = sheets::grid(bytes)?;
    let mut out = Vec::new();
    for sheet in &grid.sheets {
        let mut columns = None;
        for row in &sheet.rows {
            let value = |c: &crate::formats::table::Cell| c.value.clone().unwrap_or_default();
            let title = |key: &str| {
                let name = say(key, &["\u{1}"]);
                let start = name.split('\u{1}').next().unwrap_or_default().to_owned();
                let found = row.cells.iter().find(|c| value(c).starts_with(&start));
                found.map(|c| c.column)
            };
            let Some((target, comment)) = columns else {
                if let Some(target) = title("review.target") {
                    columns = Some((target, title("review.comment")));
                }
                continue;
            };
            let Some(key) = row.cells.iter().find_map(|c| Key::read(&value(c))) else {
                continue;
            };
            let at = |column: u32| {
                let cell = row.cells.iter().find(|c| c.column == column);
                cell.map(value).unwrap_or_default().replace("\r\n", "\n")
            };
            // each line that is not one of those that went out is a comment; who wrote it nobody knows
            let comments = comment.map(at).unwrap_or_default();
            let comments = comments.lines().map(str::trim).filter(|l| !l.is_empty());
            let text = at(target);
            out.push(Back {
                key,
                pieces: if text.is_empty() {
                    Vec::new()
                } else {
                    vec![Piece {
                        text,
                        ..Piece::default()
                    }]
                },
                comments: comments.map(|l| (String::new(), 0, l.to_owned())).collect(),
                level: None,
                has_marks: false,
            });
        }
    }
    Ok(out)
}
