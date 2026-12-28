// SPDX-License-Identifier: GPL-3.0-or-later
//! Google Drive and Google Sheets, for query sheets. The person chooses the file on Google's own page, which gives
//! access to that file alone (`drive.file`).
//!
//! What is asked of Google is what OmegaQ for Java asks (`GoogleSheetsHttp`).

use std::{path::PathBuf, sync::Mutex};

use omegaq_core::{
    Error, Result,
    formats::table::{Grid, Write},
    queries::{Asked, Cloud, Format, Service, add, cells, read_with_pictures},
};
use serde_json::{Value, json};

use crate::cloud::{File, Keys, Who, encoded, is_table, refused, rows_of};

/// Only the files that a person chooses for OmegaQ. Google wants no review of a program that asks for no more.
pub(crate) const SCOPE: &str = "https://www.googleapis.com/auth/drive.file";
const SHEET: &str = "application/vnd.google-apps.spreadsheet";
const EXCEL: &str = "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet";
const CSV: &str = "text/csv";
const TSV: &str = "text/tab-separated-values";
/// What can be chosen.
pub(crate) const KINDS: [&str; 4] = [SHEET, EXCEL, CSV, TSV];

/// Where Google is; a test has it somewhere else.
#[derive(Clone, Debug)]
pub(crate) struct Places {
    pub drive: String,
    pub upload: String,
    pub sheets: String,
}

impl Default for Places {
    fn default() -> Self {
        Self {
            drive: "https://www.googleapis.com/drive/v3".into(),
            upload: "https://www.googleapis.com/upload/drive/v3".into(),
            sheets: "https://sheets.googleapis.com/v4/spreadsheets".into(),
        }
    }
}

/// A tab of a Google Sheet.
struct Tab {
    id: i64,
    title: String,
    rows: u32,
}

fn is_sheet(file: &File) -> bool {
    file.mime == SHEET
}

/// With an ending that says what it is, since a file there need not have one.
fn as_path(file: &File) -> PathBuf {
    if !is_sheet(file) && is_table(&file.name) {
        return file.as_path();
    }
    let ending = match file.mime.as_str() {
        CSV => ".csv",
        TSV => ".tsv",
        _ => ".xlsx",
    };
    PathBuf::from(format!("{}{ending}", file.name))
}

/// What Google says it is that went wrong, in words that help. `name` is of the file that it was about.
fn no(code: u16, body: &[u8], name: &str) -> Error {
    let all: Value = serde_json::from_slice(body).unwrap_or_default();
    let error = &all["error"];
    let said = error["message"].as_str().unwrap_or_default();
    let has = |word: &str| error.to_string().contains(word);
    let of = Service::Google;
    match code {
        403 if has("SERVICE_DISABLED") || has("accessNotConfigured") => {
            // "Google Sheets API has not been used in project 123 before or it is disabled. ..."
            let which = said.split(" has not been used").next().unwrap_or_default();
            let which = if which.len() < 40 { which } else { "Google" };
            Error::new("google.off", &[&which])
        }
        403 if has("exportSizeLimitExceeded") => Error::new("google.large", &[&name]),
        403 if has("ateLimitExceeded") => refused(of, 429, said, name),
        // the sign-in is there, but not for this file
        403 if has("appNotAuthorizedToFile") => refused(of, 404, said, name),
        _ => refused(of, code, said, name),
    }
}

/// Somebody who is signed in.
#[derive(Debug)]
pub struct Google {
    pub(crate) keys: Keys,
    pub(crate) places: Places,
}

impl Google {
    pub(crate) fn new(keys: Keys) -> Self {
        Self {
            keys,
            places: Places::default(),
        }
    }

    fn checked(&self, answer: Result<(u16, Vec<u8>)>, name: &str) -> Result<Vec<u8>> {
        let (code, body) = answer?;
        if (200..300).contains(&code) {
            Ok(body)
        } else {
            Err(no(code, &body, name))
        }
    }

