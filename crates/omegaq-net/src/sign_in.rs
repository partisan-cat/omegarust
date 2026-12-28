// SPDX-License-Identifier: GPL-3.0-or-later
//! Signing in on a service's own page, in the person's browser, which then comes back to this computer. OmegaQ sees no
//! password. The steps are those of OmegaQ for Java (`GoogleAuth`).

use std::{
    io::{BufRead as _, BufReader, ErrorKind, Read as _, Write as _},
    net::{Ipv4Addr, Ipv6Addr, TcpListener, TcpStream},
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, Instant},
};

use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use omegaq_core::{Error, Result, message::text, queries::Service};
use sha2::{Digest as _, Sha256};

use crate::cloud::{Account, Client, Keys, agent, ask_token, away, form};

/// Dropbox comes back only to an address that its registration names, with the port.
pub const DROPBOX_PORT: u16 = 47218;

/// A sign-in that a browser is to finish.
pub struct SignIn {
    service: Service,
    client: Client,
    listeners: Vec<TcpListener>,
    back: String,
    verifier: String,
    state: String,
    page: String,
    /// Where the way in comes from; a test has it somewhere else.
    pub(crate) place: Option<String>,
}

/// Something that nobody can guess.
fn chance(service: Service) -> Result<String> {
    let mut bytes = [0; 32];
    getrandom::fill(&mut bytes).map_err(|e| away(service, &e))?;
    Ok(URL_SAFE_NO_PAD.encode(bytes))
}

