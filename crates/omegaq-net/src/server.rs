// SPDX-License-Identifier: GPL-3.0-or-later
//! `OmegaQ`'s own server, from the side of the programs.

use std::{fs::File, path::Path, sync::Arc, time::Duration};

use base64::{Engine, engine::general_purpose::STANDARD};
use omegaq_core::{
    Error, Result,
    wire::{self, Hello, No, PLACE, PORT, SignIn, SignedIn},
};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use sha2::{Digest, Sha256};
use ureq::{
    Agent, Body,
    http::{Method, Request, Response},
    tls::{Certificate, RootCerts, TlsConfig, TlsProvider},
};

/// The most bytes of an answer that is no file.
const ANSWER: u64 = 64 * 1024 * 1024;

/// Where a server is, and how to know it again. This is what is kept between two days.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Place {
    /// "https://translations.example:7443".
    pub address: String,
    /// The server's own authority (DER, in Base64), which the person has accepted. Only what it has signed is this
    /// server from then on. `None`: the computer itself knows who has signed.
    pub authority: Option<String>,
}

impl Place {
    /// What people compare with what the server says where it runs.
    #[must_use]
    pub fn fingerprint(&self) -> Option<String> {
        let der = STANDARD.decode(self.authority.as_ref()?).ok()?;
        Some(wire::fingerprint(&Sha256::digest(der)))
    }
}

/// A server that has answered for the first time. Nobody has said yet that it is the right one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Found(pub Place);

/// The address as it is used, from what somebody has typed: "name", "name:1234", "<https://name/>".
fn address(typed: &str) -> Result<String> {
    let odd = || Error::new("server.odd_address", &[&typed]);
    let typed = typed.trim();
    let (scheme, rest) = match typed.split_once("://") {
        Some((s, rest)) => (Some(s.to_lowercase()), rest),
        None => (None, typed),
    };
    let host = rest
        .split(['/', '?', '#'])
        .next()
        .unwrap_or_default()
        .to_lowercase();
    let odd_sign = |c: char| !(c.is_ascii_alphanumeric() || ".-:[]_".contains(c));
    if host.is_empty() || host.contains(odd_sign) {
        return Err(odd());
    }
    let after = host
        .rsplit_once(']')
        .map_or(host.as_str(), |(_, after)| after);
    let has_port = after.contains(':');
    // an address with IPv6 and no brackets
    if after.matches(':').count() > 1 {
        return Err(odd());
    }
    Ok(match scheme.as_deref() {
        None if has_port => format!("https://{host}"),
        None => format!("https://{host}:{PORT}"),
        Some("https") => format!("https://{host}"),
        Some("http") => {
            let name = host
                .rsplit_once(':')
                .map_or(host.as_str(), |(name, _)| name);
            // a password without HTTPS goes nowhere but to this computer
            if !["localhost", "127.0.0.1", "[::1]"].contains(&name) {
                return Err(Error::new("server.not_plain", &[]));
            }
            format!("http://{host}")
        }
        Some(_) => return Err(odd()),
    })
}

fn is_here(address: &str) -> bool {
    ["://localhost", "://127.", "://[::1]"]
        .iter()
        .any(|h| address.contains(h))
}

/// `tls`: who may have signed its certificate.
fn agent(address: &str, tls: TlsConfig) -> Agent {
    let config = Agent::config_builder()
        .tls_config(tls)
        .http_status_as_error(false)
        .max_redirects(0)
        .timeout_connect(Some(Duration::from_secs(10)))
        .timeout_send_request(Some(Duration::from_secs(30)))
        .timeout_recv_response(Some(Duration::from_mins(2)))
        .timeout_recv_body(Some(Duration::from_hours(1)))
        .user_agent("OmegaQ");
    if address.contains("://localhost") {
        // Windows tries ::1 first and waits there for seconds; a server on this computer is at 127.0.0.1
        let only = ureq::config::IpFamily::Ipv4Only;
        config.proxy(None).ip_family(only).build().into()
    } else if is_here(address) {
        config.proxy(None).build().into()
    } else {
        config.build().into()
    }
}

