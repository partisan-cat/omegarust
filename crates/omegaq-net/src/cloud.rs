// SPDX-License-Identifier: GPL-3.0-or-later
//! What the services that keep files for others have in common: how OmegaQ is registered there, who is signed in, and
//! one way to read a table and to write new queries in it. What each does its own way is in `google.rs`,
//! `microsoft.rs` and `dropbox.rs`.

use std::{
    path::PathBuf,
    sync::{
        Mutex, MutexGuard, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

use omegaq_core::{
    Error, Result,
    formats::table::{Cell, Grid, Write},
    queries::{Asked, Cloud, Format, Service},
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use ureq::{
    Agent, Body,
    http::Response,
    tls::{RootCerts, TlsConfig, TlsProvider},
};

use crate::{dropbox::Dropbox, google::Google, microsoft::Microsoft};

/// A larger file is no query sheet.
const MOST: u64 = 100 << 20;

/// How OmegaQ is registered at a service. Of a program on people's computers nothing of this is a secret, though Google
/// calls a part of it so.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Client {
    pub client_id: String,
    /// Only Google has one.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub client_secret: String,
    /// Of Microsoft: the company, if only its people can use the registration.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub tenant: String,
}

impl Client {
    /// Reads the file that Google gives for an OAuth client, or what OmegaQ keeps for any service. `name` is only for
    /// messages.
    ///
    /// # Errors
    /// When it is something else, or of a website.
    pub fn read(name: &str, bytes: &[u8]) -> Result<Self> {
        let all: Value = serde_json::from_slice(bytes).unwrap_or_default();
        if all.get("web").is_some() {
            return Err(Error::new("google.web_client", &[&name]));
        }
        let own = all.get("installed").unwrap_or(&all);
        let client: Option<Self> = serde_json::from_value(own.clone()).ok();
        client
            .filter(|c| !c.client_id.trim().is_empty())
            .ok_or_else(|| Error::new("google.no_client", &[&name]))
    }

    /// One that a person has typed.
    ///
    /// # Errors
    /// When it cannot be one.
    pub fn typed(id: &str, tenant: &str) -> Result<Self> {
        let (id, tenant) = (id.trim(), tenant.trim());
        let plain = |t: &str| {
            t.chars()
                .all(|c| c.is_ascii_alphanumeric() || "-._".contains(c))
        };
        if id.is_empty() || !plain(id) || !plain(tenant) {
            return Err(Error::new("cloud.no_id", &[]));
        }
        Ok(Self {
            client_id: id.to_owned(),
            client_secret: String::new(),
            tenant: tenant.to_owned(),
        })
    }

    /// The registration that this program was built with, if any.
    #[must_use]
    pub fn built_in(service: Service) -> Option<Self> {
        let own = match service {
            Service::Google => option_env!("OMEGAQ_GOOGLE_CLIENT"),
            Service::Microsoft => option_env!("OMEGAQ_MICROSOFT_CLIENT"),
            Service::Dropbox => option_env!("OMEGAQ_DROPBOX_CLIENT"),
            Service::Unknown => None,
        }?;
        // a file of Google, or only an ID
        Self::read("", own.as_bytes())
            .or_else(|_| Self::typed(own, ""))
            .ok()
    }
}

/// Who is signed in.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Who {
    pub name: String,
    pub address: String,
}

/// A file that a service has.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct File {
    pub id: String,
    pub name: String,
    /// Another one as soon as anything has changed.
    pub version: String,
    /// What the service says it is.
    pub(crate) mime: String,
    /// It can only be read, through this link.
    pub(crate) only_link: Option<String>,
}

impl File {
    pub(crate) fn as_path(&self) -> PathBuf {
        PathBuf::from(&self.name)
    }
}

/// Somebody who is signed in at one of the services.
#[derive(Debug)]
pub enum Account {
    Google(Google),
    Microsoft(Microsoft),
    Dropbox(Dropbox),
}

impl Account {
    pub(crate) fn new(service: Service, keys: Keys) -> Self {
        match service {
            Service::Microsoft => Self::Microsoft(Microsoft::new(keys)),
            Service::Dropbox => Self::Dropbox(Dropbox::new(keys)),
            Service::Google | Service::Unknown => Self::Google(Google::new(keys)),
        }
    }

