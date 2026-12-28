// SPDX-License-Identifier: GPL-3.0-or-later
//! Excel, CSV and TSV files in SharePoint and OneDrive, for query sheets, through Microsoft Graph. A link leads to the
//! file.
//!
//! A new query comes in with the whole file, which is refused if somebody has changed it meanwhile. While somebody has
//! the file open, Microsoft takes no other bytes for it; then the row goes in through Excel's own service, which works
//! in the open file. That is there for companies' accounts only.

use std::path::PathBuf;

use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use omegaq_core::{
    Error, Result,
    formats::table::{Cell, Grid, Row, Sheet, column_of, letters},
    queries::{Asked, Cloud, Format, Service, add, cells},
};
use serde_json::{Value, json};

use crate::cloud::{
    Client, File, Keys, Rows, Who, away, bytes_of, encoded, is_table, refused, rows_of,
};

/// Microsoft has no permission for only the files that somebody chooses, but for one that an administrator has to set up
/// file by file.
pub(crate) const SCOPE: &str = "offline_access User.Read Files.ReadWrite.All";

/// So much goes up at once; it has to be a multiple of 320 KiB.
const PIECE: usize = 320 * 1024 * 32;

pub(crate) fn login(client: &Client, what: &str) -> String {
    let of = match client.tenant.as_str() {
        "" => "common",
        tenant => tenant,
    };
    format!("https://login.microsoftonline.com/{of}/oauth2/v2.0/{what}")
}

/// What Microsoft says it is that went wrong. `name` is of the file that it was about.
fn no(code: u16, body: &[u8], name: &str) -> Error {
    let all: Value = serde_json::from_slice(body).unwrap_or_default();
    let said = all["error"]["message"].as_str().unwrap_or_default();
    match code {
        409 | 412 => Error::new("queries.busy", &[&name]),
        _ => refused(Service::Microsoft, code, said, name),
    }
}

/// `Queries!B3:I9`: the first row and column, both from 0, and the last row and column.
fn area(address: &str) -> Option<(u32, u32, u32, u32)> {
    let own = address.rsplit('!').next()?.replace('$', "");
    let place = |t: &str| {
        let at = t.find(|c: char| c.is_ascii_digit())?;
        let row: u32 = t[at..].parse().ok()?;
        Some((row.checked_sub(1)?, column_of(&t[..at])?))
    };
    let (from, to) = own.split_once(':').unwrap_or((&own, &own));
    let ((r1, c1), (r2, c2)) = (place(from)?, place(to)?);
    Some((r1, c1, r2, c2))
}

/// A sheet as Excel's service gives it.
fn sheet_of(name: &str, used: &Value) -> Sheet {
    let mut out = Sheet {
        name: name.to_owned(),
        hidden: false,
        rows: Vec::new(),
    };
    let Some((row, column, ..)) = used["address"].as_str().and_then(area) else {
        return out;
    };
    let empty = Vec::new();
    let rows = |key: &str| used[key].as_array().unwrap_or(&empty);
    let formulas = rows("formulas");
    for (index, (y, values)) in (row..).zip(rows("values").iter().enumerate()) {
        let mut cells = Vec::new();
        for (at, (x, value)) in
            (column..).zip(values.as_array().unwrap_or(&empty).iter().enumerate())
        {
            let text = value.as_str().map(str::to_owned);
            let value = match value {
                Value::String(s) => s.clone(),
                Value::Number(n) => n.to_string().trim_end_matches(".0").to_owned(),
                Value::Bool(b) => b.to_string().to_uppercase(),
                _ => continue,
            };
            let formula = formulas.get(y).and_then(|r| r[x].as_str());
            if value.is_empty() && formula.is_none_or(|f| !f.starts_with('=')) {
                continue;
            }
            cells.push(Cell {
                column: at,
                writable: text.is_some() && formula.is_none_or(|f| !f.starts_with('=')),
                text,
                value: Some(value),
            });
        }
        out.rows.push(Row {
            index,
            hidden: false,
            cells,
        });
    }
    out
}