    fn get(&self, address: &str, name: &str) -> Result<Vec<u8>> {
        let agent = &self.keys.agent;
        let answer = self
            .keys
            .send(|token| agent.get(address).header("Authorization", token).call());
        self.checked(answer, name)
    }

    fn get_json(&self, address: &str, name: &str) -> Result<Value> {
        self.keys.json(&self.get(address, name)?)
    }

    pub(crate) fn who(&self) -> Result<Who> {
        let place = format!(
            "{}/about?fields=user(displayName,emailAddress)",
            self.places.drive
        );
        let all = self.get_json(&place, "")?;
        let of = |key: &str| all["user"][key].as_str().unwrap_or_default().to_owned();
        Ok(Who {
            name: of("displayName"),
            address: of("emailAddress"),
        })
    }

    pub(crate) fn file(&self, cloud: &Cloud) -> Result<File> {
        let place = format!(
            "{}/files/{}?fields=name,mimeType,version,trashed&supportsAllDrives=true",
            self.places.drive,
            encoded(&cloud.id)
        );
        let all = self.get_json(&place, &cloud.name)?;
        let of = |key: &str| all[key].as_str().unwrap_or_default().to_owned();
        let file = File {
            id: cloud.id.clone(),
            name: of("name"),
            version: of("version"),
            mime: of("mimeType"),
            only_link: None,
        };
        if all["trashed"].as_bool() == Some(true) {
            return Err(refused(Service::Google, 404, "", &file.name));
        }
        // CSV files are called in many ways
        let known = KINDS.contains(&file.mime.as_str())
            || file.mime.contains("ms-excel")
            || is_table(&file.name)
                && (file.mime.starts_with("text/") || file.mime == "application/octet-stream");
        if !known {
            return Err(Error::new("cloud.kind", &[&file.name]));
        }
        Ok(file)
    }

    /// A Google Sheet comes as an Excel file.
    pub(crate) fn read(&self, file: &File) -> Result<(PathBuf, Vec<u8>)> {
        let base = format!("{}/files/{}", self.places.drive, encoded(&file.id));
        let place = if is_sheet(file) {
            format!("{base}/export?mimeType={}", encoded(EXCEL))
        } else {
            format!("{base}?alt=media&supportsAllDrives=true")
        };
        Ok((as_path(file), self.get(&place, &file.name)?))
    }

    pub(crate) fn ask(&self, cloud: &Cloud, format: &Format, new: &[Asked]) -> Result<()> {
        for _ in 0..5 {
            let file = self.file(cloud)?;
            let (path, bytes) = self.read(&file)?;
            let body = if is_sheet(&file) {
                let (grid, _) = read_with_pictures(&path, &bytes)?;
                let all = cells(&grid, format, new)?;
                let tabs = self.tabs(&file)?;
                let body = json!({ "requests": requests(&grid, &tabs, &all)? });
                body.to_string().into_bytes()
            } else {
                add(&path, &bytes, format, new)?
            };
            // somebody else has written in it meanwhile: again, with theirs
            if self.file(cloud)?.version != file.version {
                continue;
            }
            return if is_sheet(&file) {
                self.change_sheet(&file, &body)
            } else {
                self.put(&file, &body)
            };
        }
        Err(Error::new("queries.busy", &[&cloud.name]))
    }

    fn tabs(&self, file: &File) -> Result<Vec<Tab>> {
        let place = format!(
            "{}/{}?fields=sheets.properties(sheetId,title,index,sheetType,gridProperties.rowCount)",
            self.places.sheets,
            encoded(&file.id)
        );
        let all = self.get_json(&place, &file.name)?;
        let all = all["sheets"].as_array().cloned().unwrap_or_default();
        let all = all.iter().map(|s| &s["properties"]);
        // one with only a chart has no cells
        let all = all.filter(|p| p["sheetType"].as_str().is_none_or(|t| t == "GRID"));
        Ok(all
            .map(|p| Tab {
                id: p["sheetId"].as_i64().unwrap_or_default(),
                title: p["title"].as_str().unwrap_or_default().to_owned(),
                rows: p["gridProperties"]["rowCount"]
                    .as_u64()
                    .and_then(|n| u32::try_from(n).ok())
                    .unwrap_or_default(),
            })
            .collect())
    }

