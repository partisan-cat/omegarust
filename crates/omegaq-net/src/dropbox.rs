// SPDX-License-Identifier: GPL-3.0-or-later
//! Excel, CSV and TSV files in Dropbox, for query sheets. A link leads to the file. Dropbox itself refuses a new version
//! of a file that somebody has changed since it was read.

use std::{path::PathBuf, sync::OnceLock};

use omegaq_core::{
    Error, Result,
    queries::{Asked, Cloud, Format, Service, add},
};
use serde_json::{Value, json};

use crate::cloud::{File, Keys, Who, is_table, refused};

pub(crate) const SCOPE: &str =
    "account_info.read files.metadata.read files.content.read files.content.write sharing.read";

/// What a header can have: only ASCII.
fn for_header(value: &Value) -> String {
    let mut out = String::new();
    for c in value.to_string().chars() {
        if c.is_ascii() && c != '\u{7f}' {
            out.push(c);
        } else {
            let mut two = [0; 2];
            for u in c.encode_utf16(&mut two) {
                out.push_str(&format!("\\u{u:04x}"));
            }
        }
    }
    out
}

/// What Dropbox says it is that went wrong. `name` is of the file that it was about.
fn no(code: u16, body: &[u8], name: &str) -> Error {
    let of = Service::Dropbox;
    let all: Value = serde_json::from_slice(body).unwrap_or_default();
    // "path/not_found/..", for people who write programs
    let said = all["error_summary"].as_str().map(str::to_owned);
    let said = said.unwrap_or_else(|| String::from_utf8_lossy(body).chars().take(200).collect());
    let has = |word: &str| said.contains(word);
    match code {
        401 | 400 if has("missing_scope") || has("required scope") => {
            Error::new("cloud.permissions", &[&of.name()])
        }
        409 if has("shared_link_") => Error::new("cloud.not_known", &[&of.name()]),
        409 if has("conflict") => Error::new("queries.busy", &[&name]),
        409 if has("locked") => refused(of, 423, &said, name),
        409 if has("not_found") => refused(of, 404, &said, name),
        409 if has("permission") || has("restricted") || has("access") => {
            refused(of, 403, &said, name)
        }
        _ => refused(of, code, &said, name),
    }
}

/// Somebody who is signed in.
#[derive(Debug)]
pub struct Dropbox {
    pub(crate) keys: Keys,
    /// Where Dropbox is, and where its files are; a test has it somewhere else.
    pub(crate) api: String,
    pub(crate) content: String,
    /// Where the folders of a team begin: without it, only those of the person are there.
    root: OnceLock<String>,
}

impl Dropbox {
    pub(crate) fn new(keys: Keys) -> Self {
        Self {
            keys,
            api: "https://api.dropboxapi.com/2".into(),
            content: "https://content.dropboxapi.com/2".into(),
            root: OnceLock::new(),
        }
    }

    fn account(&self) -> Result<Value> {
        let place = format!("{}/users/get_current_account", self.api);
        let agent = &self.keys.agent;
        let (code, body) = self.keys.send(|token| {
            agent
                .post(&place)
                .header("Authorization", token)
                .send_empty()
        })?;
        if code != 200 {
            return Err(no(code, &body, ""));
        }
        self.keys.json(&body)
    }

    fn root(&self) -> Result<String> {
        if let Some(there) = self.root.get() {
            return Ok(there.clone());
        }
        let all = self.account()?;
        let id = all["root_info"]["root_namespace_id"].as_str();
        let root = id.map(|id| json!({ ".tag": "root", "root": id }).to_string());
        let root = root.unwrap_or_else(|| json!({ ".tag": "home" }).to_string());
        Ok(self.root.get_or_init(|| root).clone())
    }

    fn ask_for(&self, route: &str, arg: &Value, name: &str) -> Result<Value> {
        let place = format!("{}/{route}", self.api);
        let (agent, root, arg) = (&self.keys.agent, self.root()?, arg.to_string());
        let (code, body) = self.keys.send(|token| {
            agent
                .post(&place)
                .header("Authorization", token)
                .header("Dropbox-API-Path-Root", &root)
                .header("Content-Type", "application/json")
                .send(arg.as_bytes())
        })?;
        if code == 200 {
            self.keys.json(&body)
        } else {
            Err(no(code, &body, name))
        }
    }