/// Whoever the computer itself trusts.
fn known() -> TlsConfig {
    TlsConfig::builder()
        .provider(TlsProvider::NativeTls)
        .root_certs(RootCerts::PlatformVerifier)
        .build()
}

fn with_rustls() -> ureq::tls::TlsConfigBuilder {
    // see the server's certificate.rs
    #[allow(deprecated)]
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    TlsConfig::builder()
        .provider(TlsProvider::Rustls)
        .unversioned_rustls_crypto_provider(provider)
}

/// Only what this authority has signed.
fn only(authority: &str) -> Result<TlsConfig> {
    let der = STANDARD.decode(authority);
    let der = der.map_err(|e| Error::new("server.certificate", &[&e]))?;
    let one = Certificate::from_der(&der).to_owned();
    let roots = RootCerts::new_with_certs(&[one]);
    Ok(with_rustls().root_certs(roots).build())
}

/// Whether the connection failed because of who signed the certificate.
fn is_other(e: &ureq::Error) -> bool {
    let about = |e: &rustls::Error| matches!(e, rustls::Error::InvalidCertificate(_));
    match e {
        ureq::Error::Rustls(e) => about(e),
        ureq::Error::Io(e) => e
            .get_ref()
            .and_then(|e| e.downcast_ref::<rustls::Error>())
            .is_some_and(about),
        _ => false,
    }
}

fn away(address: &str, e: &ureq::Error) -> Error {
    if is_other(e) {
        return Error::new("server.other", &[&address]);
    }
    Error::new("server.away", &[&address, e])
}

fn hello(agent: &Agent, address: &str) -> std::result::Result<Response<Body>, ureq::Error> {
    agent.get(format!("{address}{PLACE}/hello")).call()
}

fn said(address: &str, mut answer: Response<Body>) -> Result<Hello> {
    let none = || Error::new("server.none", &[&address]);
    let bytes = answer
        .body_mut()
        .with_config()
        .limit(1024 * 1024)
        .read_to_vec();
    let hello: Hello = serde_json::from_slice(&bytes.map_err(|_| none())?).map_err(|_| none())?;
    if hello.program != "OmegaQ" {
        return Err(none());
    }
    understood(address, hello.version)?;
    // a server knows best what programs that are older than it have to be able to do
    if hello.oldest > wire::VERSION {
        return Err(Error::new("server.newer", &[&address]));
    }
    Ok(hello)
}

/// Whether this program still understands a server of that version. The server says whether it understands this one.
fn understood(address: &str, version: u32) -> Result<()> {
    if version < wire::OLDEST {
        return Err(Error::new("server.older", &[&address]));
    }
    Ok(())
}

/// Asks a server who it is, for the first time. If it has signed its certificate itself, the person has to compare its
/// fingerprint before anything else is sent.
///
/// # Errors
/// When the address is none, or no server of `OmegaQ` answers there.
pub fn look(typed: &str) -> Result<Found> {
    let address = address(typed)?;
    let place = |authority| {
        Found(Place {
            address: address.clone(),
            authority,
        })
    };
    let first = hello(&agent(&address, known()), &address);
    let error = match first {
        Ok(answer) => {
            said(&address, answer)?;
            return Ok(place(None));
        }
        Err(e) => e,
    };
    // nobody there at all, or nobody that this computer knows
    if !address.starts_with("https://")
        || matches!(
            error,
            ureq::Error::ConnectionFailed | ureq::Error::HostNotFound
        )
    {
        return Err(away(&address, &error));
    }
    let any = with_rustls().disable_verification(true).build();
    let answer = hello(&agent(&address, any), &address).map_err(|e| away(&address, &e))?;
    let own = said(&address, answer)?.certificate;
    let own = own.ok_or_else(|| Error::new("server.not_trusted", &[&address]))?;
    // whoever answers has to have the key that belongs to it
    let sure = agent(&address, only(&own)?);
    let again = hello(&sure, &address).map_err(|e| away(&address, &e))?;
    said(&address, again)?;
    Ok(place(Some(own)))
}

/// A server that the person has accepted.
#[derive(Clone)]
pub struct Server {
    agent: Agent,
    place: Place,
    token: String,
}