/// The new cells as a block from one column to another; what is `null` stays as it is.
fn block(rows: &Rows<'_>, from: u32, to: u32) -> Value {
    let all = (rows.first..rows.end).map(|row| {
        let cells = (from..=to).map(|column| {
            let mut own = rows.cells.iter();
            let own = own.rfind(|w| w.row == row && w.column == column);
            own.map_or(Value::Null, |w| match w.text.parse::<f64>() {
                Ok(n) if w.number => json!(n),
                // so Excel takes it for a text, whatever it looks like
                _ => json!(format!("'{}", w.text)),
            })
        });
        Value::Array(cells.collect())
    });
    Value::Array(all.collect())
}

/// Somebody who is signed in.
#[derive(Debug)]
pub struct Microsoft {
    pub(crate) keys: Keys,
    /// Where Microsoft Graph is; a test has it somewhere else.
    pub(crate) graph: String,
}

impl Microsoft {
    pub(crate) fn new(keys: Keys) -> Self {
        Self {
            keys,
            graph: "https://graph.microsoft.com/v1.0".into(),
        }
    }

    fn get(&self, path: &str, more: &[(&str, &str)], name: &str) -> Result<Vec<u8>> {
        let place = format!("{}/{path}", self.graph);
        let agent = &self.keys.agent;
        let (code, body) = self.keys.send(|token| {
            let call = agent.get(&place).header("Authorization", token);
            let call = more.iter().fold(call, |c, (k, v)| c.header(*k, *v));
            call.call()
        })?;
        if (200..300).contains(&code) {
            Ok(body)
        } else {
            Err(no(code, &body, name))
        }
    }

    fn change(
        &self,
        how: How,
        path: &str,
        body: &Value,
        more: &[(&str, &str)],
        name: &str,
    ) -> Result<Value> {
        let place = format!("{}/{path}", self.graph);
        let (agent, body) = (&self.keys.agent, body.to_string());
        let (code, answer) = self.keys.send(|token| {
            let call = match how {
                How::Post => agent.post(&place),
                How::Patch => agent.patch(&place),
            };
            let call = call
                .header("Authorization", token)
                .header("Content-Type", "application/json");
            let call = more.iter().fold(call, |c, (k, v)| c.header(*k, *v));
            call.send(body.as_bytes())
        })?;
        if (200..300).contains(&code) {
            Ok(serde_json::from_slice(&answer).unwrap_or_default())
        } else {
            Err(no(code, &answer, name))
        }
    }

    pub(crate) fn who(&self) -> Result<Who> {
        let all = self.get("me?$select=displayName,mail,userPrincipalName", &[], "")?;
        let all = self.keys.json(&all)?;
        let of = |key: &str| all[key].as_str().map(str::to_owned);
        Ok(Who {
            name: of("displayName").unwrap_or_default(),
            address: of("mail")
                .or_else(|| of("userPrincipalName"))
                .unwrap_or_default(),
        })
    }

    fn file_of(all: &Value) -> Result<File> {
        let of = |v: &Value| v.as_str().unwrap_or_default().to_owned();
        let file = File {
            id: format!(
                "{}/{}",
                of(&all["parentReference"]["driveId"]),
                of(&all["id"])
            ),
            name: of(&all["name"]),
            version: of(&all["eTag"]),
            ..File::default()
        };
        if is_table(&file.name) && all["file"].is_object() {
            Ok(file)
        } else {
            Err(Error::new("cloud.kind", &[&file.name]))
        }
    }