    /// What [`Self::keep`] gave, another day. `None`: it was for another registration.
    #[must_use]
    pub fn from_kept(service: Service, client: &Client, kept: &[u8]) -> Option<Self> {
        let kept: Kept = serde_json::from_slice(kept).ok()?;
        (kept.client == client.client_id && service != Service::Unknown).then(|| {
            Self::new(
                service,
                Keys::new(service, client.clone(), kept.refresh, None),
            )
        })
    }

    pub(crate) fn keys(&self) -> &Keys {
        match self {
            Self::Google(a) => &a.keys,
            Self::Microsoft(a) => &a.keys,
            Self::Dropbox(a) => &a.keys,
        }
    }

    /// What the computer is to keep in its store for passwords: whoever has it can open the files that this account
    /// has opened for OmegaQ.
    #[must_use]
    pub fn keep(&self) -> Vec<u8> {
        let keys = self.keys();
        keys.renewed.store(false, Ordering::Relaxed);
        let kept = Kept {
            client: keys.client.client_id.clone(),
            refresh: keys.refresh().clone(),
        };
        serde_json::to_vec(&kept).unwrap_or_default()
    }

    /// Whether the service has given something new to keep since then. The old one ends some day.
    #[must_use]
    pub fn is_renewed(&self) -> bool {
        self.keys().renewed.load(Ordering::Relaxed)
    }

    /// # Errors
    /// When the service cannot be reached, or does not accept the sign-in any more.
    pub fn who(&self) -> Result<Who> {
        match self {
            Self::Google(a) => a.who(),
            Self::Microsoft(a) => a.who(),
            Self::Dropbox(a) => a.who(),
        }
    }

    /// The file that a link leads to.
    ///
    /// # Errors
    /// When it leads to none, or to one that this account may not open.
    pub fn find(&self, link: &str) -> Result<Cloud> {
        let link = link.trim();
        let service = self.keys().service;
        let host = link.strip_prefix("https://").unwrap_or_default();
        let host = host.split(['/', '?', '#']).next().unwrap_or_default();
        if host.is_empty() || host.contains(['@', ' ']) {
            return Err(Error::new("cloud.no_link", &[&service.name()]));
        }
        match self {
            // there the file is chosen on a page of Google's
            Self::Google(_) => Err(Error::new("cloud.no_link", &[&service.name()])),
            Self::Microsoft(a) => a.find(link),
            Self::Dropbox(a) => a.find(link),
        }
    }

    /// What the service knows about a file.
    ///
    /// # Errors
    /// When this account may not open it, it is no table, or the service cannot be reached.
    pub fn file(&self, cloud: &Cloud) -> Result<File> {
        match self {
            Self::Google(a) => a.file(cloud),
            Self::Microsoft(a) => a.file(cloud),
            Self::Dropbox(a) => a.file(cloud),
        }
    }

    /// The bytes of a file, and a name that says what they are.
    ///
    /// # Errors
    /// When it cannot be read there, or is too large.
    pub fn read(&self, file: &File) -> Result<(PathBuf, Vec<u8>)> {
        match self {
            Self::Google(a) => a.read(file),
            Self::Microsoft(a) => a.read(file),
            Self::Dropbox(a) => a.read(file),
        }
    }

    /// Writes new queries in a file, each in a row of its own; nothing else in it changes.
    ///
    /// # Errors
    /// When somebody goes on changing it, when this account may only read it, when it does not have the columns, or
    /// when the service cannot be reached.
    pub fn ask(&self, cloud: &Cloud, format: &Format, new: &[Asked]) -> Result<()> {
        match self {
            Self::Google(a) => a.ask(cloud, format, new),
            Self::Microsoft(a) => a.ask(cloud, format, new),
            Self::Dropbox(a) => a.ask(cloud, format, new),
        }
    }
}

/// Whether signing in, or choosing the file, helps.
#[must_use]
pub fn needs_sign_in(error: &Error) -> bool {
    matches!(error.key, "cloud.again" | "cloud.not_there")
}

/// Whether a name is that of a table that can be read here.
pub(crate) fn is_table(name: &str) -> bool {
    let name = name.to_lowercase();
    [".csv", ".tsv", ".xlsx", ".xlsm"]
        .iter()
        .any(|e| name.ends_with(e))
}