fn decoded(text: &str) -> String {
    let all = text.as_bytes();
    let mut out = Vec::with_capacity(all.len());
    let mut i = 0;
    while i < all.len() {
        let hex = (all[i] == b'%')
            .then(|| text.get(i + 1..i + 3))
            .flatten()
            .and_then(|h| u8::from_str_radix(h, 16).ok());
        match hex {
            Some(b) => {
                out.push(b);
                i += 2;
            }
            None => out.push(if all[i] == b'+' { b' ' } else { all[i] }),
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

impl SignIn {
    /// Prepares a sign-in.
    ///
    /// # Errors
    /// When this computer lets nothing listen.
    pub fn begin(service: Service, client: &Client) -> Result<Self> {
        let fixed = service == Service::Dropbox;
        let port = if fixed { DROPBOX_PORT } else { 0 };
        let wrong = |e: std::io::Error| {
            if fixed && e.kind() == ErrorKind::AddrInUse {
                Error::new("cloud.port", &[&port])
            } else {
                away(service, &e)
            }
        };
        // only this computer can reach it
        let first = TcpListener::bind((Ipv4Addr::LOCALHOST, port)).map_err(wrong)?;
        let port = first.local_addr().map_err(wrong)?.port();
        let mut listeners = vec![first];
        let page = match service {
            Service::Microsoft => crate::microsoft::login(client, "authorize"),
            Service::Dropbox => "https://www.dropbox.com/oauth2/authorize".into(),
            Service::Google | Service::Unknown => {
                "https://accounts.google.com/o/oauth2/v2/auth".into()
            }
        };
        let host = if service == Service::Google {
            "127.0.0.1"
        } else {
            // a browser may take this name for the other kind of address
            listeners.extend(TcpListener::bind((Ipv6Addr::LOCALHOST, port)));
            "localhost"
        };
        for l in &listeners {
            l.set_nonblocking(true).map_err(wrong)?;
        }
        let end = if fixed { "/" } else { "" };
        Ok(Self {
            service,
            client: client.clone(),
            listeners,
            back: format!("http://{host}:{port}{end}"),
            verifier: chance(service)?,
            state: chance(service)?,
            page,
            place: None,
        })
    }

    /// The address to open in the browser. Google's page also asks which file OmegaQ may use: with `only`, it shows only
    /// that one. `who` is the account that is proposed.
    #[must_use]
    pub fn address(&self, only: Option<&str>, who: Option<&str>) -> String {
        let challenge = URL_SAFE_NO_PAD.encode(Sha256::digest(self.verifier.as_bytes()));
        let kinds = crate::google::KINDS.join(",");
        let mut all = vec![
            ("client_id", self.client.client_id.as_str()),
            ("redirect_uri", &self.back),
            ("response_type", "code"),
            ("code_challenge", &challenge),
            ("code_challenge_method", "S256"),
            ("state", &self.state),
        ];
        match self.service {
            Service::Google | Service::Unknown => {
                all.push(("scope", crate::google::SCOPE));
                all.extend([("access_type", "offline"), ("prompt", "consent")]);
                all.push(("trigger_onepick", "true"));
                all.push(only.map_or(("mimetypes", &kinds), |id| ("file_ids", id)));
                all.extend(who.map(|w| ("login_hint", w)));
            }
            Service::Microsoft => {
                all.push(("scope", crate::microsoft::SCOPE));
                // many have an account at work and one of their own
                all.push(("prompt", "select_account"));
            }
            Service::Dropbox => {
                all.push(("scope", crate::dropbox::SCOPE));
                all.push(("token_access_type", "offline"));
            }
        }
        format!("{}?{}", self.page, form(&all))
    }

    /// Waits until the browser comes back. Gives the way in, and the IDs of the files that were chosen at Google.
    ///
    /// # Errors
    /// When the person says no, or takes longer than `most`; when `stop` becomes true; or when the service cannot be
    /// reached.
    pub fn wait(self, most: Duration, stop: &AtomicBool) -> Result<(Account, Vec<String>)> {
        let until = Instant::now() + most;
        let of = self.service.name();
        let answer = 'waiting: loop {
            if stop.load(Ordering::Relaxed) {
                return Err(Error::new("cloud.stopped", &[]));
            }
            if Instant::now() > until {
                return Err(Error::new("cloud.late", &[&of]));
            }
            for listener in &self.listeners {
                match listener.accept() {
                    Ok((stream, _)) => {
                        if let Some(answer) = self.answer(stream) {
                            break 'waiting answer;
                        }
                    }
                    Err(e) if e.kind() == ErrorKind::WouldBlock => {}
                    Err(e) => return Err(away(self.service, &e)),
                }
            }
            std::thread::sleep(Duration::from_millis(100));
        };
        let (code, picked) = answer?;
        let mut keys = Keys::new(self.service, self.client.clone(), String::new(), None);
        if let Some(place) = &self.place {
            place.clone_into(&mut keys.place);
        }
        let mut all = vec![
            ("code", code.as_str()),
            ("client_id", &self.client.client_id),
            ("redirect_uri", &self.back),
            ("grant_type", "authorization_code"),
            ("code_verifier", &self.verifier),
        ];
        if !self.client.client_secret.is_empty() {
            all.push(("client_secret", &self.client.client_secret));
        }
        let token = ask_token(self.service, &agent(), &keys.place, &all)?;
        let refresh = token.refresh_token.clone();
        let refresh = refresh.ok_or_else(|| Error::new("cloud.again", &[&of]))?;
        let place = std::mem::take(&mut keys.place);
        let mut keys = Keys::new(self.service, self.client, refresh, Some(&token));
        keys.place = place;
        Ok((Account::new(self.service, keys), picked))
    }

    /// Reads what a browser asks, and shows a page. `None`: it was not the service's answer.
    fn answer(&self, stream: TcpStream) -> Option<Result<(String, Vec<String>)>> {
        stream.set_nonblocking(false).ok()?;
        // browsers open connections that they do not use
        stream
            .set_read_timeout(Some(Duration::from_millis(1500)))
            .ok()?;
        let mut read = BufReader::new(stream).take(64 << 10);
        let mut first = String::new();
        read.read_line(&mut first).ok()?;
        let mut line = String::new();
        while read.read_line(&mut line).is_ok_and(|n| n > 2) {
            line.clear();
        }
        let path = first.split(' ').nth(1).unwrap_or_default();
        let (_, question) = path.split_once('?').unwrap_or_default();
        let value = |key: &str| {
            let of = |p: &str| {
                let (k, v) = p.split_once('=')?;
                (k == key).then(|| decoded(v))
            };
            question.split('&').find_map(of)
        };
        let service = self.service.name();
        // somebody else's page could send a browser here too
        let ours = value("state").is_some_and(|s| s == self.state);
        let out = ours.then(|| match value("code") {
            Some(code) => {
                let picked = value("picked_file_ids").unwrap_or_default();
                let picked = picked.split([',', ' ']).filter(|p| !p.is_empty());
                Ok((code, picked.map(str::to_owned).collect()))
            }
            None => {
                let why = value("error_description").or_else(|| value("error"));
                let why = why.unwrap_or_default();
                let why = why.lines().next().unwrap_or_default();
                Err(Error::new("cloud.refused", &[&service, &why]))
            }
        });
        let said = match &out {
            Some(Ok(_)) => text("cloud.page.done", &[]),
            Some(Err(e)) => e.to_string(),
            None => String::new(),
        };
        let said = said.replace('&', "&amp;").replace('<', "&lt;");
        let page = format!(
            "<!DOCTYPE html><meta charset=utf-8><title>OmegaQ</title><body style='font:16px system-ui;margin:3em'><p>{said}</p>"
        );
        let status = if out.is_some() {
            "200 OK"
        } else {
            "404 Not Found"
        };
        let head = format!(
            "HTTP/1.1 {status}\r\nContent-Type: text/html; charset=utf-8\r\nReferrer-Policy: no-referrer\r\nConnection: close\r\nContent-Length: {}\r\n\r\n",
            page.len()
        );
        let mut stream = read.into_inner().into_inner();
        stream.write_all((head + &page).as_bytes()).ok();
        stream.flush().ok();
        out
    }
}