    fn by_link(&self, link: &str) -> Result<File> {
        let code = URL_SAFE_NO_PAD.encode(link);
        let path = format!("shares/u!{code}/driveItem?$select=id,name,eTag,file,parentReference");
        // as if the person had opened the link in the browser
        let all = self.get(&path, &[("Prefer", "redeemSharingLink")], link);
        let all = all.map_err(|e| match e.key {
            "cloud.not_there" | "cloud.forbidden" | "cloud.said" => {
                Error::new("cloud.not_known", &[&Service::Microsoft.name()])
            }
            _ => e,
        })?;
        Self::file_of(&self.keys.json(&all)?)
    }

    pub(crate) fn find(&self, link: &str) -> Result<Cloud> {
        let file = self.by_link(link)?;
        Ok(Cloud {
            service: Service::Microsoft,
            id: file.id,
            name: file.name,
            link: link.to_owned(),
        })
    }

    /// The place of a file.
    fn item(id: &str) -> String {
        let (drive, item) = id.split_once('/').unwrap_or_default();
        format!("drives/{}/items/{}", encoded(drive), encoded(item))
    }

    pub(crate) fn file(&self, cloud: &Cloud) -> Result<File> {
        let path = format!(
            "{}?$select=id,name,eTag,file,parentReference",
            Self::item(&cloud.id)
        );
        match self.get(&path, &[], &cloud.name) {
            Ok(all) => Self::file_of(&self.keys.json(&all)?),
            // whoever has only the link gets at it once the link has been opened
            Err(e)
                if matches!(e.key, "cloud.not_there" | "cloud.forbidden")
                    && !cloud.link.is_empty() =>
            {
                self.by_link(&cloud.link)
                    .map_err(|_| refused(Service::Microsoft, 404, "", &cloud.name))
            }
            Err(e) => Err(e),
        }
    }

    pub(crate) fn read(&self, file: &File) -> Result<(PathBuf, Vec<u8>)> {
        let path = format!("{}/content", Self::item(&file.id));
        Ok((file.as_path(), self.get(&path, &[], &file.name)?))
    }

    pub(crate) fn ask(&self, cloud: &Cloud, format: &Format, new: &[Asked]) -> Result<()> {
        let mut last = Error::new("queries.busy", &[&cloud.name]);
        for _ in 0..5 {
            let file = self.file(cloud)?;
            let (path, bytes) = self.read(&file)?;
            let with = add(&path, &bytes, format, new)?;
            match self.put(&file, &with) {
                Ok(()) => return Ok(()),
                // somebody else has written in it meanwhile: again, with theirs
                Err(e) if e.key == "queries.busy" => last = e,
                Err(e)
                    if e.key == "queries.open" && file.name.to_lowercase().ends_with(".xlsx") =>
                {
                    return self.ask_in_excel(&file, format, new);
                }
                Err(e) => return Err(e),
            }
        }
        Err(last)
    }

    /// Puts other bytes in the place of a file's, if it is still as it was. The old ones stay among its versions.
    fn put(&self, file: &File, bytes: &[u8]) -> Result<()> {
        let begun = self.change(
            How::Post,
            &format!("{}/createUploadSession", Self::item(&file.id)),
            &json!({ "item": { "@microsoft.graph.conflictBehavior": "replace" } }),
            &[("If-Match", &file.version)],
            &file.name,
        )?;
        let to = begun["uploadUrl"].as_str().unwrap_or_default();
        let mut from = 0;
        for piece in bytes.chunks(PIECE) {
            let range = format!("bytes {from}-{}/{}", from + piece.len() - 1, bytes.len());
            // the address is a way in by itself: Microsoft wants nothing else there
            let answer = self
                .keys
                .agent
                .put(to)
                .header("Content-Range", range)
                .send(piece)
                .map_err(|e| away(Service::Microsoft, &e))?;
            let code = answer.status().as_u16();
            let body = bytes_of(Service::Microsoft, answer)?;
            if !(200..300).contains(&code) {
                return Err(no(code, &body, &file.name));
            }
            from += piece.len();
        }
        Ok(())
    }

