// SPDX-License-Identifier: GPL-3.0-or-later
//! How a file is read: which column or field is what. `omegaq look` shows it, and `omegaq import` can be told
//! otherwise.

use std::{path::Path, process::ExitCode};

use omegaq_core::{
    Language,
    formats::{
        Format, Options,
        fields::{Fields, Role as FieldRole},
        read_file,
        table::{Column, Role, SheetColumns, Table, column_of, letters},
    },
};

use crate::{
    args::Args,
    commands::{Done, Failure, fail, say},
    text,
};

/// What `omegaq import` was told about reading its files.
pub struct Reading {
    encoding: Option<String>,
    each_line: bool,
    document: bool,
    table: bool,
    columns: Option<String>,
    headings: bool,
    record: Option<String>,
    fields: Option<String>,
}

impl Reading {
    pub fn new(args: &mut Args) -> Result<Self, Failure> {
        let out = Self {
            encoding: args.value("encoding"),
            each_line: args.flag("lines"),
            document: args.flag("as-document"),
            table: args.flag("as-table"),
            columns: args.value("columns"),
            headings: !args.flag("no-headings"),
            record: args.value("record"),
            fields: args.value("fields"),
        };
        if out.document && (out.table || out.columns.is_some()) {
            return fail("read.both", &[]);
        }
        Ok(out)
    }

    /// The options for one file.
    pub fn options(
        &self,
        path: &Path,
        bytes: &[u8],
        mut options: Options,
        source: &Language,
        targets: &[Language],
    ) -> Result<Options, Failure> {
        let Some(format) = Format::of(path, bytes) else {
            // that is said when it goes in
            return Ok(options);
        };
        options.encoding.clone_from(&self.encoding);
        options.each_line = self.each_line;
        options.whole_file = self.document;
        if matches!(format, Format::Excel | Format::Csv) {
            if let Some(columns) = &self.columns {
                options.table = Some(self.columns(columns, format, bytes, &options)?);
            } else if self.table {
                options.table = Some(format.table(bytes, &options, source, targets)?);
            }
        }
        if matches!(format, Format::Json | Format::Xml)
            && (self.record.is_some() || self.fields.is_some())
        {
            let record = match &self.record {
                // each field on its own
                Some(r) if r == "none" => None,
                Some(r) => Some(r.clone()),
                None => format
                    .settled(bytes, &options, source, targets)?
                    .fields
                    .and_then(|f| f.record),
            };
            let mut fields = format.fields_for(bytes, record.as_deref())?;
            if let Some(told) = &self.fields {
                fields = told_fields(told, fields)?;
            }
            options.fields = Some(fields);
        }
        Ok(options)
    }

    /// `A=id,B=source,C=es-AR`, or for each sheet: `Texts: A=source,B=es; Old: none`.
    fn columns(
        &self,
        told: &str,
        format: Format,
        bytes: &[u8],
        options: &Options,
    ) -> Result<Table, Failure> {
        let grid = format.grid(bytes, options)?;
        let mut out = Table::default();
        let one = |text: &str| -> Result<Option<Vec<Column>>, Failure> {
            if text.trim() == "none" {
                return Ok(None);
            }
            text.split(',')
                .map(column)
                .collect::<Result<_, _>>()
                .map(Some)
        };
        let by_sheet: Vec<(Option<&str>, &str)> = told
            .split(';')
            .filter(|p| !p.trim().is_empty())
            .map(|p| match p.rsplit_once(':') {
                Some((sheet, columns)) => (Some(sheet.trim()), columns),
                None => (None, p),
            })
            .collect();
        for (name, _) in &by_sheet {
            if let Some(name) = name
                && !grid.sheets.iter().any(|s| s.name == *name)
            {
                let all: Vec<&str> = grid.sheets.iter().map(|s| s.name.as_str()).collect();
                return fail("read.sheet", &[name, &all.join(", ")]);
            }
        }
        for sheet in &grid.sheets {
            let mut of = by_sheet
                .iter()
                .filter(|(n, _)| n.is_none_or(|n| n == sheet.name));
            let Some((name, text)) = of.next() else {
                continue;
            };
            // a hidden sheet only if it is named
            if name.is_none() && sheet.hidden {
                continue;
            }
            let columns = one(text)?;
            out.sheets.push(SheetColumns {
                name: sheet.name.clone(),
                translate: columns.is_some(),
                first_row: self.headings,
                columns: columns.unwrap_or_default(),
            });
        }
        Ok(out)
    }
}

/// `C=es-AR`
fn column(told: &str) -> Result<Column, Failure> {
    let wrong = || Failure(text("read.column", &[&told.trim()]));
    let (at, what) = told.split_once('=').ok_or_else(wrong)?;
    let index = column_of(at).ok_or_else(wrong)?;
    let what = what.trim();
    let role = Role::ALL.into_iter().find(|r| r.name() == what);
    Ok(match role {
        Some(role) => Column {
            index,
            role,
            language: String::new(),
        },
        None => Column {
            index,
            role: Role::Target,
            language: what.parse::<Language>().map_err(|_| wrong())?.to_string(),
        },
    })
}

const FIELD_ROLES: [(&str, FieldRole); 7] = [
    ("translate", FieldRole::Translate),
    ("id", FieldRole::Id),
    ("comment", FieldRole::Comment),
    ("maxlength", FieldRole::MaxLength),
    ("maxwidth", FieldRole::MaxWidth),
    ("style", FieldRole::Style),
    ("ignore", FieldRole::Ignore),
];

