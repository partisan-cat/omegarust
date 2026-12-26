// SPDX-License-Identifier: GPL-3.0-or-later
//! What was found, as a table for a spreadsheet.

use super::{Finding, Item, Severity};
use crate::{files::csv_cell, message::text};

/// A CSV with a line for each finding. `documents` are the names by the findings' numbers.
#[must_use]
pub fn report(findings: &[(&Finding, bool)], items: &[Item], documents: &[String]) -> String {
    let heads = [
        "qa.report.document",
        "qa.report.segment",
        "qa.report.severity",
        "qa.report.check",
        "qa.report.message",
        "qa.report.source",
        "qa.report.translation",
        "qa.report.ignored",
    ];
    // Excel takes a CSV for UTF-8 only if it says so
    let mut out = String::from("\u{FEFF}");
    out += &heads.map(|h| csv_cell(&text(h, &[]))).join(",");
    out += "\r\n";
    let of: std::collections::HashMap<_, _> = items.iter().map(|i| (i.segment, i)).collect();
    for (f, ignored) in findings {
        let severity = match f.severity {
            Severity::Error => "qa.severity.error",
            Severity::Warning => "qa.severity.warning",
        };
        let item = of.get(&f.segment);
        let target = item.and_then(|i| i.target.as_ref());
        let cells = [
            documents.get(f.document).cloned().unwrap_or_default(),
            (f.row + 1).to_string(),
            text(severity, &[]),
            f.label(),
            f.message.clone(),
            item.map(|i| i.source.spelled()).unwrap_or_default(),
            target.map(crate::Text::spelled).unwrap_or_default(),
            if *ignored {
                text("qa.report.yes", &[])
            } else {
                String::new()
            },
        ];
        out += &cells.map(|c| csv_cell(&c)).join(",");
        out += "\r\n";
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::qa::Check;

    #[test]
    fn a_line_for_each() {
        let item = Item {
            segment: 7,
            source: "=a, \"b\"".into(),
            ..Item::default()
        };
        let finding = Finding {
            segment: 7,
            document: 0,
            row: 2,
            check: Check::Empty,
            severity: Severity::Error,
            message: "Not translated".into(),
            detail: String::new(),
        };
        let csv = report(&[(&finding, true)], &[item], &["a.po".into()]);
        let line = csv.lines().nth(1).unwrap();
        assert_eq!(
            line,
            "a.po,3,Error,No translation,Not translated,\"'=a, \"\"b\"\"\",,yes"
        );
    }
}