    /// Fetches the bytes of a file, or puts others in their place.
    fn bytes(&self, route: &str, arg: &Value, put: Option<&[u8]>, name: &str) -> Result<Vec<u8>> {
        let place = format!("{}/{route}", self.content);
        let (agent, root, arg) = (&self.keys.agent, self.root()?, for_header(arg));
        let (code, body) = self.keys.send(|token| {
            let call = agent
                .post(&place)
                .header("Authorization", token)
                .header("Dropbox-API-Path-Root", &root)
                .header("Dropbox-API-Arg", &arg);
            match put {
                Some(bytes) => call
                    .header("Content-Type", "application/octet-stream")
                    .send(bytes),
                None => call.send_empty(),
            }
        })?;
        if code == 200 {
            Ok(body)
        } else {
            Err(no(code, &body, name))
        }
    }

    pub(crate) fn who(&self) -> Result<Who> {
        let all = self.account()?;
        let of = |v: &Value| v.as_str().unwrap_or_default().to_owned();
        Ok(Who {
            name: of(&all["name"]["display_name"]),
            address: of(&all["email"]),
        })
    }

    fn by_link(&self, link: &str) -> Result<Value> {
        let all = self.ask_for(
            "sharing/get_shared_link_metadata",
            &json!({ "url": link }),
            link,
        )?;
        if all[".tag"] != "file" {
            let name = all["name"].as_str().unwrap_or(link);
            return Err(Error::new("cloud.kind", &[&name]));
        }
        Ok(all)
    }

    fn file_of(all: &Value, only_link: Option<String>) -> Result<File> {
        let of = |key: &str| all[key].as_str().unwrap_or_default().to_owned();
        let file = File {
            id: of("id"),
            name: of("name"),
            version: of("rev"),
            mime: String::new(),
            only_link,
        };
        if is_table(&file.name) {
            Ok(file)
        } else {
            Err(Error::new("cloud.kind", &[&file.name]))
        }
    }

    pub(crate) fn find(&self, link: &str) -> Result<Cloud> {
        let file = Self::file_of(&self.by_link(link)?, None)?;
        Ok(Cloud {
            service: Service::Dropbox,
            id: file.id,
            name: file.name,
            link: link.to_owned(),
        })
    }

    pub(crate) fn file(&self, cloud: &Cloud) -> Result<File> {
        let own = self.ask_for(
            "files/get_metadata",
            &json!({ "path": cloud.id }),
            &cloud.name,
        );
        match own {
            Ok(all) => Self::file_of(&all, None),
            // it is not among the files of this person, but the link may open it
            Err(e) if e.key == "cloud.not_there" && !cloud.link.is_empty() => {
                Self::file_of(&self.by_link(&cloud.link)?, Some(cloud.link.clone()))
            }
            Err(e) => Err(e),
        }
    }

    pub(crate) fn read(&self, file: &File) -> Result<(PathBuf, Vec<u8>)> {
        let bytes = match &file.only_link {
            Some(link) => self.bytes(
                "sharing/get_shared_link_file",
                &json!({ "url": link }),
                None,
                &file.name,
            ),
            None => self.bytes(
                "files/download",
                &json!({ "path": file.id }),
                None,
                &file.name,
            ),
        };
        Ok((file.as_path(), bytes?))
    }

    pub(crate) fn ask(&self, cloud: &Cloud, format: &Format, new: &[Asked]) -> Result<()> {
        let mut last = Error::new("queries.busy", &[&cloud.name]);
        for _ in 0..5 {
            let file = self.file(cloud)?;
            if file.only_link.is_some() {
                return Err(Error::new("cloud.only_link", &[&file.name]));
            }
            let (path, bytes) = self.read(&file)?;
            let with = add(&path, &bytes, format, new)?;
            let arg = json!({
                "path": file.id,
                "mode": { ".tag": "update", "update": file.version },
                "strict_conflict": true,
            });
            match self.bytes("files/upload", &arg, Some(&with), &file.name) {
                Ok(_) => return Ok(()),
                // somebody else has written in it meanwhile: again, with theirs
                Err(e) if e.key == "queries.busy" => last = e,
                Err(e) => return Err(e),
            }
        }
        Err(last)
    }
}

#[cfg(test)]
#[path = "dropbox_tests.rs"]
mod tests;