/// `text=translate,id=id`: those not named are ignored.
fn told_fields(told: &str, guessed: Fields) -> Result<Fields, Failure> {
    let mut roles = Vec::new();
    for part in told.split(',') {
        let role = part.rsplit_once('=').and_then(|(path, what)| {
            let role = FIELD_ROLES.iter().find(|(n, _)| *n == what.trim())?.1;
            Some((path.trim().to_owned(), role))
        });
        let (path, role) = role.ok_or_else(|| Failure(text("read.field", &[&part.trim()])))?;
        if !guessed.roles.iter().any(|(p, _)| *p == path) {
            let all: Vec<&str> = guessed.roles.iter().map(|(p, _)| p.as_str()).collect();
            return fail("read.no_field", &[&path, &all.join(", ")]);
        }
        roles.push((path, role));
    }
    Ok(Fields { roles, ..guessed })
}

/// A cell or a field, not longer than a line takes.
fn short(s: &str) -> String {
    let line = s.trim().replace(['\n', '\r', '\t'], " ");
    let mut out: String = line.chars().take(48).collect();
    if out.len() < line.len() {
        out.push('…');
    }
    out
}

/// Shows how a file would be read.
pub fn look(args: &mut Args) -> Done {
    let source: Language = args.value("from").unwrap_or_else(|| "en".into()).parse()?;
    let to = args.value("to").unwrap_or_default();
    let targets = to
        .split(',')
        .filter(|c| !c.trim().is_empty())
        .map(str::parse)
        .collect::<Result<Vec<Language>, _>>()?;
    let reading = Reading::new(args)?;
    args.end()?;
    let path = args.path("FILE")?;
    let bytes = read_file(&path)?;
    let Some(format) = Format::of(&path, &bytes) else {
        return fail("read.unknown", &[&path.display()]);
    };
    let options = reading.options(&path, &bytes, Options::default(), &source, &targets)?;
    let options = format.settled(&bytes, &options, &source, &targets)?;
    let contents = format.read(&bytes, &options)?;
    say(&text(
        "look.head",
        &[&path.display(), &format.name(), &contents.units.len()],
    ));
    if let Some(e) = &options.encoding {
        say(&text("look.encoding", &[e]));
    }
    if let Some(list) = format.fields(&bytes, &options)? {
        say(&text(
            "look.record",
            &[
                &list.record.as_deref().unwrap_or("none"),
                &list.records.join("  "),
            ],
        ));
        for f in &list.fields {
            let role = FIELD_ROLES
                .iter()
                .find(|(_, r)| *r == f.role)
                .map_or("", |(n, _)| n);
            say(&format!(
                "  {:<28} {role:<10} {:>6}  {}",
                f.path,
                f.count,
                short(&f.example)
            ));
        }
        for f in &list.left_out {
            say(&text(
                "look.left_out",
                &[&f.path, &f.count, &short(&f.example)],
            ));
        }
    }
    if matches!(format, Format::Excel | Format::Csv) {
        match &options.table {
            None => say(&text("look.document", &[])),
            Some(table) => {
                let grid = format.grid(&bytes, &options)?;
                for sheet in &grid.sheets {
                    let how = table.sheets.iter().find(|s| s.name == sheet.name);
                    let used = how.is_some_and(|h| h.translate);
                    say(&text(
                        if used { "look.sheet" } else { "look.sheet.not" },
                        &[&sheet.name],
                    ));
                    let rows = sheet.first_rows(3);
                    for column in 0..sheet.width() {
                        let of = how.and_then(|h| h.columns.iter().find(|c| c.index == column));
                        let role = of.map_or("ignore", |c| c.role.name());
                        let language = of.map(|c| c.language.as_str()).filter(|l| !l.is_empty());
                        let at = usize::try_from(column).unwrap_or_default();
                        let cells: Vec<String> = rows
                            .iter()
                            .filter_map(|r| r.get(at))
                            .map(|c| short(c))
                            .collect();
                        say(&format!(
                            "  {:<4} {:<10} {}",
                            letters(column),
                            language.unwrap_or(role),
                            cells.join(" | ")
                        ));
                    }
                }
            }
        }
    }
    for u in contents.units.iter().take(5) {
        say(&format!("- {}  {}", u.id, short(&u.source.spelled())));
    }
    Ok(ExitCode::SUCCESS)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_told() {
        let c = column(" C = es_ar").unwrap();
        assert_eq!(
            (c.index, c.role, c.language.as_str()),
            (2, Role::Target, "es-AR")
        );
        assert_eq!(column("A=id").unwrap().role, Role::Id);
        for wrong in ["A", "1=id", "A=what is it", "=id"] {
            assert!(column(wrong).is_err(), "{wrong}");
        }
        let guessed = Fields {
            record: Some("/a".into()),
            roles: vec![
                ("t".into(), FieldRole::Ignore),
                ("k=".into(), FieldRole::Id),
            ],
        };
        let f = told_fields("t=translate, k==id", guessed.clone()).unwrap();
        assert_eq!(f.role("t"), FieldRole::Translate);
        assert_eq!(f.role("k="), FieldRole::Id);
        assert!(
            told_fields("x=id", guessed.clone()).is_err() && told_fields("t", guessed).is_err()
        );
    }
}