impl Server {
    /// `token`: of an earlier sign-in, or nothing.
    ///
    /// # Errors
    /// When what was kept of its certificate is damaged.
    pub fn new(place: Place, token: &str) -> Result<Self> {
        let tls = match &place.authority {
            Some(own) => only(own)?,
            None => known(),
        };
        Ok(Self {
            agent: agent(&place.address, tls),
            place,
            token: token.to_owned(),
        })
    }

    #[must_use]
    pub fn place(&self) -> &Place {
        &self.place
    }

    /// What lets the person in; to be kept like a password.
    #[must_use]
    pub fn token(&self) -> &str {
        &self.token
    }

    fn request(&self, method: &Method, path: &str) -> ureq::http::request::Builder {
        let out = Request::builder()
            .method(method)
            .uri(format!("{}{PLACE}{path}", self.place.address))
            .header(wire::SPEAKS, wire::VERSION);
        if self.token.is_empty() {
            return out;
        }
        out.header("Authorization", format!("Bearer {}", self.token))
    }

    fn took(
        &self,
        answer: std::result::Result<Response<Body>, ureq::Error>,
    ) -> Result<Response<Body>> {
        let mut answer = answer.map_err(|e| away(&self.place.address, &e))?;
        // it can have been put in the place of another one since the last request
        let speaks = answer.headers().get(wire::SPEAKS);
        let speaks = wire::spoken(speaks.and_then(|v| v.to_str().ok()));
        understood(&self.place.address, speaks)?;
        if answer.status().is_success() {
            return Ok(answer);
        }
        let bytes = answer
            .body_mut()
            .with_config()
            .limit(1024 * 1024)
            .read_to_vec();
        let no: Option<No> = bytes.ok().and_then(|b| serde_json::from_slice(&b).ok());
        match no {
            Some(no) if !no.key.is_empty() => Err(no.into()),
            _ => Err(Error::new("server.said", &[&answer.status()])),
        }
    }

    fn read<T: DeserializeOwned>(&self, mut answer: Response<Body>) -> Result<T> {
        let bytes = answer.body_mut().with_config().limit(ANSWER).read_to_vec();
        let bytes = bytes.map_err(|e| away(&self.place.address, &e))?;
        serde_json::from_slice(&bytes)
            .map_err(|_| Error::new("server.none", &[&self.place.address]))
    }

    fn ask<T: DeserializeOwned>(&self, method: &Method, path: &str, with: Vec<u8>) -> Result<T> {
        let request = self
            .request(method, path)
            .header("Content-Type", "application/json");
        let request = request.body(with);
        let request = request.map_err(|e| Error::new("server.said", &[&e]))?;
        self.read(self.took(self.agent.run(request))?)
    }

    /// Asks for something: "/projects".
    ///
    /// # Errors
    /// When the server is away or says no.
    pub fn get<T: DeserializeOwned>(&self, path: &str) -> Result<T> {
        let request = self.request(&Method::GET, path).body(());
        let request = request.map_err(|e| Error::new("server.said", &[&e]))?;
        self.read(self.took(self.agent.run(request))?)
    }

    /// Sends something.
    ///
    /// # Errors
    /// When the server is away or says no.
    pub fn post<T: DeserializeOwned>(&self, path: &str, what: &impl Serialize) -> Result<T> {
        self.ask(
            &Method::POST,
            path,
            serde_json::to_vec(what).unwrap_or_default(),
        )
    }

    /// Puts something in the place of what is there.
    ///
    /// # Errors
    /// When the server is away or says no.
    pub fn put<T: DeserializeOwned>(&self, path: &str, what: &impl Serialize) -> Result<T> {
        self.ask(
            &Method::PUT,
            path,
            serde_json::to_vec(what).unwrap_or_default(),
        )
    }

    /// Takes something away.
    ///
    /// # Errors
    /// When the server is away or says no.
    pub fn delete(&self, path: &str) -> Result<()> {
        let request = self.request(&Method::DELETE, path).body(());
        let request = request.map_err(|e| Error::new("server.said", &[&e]))?;
        self.took(self.agent.run(request)).map(|_| ())
    }