    /// All of the changes, or none.
    fn change_sheet(&self, file: &File, body: &[u8]) -> Result<()> {
        let place = format!("{}/{}:batchUpdate", self.places.sheets, encoded(&file.id));
        let agent = &self.keys.agent;
        let answer = self.keys.send(|token| {
            agent
                .post(&place)
                .header("Authorization", token)
                .header("Content-Type", "application/json")
                .send(body)
        });
        self.checked(answer, &file.name).map(drop)
    }

    /// Puts other bytes in the place of a file's. Google keeps the old ones among its versions.
    fn put(&self, file: &File, bytes: &[u8]) -> Result<()> {
        let place = format!(
            "{}/files/{}?uploadType=resumable&supportsAllDrives=true",
            self.places.upload,
            encoded(&file.id)
        );
        let agent = &self.keys.agent;
        let to = Mutex::new(String::new());
        let answer = self.keys.send(|token| {
            let answer = agent
                .patch(&place)
                .header("Authorization", token)
                .header("X-Upload-Content-Type", &file.mime)
                .send_empty()?;
            let there = answer.headers().get("Location");
            if let (Some(there), Ok(mut to)) = (there.and_then(|l| l.to_str().ok()), to.lock()) {
                there.clone_into(&mut to);
            }
            Ok(answer)
        });
        self.checked(answer, &file.name)?;
        let to = to.into_inner().unwrap_or_default();
        let answer = self.keys.send(|token| {
            agent
                .put(&to)
                .header("Authorization", token)
                .header("Content-Type", &file.mime)
                .send(bytes)
        });
        self.checked(answer, &file.name).map(drop)
    }
}

/// What a Google Sheet is asked to do for new cells. The rows are put in as new ones, so that nobody who writes at the
/// same moment loses anything; only where a row is prefilled (a formula, a tick box) it is written in that.
fn requests(grid: &Grid, tabs: &[Tab], all: &[Write]) -> Result<Vec<Value>> {
    let mut out = Vec::new();
    for rows in rows_of(grid, all)? {
        // in an Excel file the name of a tab is cut after 31 characters, so its place counts
        let tab = if tabs.len() == grid.sheets.len() {
            tabs.get(rows.sheet)
        } else {
            tabs.iter().find(|t| t.title == rows.name)
        };
        let tab = tab.ok_or_else(|| Error::new("queries.no_columns", &[]))?;
        let (first, end) = (rows.first, rows.end);
        if !rows.filled && first < tab.rows {
            // below the headings alone they look like the row that was there, and not like the headings
            let like = first > 0 && rows.cells.iter().any(|w| w.like.is_some());
            out.push(json!({ "insertDimension": {
                "range": { "sheetId": tab.id, "dimension": "ROWS", "startIndex": first, "endIndex": end },
                "inheritFromBefore": like,
            }}));
        } else if end > tab.rows {
            out.push(json!({ "appendDimension": {
                "sheetId": tab.id, "dimension": "ROWS", "length": end - tab.rows,
            }}));
        }
        for w in rows.cells {
            // a text stays one, also if it begins like a formula
            let value = match w.text.parse::<f64>() {
                Ok(n) if w.number => json!({ "numberValue": n }),
                _ => json!({ "stringValue": w.text }),
            };
            out.push(json!({ "updateCells": {
                "start": { "sheetId": tab.id, "rowIndex": w.row, "columnIndex": w.column },
                "rows": [{ "values": [{ "userEnteredValue": value }] }],
                "fields": "userEnteredValue",
            }}));
        }
    }
    Ok(out)
}

#[cfg(test)]
#[path = "google_tests.rs"]
mod tests;