// ---------------------------------------------------------------------- asking a service

pub(crate) fn agent() -> Agent {
    // the operating system's own encryption and certificates: a company may have some of its own
    let tls = TlsConfig::builder()
        .provider(TlsProvider::NativeTls)
        .root_certs(RootCerts::PlatformVerifier)
        .build();
    Agent::config_builder()
        .tls_config(tls)
        .https_only(!cfg!(test))
        // what the service says about it is in the answer
        .http_status_as_error(false)
        .timeout_global(Some(Duration::from_secs(120)))
        .timeout_connect(Some(Duration::from_secs(10)))
        .user_agent("OmegaQ")
        .build()
        .into()
}

pub(crate) fn away(service: Service, e: &dyn std::fmt::Display) -> Error {
    Error::new("cloud.away", &[&service.name(), e])
}

pub(crate) fn encoded(text: &str) -> String {
    let mut out = String::new();
    for b in text.bytes() {
        if b.is_ascii_alphanumeric() || b"-._~".contains(&b) {
            out.push(char::from(b));
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

pub(crate) fn form(all: &[(&str, &str)]) -> String {
    let all: Vec<String> = all
        .iter()
        .map(|(k, v)| format!("{k}={}", encoded(v)))
        .collect();
    all.join("&")
}

pub(crate) fn bytes_of(service: Service, mut answer: Response<Body>) -> Result<Vec<u8>> {
    let body = answer.body_mut().with_config().limit(MOST);
    body.read_to_vec().map_err(|e| away(service, &e))
}

#[derive(Deserialize)]
pub(crate) struct Token {
    pub access_token: String,
    #[serde(default)]
    pub expires_in: u64,
    pub refresh_token: Option<String>,
}

pub(crate) fn ask_token(
    service: Service,
    agent: &Agent,
    place: &str,
    all: &[(&str, &str)],
) -> Result<Token> {
    let answer = agent
        .post(place)
        .header("Content-Type", "application/x-www-form-urlencoded")
        .send(form(all).as_bytes())
        .map_err(|e| away(service, &e))?;
    let code = answer.status().as_u16();
    let body = bytes_of(service, answer)?;
    if code == 200 {
        return serde_json::from_slice(&body).map_err(|e| away(service, &e));
    }
    let all: Value = serde_json::from_slice(&body).unwrap_or_default();
    let why = all["error"].as_str().unwrap_or_default();
    if why == "invalid_grant" {
        return Err(Error::new("cloud.again", &[&service.name()]));
    }
    let said = all["error_description"].as_str().unwrap_or(why);
    // Microsoft adds lines with numbers for its own people
    let said = said.lines().next().unwrap_or_default();
    Err(Error::new("cloud.refused", &[&service.name(), &said]))
}

/// What the computer keeps for the next time, in its own store for passwords.
#[derive(Serialize, Deserialize)]
struct Kept {
    /// The registration that it is for: another one cannot use it.
    client: String,
    refresh: String,
}

struct Access {
    token: String,
    until: Instant,
}

impl Access {
    fn of(token: &Token) -> Self {
        // a new one a minute before
        let lasts = token.expires_in.saturating_sub(60).min(24 * 3600);
        Self {
            token: token.access_token.clone(),
            until: Instant::now() + Duration::from_secs(lasts),
        }
    }
}

/// The way in, and how it is renewed.
pub(crate) struct Keys {
    pub service: Service,
    pub client: Client,
    pub agent: Agent,
    /// Where new tokens come from; a test has it somewhere else.
    pub place: String,
    refresh: Mutex<String>,
    access: Mutex<Option<Access>>,
    renewed: AtomicBool,
}

// what it has must never get into a message
impl std::fmt::Debug for Keys {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Keys of {}", self.service.name())
    }
}

fn open<T>(lock: &Mutex<T>) -> MutexGuard<'_, T> {
    lock.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Keys {
    pub fn new(service: Service, client: Client, refresh: String, first: Option<&Token>) -> Self {
        Self {
            service,
            place: token_place(service, &client),
            client,
            agent: agent(),
            refresh: Mutex::new(refresh),
            access: Mutex::new(first.map(Access::of)),
            renewed: AtomicBool::new(false),
        }
    }

    fn refresh(&self) -> MutexGuard<'_, String> {
        open(&self.refresh)
    }

    fn token(&self) -> Result<String> {
        let mut access = open(&self.access);
        if let Some(there) = access.as_ref().filter(|a| a.until > Instant::now()) {
            return Ok(there.token.clone());
        }
        let refresh = self.refresh().clone();
        let mut all = vec![
            ("client_id", self.client.client_id.as_str()),
            ("refresh_token", &refresh),
            ("grant_type", "refresh_token"),
        ];
        if !self.client.client_secret.is_empty() {
            all.push(("client_secret", &self.client.client_secret));
        }
        let answer = ask_token(self.service, &self.agent, &self.place, &all)?;
        if let Some(new) = answer.refresh_token.clone().filter(|n| *n != refresh) {
            *self.refresh() = new;
            self.renewed.store(true, Ordering::Relaxed);
        }
        let new = Access::of(&answer);
        let token = new.token.clone();
        *access = Some(new);
        Ok(token)
    }

    /// Asks something; once more with a new token if the service does not accept the one that is there. Gives the status
    /// and the answer.
    pub fn send(
        &self,
        call: impl Fn(&str) -> std::result::Result<Response<Body>, ureq::Error>,
    ) -> Result<(u16, Vec<u8>)> {
        let mut again = true;
        loop {
            let token = format!("Bearer {}", self.token()?);
            let answer = call(&token).map_err(|e| away(self.service, &e))?;
            let code = answer.status().as_u16();
            if code == 401 && again {
                again = false;
                *open(&self.access) = None;
                continue;
            }
            return Ok((code, bytes_of(self.service, answer)?));
        }
    }

    pub fn json(&self, bytes: &[u8]) -> Result<Value> {
        serde_json::from_slice(bytes).map_err(|e| away(self.service, &e))
    }
}

fn token_place(service: Service, client: &Client) -> String {
    match service {
        Service::Microsoft => crate::microsoft::login(client, "token"),
        Service::Dropbox => "https://api.dropboxapi.com/oauth2/token".into(),
        Service::Google | Service::Unknown => "https://oauth2.googleapis.com/token".into(),
    }
}

/// Of those that say no: what most of them mean the same by.
pub(crate) fn refused(service: Service, code: u16, said: &str, name: &str) -> Error {
    let of = service.name();
    match code {
        401 => Error::new("cloud.again", &[&of]),
        403 => Error::new("cloud.forbidden", &[&of, &name]),
        404 | 410 => Error::new("cloud.not_there", &[&of, &name]),
        423 => Error::new("queries.open", &[&name]),
        429 | 503 => Error::new("cloud.slow", &[&of]),
        _ => Error::new("cloud.said", &[&of, &code, &said]),
    }
}

// ---------------------------------------------------------------------- rows for new queries

/// The new rows of one sheet.
pub(crate) struct Rows<'a> {
    /// Its place among the sheets, and its name.
    pub sheet: usize,
    pub name: &'a str,
    /// The first row, and the one after the last.
    pub first: u32,
    pub end: u32,
    /// Something is in them already: a formula, a tick box.
    pub filled: bool,
    pub cells: Vec<&'a Write>,
}

/// New cells, by their sheets.
pub(crate) fn rows_of<'a>(grid: &'a Grid, all: &'a [Write]) -> Result<Vec<Rows<'a>>> {
    let mut out: Vec<Rows<'a>> = Vec::new();
    for w in all {
        let at = grid.sheets.iter().position(|s| s.name == w.sheet);
        let sheet = at.ok_or_else(|| Error::new("queries.no_columns", &[]))?;
        if let Some(there) = out.iter_mut().find(|r| r.sheet == sheet) {
            there.first = there.first.min(w.row);
            there.end = there.end.max(w.row + 1);
            there.cells.push(w);
        } else {
            out.push(Rows {
                sheet,
                name: &grid.sheets[sheet].name,
                first: w.row,
                end: w.row + 1,
                filled: false,
                cells: vec![w],
            });
        }
    }
    let has = |c: &Cell| !c.writable || c.value.as_ref().is_some_and(|v| !v.is_empty());
    for r in &mut out {
        let mut rows = grid.sheets[r.sheet].rows.iter();
        r.filled =
            rows.any(|row| (r.first..r.end).contains(&row.index) && row.cells.iter().any(has));
    }
    Ok(out)
}