    /// Signs in. From then on this is the person's own.
    ///
    /// # Errors
    /// When the server is away, or the name or the password is wrong.
    pub fn sign_in(&mut self, asked: &SignIn) -> Result<SignedIn> {
        self.token.clear();
        let said: SignedIn = self.post("/sign-in", asked)?;
        if let SignedIn::Token { token, .. } = &said {
            self.token.clone_from(token);
        }
        Ok(said)
    }

    /// Sends a file.
    ///
    /// # Errors
    /// When it cannot be read, or the server is away or says no.
    pub fn send_file<T: DeserializeOwned>(&self, path: &str, file: &Path) -> Result<T> {
        let odd = |e: &dyn std::fmt::Display| Error::new("file.not_read", &[&file.display(), e]);
        let from = File::open(file).map_err(|e| odd(&e))?;
        let size = from.metadata().map_err(|e| odd(&e))?.len();
        let request = self
            .request(&Method::POST, path)
            .header("Content-Type", "application/octet-stream")
            .header("Content-Length", size)
            // the server says no before the file is on its way, and not in the middle of it, when nobody listens
            .header("Expect", "100-continue")
            .body(from);
        let request = request.map_err(|e| Error::new("server.said", &[&e]))?;
        // a TM of a million entries takes the server minutes
        let request = self
            .agent
            .configure_request(request)
            .timeout_recv_response(Some(Duration::from_hours(1)))
            .build();
        self.read(self.took(self.agent.run(request))?)
    }

    /// Fetches something small, that is no file here.
    ///
    /// # Errors
    /// When the server is away or says no, or it is larger than `most`.
    pub fn fetch_bytes(&self, path: &str, most: u64) -> Result<Vec<u8>> {
        let request = self.request(&Method::GET, path).body(());
        let request = request.map_err(|e| Error::new("server.said", &[&e]))?;
        let mut answer = self.took(self.agent.run(request))?;
        let read = answer.body_mut().with_config().limit(most).read_to_vec();
        read.map_err(|e| Error::new("server.said", &[&e]))
    }

    /// Fetches a file. What is at `to` already stays until all of the new one is there.
    ///
    /// # Errors
    /// When the server is away or says no, or it cannot be written.
    pub fn fetch_file(&self, path: &str, to: &Path) -> Result<()> {
        let odd = |e: &dyn std::fmt::Display| Error::new("file.not_written", &[&to.display(), e]);
        let request = self.request(&Method::GET, path).body(());
        let request = request.map_err(|e| Error::new("server.said", &[&e]))?;
        let mut answer = self.took(self.agent.run(request))?;
        let mut part = to.as_os_str().to_owned();
        part.push(".part");
        let mut file = File::create(&part).map_err(|e| odd(&e))?;
        let copied = std::io::copy(&mut answer.body_mut().as_reader(), &mut file)
            .and_then(|_| file.sync_all());
        drop(file);
        copied
            .and_then(|()| std::fs::rename(&part, to))
            .map_err(|e| {
                let _ = std::fs::remove_file(&part);
                odd(&e)
            })
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::address;

    #[test]
    fn addresses_as_people_type_them() {
        let of = |typed: &str| address(typed).map_err(|e| e.key);
        assert_eq!(
            of(" Server.example "),
            Ok("https://server.example:7443".into())
        );
        assert_eq!(
            of("192.168.1.5:9000"),
            Ok("https://192.168.1.5:9000".into())
        );
        assert_eq!(
            of("https://omegaq.example/"),
            Ok("https://omegaq.example".into())
        );
        assert_eq!(of("[::1]"), Ok("https://[::1]:7443".into()));
        assert_eq!(
            of("http://localhost:7443"),
            Ok("http://localhost:7443".into())
        );
        assert_eq!(of("http://server.example"), Err("server.not_plain"));
        assert_eq!(of("http://localhost.example"), Err("server.not_plain"));
        for odd in ["", "ftp://x", "a b", "ana@server", "::1", "https://"] {
            assert_eq!(of(odd), Err("server.odd_address"), "{odd}");
        }
    }
}