    /// Writes new queries in a file that somebody has open.
    fn ask_in_excel(&self, file: &File, format: &Format, new: &[Asked]) -> Result<()> {
        let book = format!("{}/workbook", Self::item(&file.id));
        let begun = self.change(
            How::Post,
            &format!("{book}/createSession"),
            &json!({ "persistChanges": true }),
            &[],
            &file.name,
        );
        let begun = begun.map_err(|e| match e.key {
            "cloud.away" | "cloud.again" | "cloud.slow" => e,
            // a person's own OneDrive has no such service: it waits until the file is closed
            _ => Error::new("queries.open", &[&file.name]),
        })?;
        let session = begun["id"].as_str().unwrap_or_default();
        let session = [("Workbook-Session-Id", session)];
        let done = self.in_session(&book, &session, &file.name, format, new);
        self.change(
            How::Post,
            &format!("{book}/closeSession"),
            &json!({}),
            &session,
            &file.name,
        )
        .ok();
        done
    }

    fn in_session(
        &self,
        book: &str,
        session: &[(&str, &str)],
        name: &str,
        format: &Format,
        new: &[Asked],
    ) -> Result<()> {
        let list = |path: &str| -> Result<Vec<Value>> {
            let all = self.keys.json(&self.get(path, session, name)?)?;
            Ok(all["value"].as_array().cloned().unwrap_or_default())
        };
        let id = |v: &Value| encoded(v["id"].as_str().unwrap_or_default());
        let sheets = list(&format!("{book}/worksheets?$select=id,name,visibility"))?;
        let mut grid = Grid::default();
        for s in &sheets {
            let path = format!(
                "{book}/worksheets/{}/usedRange?$select=address,values,formulas",
                id(s)
            );
            let used = self.keys.json(&self.get(&path, session, name)?)?;
            let mut sheet = sheet_of(s["name"].as_str().unwrap_or_default(), &used);
            sheet.hidden = s["visibility"].as_str().is_some_and(|v| v != "Visible");
            grid.sheets.push(sheet);
        }
        let all = cells(&grid, format, new)?;
        for rows in rows_of(&grid, &all)? {
            let sheet = format!("{book}/worksheets/{}", id(&sheets[rows.sheet]));
            let columns = rows.cells.iter().map(|w| w.column);
            let (Some(from), Some(to)) = (columns.clone().min(), columns.max()) else {
                continue;
            };
            // a table of Excel's grows with a row of its own
            if !rows.filled {
                let mut table = None;
                for t in list(&format!("{sheet}/tables?$select=id,name"))? {
                    let path = format!("{sheet}/tables/{}/range?$select=address", id(&t));
                    let range = self.keys.json(&self.get(&path, session, name)?)?;
                    let area = range["address"].as_str().and_then(area);
                    if let Some((_, c1, r2, c2)) = area
                        && r2 + 1 == rows.first
                        && c1 <= from
                        && to <= c2
                    {
                        table = Some((id(&t), c1, c2));
                    }
                }
                if let Some((table, c1, c2)) = table {
                    self.change(
                        How::Post,
                        &format!("{sheet}/tables/{table}/rows"),
                        &json!({ "index": null, "values": block(&rows, c1, c2) }),
                        session,
                        name,
                    )?;
                    continue;
                }
                self.change(
                    How::Post,
                    &format!(
                        "{sheet}/range(address='{}:{}')/insert",
                        rows.first + 1,
                        rows.end
                    ),
                    &json!({ "shift": "Down" }),
                    session,
                    name,
                )?;
            }
            let place = format!(
                "{}{}:{}{}",
                letters(from),
                rows.first + 1,
                letters(to),
                rows.end
            );
            self.change(
                How::Patch,
                &format!("{sheet}/range(address='{place}')"),
                &json!({ "values": block(&rows, from, to) }),
                session,
                name,
            )?;
        }
        Ok(())
    }
}

#[derive(Clone, Copy)]
enum How {
    Post,
    Patch,
}

#[cfg(test)]
#[path = "microsoft_tests.rs"]
mod tests;
